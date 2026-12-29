use std::collections::BTreeSet;

use plumage_kernel::{
    AnswerText, Choice, Choices, CommitId, ItemName, Opening, PlumeName, Prose, Question,
    QuestionId, QuestionText, Remark, ReworkStuck, Statement, Step, UnixMillis,
};

use crate::{
    Asking, HoldError, Item, ItemState, Noted, ProgressEntry, ProgressNote, Task, WorkResult,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FailedVerdict<'a> {
    pub verification: &'a ItemName,
    pub reasons: &'a Prose,
}

const SAME_FAULT_SHARE: f64 = 0.6;
const FEWEST_WORDS_IN_A_FAULT: usize = 3;
const FEWEST_LETTERS_IN_A_WORD: usize = 3;
const WORDS_OF_A_POINT_THAT_HOLDS: [&str; 12] = [
    "pass",
    "passes",
    "passed",
    "passing",
    "holds",
    "hold",
    "true",
    "met",
    "satisfied",
    "correct",
    "verified",
    "confirmed",
];
const WORDS_OF_A_POINT_THAT_FAILS: [&str; 22] = [
    "not", "never", "fail", "fails", "failed", "failing", "missing", "without", "doesn", "don",
    "isn", "didn", "wasn", "aren", "cannot", "wrong", "broken", "still", "but", "however",
    "except", "only",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stuck {
    pub why: ReworkStuck,
    pub keeps_failing: Option<String>,
}

struct Named {
    line: String,
    words: BTreeSet<String>,
}

fn words_of(line: &str) -> Vec<String> {
    line.split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_lowercase)
        .collect()
}

fn is_point_that_holds(words: &[String]) -> bool {
    let says = |list: &[&str]| words.iter().any(|word| list.contains(&word.as_str()));
    says(&WORDS_OF_A_POINT_THAT_HOLDS) && !says(&WORDS_OF_A_POINT_THAT_FAILS)
}

fn faults_named(verdict: &Prose) -> Vec<Named> {
    verdict
        .as_str()
        .lines()
        .map(str::trim)
        .filter(|line| !line.starts_with('#') && !line.ends_with(':'))
        .filter(|line| !is_point_that_holds(&words_of(line)))
        .map(|line| Named {
            line: line.to_owned(),
            words: words_of(line)
                .into_iter()
                .filter(|word| word.chars().count() >= FEWEST_LETTERS_IN_A_WORD)
                .collect(),
        })
        .filter(|named| named.words.len() >= FEWEST_WORDS_IN_A_FAULT)
        .collect()
}

fn same_fault(first: &BTreeSet<String>, second: &BTreeSet<String>) -> bool {
    let shared = first.intersection(second).count();
    let either = first.union(second).count();
    let share =
        u32::try_from(shared).map_or(1.0, f64::from) / u32::try_from(either).map_or(1.0, f64::from);
    share >= SAME_FAULT_SHARE
}

pub fn first_fault(verdict: &Prose) -> Option<String> {
    faults_named(verdict)
        .into_iter()
        .next()
        .map(|named| named.line)
}

pub fn why_not_fixed_again(earlier: Option<&Prose>, now: &Prose) -> Option<Stuck> {
    let named = faults_named(now);
    if named.is_empty() {
        return Some(Stuck {
            why: ReworkStuck::NothingToFix,
            keeps_failing: None,
        });
    }
    let before = earlier.map(faults_named).unwrap_or_default();
    named
        .into_iter()
        .find(|fault| {
            before
                .iter()
                .any(|old| same_fault(&fault.words, &old.words))
        })
        .map(|fault| Stuck {
            why: ReworkStuck::SameFault,
            keeps_failing: Some(fault.line),
        })
}

impl Item {
    pub fn is_waiting_for_news(&self) -> bool {
        self.needs_person && matches!(self.state, ItemState::Waiting(_))
    }

    #[must_use]
    pub(crate) fn waiting_for_news(
        self,
        by: &PlumeName,
        at: UnixMillis,
        stuck: &Stuck,
        verdicts: Prose,
    ) -> Item {
        let question = Question {
            id: QuestionId::of(&self.name, 1),
            item: self.name.clone(),
            opening: Opening {
                by: by.clone(),
                at,
                statement: Statement {
                    question: QuestionText::failed_again(stuck.why),
                    why_it_matters: Prose::rework_stuck(stuck.why, stuck.keeps_failing.as_deref()),
                    facts: verdicts,
                    choices: Choices::default(),
                },
            },
            later: Vec::new(),
        };
        Item {
            needs_person: true,
            ..self.with_state(ItemState::Waiting(Box::new(question)))
        }
    }

    pub fn learned(&self, by: &PlumeName, now: UnixMillis, what: &Remark) -> Option<Noted> {
        let ItemState::Waiting(question) = &self.state else {
            return None;
        };
        if !self.needs_person {
            return None;
        }
        let question = question.followed_by(by, now, Step::Withdrawn(what.clone()));
        Some(Noted {
            item: self.with_state(ItemState::Open).allowed(),
            entry: ProgressEntry {
                by: by.clone(),
                at: now,
                note: ProgressNote {
                    done: Prose::withdrawn(&question.id, what),
                    learned: None,
                    left: None,
                    branch: None,
                    commit: None,
                },
            },
            question,
        })
    }

    pub fn accepted_unchanged(
        &self,
        question: &Question,
        answer: &AnswerText,
    ) -> Option<(WorkResult, Prose)> {
        let statement = question.statement();
        let commit = self.brief.base_commit.as_ref()?;
        let handed_in = statement.question == QuestionText::handed_in_unchanged();
        if !handed_in || !answer.picks(&Choice::right_as_it_is()) {
            return None;
        }
        let result = WorkResult {
            by: None,
            summary: statement.facts.clone(),
            final_commit: Some(commit.clone()),
            checked: None,
        };
        Some((result, Prose::accepted_unchanged(&question.id, commit)))
    }

    pub fn hands_in_unchanged(&self, commit: Option<&CommitId>) -> bool {
        matches!(self.task, Task::Work)
            && self.links.reworks.is_some()
            && commit.is_some()
            && commit == self.brief.base_commit.as_ref()
    }

    pub fn wait_unchanged(
        &self,
        plume: &PlumeName,
        now: UnixMillis,
        handed_in: (&CommitId, &Prose),
        asked_before: usize,
    ) -> Result<Noted, HoldError> {
        let (commit, summary) = handed_in;
        let asking = Asking {
            statement: Statement {
                question: QuestionText::handed_in_unchanged(),
                why_it_matters: Prose::rework_waits(),
                facts: summary.clone(),
                choices: Choices::right_as_it_is(),
            },
            so_far: None,
            branch: None,
            commit: Some(commit.clone()),
        };
        let noted = self.ask(plume, now, &asking, asked_before)?;
        Ok(Noted {
            item: Item {
                needs_person: true,
                ..noted.item
            },
            ..noted
        })
    }
}
