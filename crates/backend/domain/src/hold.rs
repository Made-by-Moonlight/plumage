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
const FEWEST_WORDS_IN_A_HEADING: usize = 6;
const SECTIONS_THAT_HOLD: [&str; 5] = [
    "what holds",
    "what works",
    "what already works",
    "checks",
    "check",
];
const PASS_MARKS: [&str; 3] = ["PASS", "PASSED", "PASSES"];
const FAIL_MARKS: [&str; 3] = ["FAIL", "FAILED", "FAILS"];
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

fn raw_words(line: &str) -> Vec<&str> {
    line.split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect()
}

fn label_of(trimmed: &str) -> &str {
    let label = trimmed.trim_start_matches(['#', '*', '_', '-', '>', '[', '(', ' ', '\t']);
    let digits = label.chars().take_while(char::is_ascii_digit).count();
    let after_number = &label[digits..];
    let label = if digits > 0 && after_number.starts_with(['.', ')']) {
        &after_number[1..]
    } else {
        label
    };
    label.trim_start_matches(['*', '_', '[', '(', ' ', '\t'])
}

fn status_words(label: &str) -> Vec<&str> {
    let (head, after) = label.split_once(':').unwrap_or((label, ""));
    let mut words = raw_words(head);
    words.extend(raw_words(after).into_iter().take(1));
    words
}

fn holds_by_status(status: &[&str]) -> bool {
    let marked = |list: &[&str]| status.iter().any(|word| list.contains(word));
    let passes = marked(&PASS_MARKS);
    let fails = marked(&FAIL_MARKS);
    if passes || fails {
        return passes && !fails;
    }
    let lowered: Vec<String> = status.iter().map(|word| word.to_lowercase()).collect();
    is_point_that_holds(&lowered)
}

fn is_a_section_that_holds(words: &[String]) -> bool {
    let starts = |phrase: &[&str]| {
        words.len() >= phrase.len() && words.iter().zip(phrase).all(|(word, want)| word == want)
    };
    let names_one = SECTIONS_THAT_HOLD.iter().any(|phrase| {
        let phrase: Vec<&str> = phrase.split(' ').collect();
        starts(&phrase)
    });
    names_one
        && !words
            .iter()
            .any(|word| WORDS_OF_A_POINT_THAT_FAILS.contains(&word.as_str()))
}

fn looks_like_a_heading(trimmed: &str, label: &str) -> bool {
    let line = trimmed.trim_end();
    let bold = line.starts_with("**") && line.ends_with("**");
    (line.ends_with(':') || bold) && raw_words(label).len() <= FEWEST_WORDS_IN_A_HEADING
}

fn marker_of(raw: &str) -> Option<Marker> {
    let trimmed = raw.trim_start();
    let indent = raw.len() - trimmed.len();
    let hashes = trimmed.chars().take_while(|c| *c == '#').count();
    let label = label_of(trimmed);
    let words = words_of(label);
    let status = status_words(label);
    let explicit = status
        .iter()
        .any(|word| PASS_MARKS.contains(word) || FAIL_MARKS.contains(word));
    let is_a_point = words.first().is_some_and(|word| word == "point");
    let section = is_a_section_that_holds(&words);
    if hashes > 0 {
        Some(Marker {
            level: hashes,
            holds: section || holds_by_status(&status),
        })
    } else if is_a_point || explicit {
        Some(Marker {
            level: DEEPEST_HEADING + 1 + indent,
            holds: holds_by_status(&status),
        })
    } else if looks_like_a_heading(trimmed, label) {
        Some(Marker {
            level: DEEPEST_HEADING + indent,
            holds: section,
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

    fn names_only(now: &str, fault: &str) {
        assert_eq!(first_fault(&verdict(now)), Some(fault.to_owned()), "{now}");
    }

    const PASSING: &str = "Read the rotation job and its schedule tests carefully.";
    const FAULT: &str = "The expiry check ignores the clock.";

    #[test]
    fn pass_written_before_or_after_the_point_is_left_out() {
        for opening in [
            "Point 1: PASS",
            "PASS — Point 1:",
            "PASS: Point 1",
            "[PASS] Point 1:",
            "1. Point 1 — PASS:",
            "1. PASS: Rotation job",
            "- PASS: Rotation job",
            "- Rotation job — PASS:",
            "**Point 1 — PASS**",
            "Point 1 — PASS: Passing lines are never compared.",
        ] {
            let now = format!("{opening}\n{PASSING}\nPoint 2 — FAIL:\n{FAULT}");
            names_only(&now, FAULT);
        }
    }

    #[test]
    fn a_pass_with_negative_wording_still_passes() {
        for opening in [
            "## Point 2 — PASS: Old tokens do not work",
            "Point 2 — PASS: Old tokens do not work",
        ] {
            let now = format!("{opening}\n{PASSING}\n## Faults\n{FAULT}");
            names_only(&now, FAULT);
        }
    }

    #[test]
    fn a_passing_point_ends_at_a_heading_however_the_point_is_written() {
        let now = format!("Point 1 — PASS:\n{PASSING}\n## Faults\n{FAULT}");
        names_only(&now, FAULT);
        let now = format!("Point 1 — PASS:\n{PASSING}\n### Point 2 — FAIL\n{FAULT}");
        names_only(&now, FAULT);
    }

    #[test]
    fn a_point_inside_what_holds_stays_inside_it() {
        let now = format!("## What holds\nPoint 1: {PASSING}\n{PASSING} again\n## Faults\n{FAULT}");
        names_only(&now, FAULT);
    }

    #[test]
    fn a_bold_or_colon_fault_heading_ends_a_passing_section() {
        for (passing, faults) in [
            ("**Checks**", "**Faults**"),
            ("Checks:", "Faults:"),
            ("**What holds**", "**What failed**"),
            ("What already works:", "What fails:"),
            ("## Checks run", "## Issues"),
            ("## Checks Plumage ran", "## Faults"),
            ("## What works", "## Issues"),
        ] {
            let now = format!("{passing}\n{PASSING}\n{faults}\n{FAULT}");
            names_only(&now, FAULT);
        }
    }

    #[test]
    fn the_verdict_in_the_issue_does_not_ask_while_a_returning_fault_does() {
        let earlier = "Point 1 — FAIL:\nThe tokens never rotate at all.\nPoint 2 — PASS:\nChecked the rotation job and the schedule tests.";
        let different = "Point 1 — FAIL:\nThe expiry check ignores the clock.\nPoint 2 — PASS:\nChecked the rotation job and the schedule tests again.";
        assert_eq!(stuck_on(earlier, different), None);
        let same = "Point 1 — FAIL:\nThe tokens never rotate at all.\nPoint 2 — PASS:\nChecked the rotation job and the schedule tests again.";
        assert_eq!(
            stuck_on(earlier, same).and_then(|stuck| stuck.keeps_failing),
            Some("The tokens never rotate at all.".to_owned())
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
