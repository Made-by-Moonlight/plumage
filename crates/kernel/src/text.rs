use std::fmt;
use std::str::FromStr;

use crate::{CommitId, DecisionId, ItemName, PlumeName, QuestionId, ReworkReason};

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
    ($(#[$meta:meta])* $name:ident, $shape:expr, $max:literal) => {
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
text_type!(
    /// What a plume asks a person, at most 2,000 characters.
    QuestionText,
    Shape::Prose,
    2_000
);
text_type!(
    /// What a person answered, at most 5,000 characters.
    AnswerText,
    Shape::Prose,
    5_000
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
                | TextError::ControlCharacter(_)),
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
}

const MOST_OF_EACH_VERDICT: usize = 4_900;

fn shortened(text: &str, most: usize) -> String {
    if text.chars().count() <= most {
        return text.to_owned();
    }
    let kept: String = text.chars().take(most.saturating_sub(1)).collect();
    format!("{kept}…")
}

impl Prose {
    /// Why an item no plume may take waits for a person after several plumes gave it up.
    pub fn given_up_by_several(plumes: &[&PlumeName]) -> Self {
        let names = plumes
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join(", ");
        Self(format!(
            "{names} each gave this item up, so no plume may take it until a person allows it."
        ))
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
    /// Asked when the verification of a rework fails too.
    pub fn failed_again(work: &ItemName) -> Self {
        Self(format!(
            "The verification of {work} failed, and so did the verification of its rework. \
             What should the next rework do differently?"
        ))
    }

    /// Asked when a rework is handed in at the commit it started from.
    pub fn handed_in_unchanged(commit: &CommitId) -> Self {
        Self(format!(
            "This rework was handed in at {commit}, the commit it started from, unchanged. Is that \
             work right as it is, or what should change?"
        ))
    }
}

/// Why the choices offered with a question cannot be kept.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ChoicesError {
    #[error("a question can offer at most {max} choices")]
    TooMany { max: usize },
}

const MOST_CHOICES: usize = 8;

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
    use crate::{CommitId, DecisionId, ItemName, QuestionId};

    #[test]
    fn the_longest_question_and_answer_still_fit_in_the_log() {
        let id = QuestionId::of(&ItemName::parse(&"a".repeat(64)).unwrap(), u32::MAX);
        let question = QuestionText::parse(&"é".repeat(2_000)).unwrap();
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
        let short = Prose::parse("Fine.").unwrap();
        let both = Prose::side_by_side((&work, &short), (&work, &short));
        assert!(!both.as_str().contains('…'));
        let why = Prose::rework_waits();
        assert_eq!(Prose::parse(why.as_str()), Ok(why));
        let edited = Remark::edited_instead();
        assert_eq!(Remark::parse(edited.as_str()), Ok(edited));
        let thread = crate::ThreadId::parse(&"t".repeat(64)).unwrap();
        let reworded = Remark::decision_reworded(&DecisionId::of(&thread, u32::MAX));
        assert_eq!(Remark::parse(reworded.as_str()), Ok(reworded));
        let commit = CommitId::parse(&"c".repeat(40)).unwrap();
        for asked in [
            QuestionText::failed_again(&work),
            QuestionText::handed_in_unchanged(&commit),
        ] {
            assert_eq!(QuestionText::parse(asked.as_str()), Ok(asked));
        }
    }

    #[test]
    fn a_question_offers_a_few_choices_at_most() {
        let daily = Choice {
            text: Line::parse("Daily").unwrap(),
            leads_to: Line::parse("One more job a day.").unwrap(),
        };
        let some = |count| vec![daily.clone(); count];
        assert_eq!(Choices::new(some(8)).unwrap().as_slice().len(), 8);
        assert_eq!(Choices::new(some(9)), Err(ChoicesError::TooMany { max: 8 }));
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
