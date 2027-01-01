use std::fmt;
use std::str::FromStr;

use crate::UnixMillis;

/// Why a string is not a valid name.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum NameError {
    #[error("a name cannot be empty")]
    Empty,
    #[error("a name can be at most {max} characters")]
    TooLong { max: usize },
    #[error("a name must start with a lowercase letter")]
    MustStartWithLetter,
    #[error("a name can only hold lowercase letters, digits and `-`, not {0:?}")]
    InvalidChar(char),
    #[error("a decision is named after its work and number, such as `tokens-d1`")]
    NotADecision,
    #[error("a proposal is named after its work and number, such as `tokens-p1`")]
    NotAProposal,
    #[error("a spec line is named after its work and number, such as `tokens-s1`")]
    NotASpecLine,
}

const MAX_NAME_LEN: usize = 64;

fn validate(raw: &str, max: usize) -> Result<(), NameError> {
    let mut chars = raw.chars();
    let Some(first) = chars.next() else {
        return Err(NameError::Empty);
    };
    if raw.chars().count() > max {
        return Err(NameError::TooLong { max });
    }
    if !first.is_ascii_lowercase() {
        return Err(NameError::MustStartWithLetter);
    }
    match chars.find(|c| !(c.is_ascii_lowercase() || c.is_ascii_digit() || *c == '-')) {
        Some(bad) => Err(NameError::InvalidChar(bad)),
        None => Ok(()),
    }
}

macro_rules! name_type {
    ($(#[$meta:meta])* $name:ident) => {
        $(#[$meta])*
        #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub struct $name(String);

        impl $name {
            pub fn parse(raw: &str) -> Result<Self, NameError> {
                validate(raw, MAX_NAME_LEN).map(|()| Self(raw.to_owned()))
            }

            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl FromStr for $name {
            type Err = NameError;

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

name_type!(
    /// The unique name of an item on the board, such as `token-rotation`.
    ItemName
);
name_type!(
    /// The name a plume goes by in its swarm, such as `ethan-tawny`.
    PlumeName
);
name_type!(
    /// An area of work, such as `auth`. Plumes and items carry tags.
    Tag
);
name_type!(
    /// The name of a brain entry and of its file, such as `tokens-are-rotated-weekly`. Entries link
    /// to each other by it.
    EntryName
);
name_type!(
    /// The name of a project, made by its person, such as `plumage`.
    ProjectId
);
name_type!(
    /// The name of a piece of work within a project's chat, such as `chat-store`.
    WorkId
);

const LONGEST_SLUG: usize = MAX_NAME_LEN - 11;

const UNFILED: &str = "unfiled-";
const OTHER_QUESTIONS: &str = "other-questions";

impl WorkId {
    /// The work that keeps a message a person wrote without naming work, written at `at`, until
    /// the designer files it under the work it is about.
    pub fn unfiled(at: UnixMillis) -> Self {
        Self(format!("{UNFILED}{}", at.get().max(0)))
    }

    /// Whether this work only keeps a message the designer has not filed yet.
    pub fn is_unfiled(&self) -> bool {
        self.0.starts_with(UNFILED)
    }

    /// The thread of an item that was put on the board directly, not sent from a thread: it has
    /// the item's name, and is started when something is first said about the item.
    pub fn of_item(item: &ItemName) -> Self {
        Self(item.0.clone())
    }

    /// The work that gathers the questions waiting on a person about items no other work sent.
    pub fn other_questions() -> Self {
        Self(OTHER_QUESTIONS.to_owned())
    }

    /// Whether this is the work that gathers questions about items no other work sent.
    pub fn is_other_questions(&self) -> bool {
        self.0 == OTHER_QUESTIONS
    }

    /// The name of new work with this title: its words in lowercase joined by `-`, then `-2`, `-3`
    /// and so on when `number` is more than 1. `work` stands in for a title without words. A name
    /// taken by unfiled work or by the work for other questions is never given.
    pub fn from_title(title: &str, number: u32) -> Self {
        let name = slug(title, number, "work");
        if name.starts_with(UNFILED) || name == OTHER_QUESTIONS {
            Self(
                format!("work-{name}")
                    .chars()
                    .take(MAX_NAME_LEN)
                    .collect::<String>()
                    .trim_end_matches('-')
                    .to_owned(),
            )
        } else {
            Self(name)
        }
    }
}

fn slug(title: &str, number: u32, wordless: &str) -> String {
    let mut slug = String::new();
    for c in title.to_lowercase().chars() {
        match c {
            'a'..='z' | '0'..='9' if slug.is_empty() && !c.is_ascii_lowercase() => {}
            'a'..='z' | '0'..='9' => slug.push(c),
            _ if slug.ends_with('-') || slug.is_empty() => {}
            _ => slug.push('-'),
        }
    }
    let slug: String = slug.chars().take(LONGEST_SLUG).collect();
    let slug = match slug.trim_end_matches('-') {
        "" => wordless,
        words => words,
    };
    match number {
        0 | 1 => slug.to_owned(),
        more => format!("{slug}-{more}"),
    }
}

impl ProjectId {
    /// The name of a project with this title, made as a piece of work's is. `project` stands in
    /// for a title without words.
    pub fn from_title(title: &str, number: u32) -> Self {
        Self(slug(title, number, "project"))
    }
}

impl EntryName {
    /// The name of the entry whose file has this stem, or `None` for any other file, such as a
    /// wiki's `Home`.
    pub fn from_file_stem(stem: &str) -> Option<Self> {
        validate(stem, MAX_NAME_LEN)
            .is_ok()
            .then(|| Self(stem.to_owned()))
    }
}

impl ItemName {
    /// A work id and an item name share the same rules, so a piece of work can be named as an
    /// author's item when a designer writes to the brain.
    pub fn from_work(work: &WorkId) -> Self {
        Self(work.0.clone())
    }

    /// What the verification of a piece of work is called: `verify-x`, then `verify-x-2`. A name
    /// that would be too long loses the end of the work's own.
    pub fn for_verification(work: &Self, number: u32) -> Self {
        let suffix = match number {
            0 | 1 => String::new(),
            more => format!("-{more}"),
        };
        Self::around("verify-", work, &suffix)
    }

    /// What an item that puts a piece of work right is called: `x-rework-1`, then `x-rework-2`.
    pub fn for_rework(work: &Self, number: u32) -> Self {
        Self::around("", work, &format!("-rework-{number}"))
    }

    fn around(prefix: &str, name: &Self, suffix: &str) -> Self {
        let room = MAX_NAME_LEN.saturating_sub(prefix.len() + suffix.len());
        let name: String = name.0.chars().take(room).collect();
        Self(format!("{prefix}{name}{suffix}"))
    }
}

const ASKED: &str = "-q";
const MAX_QUESTION_ID_LEN: usize = MAX_NAME_LEN + 12;

/// Names one question that a plume asked about an item, such as `token-rotation-q1`. No two
/// questions share one, whatever items they are about.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct QuestionId(String);

impl QuestionId {
    /// The item's question with this number, counted from 1.
    pub fn of(item: &ItemName, number: u32) -> Self {
        Self(format!("{item}{ASKED}{number}"))
    }

    pub fn parse(raw: &str) -> Result<Self, NameError> {
        validate(raw, MAX_QUESTION_ID_LEN).map(|()| Self(raw.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl FromStr for QuestionId {
    type Err = NameError;

    fn from_str(raw: &str) -> Result<Self, Self::Err> {
        Self::parse(raw)
    }
}

impl fmt::Display for QuestionId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

const DECIDED: &str = "-d";

/// Names one decision of a piece of work, such as `plume-identity-at-scale-d2`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DecisionId {
    work: WorkId,
    number: u32,
}

impl DecisionId {
    /// The work's decision with this number, counted from 1.
    pub fn of(work: &WorkId, number: u32) -> Self {
        Self {
            work: work.clone(),
            number,
        }
    }

    pub fn parse(raw: &str) -> Result<Self, NameError> {
        validate(raw, MAX_QUESTION_ID_LEN)?;
        let (work, number) = raw.rsplit_once(DECIDED).ok_or(NameError::NotADecision)?;
        let number = number.parse().map_err(|_nan| NameError::NotADecision)?;
        Ok(Self {
            work: WorkId::parse(work)?,
            number,
        })
    }

    /// The work it was recorded in.
    pub fn work(&self) -> &WorkId {
        &self.work
    }

    pub fn number(&self) -> u32 {
        self.number
    }
}

impl FromStr for DecisionId {
    type Err = NameError;

    fn from_str(raw: &str) -> Result<Self, Self::Err> {
        Self::parse(raw)
    }
}

impl fmt::Display for DecisionId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}{DECIDED}{}", self.work, self.number)
    }
}

const SPECIFIED: &str = "-s";

/// Names one line of a piece of work's spec, such as `plume-identity-s2`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SpecLineId {
    work: WorkId,
    number: u32,
}

impl SpecLineId {
    /// The work's spec line with this number, counted from 1.
    pub fn of(work: &WorkId, number: u32) -> Self {
        Self {
            work: work.clone(),
            number,
        }
    }

    pub fn parse(raw: &str) -> Result<Self, NameError> {
        validate(raw, MAX_QUESTION_ID_LEN)?;
        let (work, number) = raw.rsplit_once(SPECIFIED).ok_or(NameError::NotASpecLine)?;
        let number = number.parse().map_err(|_nan| NameError::NotASpecLine)?;
        Ok(Self {
            work: WorkId::parse(work)?,
            number,
        })
    }

    /// The work whose spec it is a line of.
    pub fn work(&self) -> &WorkId {
        &self.work
    }

    pub fn number(&self) -> u32 {
        self.number
    }
}

impl FromStr for SpecLineId {
    type Err = NameError;

    fn from_str(raw: &str) -> Result<Self, Self::Err> {
        Self::parse(raw)
    }
}

impl fmt::Display for SpecLineId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}{SPECIFIED}{}", self.work, self.number)
    }
}

const PROPOSED: &str = "-p";

/// Names one proposal that a designer made in a piece of work, such as `plume-identity-p2`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ProposalId {
    work: WorkId,
    number: u32,
}

impl ProposalId {
    /// The work's proposal with this number, counted from 1.
    pub fn of(work: &WorkId, number: u32) -> Self {
        Self {
            work: work.clone(),
            number,
        }
    }

    pub fn parse(raw: &str) -> Result<Self, NameError> {
        validate(raw, MAX_QUESTION_ID_LEN)?;
        let (work, number) = raw.rsplit_once(PROPOSED).ok_or(NameError::NotAProposal)?;
        let number = number.parse().map_err(|_nan| NameError::NotAProposal)?;
        Ok(Self {
            work: WorkId::parse(work)?,
            number,
        })
    }

    /// The work it was made in.
    pub fn work(&self) -> &WorkId {
        &self.work
    }

    pub fn number(&self) -> u32 {
        self.number
    }
}

impl FromStr for ProposalId {
    type Err = NameError;

    fn from_str(raw: &str) -> Result<Self, Self::Err> {
        Self::parse(raw)
    }
}

impl fmt::Display for ProposalId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}{PROPOSED}{}", self.work, self.number)
    }
}

impl PlumeName {
    /// What a person is called on the board, made from the name they log in to their machine with.
    /// `person` if nothing of it can be used.
    pub fn for_person(login: &str) -> Self {
        let name: String = login
            .to_lowercase()
            .chars()
            .map(|c| match c {
                'a'..='z' | '0'..='9' => c,
                _ => '-',
            })
            .skip_while(|c| !c.is_ascii_lowercase())
            .take(MAX_NAME_LEN)
            .collect();
        Self::parse(name.trim_end_matches('-')).unwrap_or_else(|_unusable| Self("person".into()))
    }

    /// Whether this is what a plume goes by when it acts on a person's request, as `acting_for`
    /// makes it.
    pub fn is_acting_for(&self) -> bool {
        self.0.contains("-for-")
    }

    /// What a plume that acts on a person's request goes by, such as `kite-for-tawny`: its own name
    /// first, so the change is never taken for the person's own. The person's name is cut short
    /// to fit.
    #[must_use]
    pub fn acting_for(&self, person: &Self) -> Self {
        let own = format!("{}-for-", self.0);
        let room = MAX_NAME_LEN.saturating_sub(own.len());
        let person: String = person.0.chars().take(room).collect();
        let joined = format!("{own}{}", person.trim_end_matches('-'));
        Self::parse(joined.trim_end_matches('-')).unwrap_or_else(|_too_long| self.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::{
        DecisionId, EntryName, ItemName, NameError, PlumeName, ProjectId, ProposalId, QuestionId,
        SpecLineId, Tag, WorkId,
    };
    use crate::UnixMillis;

    #[test]
    fn unfiled_work_is_told_apart_and_never_named_from_a_title() {
        let unfiled = WorkId::unfiled(UnixMillis::new(1_700));
        assert_eq!(unfiled.as_str(), "unfiled-1700");
        assert!(unfiled.is_unfiled());
        assert_eq!(WorkId::from_title("Chat store", 2).as_str(), "chat-store-2");
        assert!(!WorkId::from_title("Chat store", 1).is_unfiled());
        let named = WorkId::from_title("Unfiled ideas", 1);
        assert_eq!(named.as_str(), "work-unfiled-ideas");
        assert!(!named.is_unfiled());
        let long = WorkId::from_title(&format!("unfiled {}", "word ".repeat(40)), u32::MAX);
        assert!(WorkId::parse(long.as_str()).is_ok());
    }

    #[test]
    fn the_work_for_other_questions_is_told_apart_and_never_named_from_a_title() {
        let other = WorkId::other_questions();
        assert!(other.is_other_questions());
        assert!(!WorkId::unfiled(UnixMillis::new(1)).is_other_questions());
        let named = WorkId::from_title("Other questions", 1);
        assert_eq!(named.as_str(), "work-other-questions");
        assert!(!named.is_other_questions());
    }

    #[test]
    fn a_project_and_its_work_are_named_like_items() {
        assert_eq!(ProjectId::parse("plumage").unwrap().as_str(), "plumage");
        assert_eq!(ProjectId::from_title("Plumage!", 2).as_str(), "plumage-2");
        assert_eq!(ProjectId::from_title("梟", 1).as_str(), "project");
        assert_eq!(WorkId::parse("Chat"), Err(NameError::MustStartWithLetter));
    }

    #[test]
    fn work_is_named_after_its_title() {
        for (title, number, id) in [
            ("Plume identity at scale", 1, "plume-identity-at-scale"),
            ("  Where brains live?!", 2, "where-brains-live-2"),
            ("42 ways: to rotate", 1, "ways-to-rotate"),
            ("梟", 3, "work-3"),
        ] {
            assert_eq!(WorkId::from_title(title, number).as_str(), id);
        }
        let long = WorkId::from_title(&"word ".repeat(40), u32::MAX);
        assert_eq!(WorkId::parse(long.as_str()), Ok(long));
    }

    #[test]
    fn a_spec_line_id_names_its_work_and_number() {
        let work = WorkId::parse("build-s3").unwrap();
        let id = SpecLineId::of(&work, 7);
        assert_eq!(id.to_string(), "build-s3-s7");
        let read = SpecLineId::parse("build-s3-s7").unwrap();
        assert_eq!((read.work(), read.number()), (&work, 7));
        assert_eq!(SpecLineId::parse("build"), Err(NameError::NotASpecLine));
        assert_eq!(SpecLineId::parse("build-sx"), Err(NameError::NotASpecLine));
    }

    #[test]
    fn a_decision_id_names_its_work_and_number() {
        let work = WorkId::parse("build-d3").unwrap();
        let id = DecisionId::of(&work, 12);
        assert_eq!(id.to_string(), "build-d3-d12");
        let read = DecisionId::parse("build-d3-d12").unwrap();
        assert_eq!((read.work(), read.number()), (&work, 12));
        assert_eq!(DecisionId::parse("build"), Err(NameError::NotADecision));
        assert_eq!(DecisionId::parse("build-dx"), Err(NameError::NotADecision));
        assert_eq!(DecisionId::parse(""), Err(NameError::Empty));
        let proposal = ProposalId::of(&work, 4);
        assert_eq!(proposal.to_string(), "build-d3-p4");
        assert_eq!(ProposalId::parse("build-d3-p4"), Ok(proposal));
        assert_eq!(ProposalId::parse("build-d3"), Err(NameError::NotAProposal));
    }

    #[test]
    fn an_entry_is_named_like_the_file_it_lives_in() {
        let name = EntryName::parse("tokens-rotate-weekly").unwrap();
        assert_eq!(format!("{name}.md"), "tokens-rotate-weekly.md");
        assert_eq!(
            EntryName::parse("Home"),
            Err(NameError::MustStartWithLetter)
        );
        assert_eq!(EntryName::parse("a.b"), Err(NameError::InvalidChar('.')));
        assert_eq!(EntryName::from_file_stem("Home"), None);
        assert_eq!(EntryName::from_file_stem("a.b"), None);
        assert_eq!(
            EntryName::from_file_stem("tokens-rotate-weekly"),
            Some(name)
        );
    }

    #[test]
    fn a_question_id_names_its_item_and_number() {
        let longest = ItemName::parse(&"a".repeat(64)).unwrap();
        for item in [ItemName::parse("token-rotation").unwrap(), longest] {
            let id = QuestionId::of(&item, u32::MAX);
            assert_eq!(id.as_str().parse(), Ok(id));
        }
        let first = QuestionId::of(&ItemName::parse("token-rotation").unwrap(), 1);
        assert_eq!(first.to_string(), "token-rotation-q1");
        assert_eq!(QuestionId::parse(""), Err(NameError::Empty));
    }

    #[test]
    fn a_plume_acting_for_a_person_goes_by_both_names_with_its_own_first() {
        let kite = PlumeName::parse("kite").unwrap();
        let tawny = PlumeName::parse("tawny").unwrap();
        assert_eq!(kite.acting_for(&tawny).as_str(), "kite-for-tawny");
        let long = PlumeName::parse(&"a".repeat(64)).unwrap();
        let acting = kite.acting_for(&long);
        assert!(acting.as_str().starts_with("kite-for-a"));
        assert_eq!(acting.as_str().len(), 64);
        assert_eq!(long.acting_for(&tawny), long);
    }

    #[test]
    fn a_person_goes_by_a_valid_name() {
        for (login, name) in [
            ("tawny", "tawny"),
            ("Tawny.Owl", "tawny-owl"),
            ("42_barn_", "barn"),
            ("梟", "person"),
            ("", "person"),
        ] {
            assert_eq!(PlumeName::for_person(login).as_str(), name);
        }
    }

    #[test]
    fn names_made_from_another_are_valid() {
        let work = ItemName::parse("token-rotation").unwrap();
        let names = [
            ItemName::for_verification(&work, 1),
            ItemName::for_verification(&work, 2),
            ItemName::for_rework(&work, 1),
        ];
        assert_eq!(
            names.map(|name| name.to_string()),
            [
                "verify-token-rotation",
                "verify-token-rotation-2",
                "token-rotation-rework-1"
            ]
        );
        let longest = ItemName::parse(&"a".repeat(64)).unwrap();
        for name in [
            ItemName::for_verification(&longest, u32::MAX),
            ItemName::for_rework(&longest, u32::MAX),
        ] {
            assert_eq!(name.as_str().len(), 64);
            assert_eq!(ItemName::parse(name.as_str()), Ok(name));
        }
    }

    #[test]
    fn accepts_lowercase_slugs() {
        assert_eq!(
            ItemName::parse("verify-token-rotation-2").map(|n| n.to_string()),
            Ok("verify-token-rotation-2".to_owned())
        );
        assert!(PlumeName::parse("ethan-tawny").is_ok());
        assert!(Tag::parse("auth").is_ok());
    }

    #[test]
    fn rejects_empty() {
        assert_eq!(ItemName::parse(""), Err(NameError::Empty));
    }

    #[test]
    fn rejects_long_names() {
        assert_eq!(
            Tag::parse(&"a".repeat(65)),
            Err(NameError::TooLong { max: 64 })
        );
        assert!(Tag::parse(&"a".repeat(64)).is_ok());
    }

    #[test]
    fn must_start_with_a_letter() {
        assert_eq!(
            PlumeName::parse("9lives"),
            Err(NameError::MustStartWithLetter)
        );
        assert_eq!(PlumeName::parse("-x"), Err(NameError::MustStartWithLetter));
    }

    #[test]
    fn rejects_other_characters() {
        assert_eq!(
            ItemName::parse("Token"),
            Err(NameError::MustStartWithLetter)
        );
        assert_eq!(
            ItemName::parse("token rotation"),
            Err(NameError::InvalidChar(' '))
        );
        assert_eq!(ItemName::parse("tokén"), Err(NameError::InvalidChar('é')));
    }
}
