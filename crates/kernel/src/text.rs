use std::fmt;
use std::str::FromStr;

use crate::{
    CommitId, DecisionId, Finding, ItemName, PointResult, QuestionId, ReworkReason,
    SmallDifference, StillFailing, VerifyAgainReason,
};

/// Why a piece of text cannot be kept on an item.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TextError {
    #[error("it cannot be blank")]
    Blank,
    #[error("it can be at most {max} characters")]
    TooLong { max: usize },
    #[error("it cannot hold spaces")]
    Space,
    #[error("it cannot hold the control character {0:?}")]
    ControlCharacter(char),
    /// Git would refuse it, or could read it as an option or as something other than a branch.
    #[error("it is not a name git accepts for a branch")]
    NotABranch,
    #[error("it has to be one sentence")]
    NotOneSentence,
    #[error("it cannot name a commit by its hash")]
    NamesACommit,
    #[error("it cannot name an item by its id")]
    NamesAnItem,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Shape {
    Word,
    Line,
    Prose,
}

fn clean(raw: &str, shape: Shape, max: usize) -> Result<String, TextError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(TextError::Blank);
    }
    if trimmed.chars().count() > max {
        return Err(TextError::TooLong { max });
    }
    let allowed = |c: char| shape == Shape::Prose && matches!(c, '\n' | '\t');
    if let Some(bad) = trimmed.chars().find(|c| c.is_control() && !allowed(*c)) {
        return Err(TextError::ControlCharacter(bad));
    }
    if shape == Shape::Word && trimmed.contains(char::is_whitespace) {
        return Err(TextError::Space);
    }
    Ok(trimmed.to_owned())
}

macro_rules! text_type {
    ($(#[$meta:meta])* $name:ident, $shape:expr, $max:expr) => {
        $(#[$meta])*
        #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub struct $name(String);

        impl $name {
            pub fn parse(raw: &str) -> Result<Self, TextError> {
                clean(raw, $shape, $max).map(Self)
            }

            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl FromStr for $name {
            type Err = TextError;

            fn from_str(raw: &str) -> Result<Self, Self::Err> {
                Self::parse(raw)
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.0)
            }
        }
    };
}

text_type!(
    /// The name of an agent harness, such as `claude`. One word.
    HarnessName,
    Shape::Word,
    100
);
text_type!(
    /// A model as its harness names it, such as `claude-opus-5-5`. One word.
    ModelName,
    Shape::Word,
    200
);
text_type!(
    /// How hard a harness is asked to think, as it names the level, such as `high`. One word.
    EffortLevel,
    Shape::Word,
    100
);
text_type!(
    /// What is true once an item is done, in one sentence. One line, at most 300 characters.
    Outcome,
    Shape::Line,
    300
);
text_type!(
    /// A command that passes once an item is done, such as `just check`. One line.
    CheckCommand,
    Shape::Line,
    500
);
text_type!(
    /// One line of free text, such as a path or a point for the verifier to judge.
    Line,
    Shape::Line,
    500
);

impl Line {
    /// A placeholder when a value such as a harness's default model is not known.
    pub fn unknown() -> Self {
        Self("unknown".to_owned())
    }
}
text_type!(
    /// The repo an item is about, such as `made-by-moonlight/plumage`. Compared exactly as written.
    RepoName,
    Shape::Word,
    200
);
text_type!(
    /// Free text that may run over several lines, at most 10,000 characters.
    Prose,
    Shape::Prose,
    10_000
);

impl Prose {
    /// Text made to fit: control characters other than line breaks and tabs become spaces, and
    /// what is too long is cut. Nothing becomes a note that there was nothing to say.
    pub fn lossy(raw: &str) -> Self {
        let cleaned: String = raw
            .chars()
            .map(|c| {
                if c.is_control() && !matches!(c, '\n' | '\t') {
                    ' '
                } else {
                    c
                }
            })
            .take(10_000)
            .collect();
        let trimmed = cleaned.trim();
        if trimmed.is_empty() {
            Self("(nothing was said)".to_owned())
        } else {
            Self(trimmed.to_owned())
        }
    }
}

/// What a plume asks a person. One sentence of at most 150 characters, without a commit hash or
/// an item id, because a person reads it at a glance and has no use for either.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct QuestionText(String);

/// The most characters a question may have.
pub const MOST_QUESTION: usize = 150;
/// The most characters the facts that come with a question may have.
pub const MOST_FACTS: usize = 1_000;
/// The most characters a designer's reply may have unless the person asked for detail.
pub const MOST_REPLY: usize = 1_200;
/// The most characters a person's answer to a question may have.
pub const MOST_ANSWER: usize = 5_000;
const MOST_STORED_QUESTION: usize = 2_000;
const SHORTEST_HASH: usize = 7;
const MOST_ITEM_WORDS: usize = 2;

impl QuestionText {
    pub fn parse(raw: &str) -> Result<Self, TextError> {
        let question = clean(raw, Shape::Line, MOST_QUESTION)?;
        if !is_one_sentence(&question) {
            return Err(TextError::NotOneSentence);
        }
        if question
            .split(|c: char| !c.is_ascii_alphanumeric())
            .any(looks_like_hash)
        {
            return Err(TextError::NamesACommit);
        }
        if question.split_whitespace().any(looks_like_item_id) {
            return Err(TextError::NamesAnItem);
        }
        Ok(Self(question))
    }

    /// Reads a question that was kept before the rules for what a person is asked were made.
    pub fn parse_stored(raw: &str) -> Result<Self, TextError> {
        clean(raw, Shape::Prose, MOST_STORED_QUESTION).map(Self)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

fn is_one_sentence(text: &str) -> bool {
    let mut ended_then_space = false;
    let mut ended = false;
    for c in text.chars() {
        if ended_then_space && !c.is_whitespace() {
            return false;
        }
        ended_then_space = (ended || ended_then_space) && c.is_whitespace();
        ended = matches!(c, '.' | '?' | '!');
    }
    true
}

fn looks_like_hash(word: &str) -> bool {
    word.len() >= SHORTEST_HASH
        && word.chars().all(|c| c.is_ascii_hexdigit())
        && word.chars().any(|c| c.is_ascii_digit())
        && word.chars().any(|c| c.is_ascii_alphabetic())
}

fn looks_like_item_id(word: &str) -> bool {
    let word = word.trim_matches(|c: char| !c.is_ascii_alphanumeric());
    word.matches('-').count() >= MOST_ITEM_WORDS && ItemName::parse(word).is_ok()
}

impl FromStr for QuestionText {
    type Err = TextError;

    fn from_str(raw: &str) -> Result<Self, Self::Err> {
        Self::parse(raw)
    }
}

impl fmt::Display for QuestionText {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

text_type!(
    /// What a person answered, at most 5,000 characters.
    AnswerText,
    Shape::Prose,
    MOST_ANSWER
);
text_type!(
    /// What somebody says about an open question without asking or answering it: what a person
    /// misses in it, or why a plume takes it back. At most 5,000 characters.
    Remark,
    Shape::Prose,
    5_000
);
text_type!(
    /// What one of an item's checks printed, without terminal colours, at most 100,000 characters.
    CheckOutput,
    Shape::Prose,
    100_000
);

/// A git branch holding work. Always a name git accepts, and never one it could read as an option.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct BranchName(String);

const MAX_BRANCH_LEN: usize = 250;

impl BranchName {
    pub fn parse(raw: &str) -> Result<Self, TextError> {
        let name = clean(raw, Shape::Word, MAX_BRANCH_LEN)?;
        if names_a_branch(&name) {
            Ok(Self(name))
        } else {
            Err(TextError::NotABranch)
        }
    }

    /// Reads a name that may have been stored before git's rules were checked. One that git
    /// refuses cannot name any branch, so it is read as no branch.
    pub fn parse_stored(raw: &str) -> Result<Option<Self>, TextError> {
        match Self::parse(raw) {
            Ok(name) => Ok(Some(name)),
            Err(TextError::NotABranch) => Ok(None),
            Err(
                error @ (TextError::Blank
                | TextError::TooLong { .. }
                | TextError::Space
                | TextError::ControlCharacter(_)
                | TextError::NotOneSentence
                | TextError::NamesACommit
                | TextError::NamesAnItem),
            ) => Err(error),
        }
    }

    /// The branch an item's work is done on, such as `plumage/token-rotation`.
    pub fn for_item(item: &ItemName) -> Self {
        Self(format!("plumage/{item}"))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

fn names_a_branch(name: &str) -> bool {
    let part_is_fine = |part: &str| {
        !part.is_empty()
            && !part.starts_with('.')
            && !part.to_ascii_lowercase().ends_with(".lock")
            && part.len() <= MAX_BRANCH_LEN
    };
    !name.starts_with('-')
        && !name.ends_with('.')
        && name != "@"
        && name != "HEAD"
        && !name.contains("..")
        && !name.contains("@{")
        && !name.contains(['~', '^', ':', '?', '*', '[', '\\'])
        && name.split('/').all(part_is_fine)
}

impl FromStr for BranchName {
    type Err = TextError;

    fn from_str(raw: &str) -> Result<Self, Self::Err> {
        Self::parse(raw)
    }
}

impl fmt::Display for BranchName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl Prose {
    /// For the progress log of an item that waits for an answer.
    pub fn asked(id: &QuestionId, question: &QuestionText) -> Self {
        Self(format!("Asked a person, as {id}: {question}"))
    }

    /// For the progress log of an item whose question a person cannot answer yet.
    pub fn more_wanted(id: &QuestionId, missing: Option<&Remark>) -> Self {
        Self(match missing {
            Some(missing) => format!("Asked for more context before answering {id}: {missing}"),
            None => format!("Asked for more context before answering {id}."),
        })
    }

    /// For the progress log of an item whose question was explained and waits for a person again.
    pub fn explained(id: &QuestionId, question: &QuestionText) -> Self {
        Self(format!("Explained {id} to a person: {question}"))
    }

    /// For the progress log of an item whose question turned out to need nobody.
    pub fn withdrawn(id: &QuestionId, reason: &Remark) -> Self {
        Self(format!("Withdrew {id}, which needs no answer: {reason}"))
    }

    /// For the progress log of a rework a person accepted as it was handed in.
    pub fn accepted_unchanged(id: &QuestionId, commit: &CommitId) -> Self {
        Self(format!(
            "Accepted unchanged at {commit}, answering {id}: it goes on to its checks and verification."
        ))
    }

    /// For the progress log of an item whose question was answered.
    pub fn answered(id: &QuestionId, question: &QuestionText, answer: &AnswerText) -> Self {
        Self(format!("Answered {id}: {question}\nThe answer: {answer}"))
    }
}

impl Prose {
    /// A designer's answer whose decision could not be settled, saying why, so the person knows
    /// nothing went on yet. The answer alone when both would be too long.
    pub fn unsettled(answer: &Self, why: &str) -> Self {
        Self::parse(&format!("{answer}\n\nNothing is settled yet: {why}."))
            .unwrap_or_else(|_too_long| answer.clone())
    }

    /// For work handed in with no change of its own, because the default branch already makes its
    /// outcome true: what is true, and the evidence for it, each shortened to fit.
    pub fn delivered_by_main(summary: &Prose, evidence: &Prose) -> Self {
        Self(format!(
            "{}\n\nThe default branch already makes this true; no change was made. Evidence: {}",
            shortened(summary.as_str(), MOST_OF_EACH_DELIVERY),
            shortened(evidence.as_str(), MOST_OF_EACH_DELIVERY)
        ))
    }

    /// For work handed in with an answer for each point it will be judged on: the summary, then
    /// for each point how the builder says it is met and the test it names, each shortened to fit.
    /// The verifier is to test these claims, not take them as proof.
    pub fn answered_point_by_point(summary: &Prose, answers: &[(&Line, &Prose, &Prose)]) -> Self {
        let share = MOST_OF_ANSWERS / answers.len().max(1) / 3;
        let mut lines = vec![
            shortened(summary.as_str(), MOST_OF_A_SUMMARY),
            String::new(),
            "The builder's answer for each point, to be tested and not taken as proof:".to_owned(),
        ];
        for (number, (point, met, test)) in answers.iter().enumerate() {
            lines.push(format!(
                "{}. {}\n   Met: {}\n   Test: {}",
                number + 1,
                shortened(point.as_str(), share),
                shortened(met.as_str(), share),
                shortened(test.as_str(), share)
            ));
        }
        Self(lines.join("\n"))
    }

    /// For a verdict given as a result for each point: the checker's summary, then each point with
    /// whether it passed, and for each that failed what is wrong and what to do, each shortened
    /// to fit. A point that passed is named only as passed.
    pub fn judged_point_by_point(
        summary: &Prose,
        points: &[(&Line, &PointResult)],
        other: Option<&Prose>,
        small: &[SmallDifference],
    ) -> Self {
        let share = MOST_OF_FINDINGS / points.len().max(1) / 3;
        let mut lines = vec![
            shortened(summary.as_str(), MOST_OF_A_SUMMARY),
            String::new(),
            "Result for each point:".to_owned(),
        ];
        for (point, result) in points {
            let named = shortened(point.as_str(), share);
            lines.push(match &result.finding {
                Finding::Passed => format!("{}. {named}: passed", result.point),
                Finding::Failed { wrong, to_do } => format!(
                    "{}. {named}: FAILED\n   Wrong: {}\n   To do: {}",
                    result.point,
                    shortened(wrong.as_str(), share),
                    shortened(to_do.as_str(), share)
                ),
            });
        }
        if let Some(other) = other {
            lines.push(format!(
                "Another fault, which belongs to no point: {}",
                shortened(other.as_str(), MOST_OF_A_FAULT * 4)
            ));
        }
        if !small.is_empty() {
            lines.push("Small visual differences, which are not faults:".to_owned());
            let share = MOST_OF_SMALL_DIFFERENCES / small.len();
            for difference in small {
                lines.push(format!(
                    "- {}: {}",
                    shortened(difference.screen.as_str(), MOST_OF_A_FAULT / 2),
                    shortened(difference.what.as_str(), share)
                ));
            }
        }
        Self(lines.join("\n"))
    }

    /// Whether this says nothing, as the one word "placeholder" or a bare "todo" does, however it
    /// is cased or punctuated.
    pub fn is_placeholder(&self) -> bool {
        let word: String = self
            .0
            .chars()
            .filter(|c| c.is_alphanumeric())
            .flat_map(char::to_lowercase)
            .collect();
        matches!(
            word.as_str(),
            "placeholder" | "todo" | "tbd" | "reply" | "text" | "answer"
        )
    }
}

impl Prose {
    /// For the progress log of work a verifier judged and failed, which is how a rework's checker
    /// finds the last verdict.
    pub fn judged_and_failed(
        by: &impl fmt::Display,
        judged: &impl fmt::Display,
        verification: &impl fmt::Display,
    ) -> String {
        format!("{by} judged {judged} for {verification}{FAILED_VERDICT_ENDING}")
    }

    /// Whether this is the note of a failed verdict, as `judged_and_failed` words it.
    pub fn is_failed_verdict(&self) -> bool {
        self.0.ends_with(FAILED_VERDICT_ENDING)
    }

    /// For the progress log of a rework opened on work that was already verified.
    pub fn rework_opened(reason: ReworkReason) -> Self {
        Self(match reason {
            ReworkReason::Conflict => {
                "Opened because the verified work no longer merges cleanly into the default branch."
            }
            ReworkReason::CiFailed => "Opened because the checks failed for the verified work.",
        }
        .to_owned())
    }

    /// For the progress log of a verification opened again on work that was already verified.
    pub fn verification_opened_again(reason: VerifyAgainReason, commit: &CommitId) -> Self {
        Self(match reason {
            VerifyAgainReason::DiffChanged => format!(
                "Opened because the diff of the verified work changed, so it is verified again \
                 at commit {commit}."
            ),
        })
    }
}

const FAILED_VERDICT_ENDING: &str = ", and it failed.";
const MOST_OF_EACH_VERDICT: usize = 450;
const MOST_OF_EACH_DELIVERY: usize = 4_800;
const MOST_OF_A_SUMMARY: usize = 2_000;
const MOST_OF_ANSWERS: usize = 6_000;
const MOST_OF_FINDINGS: usize = 4_000;
const MOST_OF_A_FAULT: usize = 200;
const MOST_OF_SMALL_DIFFERENCES: usize = 1_000;
const MOST_OF_WHAT_WAS_SAID: usize = 3_000;
const MOST_OF_A_VERDICT_WITH_HISTORY: usize = 6_000;

fn named(fault: &StillFailing<'_>) -> String {
    match fault.named {
        Some(line) => format!("{}. {line}", fault.point),
        None => format!("point {}", fault.point),
    }
}

fn shortened(text: &str, most: usize) -> String {
    if text.chars().count() <= most {
        return text.to_owned();
    }
    let kept: String = text.chars().take(most.saturating_sub(1)).collect();
    format!("{kept}…")
}

impl Prose {
    /// Why an item no plume may take waits for a person after several plumes gave it up.
    pub fn given_up_by_several(count: usize) -> Self {
        Self(format!(
            "{count} plumes each gave this feature up, so no plume may take it until a person allows it."
        ))
    }

    /// Why a rework waits for a person once reworks have failed three times, naming each point
    /// that still fails and in how many verifications it failed.
    pub fn rework_stuck(failing: &[StillFailing<'_>]) -> Self {
        const UNTIL: &str = "Nobody takes this until it is answered, the item is edited, or its decision is reworded.";
        let share = MOST_OF_A_FAULT.min(2_000 / failing.len().max(1));
        let points: Vec<String> = failing
            .iter()
            .map(|fault| {
                let count = fault.said.len();
                let noun = if count == 1 {
                    "verification"
                } else {
                    "verifications"
                };
                format!(
                    "\"{}\" in {count} {noun}",
                    shortened(named(fault).trim(), share),
                )
            })
            .collect();
        let still = if points.is_empty() {
            String::new()
        } else {
            format!(
                " Still failing: {}.",
                shortened(&points.join("; "), MOST_OF_WHAT_WAS_SAID)
            )
        };
        Self(format!(
            "Three reworks have failed.{still} Plumage stops fixing it by itself. {UNTIL}"
        ))
    }

    /// For a rework whose builder is told a point failed before too: the verdict, then each such
    /// point with what every verification said about it, and that the same try again is not
    /// wanted. Each part is shortened to fit.
    pub fn judged_again(verdict: &Prose, failing: &[StillFailing<'_>]) -> Self {
        let again: Vec<&StillFailing<'_>> = failing
            .iter()
            .filter(|fault| fault.said.len() > 1)
            .collect();
        let said: usize = again.iter().map(|fault| fault.said.len()).sum();
        let share = MOST_OF_WHAT_WAS_SAID / said.max(1) / 2;
        let mut history = Vec::new();
        for fault in again {
            history.push(format!(
                "{} (failed in {} verifications)",
                shortened(&named(fault), share),
                fault.said.len()
            ));
            for said in &fault.said {
                history.push(format!(
                    "   {}: wrong: {} To do: {}",
                    said.by,
                    shortened(said.wrong.as_str(), share),
                    shortened(said.to_do.as_str(), share)
                ));
            }
        }
        let told = format!(
            "{}\n\nThese points failed before too, so what was done about them did not hold. Do not \
             try the same thing again; do it differently. What was said about each, oldest first:\n{}",
            shortened(verdict.as_str(), MOST_OF_A_VERDICT_WITH_HISTORY),
            shortened(&history.join("\n"), MOST_OF_WHAT_WAS_SAID)
        );
        Self(told.trim_end().to_owned())
    }

    /// Why a rework waits for a person instead of being offered to plumes.
    pub fn rework_waits() -> Self {
        Self(
            "Plumage reworks only when something new is known, so nobody takes this item until \
             this is answered, the item is edited, or the decision it carries out is reworded."
                .to_owned(),
        )
    }

    /// Two verdicts on one piece of work, side by side, each shortened to fit.
    pub fn side_by_side(first: (&ItemName, &Prose), second: (&ItemName, &Prose)) -> Self {
        let said = |(by, verdict): (&ItemName, &Prose)| {
            format!(
                "{by} said:\n{}",
                shortened(verdict.as_str(), MOST_OF_EACH_VERDICT)
            )
        };
        Self(format!("{}\n\n{}", said(first), said(second)))
    }
}

impl Remark {
    /// Why work that is done was taken off the board: its pull request was closed, not merged.
    pub fn pull_request_closed() -> Self {
        Self("The pull request was closed without being merged.".to_owned())
    }

    /// Why a follow-up is taken off the board: the work it followed was withdrawn and nothing
    /// replaced it.
    pub fn follows_withdrawn(work: &ItemName) -> Self {
        Self(format!(
            "{work}, the work it followed, was withdrawn with nothing in its place."
        ))
    }

    /// Why a rework that waited for something new is offered again after a person edited it.
    pub fn edited_instead() -> Self {
        Self("The item was edited, which is something new to go on.".to_owned())
    }

    /// Why a rework that waited for something new is offered again after its decision changed.
    pub fn decision_reworded(decision: &DecisionId) -> Self {
        Self(format!(
            "{decision} was reworded, which is something new to go on."
        ))
    }
}

impl QuestionText {
    /// Asked when the verification of the third rework fails.
    pub fn failed_again() -> Self {
        Self(
            "The third rework failed verification too; what should the next one do differently?"
                .to_owned(),
        )
    }

    /// Asked when a rework is handed in at the commit it started from.
    pub fn handed_in_unchanged() -> Self {
        Self("The rework came back unchanged; is the work right, or what should change?".to_owned())
    }
}

/// Why the choices offered with a question cannot be kept.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ChoicesError {
    #[error("a question can offer at most {max} choices")]
    TooMany { max: usize },
}

/// The most choices a question may offer.
pub const MOST_CHOICES: usize = 3;
const MOST_STORED_CHOICES: usize = 8;

/// One answer a person can pick.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice {
    pub text: Line,
    /// What happens if they pick it.
    pub leads_to: Line,
}

/// Answers a person can pick from. There may be none, and they may always answer something else.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Choices(Vec<Choice>);

impl Choice {
    /// The answer that lets a rework handed in unchanged go on to its checks and verification.
    pub fn right_as_it_is() -> Self {
        Self {
            text: Line("Right as it is".to_owned()),
            leads_to: Line(
                "The work goes on to its checks and verification, noted as accepted unchanged."
                    .to_owned(),
            ),
        }
    }
}

impl AnswerText {
    /// Whether this answer picks the choice, word for word.
    pub fn picks(&self, choice: &Choice) -> bool {
        self.as_str() == choice.text.as_str()
    }
}

impl Choices {
    /// The one choice a person has on a rework handed in unchanged, besides saying what to change.
    pub fn right_as_it_is() -> Self {
        Self(vec![Choice::right_as_it_is()])
    }

    pub fn new(choices: Vec<Choice>) -> Result<Self, ChoicesError> {
        if choices.len() > MOST_CHOICES {
            Err(ChoicesError::TooMany { max: MOST_CHOICES })
        } else {
            Ok(Self(choices))
        }
    }

    /// Reads choices that were kept before the rules for what a person is asked were made.
    pub fn stored(choices: Vec<Choice>) -> Result<Self, ChoicesError> {
        if choices.len() > MOST_STORED_CHOICES {
            Err(ChoicesError::TooMany {
                max: MOST_STORED_CHOICES,
            })
        } else {
            Ok(Self(choices))
        }
    }

    pub fn as_slice(&self) -> &[Choice] {
        &self.0
    }
}

impl CheckOutput {
    /// Stands in for the output of a check that a person reported on, so it cannot be taken for
    /// one Plumage ran.
    pub fn by_hand() -> Self {
        Self("Reported by a person, not run by Plumage.".to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::{
        AnswerText, BranchName, CheckCommand, CheckOutput, Choice, Choices, ChoicesError, Line,
        Outcome, Prose, QuestionText, Remark, RepoName, TextError,
    };
    use crate::{
        DecisionId, Finding, ItemName, PointResult, QuestionId, Said, SmallDifference, StillFailing,
    };

    #[test]
    fn a_failed_verdict_note_is_known_and_others_are_not() {
        let item = ItemName::parse("a").unwrap();
        let note = Prose::judged_and_failed(&"snowy", &item, &"verify-a");

        assert!(Prose::parse(&note).unwrap().is_failed_verdict());
        assert!(
            !Prose::parse("Asked a person, as q1: why?")
                .unwrap()
                .is_failed_verdict()
        );
    }

    #[test]
    fn answers_for_many_long_points_still_fit_in_a_summary() {
        let summary = Prose::parse("Done.").unwrap();
        let point = Line::parse(&"é".repeat(200)).unwrap();
        let text = Prose::parse(&"é".repeat(3_000)).unwrap();
        let answers: Vec<_> = (0..120).map(|_| (&point, &text, &text)).collect();

        let out = Prose::answered_point_by_point(&summary, &answers);

        assert_eq!(Prose::parse(out.as_str()), Ok(out));
    }

    #[test]
    fn a_verdict_by_points_names_what_failed_and_only_that_what_passed() {
        let summary = Prose::parse("Two of three hold.").unwrap();
        let first = Line::parse("It parses").unwrap();
        let second = Line::parse("It prints").unwrap();
        let passed = PointResult {
            point: 1,
            finding: Finding::Passed,
        };
        let failed = PointResult {
            point: 2,
            finding: Finding::Failed {
                wrong: Prose::parse("Nothing is printed").unwrap(),
                to_do: Prose::parse("Print the table").unwrap(),
            },
        };
        let other = Prose::parse("The docs are stale").unwrap();

        let told = Prose::judged_point_by_point(
            &summary,
            &[(&first, &passed), (&second, &failed)],
            Some(&other),
            &[],
        );

        let told = told.as_str();
        assert!(told.contains("1. It parses: passed"));
        assert!(told.contains("2. It prints: FAILED"));
        assert!(told.contains("Wrong: Nothing is printed"));
        assert!(told.contains("To do: Print the table"));
        assert!(told.contains("belongs to no point: The docs are stale"));
    }

    #[test]
    fn a_verdict_lists_small_differences_apart_from_faults() {
        let summary = Prose::parse("Looks right").unwrap();
        let first = Line::parse("It parses").unwrap();
        let passed = PointResult {
            point: 1,
            finding: Finding::Passed,
        };
        let small = [SmallDifference {
            screen: Line::parse("Under way").unwrap(),
            what: Prose::parse("The gap is 8, not 12").unwrap(),
        }];

        let told = Prose::judged_point_by_point(&summary, &[(&first, &passed)], None, &small);

        assert!(
            told.as_str()
                .contains("Small visual differences, which are not faults:")
        );
        assert!(told.as_str().contains("- Under way: The gap is 8, not 12"));
    }

    #[test]
    fn a_verdict_by_points_is_valid_text_however_long() {
        let summary = Prose::parse(&"é".repeat(9_000)).unwrap();
        let point = Line::parse(&"é".repeat(250)).unwrap();
        let long = Prose::parse(&"é".repeat(9_000)).unwrap();
        let failed = PointResult {
            point: 1,
            finding: Finding::Failed {
                wrong: long.clone(),
                to_do: long.clone(),
            },
        };
        let points: Vec<_> = (0..60).map(|_| (&point, &failed)).collect();

        let told = Prose::judged_point_by_point(&summary, &points, Some(&long), &[]);

        assert_eq!(Prose::parse(told.as_str()), Ok(told));
    }

    #[test]
    fn the_longest_question_and_answer_still_fit_in_the_log() {
        let id = QuestionId::of(&ItemName::parse(&"a".repeat(64)).unwrap(), u32::MAX);
        let question = QuestionText::parse_stored(&"é".repeat(2_000)).unwrap();
        let answer = AnswerText::parse(&"é".repeat(5_000)).unwrap();
        let remark = Remark::parse(&"é".repeat(5_000)).unwrap();
        for logged in [
            Prose::more_wanted(&id, Some(&remark)),
            Prose::more_wanted(&id, None),
            Prose::explained(&id, &question),
            Prose::withdrawn(&id, &remark),
            Prose::asked(&id, &question),
            Prose::answered(&id, &question, &answer),
        ] {
            assert_eq!(Prose::parse(logged.as_str()), Ok(logged));
        }
    }

    #[test]
    fn the_words_of_a_waiting_rework_are_valid_text() {
        let work = ItemName::parse(&"a".repeat(64)).unwrap();
        let long = Prose::parse(&"é".repeat(10_000)).unwrap();
        let side_by_side = Prose::side_by_side((&work, &long), (&work, &long));
        assert_eq!(
            Prose::parse(side_by_side.as_str()),
            Ok(side_by_side.clone())
        );
        assert!(side_by_side.as_str().contains('…'));
        let delivered = Prose::delivered_by_main(&long, &long);
        assert_eq!(Prose::parse(delivered.as_str()), Ok(delivered.clone()));
        assert!(delivered.as_str().contains('…'));
        let short = Prose::parse("Fine.").unwrap();
        let both = Prose::side_by_side((&work, &short), (&work, &short));
        assert!(!both.as_str().contains('…'));
        let why = Prose::rework_waits();
        assert_eq!(Prose::parse(why.as_str()), Ok(why));
        let closed = Remark::pull_request_closed();
        assert_eq!(Remark::parse(closed.as_str()), Ok(closed));
        let edited = Remark::edited_instead();
        assert_eq!(Remark::parse(edited.as_str()), Ok(edited));
        let work = crate::WorkId::parse(&"t".repeat(64)).unwrap();
        let reworded = Remark::decision_reworded(&DecisionId::of(&work, u32::MAX));
        assert_eq!(Remark::parse(reworded.as_str()), Ok(reworded));
        let asked = QuestionText::failed_again();
        assert_eq!(QuestionText::parse(asked.as_str()), Ok(asked));
        let wrong = Prose::parse(&"é".repeat(9_000)).unwrap();
        let by = ItemName::parse(&"a".repeat(64)).unwrap();
        let point = Line::parse(&"é".repeat(250)).unwrap();
        let said = Said {
            by: &by,
            wrong: &wrong,
            to_do: &wrong,
        };
        let failing: Vec<StillFailing<'_>> = (1..=60)
            .map(|number| StillFailing {
                point: number,
                named: Some(&point),
                said: vec![said; 5],
            })
            .collect();
        for failing in [&failing[..], &failing[..1], &[]] {
            let why = Prose::rework_stuck(failing);
            assert_eq!(Prose::parse(why.as_str()), Ok(why));
            let told = Prose::judged_again(&wrong, failing);
            assert_eq!(Prose::parse(told.as_str()), Ok(told));
        }
        let handed_in = QuestionText::handed_in_unchanged();
        assert_eq!(QuestionText::parse(handed_in.as_str()), Ok(handed_in));
    }

    #[test]
    fn a_question_offers_a_few_choices_at_most() {
        let daily = Choice {
            text: Line::parse("Daily").unwrap(),
            leads_to: Line::parse("One more job a day.").unwrap(),
        };
        let some = |count| vec![daily.clone(); count];
        assert_eq!(Choices::new(some(3)).unwrap().as_slice().len(), 3);
        assert_eq!(Choices::new(some(4)), Err(ChoicesError::TooMany { max: 3 }));
        assert_eq!(Choices::stored(some(8)).unwrap().as_slice().len(), 8);
        assert_eq!(
            Choices::stored(some(9)),
            Err(ChoicesError::TooMany { max: 8 })
        );
    }

    #[test]
    fn a_question_is_one_plain_sentence_of_a_person_sized_length() {
        for fine in [
            "Which way should tokens rotate?",
            "Should in-depth logs be kept, or dropped?",
            "Is 3.5 seconds fine?",
            "Which year is 2026 for?",
            "Is defaced fine?",
        ] {
            assert!(QuestionText::parse(fine).is_ok(), "{fine}");
        }
        assert_eq!(
            QuestionText::parse(&"x".repeat(151)),
            Err(TextError::TooLong { max: 150 })
        );
        assert!(QuestionText::parse(&"x".repeat(150)).is_ok());
        for two in ["Which one? And why?", "Use A. Or B?", "Fine! Go?"] {
            assert_eq!(
                QuestionText::parse(two),
                Err(TextError::NotOneSentence),
                "{two}"
            );
        }
        assert_eq!(
            QuestionText::parse("Is the work at 4dae80a right?"),
            Err(TextError::NamesACommit)
        );
        assert_eq!(
            QuestionText::parse("Is afb976b1c2d3e4f5a6b7c8d9e0f1a2b3c4d5e6f7 right?"),
            Err(TextError::NamesACommit)
        );
        assert_eq!(
            QuestionText::parse("Is questions-say-the-ask-in-one-line done?"),
            Err(TextError::NamesAnItem)
        );
        assert_eq!(
            QuestionText::parse("Two\nlines?"),
            Err(TextError::ControlCharacter('\n'))
        );
    }

    #[test]
    fn a_question_kept_before_the_rules_is_still_read() {
        let old = format!("{} Then more. 4dae80a", "x".repeat(300));
        assert!(QuestionText::parse(&old).is_err());
        assert!(QuestionText::parse_stored(&old).is_ok());
    }

    #[test]
    fn what_stands_in_for_output_is_valid_output() {
        let by_hand = CheckOutput::by_hand();
        assert_eq!(CheckOutput::parse(by_hand.as_str()), Ok(by_hand));
    }

    #[test]
    fn trims_and_keeps_text() {
        assert_eq!(
            Outcome::parse(" Tokens rotate daily. ").map(|o| o.to_string()),
            Ok("Tokens rotate daily.".to_owned())
        );
        assert_eq!(
            "just check".parse::<CheckCommand>().unwrap().as_str(),
            "just check"
        );
    }

    #[test]
    fn rejects_blank() {
        assert_eq!(Outcome::parse(" \n"), Err(TextError::Blank));
        assert_eq!(Prose::parse(""), Err(TextError::Blank));
    }

    #[test]
    fn rejects_long() {
        assert!(Outcome::parse(&"é".repeat(300)).is_ok());
        assert_eq!(
            Outcome::parse(&"x".repeat(301)),
            Err(TextError::TooLong { max: 300 })
        );
    }

    #[test]
    fn only_prose_runs_over_several_lines() {
        assert_eq!(
            Line::parse("one\ntwo"),
            Err(TextError::ControlCharacter('\n'))
        );
        assert!(Prose::parse("one\n\ttwo").is_ok());
        assert_eq!(
            CheckOutput::parse("\u{1b}[31mfailed"),
            Err(TextError::ControlCharacter('\u{1b}'))
        );
    }

    #[test]
    fn repos_and_branches_hold_no_spaces() {
        assert!(RepoName::parse("made-by-moonlight/plumage").is_ok());
        assert_eq!(RepoName::parse("my repo"), Err(TextError::Space));
        assert_eq!(BranchName::parse("my branch"), Err(TextError::Space));
    }

    const REFUSED: [&str; 26] = [
        "-x",
        "--upload-pack=evil",
        "/x",
        "x/",
        "a//b",
        ".x",
        "a/.b",
        "x.",
        "a..b",
        "x.lock",
        "x.LOCK",
        "a.lock/b",
        "@",
        "HEAD",
        "a@{b",
        "a~b",
        "a^b",
        "a:b",
        "a?b",
        "a*b",
        "a[b",
        "a\\b",
        "+a:b",
        "..",
        "a/../b",
        ".git/config",
    ];

    #[test]
    fn branches_are_names_git_accepts() {
        for good in ["main", "plumage/token-rotation", "a-b", "a@b", "é", "v1.2"] {
            assert!(BranchName::parse(good).is_ok(), "{good}");
        }
        for bad in REFUSED {
            assert_eq!(BranchName::parse(bad), Err(TextError::NotABranch), "{bad}");
        }
        assert_eq!(
            BranchName::parse(&"é".repeat(126)),
            Err(TextError::NotABranch)
        );
    }

    #[test]
    fn an_old_name_git_refuses_is_read_as_no_branch() {
        for bad in REFUSED {
            assert_eq!(BranchName::parse_stored(bad), Ok(None), "{bad}");
        }
        assert_eq!(
            BranchName::parse_stored("plume/gamma"),
            BranchName::parse("plume/gamma").map(Some)
        );
        assert_eq!(BranchName::parse_stored(" "), Err(TextError::Blank));
    }

    #[test]
    fn every_item_has_a_valid_branch() {
        for name in ["a", "a-", &"a".repeat(64)] {
            let branch = BranchName::for_item(&ItemName::parse(name).unwrap());
            assert_eq!(BranchName::parse(branch.as_str()), Ok(branch));
        }
    }
}
