use plumage_kernel::{
    AnswerText, BranchName, Choices, CommitId, ItemName, PlumeName, Prose, QuestionId,
    QuestionText, UnixMillis,
};

use crate::{HoldError, Item, ItemState, ProgressEntry, ProgressNote};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Asking {
    pub question: QuestionText,
    pub considered: Prose,
    pub choices: Choices,
    pub so_far: Option<Prose>,
    pub branch: Option<BranchName>,
    pub commit: Option<CommitId>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Answer {
    pub text: AnswerText,
    pub by: PlumeName,
    pub at: UnixMillis,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Question {
    pub id: QuestionId,
    pub item: ItemName,
    pub asked_by: PlumeName,
    pub asked_at: UnixMillis,
    pub text: QuestionText,
    pub considered: Prose,
    pub choices: Choices,
    pub answer: Option<Answer>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AnswerError {
    #[error("{by} already answered this question")]
    AlreadyAnswered { by: PlumeName },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Noted {
    pub item: Item,
    pub question: Question,
    pub entry: ProgressEntry,
}

impl Question {
    pub fn repeats(&self, plume: &PlumeName, asking: &Asking) -> bool {
        &self.asked_by == plume
            && self.text == asking.question
            && self.considered == asking.considered
            && self.choices == asking.choices
    }
}

impl Item {
    pub fn ask(
        &self,
        plume: &PlumeName,
        now: UnixMillis,
        asking: &Asking,
        asked_before: usize,
    ) -> Result<Noted, HoldError> {
        self.held_by(plume, now)?;
        let number = u32::try_from(asked_before)
            .unwrap_or(u32::MAX)
            .saturating_add(1);
        let question = Question {
            id: QuestionId::of(&self.name, number),
            item: self.name.clone(),
            asked_by: plume.clone(),
            asked_at: now,
            text: asking.question.clone(),
            considered: asking.considered.clone(),
            choices: asking.choices.clone(),
            answer: None,
        };
        let asked = Prose::asked(&question.id, &question.text);
        let (done, left) = match &asking.so_far {
            Some(so_far) => (so_far.clone(), Some(asked)),
            None => (asked, None),
        };
        let note = ProgressNote {
            done,
            learned: Some(asking.considered.clone()),
            left,
            branch: asking.branch.clone(),
            commit: asking.commit.clone(),
        };
        let (item, entry) = self.log(plume, now, note)?;
        Ok(Noted {
            item: item.with_state(ItemState::Waiting(Box::new(question.clone()))),
            question,
            entry,
        })
    }

    pub fn answer(
        &self,
        question: &Question,
        by: &PlumeName,
        now: UnixMillis,
        text: &AnswerText,
    ) -> Result<Noted, AnswerError> {
        if let Some(answer) = &question.answer {
            return Err(AnswerError::AlreadyAnswered {
                by: answer.by.clone(),
            });
        }
        let entry = ProgressEntry {
            by: by.clone(),
            at: now,
            note: ProgressNote {
                done: Prose::answered(&question.id, &question.text, text),
                learned: None,
                left: None,
                branch: None,
                commit: None,
            },
        };
        Ok(Noted {
            item: self.with_state(ItemState::Open),
            question: Question {
                answer: Some(Answer {
                    text: text.clone(),
                    by: by.clone(),
                    at: now,
                }),
                ..question.clone()
            },
            entry,
        })
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::time::Duration;

    use plumage_kernel::{
        BranchName, Choices, ItemName, Line, Outcome, PlumeName, Prose, Title, UnixMillis,
    };

    use super::{AnswerError, Asking, Noted};
    use crate::{
        Assignee, Backlog, Brief, ClaimError, HoldError, Item, ItemState, Lease, Links, PauseLimit,
        Task,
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
        Asking {
            question: "Hello or hi?".parse().unwrap(),
            considered: "The readme uses both.".parse().unwrap(),
            choices: Choices::new(vec![
                Line::parse("Hello").unwrap(),
                Line::parse("Hi").unwrap(),
            ])
            .unwrap(),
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
            (question.asked_by, question.asked_at),
            (plume("tawny"), at(2))
        );
        assert_eq!(question.answer, None);
        assert_eq!(entry.note.done, Prose::parse("Half of it.").unwrap());
        assert_eq!(
            entry.note.left,
            Some(Prose::parse("Asked a person, as greeting-q2: Hello or hi?").unwrap())
        );
        assert!(entry.note.branch.is_some());
        assert_eq!(item.built_by, [plume("tawny")].into());
        assert_eq!(item.given_up_by, BTreeSet::new());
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
                plume: who,
                repo: "plumage".parse().unwrap(),
                tags: BTreeSet::new(),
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
        let kept = answered.question.answer.clone().unwrap();
        assert_eq!((kept.text, kept.by, kept.at), (answer, by.clone(), at(9)));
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
            Err(AnswerError::AlreadyAnswered { by: plume("barn") })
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
        let question = asked().question;
        let same = asking(None, None);
        assert!(question.repeats(&plume("tawny"), &same));
        assert!(!question.repeats(&plume("snowy"), &same));
        let other = Asking {
            question: "Where?".parse().unwrap(),
            ..same
        };
        assert!(!question.repeats(&plume("tawny"), &other));
    }
}
