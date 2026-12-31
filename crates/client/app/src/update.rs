use std::future::Future;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use plumage_kernel::{Fault, UnixMillis};

use crate::{
    BoardApi, Clock, Doing, Machine, Program, RoostControl, ServiceManager, ServiceState,
    full_reason,
};

/// How long a program that was just installed has to answer before it counts as broken.
pub const COMING_UP: Duration = Duration::from_secs(90);
const BETWEEN_LOOKS: Duration = Duration::from_secs(2);
const BETWEEN_WAITS: Duration = Duration::from_secs(30);
/// How long a release may take to reach Homebrew before it counts as missed.
pub const REACH_GRACE: Duration = Duration::from_mins(30);
/// How often the tray checks whether a release has reached Homebrew, so that a missed one is said
/// within a few minutes of [`REACH_GRACE`].
pub const REACH_LOOK: Duration = Duration::from_mins(5);

/// A version of Plumage that was released, such as `0.9.0`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    pub version: String,
}

/// The newest release on GitHub, and when it was published.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewestRelease {
    pub version: String,
    pub at: UnixMillis,
}

/// A release on GitHub for longer than [`REACH_GRACE`] that Homebrew does not offer yet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MissedRelease {
    pub version: String,
    pub homebrew: String,
}

impl MissedRelease {
    pub fn words(&self) -> String {
        format!(
            "Plumage {} is out, but Homebrew only has {}",
            self.version, self.homebrew
        )
    }
}

/// Whether `published` is newer than `offered` and has been out for longer than [`REACH_GRACE`].
/// Versions that do not read as dotted numbers are never missed.
pub fn missed_release(
    published: &NewestRelease,
    offered: &str,
    now: UnixMillis,
) -> Option<MissedRelease> {
    let behind = dotted(&published.version)? > dotted(offered)?;
    (behind && is_overdue(published, now)).then(|| MissedRelease {
        version: published.version.clone(),
        homebrew: offered.to_owned(),
    })
}

fn is_overdue(published: &NewestRelease, now: UnixMillis) -> bool {
    now >= published.at.plus(REACH_GRACE)
}

fn dotted(version: &str) -> Option<Vec<u64>> {
    let mut numbers = Vec::new();
    for part in version.split('.') {
        match part.parse::<u64>() {
            Ok(number) => numbers.push(number),
            Err(_not_a_number) => return None,
        }
    }
    Some(numbers)
}

/// What became of the last update this machine tried.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateOutcome {
    Installed {
        version: String,
        at: UnixMillis,
    },
    /// The release did not come up, so what ran before and its board are back.
    RolledBack {
        version: String,
        kept: String,
        why: String,
        at: UnixMillis,
    },
}

#[derive(Debug, thiserror::Error)]
pub enum PackagesError {
    /// In the package manager's own words.
    #[error("{0}")]
    Refused(String),
    /// A program that was installed does not run, or says it is another version.
    #[error("{program} does not run: {why}")]
    DoesNotRun { program: String, why: String },
    #[error("the package manager could not be asked")]
    Unavailable(#[source] Fault),
}

/// The packages that Plumage is installed as on this machine, and only those.
pub trait Packages: Send + Sync {
    /// What it takes to put back what is installed now.
    type Before: Send + Sync;

    /// The newest release this machine does not have yet, after asking where releases come from.
    fn newer(&self) -> impl Future<Output = Result<Option<Release>, PackagesError>> + Send;

    /// The version that the package source offers now, without any revision, or `None` if this
    /// machine has no Plumage packages.
    fn offered(&self) -> impl Future<Output = Result<Option<String>, PackagesError>> + Send;

    fn before(&self) -> impl Future<Output = Result<Self::Before, PackagesError>> + Send;

    /// Installs the release and makes sure each of its programs runs, without starting any service.
    fn install(&self, release: &Release) -> impl Future<Output = Result<(), PackagesError>> + Send;

    /// Removes the older versions of the packages and their downloads, keeping what is installed
    /// now and what [`before`](Self::before) saw. Only called once the release runs.
    fn clean_up(
        &self,
        before: &Self::Before,
    ) -> impl Future<Output = Result<(), PackagesError>> + Send;

    /// Puts back exactly what [`before`](Self::before) saw, whatever the install got to.
    fn roll_back(
        &self,
        before: &Self::Before,
    ) -> impl Future<Output = Result<(), PackagesError>> + Send;
}

/// How many looks for a release in a row may fail before the menu says so.
pub const FAILED_LOOKS_BEFORE_SAYING: u32 = 3;

/// Counts the looks for a release that failed in a row, and what the last look for a missed
/// release found, for the menu to show. Clones share one state.
#[derive(Debug, Clone, Default)]
pub struct UpdateWatch {
    failed: Arc<AtomicU32>,
    reach: Arc<Mutex<Reach>>,
}

#[derive(Debug, Default)]
struct Reach {
    missed: Option<MissedRelease>,
    said: Option<String>,
}

impl UpdateWatch {
    /// Records how a look went; a look that succeeded forgets the failures before it.
    pub fn looked(&self, succeeded: bool) {
        if succeeded {
            self.failed.store(0, Ordering::Relaxed);
        } else {
            self.failed.fetch_add(1, Ordering::Relaxed);
        }
    }

    /// Records what the last look for a missed release found. Returns whether that is news to
    /// say: once for each version that is missed, and again only after it stopped being missed.
    pub fn reached(&self, missed: Option<MissedRelease>) -> bool {
        let mut reach = self.reach();
        let said = match &missed {
            None => {
                reach.said = None;
                false
            }
            Some(found) if reach.said.as_deref() == Some(found.version.as_str()) => false,
            Some(found) => {
                reach.said = Some(found.version.clone());
                true
            }
        };
        reach.missed = missed;
        said
    }

    /// A look that could not tell whether a release is missed. Clears what the menu shows, but
    /// keeps which version was already said, so a later look that finds it again does not say it.
    pub fn unknown(&self) {
        self.reach().missed = None;
    }

    /// One plain line once a release is missed, or once looks keep failing, with what to do.
    pub fn line(&self) -> Option<String> {
        if let Some(missed) = self.reach().missed.as_ref() {
            return Some(missed.words());
        }
        (self.failed.load(Ordering::Relaxed) >= FAILED_LOOKS_BEFORE_SAYING)
            .then(|| "Updates keep failing: run `brew update` in a terminal to see why".to_owned())
    }

    fn reach(&self) -> MutexGuard<'_, Reach> {
        self.reach.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[derive(Debug, thiserror::Error)]
pub enum NewestReleaseError {
    #[error("GitHub could not say which release is newest: {0}")]
    Unavailable(String),
}

/// Where the newest release is published.
pub trait Releases: Send + Sync {
    /// `None` if no release is published yet.
    fn newest(
        &self,
    ) -> impl Future<Output = Result<Option<NewestRelease>, NewestReleaseError>> + Send;
}

#[derive(Debug, thiserror::Error)]
pub enum LookForMissedError {
    #[error(transparent)]
    Newest(NewestReleaseError),
    #[error("could not ask Homebrew which version it offers")]
    Packages(#[source] PackagesError),
}

/// The release that GitHub has and Homebrew does not, if it has been out long enough. Not
/// reaching GitHub is an error, never a missed release.
pub async fn look_for_missed<P, L, C>(
    packages: &P,
    releases: &L,
    clock: &C,
) -> Result<Option<MissedRelease>, LookForMissedError>
where
    P: Packages,
    L: Releases,
    C: Clock,
{
    let Some(published) = releases
        .newest()
        .await
        .map_err(LookForMissedError::Newest)?
    else {
        return Ok(None);
    };
    let now = clock.now();
    if !is_overdue(&published, now) {
        return Ok(None);
    }
    let offered = packages
        .offered()
        .await
        .map_err(LookForMissedError::Packages)?;
    Ok(offered.and_then(|offered| missed_release(&published, &offered, now)))
}

#[derive(Debug, thiserror::Error)]
pub enum BoardBackupError {
    #[error("the board's files could not be copied")]
    NotCopied(#[source] Fault),
    #[error("the board's files could not be put back")]
    NotRestored(#[source] Fault),
}

/// Where a copy of the board's files is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Backup {
    pub place: PathBuf,
}

/// The files of the board's server on this machine, while it is stopped.
pub trait BoardBackup: Send + Sync {
    /// `None` if this machine keeps no board.
    fn back_up(
        &self,
        version: &str,
    ) -> impl Future<Output = Result<Option<Backup>, BoardBackupError>> + Send;

    /// Puts the board back as it was in the copy. What was there instead is kept aside.
    fn restore(&self, backup: &Backup)
    -> impl Future<Output = Result<(), BoardBackupError>> + Send;
}

#[derive(Debug, thiserror::Error)]
pub enum UpdateNotesError {
    #[error("the update notes could not be read")]
    Unreadable(#[source] Fault),
    #[error("the update notes could not be written")]
    NotWritten(#[source] Fault),
}

/// What a person chose about updates, and what came of the last one.
pub trait UpdateNotes: Send + Sync {
    /// On unless a person turned it off.
    fn is_on(&self) -> impl Future<Output = Result<bool, UpdateNotesError>> + Send;

    fn turn(&self, on: bool) -> impl Future<Output = Result<(), UpdateNotesError>> + Send;

    fn last(&self) -> impl Future<Output = Result<Option<UpdateOutcome>, UpdateNotesError>> + Send;

    fn write(
        &self,
        outcome: &UpdateOutcome,
    ) -> impl Future<Output = Result<(), UpdateNotesError>> + Send;
}

#[derive(Debug, thiserror::Error)]
pub enum LookForUpdateError {
    #[error(transparent)]
    Notes(UpdateNotesError),
    #[error("could not learn of new releases")]
    Packages(#[source] PackagesError),
}

#[derive(Debug, thiserror::Error)]
pub enum InstallUpdateError {
    /// Nothing was changed, and what ran before runs again.
    #[error("Plumage {version} was not installed: {why}")]
    NotBegun { version: String, why: String },
    #[error("Plumage {version} did not come up, so {kept} is back with the board as it was: {why}")]
    RolledBack {
        version: String,
        kept: String,
        why: String,
    },
    #[error(
        "Plumage {version} did not come up ({why}), and putting back {kept} failed too: {failure}"
    )]
    NotRolledBack {
        version: String,
        kept: String,
        why: String,
        failure: String,
    },
}

/// A release that was installed and runs.
#[derive(Debug)]
pub struct Installed {
    pub release: Release,
    /// Why older versions could not be removed afterwards. The release stays installed.
    pub clean_up: Option<PackagesError>,
}

/// What a person sees of updates, wherever they look.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdatesView {
    pub is_on: bool,
    /// A line on the last update, if there was one.
    pub last: Option<String>,
    /// The version to restart into, when one was installed after this program started.
    pub restart_into: Option<String>,
}

impl UpdatesView {
    /// `running` is the version of the program that shows it.
    pub fn new(is_on: bool, last: Option<&UpdateOutcome>, running: &str) -> Self {
        let line = last.map(|outcome| match outcome {
            UpdateOutcome::Installed { version, .. } => format!("Plumage {version} was installed"),
            UpdateOutcome::RolledBack {
                version, kept, why, ..
            } => format!(
                "Plumage {version} did not come up, so {kept} was put back with the board as it \
                 was: {why}"
            ),
        });
        let restart_into = match last {
            Some(UpdateOutcome::Installed { version, .. }) if version != running => {
                Some(version.clone())
            }
            Some(UpdateOutcome::Installed { .. } | UpdateOutcome::RolledBack { .. }) | None => None,
        };
        Self {
            is_on,
            last: line,
            restart_into,
        }
    }

    /// The offer to restart, in one line.
    pub fn restart_words(version: &str) -> String {
        format!("Plumage {version} is installed. Restart the app to use it.")
    }
}

/// Plumage on this machine, as it brings itself up to date.
#[derive(Debug)]
pub struct Updater<'a, R, B, S, P, D, N, C> {
    pub machine: Machine<'a, R, B, S>,
    pub packages: &'a P,
    pub backup: &'a D,
    pub notes: &'a N,
    pub clock: &'a C,
    /// The version that runs now.
    pub running: &'a str,
}

impl<R, B, S, P, D, N, C> Updater<'_, R, B, S, P, D, N, C>
where
    R: RoostControl,
    B: BoardApi,
    S: ServiceManager,
    P: Packages,
    D: BoardBackup,
    N: UpdateNotes,
    C: Clock,
{
    /// The release to install, if updates are on and there is one. A release that did not come up
    /// here is not tried again; the next one is.
    pub async fn look(&self) -> Result<Option<Release>, LookForUpdateError> {
        if !self
            .notes
            .is_on()
            .await
            .map_err(LookForUpdateError::Notes)?
        {
            return Ok(None);
        }
        let Some(release) = self
            .packages
            .newer()
            .await
            .map_err(LookForUpdateError::Packages)?
        else {
            return Ok(None);
        };
        let last = self.notes.last().await.map_err(LookForUpdateError::Notes)?;
        let failed_before = matches!(
            last,
            Some(UpdateOutcome::RolledBack { ref version, .. }) if *version == release.version
        );
        Ok((!failed_before).then_some(release))
    }

    /// Whether no session and no check runs on this machine, so that nothing is cut off.
    pub async fn is_quiet(&self) -> bool {
        self.is_quiet_but(|_| false).await
    }

    /// Whether nothing runs except what `leaves` says may go on.
    async fn is_quiet_but(&self, leaves: impl Fn(&Doing) -> bool + Send) -> bool {
        match self.machine.roost.status().await {
            Ok(status) => status.plumes.iter().chain(&status.designer).all(|plume| {
                leaves(&plume.doing)
                    || (!plume.doing.is_at_work() && plume.doing != Doing::ClearingUp)
            }),
            Err(_) => !self.machine.answers(Program::Roost).await,
        }
    }

    /// Has builders finish what they hold and take nothing new, and waits until none of them
    /// runs. Designers go on answering meanwhile. Then has designers finish the answer they are
    /// writing and start none, waits until nothing runs, looks once more and installs the newest
    /// release, or `release` if that look fails, and lets plumes take work and answer again
    /// whatever came of it. The release installed is what comes back. A message that came in
    /// while it was being installed is answered then. `None` if updates were turned off while it
    /// waited, or if the look finds nothing to install any more, such as a newest release that was
    /// rolled back before; in both cases nothing was installed. A person's pause is left as it was.
    pub async fn install_in_turn(
        &self,
        release: &Release,
    ) -> Option<Result<Installed, InstallUpdateError>> {
        let roost = &self.machine.roost;
        drop(roost.set_intake_closed(true).await);
        while !self
            .is_quiet_but(|doing| matches!(doing, Doing::Answering { .. }))
            .await
        {
            self.clock.sleep(BETWEEN_WAITS).await;
        }
        drop(roost.set_design_closed(true).await);
        while !self.is_quiet().await {
            self.clock.sleep(BETWEEN_WAITS).await;
        }
        let is_on = self.notes.is_on().await.unwrap_or(false);
        let installed = if is_on {
            match self.look().await {
                Ok(Some(newest)) => {
                    let release = newest.clone();
                    Some(
                        self.install(&newest)
                            .await
                            .map(|clean_up| Installed { release, clean_up }),
                    )
                }
                Ok(None) => None,
                Err(_) => {
                    let installed = self.install(release).await;
                    let release = release.clone();
                    Some(installed.map(|clean_up| Installed { release, clean_up }))
                }
            }
        } else {
            None
        };
        drop(roost.set_design_closed(false).await);
        drop(roost.set_intake_closed(false).await);
        installed
    }

    /// Stops Plumage, backs up its board, installs the release and starts Plumage again. If the
    /// release does not come up, what ran before comes back with the backup. The icon is left
    /// running as it was; [`restart_icon`](Self::restart_icon) brings in its new version. Once the
    /// release came up, older versions are removed; if that fails the release stays installed and
    /// the failure comes back in `Ok`.
    pub async fn install(
        &self,
        release: &Release,
    ) -> Result<Option<PackagesError>, InstallUpdateError> {
        let version = release.version.clone();
        let not_begun = |why: String| InstallUpdateError::NotBegun {
            version: version.clone(),
            why,
        };
        let before = self
            .packages
            .before()
            .await
            .map_err(|error| not_begun(error.to_string()))?;
        if let Err(error) = self.machine.quit().await {
            let started = self.machine.start().await;
            let why = started.err().map_or_else(
                || error.to_string(),
                |also| format!("{error}, and then {also}"),
            );
            return Err(not_begun(why));
        }
        let backup = match self.backup.back_up(self.running).await {
            Ok(backup) => backup,
            Err(error) => {
                let started = self.machine.start().await;
                let why = started.err().map_or_else(
                    || full_reason(&error),
                    |also| format!("{}, and then {also}", full_reason(&error)),
                );
                return Err(not_begun(why));
            }
        };
        let tried = match self.packages.install(release).await {
            Ok(()) => self.why_not_up().await,
            Err(error) => Some(full_reason(&error)),
        };
        match tried {
            None => {
                let at = self.clock.now();
                let outcome = UpdateOutcome::Installed { version, at };
                self.note(&outcome).await;
                Ok(self.packages.clean_up(&before).await.err())
            }
            Some(why) => Err(self.roll_back(release, &before, backup.as_ref(), why).await),
        }
    }

    /// Starts the icon's new version in place of this one, if the icon is a service.
    pub async fn restart_icon(&self) -> bool {
        let manager = &self.machine.services.manager;
        match manager.state(Program::Icon).await {
            Ok(ServiceState::Running) => manager.restart(Program::Icon).await.is_ok(),
            Ok(ServiceState::NotInstalled | ServiceState::Stopped | ServiceState::Stopping)
            | Err(_) => false,
        }
    }

    async fn note(&self, outcome: &UpdateOutcome) {
        drop(self.notes.write(outcome).await);
    }

    /// Starts Plumage and waits for it. `None` once all of it answers, or else why it does not.
    async fn why_not_up(&self) -> Option<String> {
        if let Err(error) = self.machine.start().await {
            return Some(full_reason(&error));
        }
        let until = self.clock.now().plus(COMING_UP);
        loop {
            let program = self.missing().await?;
            if self.clock.now() >= until {
                return Some(format!(
                    "{program} did not answer within {} seconds",
                    COMING_UP.as_secs()
                ));
            }
            self.clock.sleep(BETWEEN_LOOKS).await;
        }
    }

    async fn missing(&self) -> Option<Program> {
        let manager = &self.machine.services.manager;
        for program in [Program::Server, Program::Roost] {
            let state = match program {
                Program::Server => self.machine.server().await,
                Program::Roost | Program::Icon => manager.state(program).await,
            };
            let is_ours = !matches!(state, Ok(ServiceState::NotInstalled));
            if is_ours && !self.machine.answers(program).await {
                return Some(program);
            }
        }
        None
    }

    async fn roll_back(
        &self,
        release: &Release,
        before: &P::Before,
        backup: Option<&Backup>,
        why: String,
    ) -> InstallUpdateError {
        let mut failures = Vec::new();
        if let Err(error) = self.machine.quit().await {
            failures.push(full_reason(&error));
        }
        if let Err(error) = self.packages.roll_back(before).await {
            failures.push(full_reason(&error));
        }
        if let Some(backup) = backup
            && let Err(error) = self.backup.restore(backup).await
        {
            failures.push(full_reason(&error));
        }
        if failures.is_empty()
            && let Some(failure) = self.why_not_up().await
        {
            failures.push(failure);
        }
        let (version, kept) = (release.version.clone(), self.running.to_owned());
        let outcome = UpdateOutcome::RolledBack {
            version: version.clone(),
            kept: kept.clone(),
            why: why.clone(),
            at: self.clock.now(),
        };
        self.note(&outcome).await;
        if failures.is_empty() {
            InstallUpdateError::RolledBack { version, kept, why }
        } else {
            InstallUpdateError::NotRolledBack {
                version,
                kept,
                why,
                failure: failures.join("; "),
            }
        }
    }
}
