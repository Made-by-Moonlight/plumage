use std::fmt;
use std::str::FromStr;

use crate::{ProjectId, UnixMillis, WorkId};

const MOST_NAME: usize = 100;

/// How far an idea from an issue tracker goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum IdeaLevel {
    /// Nothing happens.
    Keep,
    /// The designer writes the spec, finds what it needs and blocks, then waits for the person.
    WorkItOut,
    /// The same, then it is built and merged without waiting, unless a gate stops it.
    BuildIt,
}

impl IdeaLevel {
    pub const ALL: [IdeaLevel; 3] = [IdeaLevel::Keep, IdeaLevel::WorkItOut, IdeaLevel::BuildIt];

    /// The label on an issue that sets this level.
    pub const fn label(self) -> &'static str {
        match self {
            IdeaLevel::Keep => "plumage:keep",
            IdeaLevel::WorkItOut => "plumage:work-it-out",
            IdeaLevel::BuildIt => "plumage:build-it",
        }
    }

    pub fn from_label(label: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|level| level.label().eq_ignore_ascii_case(label.trim()))
    }

    /// Whether the designer takes the idea up.
    pub const fn is_worked_out(self) -> bool {
        match self {
            IdeaLevel::Keep => false,
            IdeaLevel::WorkItOut | IdeaLevel::BuildIt => true,
        }
    }
}

impl fmt::Display for IdeaLevel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            IdeaLevel::Keep => "keep",
            IdeaLevel::WorkItOut => "work-it-out",
            IdeaLevel::BuildIt => "build-it",
        })
    }
}

/// Why a word is not a level.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0:?} is not a level; use keep, work-it-out or build-it")]
pub struct IdeaLevelError(String);

impl FromStr for IdeaLevel {
    type Err = IdeaLevelError;

    fn from_str(raw: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .into_iter()
            .find(|level| level.to_string() == raw.trim().to_ascii_lowercase())
            .ok_or_else(|| IdeaLevelError(raw.to_owned()))
    }
}

/// Why a string is not a name on a tracker.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TrackerNameError {
    #[error("a name on a tracker cannot be blank")]
    Blank,
    #[error("a name on a tracker can be at most {max} characters")]
    TooLong { max: usize },
    #[error("a name on a tracker cannot hold {0:?}")]
    BadCharacter(char),
}

/// A login, owner or repo name on a tracker. Trackers do not tell capitals apart, so neither does
/// this: it is kept in lowercase.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TrackerName(String);

impl TrackerName {
    pub fn parse(raw: &str) -> Result<Self, TrackerNameError> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Err(TrackerNameError::Blank);
        }
        if trimmed.chars().count() > MOST_NAME {
            return Err(TrackerNameError::TooLong { max: MOST_NAME });
        }
        if let Some(bad) = trimmed
            .chars()
            .find(|c| !(c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '[' | ']')))
        {
            return Err(TrackerNameError::BadCharacter(bad));
        }
        Ok(Self(trimmed.to_ascii_lowercase()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl FromStr for TrackerName {
    type Err = TrackerNameError;

    fn from_str(raw: &str) -> Result<Self, Self::Err> {
        Self::parse(raw)
    }
}

impl fmt::Display for TrackerName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Which tracker a project's ideas come from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum IdeaTracker {
    GitHub,
    Linear,
}

impl IdeaTracker {
    pub const ALL: [IdeaTracker; 2] = [IdeaTracker::GitHub, IdeaTracker::Linear];
}

impl fmt::Display for IdeaTracker {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            IdeaTracker::GitHub => "github",
            IdeaTracker::Linear => "linear",
        })
    }
}

/// Why a word is not a tracker.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0:?} is not a tracker; use github or linear")]
pub struct IdeaTrackerError(String);

impl FromStr for IdeaTracker {
    type Err = IdeaTrackerError;

    fn from_str(raw: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .into_iter()
            .find(|tracker| tracker.to_string() == raw.trim().to_ascii_lowercase())
            .ok_or_else(|| IdeaTrackerError(raw.to_owned()))
    }
}

/// The `repo` of a Linear source that takes in a whole team and not one of its projects.
pub const WHOLE_TEAM: &str = "all";

/// Where a project's ideas come from, and the people whose word counts there. On GitHub it is a
/// repo, `owner` and `repo`. On Linear `owner` is a team's key and `repo` is the slug of one of
/// its projects, or `WHOLE_TEAM`. Only an issue one of them wrote, or approved with a level
/// label, is ever read by an agent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IdeaSource {
    pub project: ProjectId,
    pub tracker: IdeaTracker,
    pub owner: TrackerName,
    pub repo: TrackerName,
    pub people: Vec<TrackerName>,
    pub connected_at: UnixMillis,
}

impl IdeaSource {
    pub fn is_person(&self, login: &TrackerName) -> bool {
        self.people.contains(login)
    }

    pub fn issue_url(&self, number: u64) -> String {
        match self.tracker {
            IdeaTracker::GitHub => format!(
                "https://github.com/{}/{}/issues/{number}",
                self.owner, self.repo
            ),
            IdeaTracker::Linear => {
                format!("https://linear.app/issue/{}-{number}", self.owner)
            }
        }
    }

    pub fn is_whole_team(&self) -> bool {
        self.repo.as_str() == WHOLE_TEAM
    }
}

/// The text of an issue a person wrote or approved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IdeaText {
    pub title: String,
    pub body: String,
}

/// What Plumage last wrote on the issue.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Told {
    Nothing,
    Started,
    NeedsPerson,
    Closed,
}

/// An idea from an issue, and how far it has been taken.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Idea {
    pub project: ProjectId,
    pub number: u64,
    pub level: IdeaLevel,
    /// When the level was last set, by the app or by a label.
    pub level_at: UnixMillis,
    /// The text a person last wrote or approved. Nothing else is ever given to an agent.
    pub vouched: Option<IdeaText>,
    /// The issue's text now is not one a person wrote or approved, so nothing of it is acted on.
    pub held: bool,
    /// The designer has been given the vouched text as it is now.
    pub sent: bool,
    pub work: Option<WorkId>,
    pub told: Told,
    pub blocked_by: Vec<u64>,
}

#[cfg(test)]
mod tests {
    use super::{
        IdeaLevel, IdeaLevelError, IdeaTracker, IdeaTrackerError, TrackerName, TrackerNameError,
    };

    #[test]
    fn levels_are_read_from_labels_and_words() {
        assert_eq!(
            IdeaLevel::from_label("Plumage:Build-It"),
            Some(IdeaLevel::BuildIt)
        );
        assert_eq!(IdeaLevel::from_label("bug"), None);
        assert_eq!("work-it-out".parse(), Ok(IdeaLevel::WorkItOut));
        assert_eq!(
            "build".parse::<IdeaLevel>(),
            Err(IdeaLevelError("build".into()))
        );
        assert!(IdeaLevel::BuildIt.is_worked_out());
        assert!(!IdeaLevel::Keep.is_worked_out());
    }

    #[test]
    fn trackers_are_read_from_words() {
        assert_eq!(" Linear ".parse(), Ok(IdeaTracker::Linear));
        assert_eq!("github".parse(), Ok(IdeaTracker::GitHub));
        assert_eq!(
            "gitlab".parse::<IdeaTracker>(),
            Err(IdeaTrackerError("gitlab".into()))
        );
    }

    #[test]
    fn names_on_a_tracker_are_checked_and_lowercased() {
        assert_eq!(TrackerName::parse(" Ada-L ").unwrap().as_str(), "ada-l");
        assert_eq!(TrackerName::parse(" "), Err(TrackerNameError::Blank));
        assert_eq!(
            TrackerName::parse(&"a".repeat(101)),
            Err(TrackerNameError::TooLong { max: 100 })
        );
        assert_eq!(
            TrackerName::parse("a b"),
            Err(TrackerNameError::BadCharacter(' '))
        );
    }
}
