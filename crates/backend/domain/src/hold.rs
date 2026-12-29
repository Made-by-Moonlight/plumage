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
const DEEPEST_HEADING: usize = 7;
const SECTIONS_THAT_HOLD: [&str; 3] = ["what holds", "what already works", "checks"];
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

struct Marker {
    level: usize,
    holds: bool,
}

fn marker_of(raw: &str) -> Option<Marker> {
    let trimmed = raw.trim_start();
    let indent = raw.len() - trimmed.len();
    let hashes = trimmed.chars().take_while(|c| *c == '#').count();
    let label = trimmed
        .trim_start_matches(['#', '*', '_', '-', '>', ' ', '\t'])
        .trim_end_matches([':', '*', '_', ' ', '\t'])
        .to_lowercase();
    let words = words_of(&label);
    let names_a_section = SECTIONS_THAT_HOLD.contains(&label.as_str());
    let is_a_point = words.first().is_some_and(|word| word == "point");
    let holds = names_a_section || is_point_that_holds(&words);
    if hashes > 0 {
        Some(Marker {
            level: hashes,
            holds,
        })
    } else if is_a_point {
        Some(Marker {
            level: 1 + indent,
            holds,
        })
    } else if names_a_section {
        Some(Marker {
            level: DEEPEST_HEADING + indent,
            holds,
        })
    } else {
        None
    }
}

fn lines_outside_points_that_hold(verdict: &Prose) -> Vec<&str> {
    let mut skipping: Option<usize> = None;
    let mut kept = Vec::new();
    for raw in verdict.as_str().lines() {
        if let Some(marker) = marker_of(raw) {
            if skipping.is_some_and(|level| marker.level <= level) {
                skipping = None;
            }
            if marker.holds && skipping.is_none() {
                skipping = Some(marker.level);
            }
        }
        if skipping.is_none() {
            kept.push(raw.trim());
        }
    }
    kept
}

fn faults_named(verdict: &Prose) -> Vec<Named> {
    lines_outside_points_that_hold(verdict)
        .into_iter()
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

#[cfg(test)]
mod tests {
    use super::*;

    fn verdict(text: &str) -> Prose {
        Prose::parse(text).unwrap()
    }

    fn stuck_on(earlier: &str, now: &str) -> Option<Stuck> {
        why_not_fixed_again(Some(&verdict(earlier)), &verdict(now))
    }

    #[test]
    fn a_line_under_a_passing_point_is_never_compared() {
        let earlier = "Point 1 — FAIL:\nThe tokens never rotate at all.\nPoint 2 — PASS:\nRead the rotation job and its schedule tests carefully.";
        let now = "Point 1 — FAIL:\nThe expiry check ignores the clock.\nPoint 2 — PASS:\nRead the rotation job and its schedule tests carefully again.";
        assert_eq!(stuck_on(earlier, now), None);
    }

    #[test]
    fn a_fault_that_comes_back_is_still_asked_about_and_quoted() {
        let earlier = "Point 1 — FAIL:\nThe tokens never rotate at all.\nPoint 2 — PASS:\nRead the rotation job and its schedule tests carefully.";
        let now = "Point 1 — FAIL:\nThe tokens never rotate at all.\nPoint 2 — PASS:\nRead the rotation job and its schedule tests carefully again.";
        assert_eq!(
            stuck_on(earlier, now),
            Some(Stuck {
                why: ReworkStuck::SameFault,
                keeps_failing: Some("The tokens never rotate at all.".to_owned()),
            })
        );
    }

    #[test]
    fn pass_in_a_heading_leaves_out_what_is_under_it_until_the_next_equal_or_higher_heading() {
        let now = "## Point 1 — PASS\nRead the rotation job and its schedule tests carefully.\n### Detail\nOpened the clock module and its fixtures today.\n## Point 2 — FAIL\nThe expiry check ignores the clock.\n";
        assert_eq!(
            first_fault(&verdict(now)),
            Some("The expiry check ignores the clock.".to_owned())
        );
    }

    #[test]
    fn pass_after_the_point_works_like_pass_before_it() {
        let now = "Point 1: PASS\nRead the rotation job and its schedule tests carefully.\nPoint 2: FAIL\nThe expiry check ignores the clock.";
        assert_eq!(
            first_fault(&verdict(now)),
            Some("The expiry check ignores the clock.".to_owned())
        );
    }

    #[test]
    fn what_holds_what_already_works_and_checks_are_left_out() {
        for heading in [
            "## What holds",
            "## What already works",
            "**Checks**",
            "Checks:",
        ] {
            let now = format!(
                "{heading}\nRead the rotation job and its schedule tests carefully.\n## Faults\nThe expiry check ignores the clock."
            );
            assert_eq!(
                first_fault(&verdict(&now)),
                Some("The expiry check ignores the clock.".to_owned()),
                "{heading}"
            );
        }
    }

    #[test]
    fn a_verdict_with_only_passing_lines_names_nothing_to_fix() {
        let now = "## What holds\nRead the rotation job and its schedule tests carefully.";
        assert_eq!(
            why_not_fixed_again(None, &verdict(now)).map(|stuck| stuck.why),
            Some(ReworkStuck::NothingToFix)
        );
    }
}
