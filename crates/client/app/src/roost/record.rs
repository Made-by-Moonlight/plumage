use std::num::NonZeroU32;
use std::path::PathBuf;

use plumage_kernel::{CommitId, Craft, Fault, ItemName, PlumeName, RepoName, Tag, UnixMillis};

use crate::{
    Assignee, CheckRun, GitIdentity, ItemDetail, RepoSource, ResourceChoice, ResourceLimit,
    SessionId, SessionTrace, SettledPull, Submission, Toolchain, UnsavedWork,
};

/// What a person decides about a plume when adding it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlumeSetup {
    pub plume: PlumeName,
    /// The name of a harness definition.
    pub harness: String,
    /// `None` for the harness's own default.
    pub model: Option<String>,
    /// How hard the harness is asked to think, as it names the level. `None` for its own default.
    pub effort: Option<String>,
    pub tags: Vec<Tag>,
    pub role: Role,
}

impl PlumeSetup {
    /// What the plume's work is recorded with. A setup whose names are not words records nothing.
    pub fn craft(&self) -> Option<Craft> {
        Craft::parse(&self.harness, self.model.as_deref(), self.effort.as_deref())
            .into_iter()
            .next()
    }

    pub(crate) fn assignee(&self, repos: Vec<RepoName>) -> Assignee {
        Assignee {
            plume: self.plume.clone(),
            repos,
            tags: self.tags.clone(),
            craft: self.craft(),
        }
    }
}

/// What a plume is for. It never changes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Role {
    /// Takes items from the board, builds and verifies them.
    #[default]
    Builder,
    /// Answers in the chat of projects' work. It reads the roost's repos and only
    /// proposes: it takes no items and changes nothing on the board.
    Designer,
}

/// Work found on an item, and whether its checks were reported.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Offered {
    pub work: Submission,
    pub checked: bool,
}

impl Offered {
    pub(super) fn on(item: &ItemDetail) -> Option<Self> {
        item.result.as_ref().map(|result| Self {
            work: Submission {
                summary: result.summary.clone(),
                final_commit: result.final_commit.clone(),
            },
            checked: result.checked.is_some(),
        })
    }
}

/// What a plume has to do next.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Duty {
    Free,
    Working {
        item: ItemName,
        /// The repo it is built or verified in, which its workspace holds.
        repo: RepoName,
        /// What was submitted for the item before the plume took it, or before its checks
        /// failed. Anything else found there later is new work of this plume.
        submitted_before: Option<Offered>,
    },
    /// Its work is offered and the roost has to check it. No session runs meanwhile.
    Submitted {
        item: ItemName,
        repo: RepoName,
    },
    /// A verifier of this plume passed the work, and its pull request has to be merged. Nothing is
    /// held, and no session runs. It is written down before the merge, so that a roost that
    /// stops meanwhile merges it once, whichever side of the merge it stopped on. If it cannot be
    /// merged at once, it becomes [`Awaited::Merge`] and the plume goes on.
    Merging {
        /// The verification that passed.
        item: ItemName,
        repo: RepoName,
    },
}

impl Duty {
    /// The item the plume holds, and the repo it is in.
    pub fn holding(&self) -> Option<(&ItemName, &RepoName)> {
        match self {
            Self::Free | Self::Merging { .. } => None,
            Self::Working { item, repo, .. } | Self::Submitted { item, repo } => Some((item, repo)),
        }
    }
}

/// Work of the plume that the roost looks after while the plume does something else.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Waiting {
    pub item: ItemName,
    pub repo: RepoName,
    pub since: UnixMillis,
    /// Whether the board says that the work goes before other work, when last looked.
    pub priority: bool,
    /// How often the forge was asked to bring its branch up to date with the default branch.
    pub updates: u32,
    pub what: Awaited,
}

impl Waiting {
    /// Whether the forge has to be asked how it is going.
    pub fn is_with_the_forge(&self) -> bool {
        match self.what {
            Awaited::Checks { .. } | Awaited::Merge { .. } => true,
            Awaited::PutRight { .. } | Awaited::Rework => false,
        }
    }

    /// Whether the plume still has the claim on the item.
    pub fn is_claimed(&self) -> bool {
        match self.what {
            Awaited::Checks { .. } | Awaited::PutRight { .. } => true,
            Awaited::Merge { .. } | Awaited::Rework => false,
        }
    }
}

/// What work of a plume waits for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Awaited {
    /// The item is handed in at this commit and passed its checks here. The checks of its pull
    /// request run. The claim is kept, in a way that lets the plume take other work.
    Checks {
        commit: CommitId,
        /// What its checks said here, to be reported once the pull request can be verified.
        runs: Vec<CheckRun>,
        /// Earlier submissions of it that failed.
        failed_checks: u32,
        /// The session that handed it in.
        conversation: Option<Conversation>,
    },
    /// The item could not be verified as it was handed in, for these reasons, and the plume takes
    /// it back before anything new. Without reasons, its submission is looked at anew.
    PutRight {
        facts: Vec<String>,
        failed_checks: u32,
        conversation: Option<Conversation>,
    },
    /// The item is a verification that passed this work, whose pull request is to be merged.
    Merge { work: ItemName },
    /// The item was opened because verified work could not be merged. The plume takes it before
    /// anything new, unless another plume has it by then. Nothing is claimed yet.
    Rework,
}

/// A session that the next one on the same item carries on, because it was cut short or has to
/// hear what its checks said.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Conversation {
    pub session: SessionId,
    pub item: ItemName,
    /// It ended by itself after submitting. If not, it was cut short.
    pub submitted: bool,
}

/// Sessions in a row that came to nothing, for knowing when to stop trying.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Tally {
    /// Ended without calling `whoami`.
    pub never_asked: u32,
    /// Ended without submitting or releasing the item they had.
    pub unfinished: u32,
    /// Submissions of the item the plume has whose checks failed.
    pub failed_checks: u32,
    /// Broke off on the item they had, because the harness failed or exited.
    pub broken_off: u32,
    /// Items the roost gave back for the plume after too many unfinished or broken off
    /// sessions, or submissions whose checks failed.
    pub given_back: u32,
    /// Found that their claim was gone, then or while their work was checked.
    pub lost: u32,
    /// Could not work because their files could not be made ready.
    pub no_files: u32,
}

/// A person asked for the plume to be removed. Nothing is started for it any more, and the removal
/// goes on until this record is gone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Removal {
    pub unsaved: UnsavedWork,
}

/// Everything a roost has to remember about one plume.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlumeRecord {
    pub setup: PlumeSetup,
    /// Set from before a session starts until nothing of it is left.
    pub session: Option<SessionTrace>,
    pub duty: Duty,
    /// Work that waits beside the duty, oldest first.
    pub waiting: Vec<Waiting>,
    pub conversation: Option<Conversation>,
    pub tally: Tally,
    /// Why nothing more is started for the plume until a person steps in.
    pub faulty: Option<String>,
    /// What a person should know, oldest first.
    pub notices: Vec<String>,
    /// Written before anything is ended, saved or deleted for it.
    pub removal: Option<Removal>,
    /// What this plume's commits carry in place of the roost's.
    pub identity: Option<GitIdentity>,
    /// A person paused this plume alone. It stays so until a person resumes it, also after the
    /// roost restarts.
    pub paused: bool,
}

impl PlumeRecord {
    pub fn new(setup: PlumeSetup) -> Self {
        Self {
            setup,
            session: None,
            duty: Duty::Free,
            waiting: Vec::new(),
            conversation: None,
            tally: Tally::default(),
            faulty: None,
            notices: Vec::new(),
            removal: None,
            identity: None,
            paused: false,
        }
    }
}

/// The plumes could not be read. Starting without them could leave processes running, or lose
/// track of work, so nothing is replaced and nothing starts.
#[derive(Debug, thiserror::Error)]
pub enum LoadRecordError {
    #[error("the record {} is damaged ({why}); nothing was changed", path.display())]
    Damaged { path: PathBuf, why: String },
    #[error("the records could not be read")]
    Unavailable(#[source] Fault),
}

/// A record could not be written. The one written before it still stands.
#[derive(Debug, thiserror::Error)]
pub enum SaveRecordError {
    #[error("the record could not be written")]
    Unavailable(#[source] Fault),
}

/// Remembers the plumes of this machine, its repos, and whether they are paused, across crashes.
/// Implemented as files in `client/adapters/records`.
///
/// The calls block, for as long as one small file takes to reach the disk: a caller that must
/// write something down before it acts has nothing else to do.
pub trait PlumeRecords: Send + Sync {
    /// Records from before roosts had many repos name the one repo of their plume. Loading them adds
    /// each such repo to the end of [`repos`](Self::repos) if no repo of that name is there, and
    /// writes them anew, with the repo of the item they hold.
    fn load(&self) -> Result<Vec<PlumeRecord>, LoadRecordError>;

    /// Replaces what is remembered of the plume, entirely or not at all.
    fn store(&self, record: &PlumeRecord) -> Result<(), SaveRecordError>;

    /// Forgets the plume. It is fine if it was not known.
    fn remove(&self, plume: &PlumeName) -> Result<(), SaveRecordError>;

    /// Since when the whole roost is paused, or `None` if it is not.
    fn paused_since(&self) -> Result<Option<UnixMillis>, LoadRecordError>;

    fn set_paused(&self, since: Option<UnixMillis>) -> Result<(), SaveRecordError>;

    /// The folders put in front of `PATH`; empty if none were ever set.
    fn toolchain(&self) -> Result<Toolchain, LoadRecordError>;

    fn set_toolchain(&self, toolchain: &Toolchain) -> Result<(), SaveRecordError>;

    /// How many builder plumes may hold work at once; `None` if no limit was ever set.
    fn work_limit(&self) -> Result<Option<NonZeroU32>, LoadRecordError>;

    fn set_work_limit(&self, limit: Option<NonZeroU32>) -> Result<(), SaveRecordError>;

    /// How much of the machine all plumes may use; `Unchosen` if nobody ever said, which is not
    /// the same as `Unlimited`.
    fn resource_limit(&self) -> Result<ResourceChoice, LoadRecordError>;

    /// Writes the limit, or with `None` that there is no limit.
    fn set_resource_limit(&self, limit: Option<ResourceLimit>) -> Result<(), SaveRecordError>;

    /// The identity commits carry in every plume that has none of its own; `None` if none was ever
    /// set.
    fn identity(&self) -> Result<Option<GitIdentity>, LoadRecordError>;

    fn set_identity(&self, identity: Option<&GitIdentity>) -> Result<(), SaveRecordError>;

    /// The repos plumes here take work from, in the order they were added; empty if none were.
    fn repos(&self) -> Result<Vec<RepoSource>, LoadRecordError>;

    fn set_repos(&self, repos: &[RepoSource]) -> Result<(), SaveRecordError>;

    /// The pull requests seen settled, which are not asked about again; empty if none were written.
    fn settled_pulls(&self) -> Result<Vec<SettledPull>, LoadRecordError>;

    fn set_settled_pulls(&self, settled: &[SettledPull]) -> Result<(), SaveRecordError>;
}
