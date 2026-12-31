use std::future::Future;
use std::num::NonZeroU32;
use std::path::Path;

use plumage_kernel::{CheckCommand, Fault, ItemName, PlumeName, RepoName, UnixMillis, WorkId};

use crate::{
    Awaited, ChosenIdentity, Enforcement, GitIdentity, HarnessMissing, PlumeSetup, RepoSource,
    ResourceLimit, Toolchain, Transcript, UnsavedWork, Waiting, age_label,
};

/// What a plume is busy with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Doing {
    /// Ending what an earlier session left running.
    ClearingUp,
    LookingForWork,
    /// Nothing on the board is for it now.
    Idle,
    Starting {
        item: ItemName,
    },
    Working {
        item: ItemName,
    },
    /// A designer plume answers in the chat of one piece of work.
    Answering {
        work: WorkId,
    },
    /// Its work is submitted, and is made ready to be checked or reported on.
    AwaitingCheck {
        item: ItemName,
    },
    /// One of the item's checks is running.
    Checking {
        item: ItemName,
        check: CheckCommand,
        /// Counted from 1.
        number: usize,
        of: usize,
    },
    /// Work it verified is about to be merged.
    Merging {
        work: ItemName,
    },
    /// The whole roost is paused. Nothing of the plume runs.
    Paused {
        /// What it carries on with.
        item: Option<ItemName>,
        /// Why the server does not know about the pause yet.
        untold: Option<String>,
    },
    /// A new release waits to be installed. The plume finished what it held and takes nothing
    /// new until that is done.
    WaitingForUpdate,
    /// As many plumes hold work as the roost allows, so this one takes none until a place is free.
    WaitingForPlace {
        limit: NonZeroU32,
    },
    /// Something outside the plume is in the way. It tries again by itself.
    Held {
        why: String,
        until: UnixMillis,
    },
    /// Nothing is started until a person steps in.
    Faulty {
        why: String,
    },
    /// A person asked for it to go. It starts nothing any more.
    Removing {
        /// What is in the way. It tries again by itself.
        waiting: Option<String>,
    },
    Stopped,
}

/// What the chat of every project says while work on this machine is held up because the remote
/// cannot be reached or refuses the login.
pub const REMOTE_CUT_OFF: &str = "GitHub or GitLab can't be reached, so work is held up and \
     Aerie answers from the last copy it has, or from the board alone; unlocking your SSH keys may be \
     needed.";

/// "1 plume" or "3 plumes".
pub fn plumes_words(count: NonZeroU32) -> String {
    format!(
        "{count} {}",
        if count.get() == 1 { "plume" } else { "plumes" }
    )
}

impl Doing {
    /// For a person, in one line.
    pub fn words(&self, now: UnixMillis) -> String {
        match self {
            Self::ClearingUp => "ending its last session".to_owned(),
            Self::LookingForWork => "looking for work".to_owned(),
            Self::Idle => "idle, nothing on the board is for it".to_owned(),
            Self::Starting { item } => format!("starting on {item}"),
            Self::Working { item } => format!("working on {item}"),
            Self::Answering { work } => format!("answering in the chat of {work}"),
            Self::AwaitingCheck { item } => format!("waiting for {item} to be checked"),
            Self::Checking {
                item,
                check,
                number,
                of,
            } => format!("checking {item}, {number} of {of}: {check}"),
            Self::Merging { work } => format!("merging {work}"),
            Self::Paused { item, untold } => {
                let keeping = item.as_ref().map(|item| format!(", keeping {item}"));
                let untold = untold
                    .as_ref()
                    .map(|why| format!("; its claim could not be looked after: {why}"));
                format!(
                    "paused{}{}",
                    keeping.unwrap_or_default(),
                    untold.unwrap_or_default()
                )
            }
            Self::WaitingForUpdate => "waiting for an update to be installed".to_owned(),
            Self::WaitingForPlace { limit } => format!(
                "waiting for a free place, at most {} at work at once",
                plumes_words(*limit)
            ),
            Self::Held { why, until } => {
                format!("waiting, next try in {}: {why}", age_label(*until, now))
            }
            Self::Faulty { why } => format!("faulty, needs you: {why}"),
            Self::Removing { waiting: None } => "being removed".to_owned(),
            Self::Removing { waiting: Some(why) } => format!("being removed, but waiting: {why}"),
            Self::Stopped => "stopped".to_owned(),
        }
    }

    /// The same without reasons, for a place with little room.
    pub fn short_words(&self, now: UnixMillis) -> String {
        match self {
            Self::Idle => "idle".to_owned(),
            Self::Checking {
                item, number, of, ..
            } => format!("checking {item}, {number} of {of}"),
            Self::Paused {
                item: Some(item), ..
            } => format!("paused, keeping {item}"),
            Self::Paused { item: None, .. } => "paused".to_owned(),
            Self::Held { until, .. } => {
                format!("waiting, next try in {}", age_label(*until, now))
            }
            Self::Faulty { .. } => "faulty, needs you".to_owned(),
            Self::Removing { waiting: Some(_) } => "being removed, but waiting".to_owned(),
            Self::ClearingUp
            | Self::LookingForWork
            | Self::Starting { .. }
            | Self::Working { .. }
            | Self::Answering { .. }
            | Self::AwaitingCheck { .. }
            | Self::Merging { .. }
            | Self::WaitingForUpdate
            | Self::WaitingForPlace { .. }
            | Self::Removing { waiting: None }
            | Self::Stopped => self.words(now),
        }
    }

    /// What the plume's work is called: the item, or the work whose chat it answers in.
    pub fn work_name(&self) -> Option<String> {
        match self {
            Self::Starting { item }
            | Self::Working { item }
            | Self::AwaitingCheck { item }
            | Self::Checking { item, .. }
            | Self::Merging { work: item }
            | Self::Paused {
                item: Some(item), ..
            } => Some(item.to_string()),
            Self::Answering { work } => Some(work.to_string()),
            Self::ClearingUp
            | Self::LookingForWork
            | Self::Idle
            | Self::Paused { item: None, .. }
            | Self::WaitingForUpdate
            | Self::WaitingForPlace { .. }
            | Self::Held { .. }
            | Self::Faulty { .. }
            | Self::Removing { .. }
            | Self::Stopped => None,
        }
    }

    /// Whether an item is being worked on or checked right now.
    pub fn is_at_work(&self) -> bool {
        match self {
            Self::Starting { .. }
            | Self::Working { .. }
            | Self::Answering { .. }
            | Self::AwaitingCheck { .. }
            | Self::Checking { .. }
            | Self::Merging { .. } => true,
            Self::ClearingUp
            | Self::LookingForWork
            | Self::Idle
            | Self::Paused { .. }
            | Self::WaitingForUpdate
            | Self::WaitingForPlace { .. }
            | Self::Held { .. }
            | Self::Faulty { .. }
            | Self::Removing { .. }
            | Self::Stopped => false,
        }
    }

    /// Whether something is in the way that a person may want to look at.
    pub fn is_in_trouble(&self) -> bool {
        match self {
            Self::Held { .. } | Self::Faulty { .. } | Self::Removing { waiting: Some(_) } => true,
            Self::ClearingUp
            | Self::LookingForWork
            | Self::Idle
            | Self::Starting { .. }
            | Self::Working { .. }
            | Self::Answering { .. }
            | Self::AwaitingCheck { .. }
            | Self::Checking { .. }
            | Self::Merging { .. }
            | Self::Paused { .. }
            | Self::WaitingForUpdate
            | Self::WaitingForPlace { .. }
            | Self::Removing { waiting: None }
            | Self::Stopped => false,
        }
    }
}

/// How far work that waits for the forge has got.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Stage {
    /// Nothing is known yet, or the forge has not made up its mind.
    Looking,
    /// The checks of its pull request run.
    Checks,
    /// Its branch was behind the default branch and is brought up to date, for this time.
    Updating { times: u32 },
    /// Other work of the same repo is merged first.
    InLine { behind: ItemName },
    /// Only a person may merge it.
    Person,
    /// Something is in the way. It is tried again by itself.
    Trouble { why: String },
}

/// Work that waits while its plume does something else, for a person to look at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WaitingWork {
    pub work: ItemName,
    /// What is happening, in one line that names the work.
    pub words: String,
}

impl WaitingWork {
    /// `stage` is `None` while the plume is paused, when nobody looks.
    pub fn of(waiting: &Waiting, stage: Option<&Stage>) -> Self {
        let (work, words) = match &waiting.what {
            Awaited::Merge { work } => (work, merging_words(work, stage)),
            Awaited::Checks { .. } => {
                let work = &waiting.item;
                let words = match stage {
                    Some(Stage::Updating { .. } | Stage::InLine { .. } | Stage::Person) => {
                        merging_words(work, stage)
                    }
                    Some(Stage::Trouble { why }) => {
                        format!("waiting for {work} to be checked: {why}")
                    }
                    Some(Stage::Looking | Stage::Checks) | None => {
                        format!("waiting for {work} to be checked")
                    }
                };
                (work, words)
            }
            Awaited::PutRight { .. } => (
                &waiting.item,
                format!("putting {} right next", waiting.item),
            ),
            Awaited::Rework => (
                &waiting.item,
                format!(
                    "taking {} next, because what it reworks could not be merged",
                    waiting.item
                ),
            ),
        };
        Self {
            work: work.clone(),
            words,
        }
    }
}

fn merging_words(work: &ItemName, stage: Option<&Stage>) -> String {
    let how = match stage {
        None => ": paused".to_owned(),
        Some(Stage::Looking) => String::new(),
        Some(Stage::Checks) => ": waiting for its checks".to_owned(),
        Some(Stage::Updating { times: 0 | 1 }) => ": bringing it up to date with main".to_owned(),
        Some(Stage::Updating { times }) => format!(
            ": bringing it up to date with main, {} time",
            ordinal(*times)
        ),
        Some(Stage::InLine { behind }) => format!(": waiting for {behind} to be merged first"),
        Some(Stage::Person) => ": waiting for a person to merge it".to_owned(),
        Some(Stage::Trouble { why }) => format!(": {why}"),
    };
    format!("merging {work}{how}")
}

fn ordinal(number: u32) -> String {
    let ending = match (number % 100, number % 10) {
        (11..=13, _) => "th",
        (_, 1) => "st",
        (_, 2) => "nd",
        (_, 3) => "rd",
        (_, _) => "th",
    };
    format!("{number}{ending}")
}

/// One plume, for a person to look at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlumeStatus {
    pub plume: PlumeName,
    pub harness: String,
    /// The repo of the item it holds, if it holds one.
    pub repo: Option<RepoName>,
    pub doing: Doing,
    /// Work of it that waits while it does something else, oldest first.
    pub waiting: Vec<WaitingWork>,
    /// What it commits with, or `None` while nothing sets an identity.
    pub identity: Option<ChosenIdentity>,
    /// What a person should know, oldest first.
    pub notices: Vec<String>,
}

impl DiskUse {
    /// What the workspaces take, of what they may, and when build output was last removed. Says
    /// so too when the work in progress alone takes more than they may, which cleaning cannot fix.
    pub fn words(&self, now: UnixMillis) -> String {
        let cleaned = match self.cleaned_at {
            Some(at) => format!("build output last removed {} ago", age_label(now, at)),
            None => "no build output removed yet".to_owned(),
        };
        let held = if self.in_progress > self.limit {
            format!(
                "; work in progress alone takes {}, more than they may, so cleaning cannot bring them under it",
                sized(self.in_progress)
            )
        } else {
            String::new()
        };
        format!(
            "workspaces take {} of the {} they may; {cleaned}{held}",
            sized(self.used),
            sized(self.limit)
        )
    }
}

fn sized(bytes: u64) -> String {
    const MIB: u64 = 1024 * 1024;
    const GIB: u64 = 1024 * MIB;
    if bytes >= GIB {
        format!("{}.{} GiB", bytes / GIB, bytes % GIB * 10 / GIB)
    } else {
        format!("{} MiB", bytes / MIB)
    }
}

impl RoostStatus {
    /// What happens to this work here while no plume works on it: it is merged, or it waits.
    pub fn waiting_work(&self, work: &ItemName) -> Option<String> {
        self.plumes.iter().find_map(|plume| {
            if let Doing::Merging { work: merging } = &plume.doing
                && merging == work
            {
                return Some(format!("merging {work}"));
            }
            let found = plume.waiting.iter().find(|one| one.work == *work);
            found.map(|one| one.words.clone())
        })
    }

    /// The line for the chat of a project, while a plume here is held up by the remote.
    pub fn chat_notice(&self) -> Option<&'static str> {
        self.advice
            .iter()
            .any(|line| line == REMOTE_CUT_OFF)
            .then_some(REMOTE_CUT_OFF)
    }
}

/// The line for a project's chat from this machine's roost, if there is one to ask. A roost that
/// does not answer has no line: the chat does not depend on it.
pub async fn chat_notice<R: RoostControl>(roost: Option<&R>) -> Option<&'static str> {
    let roost = roost?;
    match roost.status().await {
        Ok(status) => status.chat_notice(),
        Err(_unreachable) => None,
    }
}

/// What this machine's roost, if there is one to ask, does for this work while no plume works on
/// it. The board knows nothing of it, and shows the work without it.
pub async fn waiting_work<R: RoostControl>(roost: Option<&R>, work: &ItemName) -> Option<String> {
    match roost?.status().await {
        Ok(status) => status.waiting_work(work),
        Err(_unreachable) => None,
    }
}

/// This machine's roost, for a person to look at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoostStatus {
    /// Since when every plume here is paused, or `None` if they are not.
    pub paused: Option<UnixMillis>,
    pub plumes: Vec<PlumeStatus>,
    /// The one designer, who answers in projects' chat and is none of the plumes above: it takes
    /// no place in the limit and goes on answering while builds are paused.
    pub designer: Option<PlumeStatus>,
    /// What a person should know about the machine itself.
    pub advice: Vec<String>,
    /// What sessions and checks find first on `PATH`.
    pub toolchain: Toolchain,
    /// What every plume without an identity of its own commits with, in place of the machine's.
    pub identity: Option<GitIdentity>,
    /// Where plumes here take work from, in the order they were added.
    pub repos: Vec<RepoSource>,
    /// How many builder plumes may hold work at once; `None` if there is no limit.
    pub work_limit: Option<NonZeroU32>,
    /// How much of the machine all plumes together may use; `None` until the roost has set one.
    pub resource_limit: Option<ResourceLimit>,
    /// Whether that limit is held by the system; `None` until it was tried.
    pub enforcement: Option<Enforcement>,
    /// What the workspaces take, of what they may, once the roost has cleaned for the first time.
    pub disk: Option<DiskUse>,
}

/// What all workspaces take together and what was cleaned last.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiskUse {
    /// Bytes the workspaces take after the last cleaning.
    pub used: u64,
    /// Bytes the workspaces of plumes holding work take, which cleaning does not remove.
    pub in_progress: u64,
    /// Bytes they may take together.
    pub limit: u64,
    /// When build output was last removed, if it ever was.
    pub cleaned_at: Option<UnixMillis>,
}

/// How far the removal of a plume got while the person waited.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Removed {
    /// The plume is gone, with its files.
    Gone {
        /// What a person should know, such as where its work was saved.
        notes: Vec<String>,
    },
    /// Nothing of the plume is lost, and the roost finishes by itself, even after a restart.
    GoesOn {
        /// What is in the way, if it is not just slow.
        waiting: Option<String>,
        notes: Vec<String>,
    },
}

/// The roost did not do what a person asked.
#[derive(Debug, thiserror::Error)]
pub enum RoostControlError {
    #[error("no roost is running on this machine; start one with `plumage-roost`")]
    NotRunning,
    #[error("a plume with this name is already here")]
    AlreadyHere,
    #[error(
        "a plume with this name is being removed; add it again once `plumage plumes` no longer shows it"
    )]
    BeingRemoved,
    #[error("there is no plume with this name here")]
    UnknownPlume,
    #[error("there is no such harness; choose one of {}", known.join(", "))]
    UnknownHarness { known: Vec<String> },
    /// The plume would only wait, so it is not added.
    #[error(transparent)]
    HarnessMissing(HarnessMissing),
    /// Plumes on one repo share this machine's copy of it.
    #[error("this roost reaches a repo of this name at a different address")]
    OtherAddress,
    #[error("this roost has no repo of this name")]
    UnknownRepo,
    /// Its workspace needs the repo until the item is behind it.
    #[error("{} in this repo", holding_words(.holding))]
    RepoInUse { holding: Vec<(PlumeName, ItemName)> },
    #[error("the roost could not write it down: {0}")]
    NotRecorded(String),
    /// The plume is still known and starts nothing. The roost goes on trying.
    #[error("the plume's session could not be ended, so nothing is deleted: {0}")]
    NotEnded(String),
    /// The plume is stopped and starts nothing. The roost goes on trying.
    #[error(
        "the plume's work could not be saved, so nothing is deleted: {0}; put that right, or \
         delete the work for good with `plumage remove --delete-unsaved-work`"
    )]
    NotSaved(String),
    /// The roost is paused and starts nothing, but this is left over. It goes on trying to end it.
    #[error("the roost is paused, but some sessions could not be ended: {0}")]
    StillRunning(String),
    /// Resuming one plume does not end a pause of the whole roost.
    #[error("the whole roost is paused; resume it with `plumage resume`")]
    RoostPaused,
    #[error("the roost was told to resume before everything had ended")]
    ResumedMeanwhile,
    #[error("the roost is stopping")]
    Stopping,
    #[error("the roost could not be asked")]
    Unavailable(#[source] Fault),
}

fn holding_words(holding: &[(PlumeName, ItemName)]) -> String {
    let each: Vec<String> = holding
        .iter()
        .map(|(plume, item)| format!("{plume} holds {item}"))
        .collect();
    each.join(", ")
}

/// What a person can ask of the roost on this machine. The roost does it, and
/// `client/adapters/control` passes it on from another program.
pub trait RoostControl: Send + Sync {
    /// Adds a plume, which starts looking for work straight away, in any repo the roost has. The
    /// repo it brings is added to those first, unless the roost has it.
    fn spawn(
        &self,
        setup: &PlumeSetup,
        bringing: Option<&RepoSource>,
    ) -> impl Future<Output = Result<(), RoostControlError>> + Send;

    /// Lets plumes here take work from the repo. Adding it again with the same address is fine.
    fn add_repo(
        &self,
        repo: &RepoSource,
    ) -> impl Future<Output = Result<(), RoostControlError>> + Send;

    /// What is missing before work in the repo can start, one line each, found against the remote
    /// and its host. `near` is a folder in a checkout of the same remote on this machine, if one
    /// is at hand. Nothing is added or pushed. An empty list means nothing is missing.
    fn check_repo(
        &self,
        repo: &RepoSource,
        near: Option<&Path>,
    ) -> impl Future<Output = Result<Vec<String>, RoostControlError>> + Send;

    /// Gives every item in the repo that names no checks of its own these, from its next claim on.
    /// Empty gives none.
    fn set_repo_checks(
        &self,
        name: &RepoName,
        checks: &[CheckCommand],
    ) -> impl Future<Output = Result<(), RoostControlError>> + Send;

    /// Takes no more work from the repo. Refused while a plume here holds an item in it.
    fn remove_repo(
        &self,
        name: &RepoName,
    ) -> impl Future<Output = Result<(), RoostControlError>> + Send;

    fn status(&self) -> impl Future<Output = Result<RoostStatus, RoostControlError>> + Send;

    /// Has every builder finish what it holds and take nothing new, so that an update can be
    /// installed, or take work again. Designers go on answering. A pause stays as it was. It is
    /// fine to ask twice.
    fn set_intake_closed(
        &self,
        closed: bool,
    ) -> impl Future<Output = Result<(), RoostControlError>> + Send;

    /// Has every designer finish the answer it writes and start no other, or answer again, those
    /// that came in meanwhile first. A pause stays as it was. It is fine to ask twice.
    fn set_design_closed(
        &self,
        closed: bool,
    ) -> impl Future<Output = Result<(), RoostControlError>> + Send;

    /// Ends every build, check and verification on this machine at once, and starts none until
    /// [`resume`](Self::resume). Designers go on answering in projects' chat. Workspaces stay as
    /// they are, and so do claims, up to the server's limit. Returns once none of them is running.
    /// It is fine if the roost was paused already.
    fn pause(&self) -> impl Future<Output = Result<(), RoostControlError>> + Send;

    /// Has every plume carry on. It is fine if the roost was not paused.
    fn resume(&self) -> impl Future<Output = Result<(), RoostControlError>> + Send;

    /// Ends what this one plume runs and starts nothing for it until
    /// [`resume_plume`](Self::resume_plume), also after the roost restarts. Its workspace and its
    /// claim stay as they are, up to the server's limit, and the other plumes carry on. Returns
    /// once nothing of it is running. It is fine if it was paused already.
    fn pause_plume(
        &self,
        plume: &PlumeName,
    ) -> impl Future<Output = Result<(), RoostControlError>> + Send;

    /// Has this one plume carry on from where it was. It is fine if it was not paused.
    fn resume_plume(
        &self,
        plume: &PlumeName,
    ) -> impl Future<Output = Result<(), RoostControlError>> + Send;

    /// Puts these folders in front of `PATH` for every session and check started from now on, in
    /// place of the ones set before. Empty puts none there.
    fn set_toolchain(
        &self,
        toolchain: &Toolchain,
    ) -> impl Future<Output = Result<(), RoostControlError>> + Send;

    /// Sets the identity commits carry in every plume that has none of its own, in place of the
    /// machine's git identity; `None` goes back to the machine's. Given a plume, sets or clears
    /// that plume's own instead. Work started from now on uses it.
    fn set_identity(
        &self,
        plume: Option<&PlumeName>,
        identity: Option<&GitIdentity>,
    ) -> impl Future<Output = Result<(), RoostControlError>> + Send;

    /// Sets how many builder plumes may hold work at once; `None` takes the limit away. Plumes
    /// that hold work keep it, so a lower limit ends nothing. Plumes without work take none until
    /// fewer than the limit hold some.
    fn set_work_limit(
        &self,
        limit: Option<NonZeroU32>,
    ) -> impl Future<Output = Result<(), RoostControlError>> + Send;

    /// Sets how much of the machine all plumes together may use, cores and memory, with everything
    /// they start, or with `None` no limit at all. It holds at once and after a restart. The answer says whether the system holds
    /// them to it.
    fn set_resource_limit(
        &self,
        limit: Option<ResourceLimit>,
    ) -> impl Future<Output = Result<Enforcement, RoostControlError>> + Send;

    /// What the plume's current session has done lately: what it said, its tool calls and what they
    /// printed. This only reads. Nothing a person does with it reaches the session, and asking
    /// again or never asking again changes nothing for the plume.
    fn watch(
        &self,
        plume: &PlumeName,
    ) -> impl Future<Output = Result<Transcript, RoostControlError>> + Send;

    /// What a session that has ended did, as this machine kept it: the session of the plume that
    /// began at that time. Nothing at all if this machine kept nothing of it, which it does for
    /// the last few sessions of a plume and until the roost stops. This only reads.
    fn read_session(
        &self,
        plume: &PlumeName,
        began: UnixMillis,
    ) -> impl Future<Output = Result<Transcript, RoostControlError>> + Send;

    /// Clears a plume's faults and notices, and has it try again now.
    fn retry(
        &self,
        plume: &PlumeName,
    ) -> impl Future<Output = Result<(), RoostControlError>> + Send;

    /// Ends what the plume runs, saves its work, gives its item back, and deletes its files and its
    /// record. Once this is written down it goes on by itself, so this waits only a short while. It
    /// is fine to ask again meanwhile, which tries again at once.
    fn remove(
        &self,
        plume: &PlumeName,
        unsaved: UnsavedWork,
    ) -> impl Future<Output = Result<Removed, RoostControlError>> + Send;
}

impl RoostControlError {
    /// What to tell a person on a screen who asked to pause or resume one plume and was refused.
    /// Screens never name the roost, so this says Plumage or this computer.
    pub fn pause_refusal_words(&self) -> String {
        match self {
            Self::NotRunning => "Plumage is not running on this computer.".to_owned(),
            Self::UnknownPlume => "There is no plume with this name on this computer.".to_owned(),
            Self::RoostPaused => {
                "Everything on this computer is paused. Resume it first, then this plume."
                    .to_owned()
            }
            Self::NotRecorded(_) => "Plumage could not write that down.".to_owned(),
            Self::Stopping => "Plumage is stopping.".to_owned(),
            Self::Unavailable(_) => "Plumage could not be asked just now.".to_owned(),
            Self::AlreadyHere
            | Self::BeingRemoved
            | Self::UnknownHarness { .. }
            | Self::HarnessMissing(_)
            | Self::OtherAddress
            | Self::UnknownRepo
            | Self::RepoInUse { .. }
            | Self::NotEnded(_)
            | Self::NotSaved(_)
            | Self::StillRunning(_)
            | Self::ResumedMeanwhile => "Plumage could not do that just now.".to_owned(),
        }
    }
}
