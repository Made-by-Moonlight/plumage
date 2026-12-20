use plumage_kernel::{
    AnswerText, BranchName, CommitId, Opening, PlumeName, Prose, Question, QuestionId, Remark,
    Settled, Stage, Statement, Step, UnixMillis,
};

use crate::{HoldError, Item, ItemState, ProgressEntry, ProgressNote};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Asking {
    pub statement: Statement,
    pub so_far: Option<Prose>,
    pub branch: Option<BranchName>,
    pub commit: Option<CommitId>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum WantMoreError {
    #[error(transparent)]
    Settled(#[from] Settled),
    #[error("{by} already asked for more context")]
    AlreadyWanted { by: PlumeName },
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum WithdrawError {
    #[error(transparent)]
    Settled(#[from] Settled),
    #[error(transparent)]
    NotHeld(#[from] HoldError),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Noted {
    pub item: Item,
    pub question: Question,
    pub entry: ProgressEntry,
}

fn entry(by: &PlumeName, at: UnixMillis, done: Prose) -> ProgressEntry {
    ProgressEntry {
        by: by.clone(),
        at,
        note: ProgressNote {
            done,
            learned: None,
            left: None,
            branch: None,
            commit: None,
        },
    }
}

impl Item {
    pub fn open_question(&self) -> Option<&Question> {
        match &self.state {
            ItemState::Waiting(question) => Some(question),
            ItemState::Open | ItemState::Claimed(_) | ItemState::Done(_) => {
                self.to_explain.as_deref()
            }
        }
    }

    pub fn ask(
        &self,
        plume: &PlumeName,
        now: UnixMillis,
        asking: &Asking,
        asked_before: usize,
    ) -> Result<Noted, HoldError> {
        self.held_by(plume, now)?;
        let Statement {
            question: text,
            facts,
            ..
        } = &asking.statement;
        let (question, asked) = if let Some(question) = &self.to_explain {
            let step = Step::Stated(asking.statement.clone());
            let asked = Prose::explained(&question.id, text);
            (question.followed_by(plume, now, step), asked)
        } else {
            let number = u32::try_from(asked_before).unwrap_or(u32::MAX);
            let id = QuestionId::of(&self.name, number.saturating_add(1));
            let asked = Prose::asked(&id, text);
            let question = Question {
                id,
                item: self.name.clone(),
                opening: Opening {
                    by: plume.clone(),
                    at: now,
                    statement: asking.statement.clone(),
                },
                later: Vec::new(),
            };
            (question, asked)
        };
        let (done, left) = match &asking.so_far {
            Some(so_far) => (so_far.clone(), Some(asked)),
            None => (asked, None),
        };
        let note = ProgressNote {
            done,
            learned: Some(facts.clone()),
            left,
            branch: asking.branch.clone(),
            commit: asking.commit.clone(),
        };
        let (item, entry) = self.log(plume, now, note)?;
        Ok(Noted {
            item: Item {
                state: ItemState::Waiting(Box::new(question.clone())),
                to_explain: None,
                ..item
            },
            question,
            entry,
        })
    }

    pub fn want_more(
        &self,
        question: &Question,
        by: &PlumeName,
        now: UnixMillis,
        missing: Option<&Remark>,
    ) -> Result<Noted, WantMoreError> {
        question.still_open()?;
        if let Stage::AwaitsPlume { wanted_by: by } = question.stage() {
            return Err(WantMoreError::AlreadyWanted { by });
        }
        let question = question.followed_by(by, now, Step::MoreWanted(missing.cloned()));
        Ok(Noted {
            item: Item {
                to_explain: Some(Box::new(question.clone())),
                ..self.with_state(ItemState::Open)
            },
            entry: entry(by, now, Prose::more_wanted(&question.id, missing)),
            question,
        })
    }

    pub fn answer(
        &self,
        question: &Question,
        by: &PlumeName,
        now: UnixMillis,
        text: &AnswerText,
    ) -> Result<Noted, Settled> {
        question.still_open()?;
        let state = match &self.state {
            ItemState::Waiting(_) => ItemState::Open,
            ItemState::Open | ItemState::Claimed(_) | ItemState::Done(_) => self.state.clone(),
        };
        let asked = &question.statement().question;
        Ok(Noted {
            item: Item {
                to_explain: None,
                ..self.with_state(state).allowed()
            },
            entry: entry(by, now, Prose::answered(&question.id, asked, text)),
            question: question.followed_by(by, now, Step::Answered(text.clone())),
        })
    }

    pub fn withdraw(
        &self,
        question: &Question,
        plume: &PlumeName,
        now: UnixMillis,
        reason: &Remark,
    ) -> Result<Noted, WithdrawError> {
        question.still_open()?;
        self.held_by(plume, now)?;
        Ok(Noted {
            item: Item {
                to_explain: None,
                ..self.clone()
            },
            entry: entry(plume, now, Prose::withdrawn(&question.id, reason)),
            question: question.followed_by(plume, now, Step::Withdrawn(reason.clone())),
        })
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::time::Duration;

    use plumage_kernel::{
        BranchName, Choice, Choices, ItemName, Line, Outcome, PlumeName, Prose, Remark, Settled,
        Stage, Statement, Step, Title, UnixMillis, Verdict,
    };

    use super::{Asking, Noted, WantMoreError, WithdrawError};
    use crate::{
        Assignee, Backlog, Brief, CheckError, CheckRuns, ClaimError, HoldError, Item, ItemState,
        JudgeError, Judgement, Lease, Links, PauseLimit, Reviewed, SubmitError, Task, WorkResult,
    };

    const LEASE: Lease = Lease {
        ttl: Duration::from_secs(60),
    };
    const NOBODY: BTreeSet<PlumeName> = BTreeSet::new();

    fn at(secs: i64) -> UnixMillis {
        UnixMillis::new(secs * 1000)
    }

    fn plume(raw: &str) -> PlumeName {
        PlumeName::parse(raw).unwrap()
    }

    fn held(task: Task) -> Item {
        let item = Item::new(
            ItemName::parse("greeting").unwrap(),
            Title::parse("Greet the reader").unwrap(),
            task,
            BTreeSet::new(),
            Brief {
                outcome: Some(Outcome::parse("The greeting exists.").unwrap()),
                repo: Some("plumage".parse().unwrap()),
                ..Brief::default()
            },
            Links::default(),
            at(0),
        );
        let claimed = item.unwrap().claim(&plume("tawny"), at(1), LEASE, &NOBODY);
        claimed.unwrap()
    }

    fn asking(branch: Option<&str>, so_far: Option<&str>) -> Asking {
        let choice = |text, leads_to| Choice {
            text: Line::parse(text).unwrap(),
            leads_to: Line::parse(leads_to).unwrap(),
        };
        Asking {
            statement: Statement {
                question: "Hello or hi?".parse().unwrap(),
                why_it_matters: "It is the first thing a reader sees.".parse().unwrap(),
                facts: "README.md uses both.".parse().unwrap(),
                choices: Choices::new(vec![
                    choice("Hello", "A formal page."),
                    choice("Hi", "A casual page."),
                ])
                .unwrap(),
            },
            so_far: so_far.map(|raw| raw.parse().unwrap()),
            branch: branch.map(|raw| BranchName::parse(raw).unwrap()),
            commit: None,
        }
    }

    fn asked() -> Noted {
        let asking = asking(Some("plumage-saved/x"), Some("Half of it."));
        held(Task::Work)
            .ask(&plume("tawny"), at(2), &asking, 1)
            .unwrap()
    }

    #[test]
    fn asking_ends_the_hold_and_keeps_the_question_and_the_work() {
        let Noted {
            item,
            question,
            entry,
        } = asked();
        assert_eq!(item.state, ItemState::Waiting(Box::new(question.clone())));
        assert_eq!(question.id.as_str(), "greeting-q2");
        assert_eq!(question.item, item.name);
        assert_eq!(
            (&question.opening.by, question.opening.at),
            (&plume("tawny"), at(2))
        );
        assert_eq!(question.stage(), Stage::AwaitsPerson);
        assert_eq!(question.settled_at(), None);
        assert_eq!(entry.note.done, Prose::parse("Half of it.").unwrap());
        assert_eq!(
            entry.note.left,
            Some(Prose::parse("Asked a person, as greeting-q2: Hello or hi?").unwrap())
        );
        assert!(entry.note.branch.is_some());
        assert_eq!(item.built_by, [plume("tawny")].into());
        assert!(item.given_up_by.is_empty());
    }

    #[test]
    fn only_the_holder_asks() {
        let ask = |item: &Item, who, now| {
            item.ask(&plume(who), at(now), &asking(None, None), 0)
                .map(|noted| noted.question.id.to_string())
        };
        let item = held(Task::Work);
        assert_eq!(ask(&item, "tawny", 2), Ok("greeting-q1".to_owned()));
        assert_eq!(
            ask(&item, "snowy", 2),
            Err(HoldError::ClaimedByOther { by: plume("tawny") })
        );
        assert_eq!(ask(&item, "tawny", 61), Err(HoldError::LeaseExpired));
        assert_eq!(ask(&asked().item, "tawny", 3), Err(HoldError::NotClaimed));
    }

    #[test]
    fn nobody_gets_or_holds_an_item_while_its_question_is_open() {
        let Noted { item, question, .. } = asked();
        let later = at(1_000_000);
        assert_eq!(item.state_at(later), item.state);
        for who in ["tawny", "snowy"] {
            let who = plume(who);
            assert_eq!(
                item.claim(&who, later, LEASE, &NOBODY),
                Err(ClaimError::AwaitsAnswer {
                    question: question.id.clone()
                })
            );
            assert_eq!(item.renew(&who, later, LEASE), Err(HoldError::NotClaimed));
            let limit = PauseLimit::default();
            assert_eq!(item.pause(&who, later, limit), Err(HoldError::NotClaimed));
            let assignee = Assignee {
                craft: None,
                plume: who,
                repos: ["plumage".parse().unwrap()].into(),
                tags: BTreeSet::new(),
                explains_questions: true,
            };
            let backlog = Backlog::new([&item], later);
            assert_eq!(backlog.offer(&item, &assignee, LEASE), None);
        }
    }

    #[test]
    fn an_answer_opens_the_item_for_the_plume_that_asked_too() {
        let Noted { item, question, .. } = asked();
        let answer = "Hello.".parse().unwrap();
        let by = plume("barn");
        let answered = item.answer(&question, &by, at(9), &answer).unwrap();

        assert_eq!(answered.item.state, ItemState::Open);
        assert_eq!(answered.item.built_by, [plume("tawny")].into());
        assert!(
            answered
                .item
                .claim(&plume("tawny"), at(10), LEASE, &NOBODY)
                .is_ok()
        );
        assert!(answered.question.ends_with(&by, &Step::Answered(answer)));
        assert_eq!(answered.question.settled_at(), Some(at(9)));
        assert_eq!(answered.entry.by, by);
        assert_eq!(
            answered.entry.note.done.as_str(),
            "Answered greeting-q2: Hello or hi?\nThe answer: Hello."
        );
    }

    #[test]
    fn a_question_is_answered_once() {
        let Noted { item, question, .. } = asked();
        let answer = "Hello.".parse().unwrap();
        let answered = item
            .answer(&question, &plume("barn"), at(9), &answer)
            .unwrap();
        assert_eq!(
            answered
                .item
                .answer(&answered.question, &plume("elf"), at(10), &answer),
            Err(Settled::Answered { by: plume("barn") })
        );
    }

    #[test]
    fn a_verifier_asks_too_and_builds_nothing_by_it() {
        let item = held(Task::Verify(ItemName::parse("work").unwrap()));
        let noted = item.ask(&plume("tawny"), at(2), &asking(None, None), 0);
        let noted = noted.unwrap();
        assert!(matches!(noted.item.state, ItemState::Waiting(_)));
        assert_eq!(noted.item.built_by, BTreeSet::new());
    }

    #[test]
    fn asking_the_same_again_is_a_repeat() {
        let Noted { item, question, .. } = asked();
        let same = asking(None, None).statement;
        assert!(question.was_put_by(&plume("tawny"), &same));
        assert!(!question.was_put_by(&plume("snowy"), &same));
        let other = Statement {
            question: "Where?".parse().unwrap(),
            ..same.clone()
        };
        assert!(!question.was_put_by(&plume("tawny"), &other));
        let unclear = item.want_more(&question, &plume("barn"), at(3), None);
        assert!(!unclear.unwrap().question.was_put_by(&plume("tawny"), &same));
    }

    fn remark(raw: &str) -> Remark {
        raw.parse().unwrap()
    }

    fn unclear() -> Noted {
        let Noted { item, question, .. } = asked();
        item.want_more(
            &question,
            &plume("barn"),
            at(3),
            Some(&remark("Who reads it?")),
        )
        .unwrap()
    }

    fn explaining(who: &str) -> Item {
        unclear()
            .item
            .claim(&plume(who), at(4), LEASE, &NOBODY)
            .unwrap()
    }

    #[test]
    fn wanting_more_context_gives_the_question_back_to_the_plumes() {
        let Noted {
            item,
            question,
            entry,
        } = unclear();
        assert_eq!(item.state, ItemState::Open);
        assert_eq!(item.open_question(), Some(&question));
        assert_eq!(
            entry.note.done.as_str(),
            "Asked for more context before answering greeting-q2: Who reads it?"
        );
        assert_eq!(
            item.want_more(&question, &plume("elf"), at(4), None),
            Err(WantMoreError::AlreadyWanted { by: plume("barn") })
        );
    }

    #[test]
    fn an_explanation_goes_on_the_same_question_any_number_of_times() {
        let mut item = explaining("snowy");
        for round in 1..=3 {
            let explained = item
                .ask(&plume("snowy"), at(5), &asking(None, None), 9)
                .unwrap();
            assert_eq!(explained.question.id.as_str(), "greeting-q2");
            assert_eq!(explained.question.later.len(), 2 * round);
            assert_eq!(explained.question.stage(), Stage::AwaitsPerson);
            assert!(matches!(explained.item.state, ItemState::Waiting(_)));
            assert_eq!(explained.item.to_explain, None);
            let again = explained
                .item
                .want_more(&explained.question, &plume("barn"), at(6), None)
                .unwrap();
            let held = again
                .item
                .claim(&plume("snowy"), at(6), LEASE, &NOBODY)
                .unwrap();
            item = held;
        }
        assert!(item.given_up_by.is_empty());
    }

    #[test]
    fn nothing_is_handed_in_while_its_question_is_open() {
        let item = explaining("tawny");
        let submit = |item: &Item| {
            item.submit(
                &plume("tawny"),
                at(5),
                "Guessed.".parse().unwrap(),
                Some("a".repeat(40).parse().unwrap()),
            )
            .map(|_| ())
        };
        let question = item.open_question().unwrap().clone();
        assert_eq!(
            submit(&item),
            Err(SubmitError::QuestionOpen {
                question: question.id.clone()
            })
        );
        let answer = "Hello.".parse().unwrap();
        let answered = item.answer(&question, &plume("barn"), at(5), &answer);
        let answered = answered.unwrap();
        assert_eq!(answered.item.state, item.state);
        assert_eq!(submit(&answered.item), Ok(()));
    }

    #[test]
    fn neither_checks_nor_a_verdict_close_an_item_with_an_open_question() {
        let item = explaining("tawny");
        let handed_in = WorkResult {
            by: Some(plume("tawny")),
            summary: "Before it asked.".parse().unwrap(),
            final_commit: None,
            checked: None,
        };
        let runs = CheckRuns::new(Vec::new()).unwrap();
        assert_eq!(
            item.check(&plume("tawny"), at(5), Some(&handed_in), None, runs),
            Err(CheckError::NotSubmitted)
        );
        let check = Item {
            task: Task::Verify(ItemName::parse("work").unwrap()),
            ..item
        };
        let judgement = Judgement {
            verdict: Verdict::Pass,
            reasons: "Looks right.".parse().unwrap(),
            commit: None,
        };
        let work = held(Task::Work);
        let reviewed = Reviewed {
            work: &work,
            commit: None,
            builders: BTreeSet::new(),
        };
        assert!(matches!(
            check.judge(&plume("tawny"), at(5), &judgement, &reviewed),
            Err(JudgeError::QuestionOpen { question }) if question.as_str() == "greeting-q2"
        ));
    }

    #[test]
    fn the_plume_that_explains_can_withdraw_the_question_and_goes_on() {
        let item = explaining("snowy");
        let question = item.open_question().unwrap().clone();
        let reason = remark("STYLE.md says Hello.");
        let withdraw = |who| item.withdraw(&question, &plume(who), at(5), &reason);
        assert_eq!(
            withdraw("tawny"),
            Err(WithdrawError::NotHeld(HoldError::ClaimedByOther {
                by: plume("snowy")
            }))
        );
        let withdrawn = withdraw("snowy").unwrap();
        assert_eq!(withdrawn.item.state, item.state);
        assert_eq!(withdrawn.item.open_question(), None);
        assert_eq!(withdrawn.question.settled_at(), Some(at(5)));
        let settled = Settled::Withdrawn { by: plume("snowy") };
        let person = plume("barn");
        assert_eq!(
            withdrawn
                .item
                .answer(&withdrawn.question, &person, at(6), &"Hi.".parse().unwrap()),
            Err(settled.clone())
        );
        assert_eq!(
            withdrawn
                .item
                .want_more(&withdrawn.question, &person, at(6), None),
            Err(WantMoreError::Settled(settled.clone()))
        );
        assert_eq!(
            withdrawn
                .item
                .withdraw(&withdrawn.question, &plume("snowy"), at(6), &reason),
            Err(WithdrawError::Settled(settled))
        );
    }

    #[test]
    fn explaining_comes_first_and_only_for_plumes_that_can() {
        let offer = |item: &Item, who, explains_questions| {
            let assignee = Assignee {
                craft: None,
                plume: plume(who),
                repos: ["plumage".parse().unwrap()].into(),
                tags: BTreeSet::new(),
                explains_questions,
            };
            Backlog::new([item], at(4))
                .offer(item, &assignee, LEASE)
                .map(|offer| offer.rank)
        };
        let unclear = unclear().item;
        assert_eq!(offer(&unclear, "tawny", false), None);
        let plain = Item {
            to_explain: None,
            added_at: at(-9),
            ..unclear.clone()
        };
        assert!(offer(&unclear, "tawny", true) < offer(&unclear, "snowy", true));
        assert!(offer(&unclear, "snowy", true) < offer(&plain, "snowy", true));
    }
}
