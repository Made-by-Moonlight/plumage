use std::collections::{BTreeMap, BTreeSet};
use std::num::NonZeroU32;
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use plumage_kernel::{CheckCommand, Fault, ItemName, PlumeName, RepoName, UnixMillis};

use super::ledger::Ledger;
use super::pull_watch::PullWatch;
use super::signal::{Asks, Farewell, First, Rest, race};
use super::trouble::Trouble;
use crate::repo_check::missing_in;
use crate::{
    ChosenIdentity, DiskUse, Enforcement, Forge as _, GitIdentity, RepoProblem, ResourceChoice,
    ResourceGovernor as _, ResourceLimit,
};
use crate::{
    Clock as _, Doing, Harnesses as _, Keeper, LoadRecordError, Place, PlumeRecord,
    PlumeRecords as _, PlumeSetup, PlumeStatus, REMOTE_CUT_OFF, RemoteAddress, Removal, Removed,
    RepoSource, Role, RoostControlError, RoostPorts, RoostStatus, Tally, Toolchain, Transcript,
    Trimmed, UnsavedWork, Watcher, Workspaces as _, full_reason,
};

const DESIGNER: &str = "designer";

type Plumes<P> = BTreeMap<PlumeName, Arc<Ledger<P>>>;

/// How long a harness that did not work is left alone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SetAside {
    pub until: UnixMillis,
    /// Failures in a row.
    pub failures: u32,
}

/// What a roost knows, shared with its keepers, so that a plume that is gone can be forgotten.
pub struct Known<P> {
    pub plumes: Plumes<P>,
    paused: Option<UnixMillis>,
    intake_closed: bool,
    design_closed: bool,
    pub toolchain: Toolchain,
    /// What plumes without an identity of their own commit with, in place of the machine's.
    pub identity: Option<GitIdentity>,
    /// What this machine's own git settings gave when a keeper last looked.
    pub machine: Option<GitIdentity>,
    /// Where plumes here may take work from, in the order they were added.
    pub repos: Vec<RepoSource>,
    /// How many builder plumes may hold work at once; `None` if there is no limit.
    pub work_limit: Option<NonZeroU32>,
    pub resource_limit: ResourceChoice,
    pub enforcement: Option<Enforcement>,
    /// Plumes that are asking the board for work right now, so that two cannot take the last slot.
    pub asking: BTreeSet<PlumeName>,
    /// The remotes that could not be reached or refused the login when last tried, whichever
    /// plume tried. Only the roost's watcher takes one off, once it answers again.
    pub cut_off: Vec<RemoteAddress>,
    /// What the watcher found missing in a repo when it last looked, for each repo that cannot be
    /// used as it is.
    pub unusable: BTreeMap<RepoName, Vec<RepoProblem>>,
    /// The work at the head of each repo's line, while the forge is asked to merge it.
    pub landing: BTreeMap<RepoName, ItemName>,
    /// Handed in items that are merged before they are verified, and whose checks are green.
    pub ready: BTreeSet<ItemName>,
    /// What waits and met trouble when it was last looked at.
    pub stumbled: BTreeSet<ItemName>,
    /// Harnesses at their account's usage limit, with when each is tried again and what it said.
    pub limited: BTreeMap<String, (UnixMillis, String)>,
    /// Harnesses that did not work when last tried.
    pub set_aside: BTreeMap<String, SetAside>,
    /// One line for each workspace that could not be cleaned or holds what is not Plumage's, until
    /// a cleaning finds nothing wrong with it.
    pub cleaning: BTreeMap<String, String>,
    /// What the workspaces take and when they were last cleaned, once a cleaning has run.
    pub disk: Option<DiskUse>,
    /// Why no new work starts, while the disk is too full.
    pub short_of_room: Option<String>,
    /// The one watch on pull requests that every plume asks.
    pub pulls: PullWatch,
}

/// A plume's place among those taking work. It is given up when this is dropped, whether the plume
/// found work or not, or was halted on the way.
pub struct Slot<P> {
    known: Arc<Mutex<Known<P>>>,
    plume: PlumeName,
}

impl<P> Slot<P> {
    pub fn new(known: Arc<Mutex<Known<P>>>, plume: PlumeName) -> Self {
        Self { known, plume }
    }
}

impl<P> Drop for Slot<P> {
    fn drop(&mut self) {
        let mut known = self.known.lock().unwrap_or_else(PoisonError::into_inner);
        known.asking.remove(&self.plume);
    }
}

/// The plumes of this machine.
pub struct Roost<P: RoostPorts> {
    ports: Arc<P>,
    known: Arc<Mutex<Known<P>>>,
    watching: Arc<Asks>,
}

impl<P: RoostPorts> Known<P> {
    /// Notes that the plume is taking work, so a limit set meanwhile counts it. Unless as many
    /// plumes hold work or are taking it as the limit allows, which is returned.
    pub fn take_slot(&mut self, plume: &PlumeName) -> Result<(), NonZeroU32> {
        let Some(limit) = self.work_limit else {
            self.asking.insert(plume.clone());
            return Ok(());
        };
        let busy = self
            .plumes
            .iter()
            .filter(|(name, _)| *name != plume)
            .filter(|(name, ledger)| {
                self.asking.contains(*name) || ledger.record().duty.holding().is_some()
            })
            .count();
        if busy >= usize::try_from(limit.get()).unwrap_or(usize::MAX) {
            return Err(limit);
        }
        self.asking.insert(plume.clone());
        Ok(())
    }

    /// Lets plumes that wait for a free place look again, because the plume that held work let go
    /// of it.
    pub fn wake_others_waiting_for_place(&self, plume: &PlumeName) {
        if self.work_limit.is_none() {
            return;
        }
        for (name, ledger) in &self.plumes {
            if name != plume {
                ledger.asks.try_again();
            }
        }
    }

    pub fn cut_off_from(&mut self, remote: RemoteAddress) {
        if !self.cut_off.contains(&remote) {
            self.cut_off.push(remote);
        }
    }

    /// What a person should know about the machine itself, one line each.
    fn advice(&self, now: UnixMillis) -> Vec<String> {
        let cut_off = (!self.cut_off.is_empty()).then(|| REMOTE_CUT_OFF.to_owned());
        let unusable = self.unusable.iter().map(|(repo, problems)| {
            let lines: Vec<String> = problems.iter().map(RepoProblem::line).collect();
            let verb = if problems.iter().all(RepoProblem::is_no_connection) {
                "waits"
            } else {
                "will get stuck"
            };
            format!("work in {repo} {verb}: {}", lines.join("; "))
        });
        cut_off
            .into_iter()
            .chain(unusable)
            .chain(self.cleaning.values().cloned())
            .chain(self.short_of_room.clone())
            .chain(self.pulls.advice(now))
            .collect()
    }

    /// The workspaces of items that plumes are still working on, or that await their checks.
    pub fn busy_places(&self) -> Vec<Place> {
        self.plumes
            .values()
            .map(|ledger| ledger.record())
            .filter_map(|other| {
                let (_, repo) = other.duty.holding()?;
                Some(Place {
                    plume: other.setup.plume.clone(),
                    repo: repo.clone(),
                })
            })
            .collect()
    }

    /// Remembers what a cleaning left, and says one line for each workspace that is not as it
    /// should be. Workspaces that are fine are no longer said.
    pub fn cleaned(&mut self, trimmed: &Trimmed, limit: u64, now: UnixMillis) {
        let mut lines: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for stranger in &trimmed.strangers {
            let workspace = stranger.path.parent().unwrap_or(&stranger.path);
            lines
                .entry(workspace.display().to_string())
                .or_default()
                .push(format!(
                    "{} is not Plumage's and was left alone, it takes {} bytes",
                    stranger.path.display(),
                    stranger.size
                ));
        }
        for workspace in &trimmed.failed {
            lines
                .entry(workspace.display().to_string())
                .or_default()
                .push("it could not be cleaned".to_owned());
        }
        self.cleaning = lines
            .into_iter()
            .map(|(workspace, said)| {
                (
                    workspace.clone(),
                    format!("{workspace}: {}", said.join("; ")),
                )
            })
            .collect();
        let last = self.disk.as_ref().and_then(|disk| disk.cleaned_at);
        self.disk = Some(DiskUse {
            used: trimmed.size,
            in_progress: trimmed.in_progress,
            limit,
            cleaned_at: if trimmed.cleared > 0 { Some(now) } else { last },
        });
    }

    /// Says that no cleaning could be done at all.
    pub fn could_not_clean(&mut self, why: &str) {
        self.cleaning = BTreeMap::from([(
            "all".to_owned(),
            format!("workspaces could not be cleaned: {why}"),
        )]);
    }

    pub fn reached(&mut self, remote: &RemoteAddress) {
        self.cut_off.retain(|one| one != remote);
    }

    fn status_of(&self, ledger: &Ledger<P>) -> PlumeStatus {
        PlumeStatus {
            identity: self.identity_for(ledger.record().identity.as_ref()),
            ..ledger.status()
        }
    }

    /// What a plume with this identity of its own commits with, if anything gives it one.
    pub fn identity_for(&self, own: Option<&GitIdentity>) -> Option<ChosenIdentity> {
        ChosenIdentity::choose(own, self.identity.as_ref(), self.machine.as_ref())
    }
}

impl<P: RoostPorts> Roost<P> {
    /// Reads the plumes and ends whatever a previous run left behind, before anything touches a
    /// workspace. Run each keeper returned. A plume whose last session cannot be ended has one
    /// too, which keeps trying. Only one roost at a time may use the same records.
    pub async fn open(ports: P) -> Result<(Self, Vec<Keeper<P>>), LoadRecordError> {
        let ports = Arc::new(ports);
        let paused = ports.records().paused_since()?;
        let toolchain = ports.records().toolchain()?;
        ports.workspaces().use_toolchain(&toolchain);
        ports.forge().use_toolchain(&toolchain);
        let identity = ports.records().identity()?;
        let machine = ports.workspaces().machine_identity().await;
        let records = ports.records().load()?;
        let repos = ports.records().repos()?;
        let work_limit = ports.records().work_limit()?;
        let settled_pulls = ports.records().settled_pulls()?;
        let resource_limit = ports.records().resource_limit()?;
        let mut plumes = BTreeMap::new();
        let mut has_designer = false;
        for mut record in records {
            if record.setup.role == Role::Designer {
                if has_designer {
                    continue;
                }
                has_designer = true;
                record.paused = false;
            }
            let name = record.setup.plume.clone();
            let ledger = Ledger::new(Arc::clone(&ports), record);
            if ledger.record().removal.is_some() {
                ledger.asks.leave();
            } else if ledger.record().paused
                || (paused.is_some() && ledger.record().setup.role == Role::Builder)
            {
                ledger.asks.pause();
            }
            plumes.insert(name, Arc::new(ledger));
        }
        for ledger in plumes.values() {
            match ledger.clear_away().await {
                Ok(()) | Err(_) => {}
            }
        }
        let ledgers: Vec<Arc<Ledger<P>>> = plumes.values().map(Arc::clone).collect();
        let known = Arc::new(Mutex::new(Known {
            plumes,
            paused,
            intake_closed: false,
            design_closed: false,
            toolchain,
            identity,
            machine,
            repos,
            work_limit,
            resource_limit,
            enforcement: None,
            asking: BTreeSet::new(),
            cut_off: Vec::new(),
            unusable: BTreeMap::new(),
            landing: BTreeMap::new(),
            ready: BTreeSet::new(),
            stumbled: BTreeSet::new(),
            limited: BTreeMap::new(),
            set_aside: BTreeMap::new(),
            cleaning: BTreeMap::new(),
            disk: None,
            short_of_room: None,
            pulls: PullWatch::remembering(settled_pulls),
        }));
        Self::apply_identities(
            &ports,
            &known.lock().unwrap_or_else(PoisonError::into_inner),
        );
        let keepers = ledgers
            .into_iter()
            .map(|ledger| Keeper::new(Arc::clone(&ports), ledger, Arc::clone(&known), true))
            .collect();
        Ok((
            Self {
                ports,
                known,
                watching: Arc::new(Asks::default()),
            },
            keepers,
        ))
    }

    fn apply_identities(ports: &P, known: &Known<P>) {
        for (plume, ledger) in &known.plumes {
            let own = ledger.record().identity;
            if let Some(chosen) = known.identity_for(own.as_ref()) {
                ports.workspaces().use_identity(plume, &chosen.identity);
            }
            if let Some(craft) = ledger.record().setup.craft() {
                ports.workspaces().use_craft(plume, &craft);
            }
        }
    }

    fn known(&self) -> MutexGuard<'_, Known<P>> {
        self.known.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn find(&self, plume: &PlumeName) -> Result<Arc<Ledger<P>>, RoostControlError> {
        let found = self.known().plumes.get(plume).cloned();
        found.ok_or(RoostControlError::UnknownPlume)
    }

    fn find_builder(&self, plume: &PlumeName) -> Result<Arc<Ledger<P>>, RoostControlError> {
        let found = self.find(plume)?;
        match found.record().setup.role {
            Role::Builder => Ok(found),
            Role::Designer => Err(RoostControlError::UnknownPlume),
        }
    }

    /// Adds a plume, paused if the roost is, or for a designer if design is. It does nothing until the keeper returned is run. The
    /// repo it brings is added first, unless the roost has it.
    pub fn add(
        &self,
        setup: &PlumeSetup,
        bringing: Option<&RepoSource>,
    ) -> Result<Keeper<P>, RoostControlError> {
        let definitions = self.ports.definitions();
        let Some(harness) = definitions.iter().find(|one| one.name == setup.harness) else {
            let known = definitions.iter().map(|known| known.name.clone()).collect();
            return Err(RoostControlError::UnknownHarness { known });
        };
        let mut known = self.known();
        self.ports
            .harnesses()
            .look_for(harness, &known.toolchain)
            .map_err(RoostControlError::HarnessMissing)?;
        let paused = setup.role == Role::Builder && known.paused.is_some();
        if let Some(here) = known.plumes.get(&setup.plume) {
            return Err(match here.record().removal {
                Some(_) => RoostControlError::BeingRemoved,
                None => RoostControlError::AlreadyHere,
            });
        }
        if let Some(repo) = bringing {
            self.note_repo(&mut known.repos, repo)?;
        }
        let intake_closed = known.intake_closed;
        let design_closed = known.design_closed;
        let plumes = &mut known.plumes;
        let record = PlumeRecord::new(setup.clone());
        self.ports
            .records()
            .store(&record)
            .map_err(|error| RoostControlError::NotRecorded(full_reason(&error)))?;
        let ledger = Arc::new(Ledger::new(Arc::clone(&self.ports), record));
        if paused {
            ledger.asks.pause();
        }
        ledger.asks.set_intake_closed(intake_closed);
        ledger.asks.set_design_closed(design_closed);
        plumes.insert(setup.plume.clone(), Arc::clone(&ledger));
        Ok(Keeper::new(
            Arc::clone(&self.ports),
            ledger,
            Arc::clone(&self.known),
            false,
        ))
    }

    /// Adds a designer plume unless the roost has one, on the harness of the first plume here or
    /// else the first harness that can run. `None` if it has one, or no harness can run.
    pub fn ensure_designer(&self) -> Result<Option<Keeper<P>>, RoostControlError> {
        let setup = {
            let known = self.known();
            let designed = known.plumes.values().any(|ledger| {
                let record = ledger.record();
                record.setup.role == Role::Designer && record.removal.is_none()
            });
            if designed {
                return Ok(None);
            }
            let harnesses = self.ports.harnesses();
            let own = known
                .plumes
                .values()
                .map(|ledger| ledger.record().setup.harness)
                .find(|name| self.ports.definitions().iter().any(|one| one.name == *name));
            let usable = |name: &str| {
                let found = self.ports.definitions().iter().find(|one| one.name == name);
                found.is_some_and(|one| harnesses.look_for(one, &known.toolchain).is_ok())
            };
            let defined = self.ports.definitions().iter().map(|one| one.name.clone());
            let Some(harness) = own.into_iter().chain(defined).find(|name| usable(name)) else {
                return Ok(None);
            };
            let plume = (1..=known.plumes.len() + 1)
                .map(|number| match number {
                    1 => DESIGNER.to_owned(),
                    more => format!("{DESIGNER}-{more}"),
                })
                .flat_map(|name| PlumeName::parse(&name))
                .find(|name| !known.plumes.contains_key(name));
            let Some(plume) = plume else {
                return Ok(None);
            };
            PlumeSetup {
                plume,
                harness,
                model: None,
                effort: None,
                tags: Vec::new(),
                role: Role::Designer,
            }
        };
        self.add(&setup, None).map(Some)
    }

    /// Notes that a plume was refused by the remote, to be tried again by the watcher.
    pub fn refused_by(&self, remote: &RemoteAddress) {
        self.known().cut_off_from(remote.clone());
    }

    /// The one watcher of this roost. Run it beside the keepers; it ends when the roost is stopped.
    pub fn watcher(&self) -> Watcher<P> {
        Watcher::new(
            Arc::clone(&self.ports),
            Arc::clone(&self.known),
            Arc::clone(&self.watching),
        )
    }

    /// Deletes the workspaces of every plume in a repo the roost no longer takes work from, and
    /// then the roost's copy of it. A workspace that holds work not on the remote, one still in
    /// use and a copy that others need stay where they are. Call it once
    /// [`remove_repo`](Self::remove_repo) has succeeded.
    pub async fn forget_files_of(&self, name: &RepoName) {
        let plumes: Vec<PlumeName> = self.known().plumes.keys().cloned().collect();
        for plume in plumes {
            let place = Place {
                plume,
                repo: name.clone(),
            };
            drop(
                self.ports
                    .workspaces()
                    .discard(&place, UnsavedWork::Keep)
                    .await,
            );
        }
        drop(self.ports.workspaces().discard_copy(name).await);
    }

    pub fn status(&self) -> RoostStatus {
        let known = self.known();
        RoostStatus {
            paused: known.paused,
            plumes: known
                .plumes
                .values()
                .filter(|one| one.record().setup.role == Role::Builder)
                .map(|one| known.status_of(one))
                .collect(),
            designer: known
                .plumes
                .values()
                .find(|one| one.record().setup.role == Role::Designer)
                .map(|one| known.status_of(one)),
            advice: known.advice(self.ports.clock().now()),
            toolchain: known.toolchain.clone(),
            identity: known.identity.clone(),
            repos: known.repos.clone(),
            work_limit: known.work_limit,
            resource_limit: known.resource_limit.limit(),
            enforcement: known.enforcement.clone(),
            disk: known.disk.clone(),
        }
    }

    /// Writes the repo down at the end of the list, unless it is there already.
    fn note_repo(
        &self,
        repos: &mut Vec<RepoSource>,
        repo: &RepoSource,
    ) -> Result<(), RoostControlError> {
        match repos.iter().find(|known| known.name == repo.name) {
            Some(known) if known.remote == repo.remote => return Ok(()),
            Some(_) => return Err(RoostControlError::OtherAddress),
            None => {}
        }
        let mut more = repos.clone();
        more.push(repo.clone());
        self.ports
            .records()
            .set_repos(&more)
            .map_err(|error| RoostControlError::NotRecorded(full_reason(&error)))?;
        *repos = more;
        Ok(())
    }

    /// What is missing before work in the repo can start, one line each. See
    /// [`RoostControl::check_repo`](crate::RoostControl::check_repo).
    pub async fn check_repo(
        &self,
        repo: &RepoSource,
        near: Option<&Path>,
    ) -> Result<Vec<String>, RoostControlError> {
        let problems = missing_in(&*self.ports, repo, near)
            .await
            .map_err(|error| RoostControlError::Unavailable(Fault::new(error)))?;
        Ok(problems.iter().map(RepoProblem::line).collect())
    }

    /// Lets plumes here take work from the repo from now on. Adding it again is fine. A registered
    /// name given a new remote moves to it, keeping its checks, even while plumes hold items in it.
    pub fn add_repo(&self, repo: &RepoSource) -> Result<(), RoostControlError> {
        let mut known = self.known();
        let moved = known
            .repos
            .iter()
            .find(|registered| registered.name == repo.name && registered.remote != repo.remote)
            .cloned();
        match moved {
            Some(registered) => {
                let changed: Vec<RepoSource> = known
                    .repos
                    .iter()
                    .map(|one| {
                        if one.name == repo.name {
                            RepoSource {
                                remote: repo.remote.clone(),
                                ..registered.clone()
                            }
                        } else {
                            one.clone()
                        }
                    })
                    .collect();
                self.ports
                    .records()
                    .set_repos(&changed)
                    .map_err(|error| RoostControlError::NotRecorded(full_reason(&error)))?;
                known.repos = changed;
                known.unusable.remove(&repo.name);
            }
            None => self.note_repo(&mut known.repos, repo)?,
        }
        for ledger in known.plumes.values() {
            ledger.asks.try_again();
        }
        Ok(())
    }

    /// Writes the checks down first, so that they hold after a restart. Items claimed from now on
    /// get them; ones held already keep what they have.
    pub fn set_repo_checks(
        &self,
        name: &RepoName,
        checks: &[CheckCommand],
    ) -> Result<(), RoostControlError> {
        let mut known = self.known();
        if !known.repos.iter().any(|known| known.name == *name) {
            return Err(RoostControlError::UnknownRepo);
        }
        let changed: Vec<RepoSource> = known
            .repos
            .iter()
            .map(|repo| RepoSource {
                checks: if repo.name == *name {
                    checks.to_vec()
                } else {
                    repo.checks.clone()
                },
                ..repo.clone()
            })
            .collect();
        self.ports
            .records()
            .set_repos(&changed)
            .map_err(|error| RoostControlError::NotRecorded(full_reason(&error)))?;
        known.repos = changed;
        Ok(())
    }

    /// Takes no more work from the repo. Refused while a plume here holds an item in it, whose
    /// workspace needs it. Workspaces and the copy of the repo stay on the disk.
    pub fn remove_repo(&self, name: &RepoName) -> Result<(), RoostControlError> {
        let mut known = self.known();
        if !known.repos.iter().any(|known| known.name == *name) {
            return Err(RoostControlError::UnknownRepo);
        }
        let holding: Vec<(PlumeName, ItemName)> = known
            .plumes
            .values()
            .flat_map(|ledger| {
                let record = ledger.record();
                let waiting = record.waiting.iter().map(|one| (&one.item, &one.repo));
                record
                    .duty
                    .holding()
                    .into_iter()
                    .chain(waiting)
                    .filter(|(_, repo)| *repo == name)
                    .map(|(item, _)| (record.setup.plume.clone(), item.clone()))
                    .collect::<Vec<_>>()
            })
            .collect();
        if !holding.is_empty() {
            return Err(RoostControlError::RepoInUse { holding });
        }
        let fewer: Vec<RepoSource> = known
            .repos
            .iter()
            .filter(|known| known.name != *name)
            .cloned()
            .collect();
        self.ports
            .records()
            .set_repos(&fewer)
            .map_err(|error| RoostControlError::NotRecorded(full_reason(&error)))?;
        known.repos = fewer;
        known.unusable.remove(name);
        Ok(())
    }

    /// Writes the folders down first, so that they hold after a restart. Each session and check
    /// started from now on gets them; running ones keep what they started with.
    pub fn set_toolchain(&self, toolchain: &Toolchain) -> Result<(), RoostControlError> {
        let mut known = self.known();
        self.ports
            .records()
            .set_toolchain(toolchain)
            .map_err(|error| RoostControlError::NotRecorded(full_reason(&error)))?;
        known.toolchain = toolchain.clone();
        self.ports.workspaces().use_toolchain(toolchain);
        self.ports.forge().use_toolchain(toolchain);
        Ok(())
    }

    /// Writes the limit down first, so that it holds after a restart. Plumes that hold work keep
    /// it. The others look again at once.
    pub fn set_work_limit(&self, limit: Option<NonZeroU32>) -> Result<(), RoostControlError> {
        let mut known = self.known();
        self.ports
            .records()
            .set_work_limit(limit)
            .map_err(|error| RoostControlError::NotRecorded(full_reason(&error)))?;
        known.work_limit = limit;
        for ledger in known.plumes.values() {
            ledger.asks.try_again();
        }
        Ok(())
    }

    /// Writes the limit down first, so that it holds after a restart, and then holds the roost to
    /// it; `None` writes that there is no limit and lets the roost use everything.
    pub async fn set_resource_limit(
        &self,
        limit: Option<ResourceLimit>,
    ) -> Result<Enforcement, RoostControlError> {
        {
            let mut known = self.known();
            self.ports
                .records()
                .set_resource_limit(limit)
                .map_err(|error| RoostControlError::NotRecorded(full_reason(&error)))?;
            known.resource_limit = ResourceChoice::from(limit);
            known.enforcement = None;
        }
        let held = self.ports.governor().hold_to(limit).await;
        self.note_enforcement(held.clone());
        Ok(held)
    }

    /// Holds the roost to the limit written down. If nobody ever said, that is half of the
    /// machine, written down too. `None` if the size of the machine cannot be told, in which case
    /// nothing is held.
    pub async fn hold_to_its_limit(&self) -> Result<Option<Enforcement>, RoostControlError> {
        let chosen = self.known().resource_limit;
        let limit = match chosen {
            ResourceChoice::Limited(limit) => Some(limit),
            ResourceChoice::Unlimited => None,
            ResourceChoice::Unchosen => {
                let Some(size) = self.ports.governor().machine().await else {
                    return Ok(None);
                };
                Some(ResourceLimit::half_of(size))
            }
        };
        self.set_resource_limit(limit).await.map(Some)
    }

    /// What the system said when the roost was held to its limit.
    pub fn note_enforcement(&self, enforcement: Enforcement) {
        self.known().enforcement = Some(enforcement);
    }

    /// Writes the identity down first, so that it holds after a restart. Without a plume it is the
    /// roost's, for every plume without one of its own. Work started from now on carries it.
    pub fn set_identity(
        &self,
        plume: Option<&PlumeName>,
        identity: Option<&GitIdentity>,
    ) -> Result<(), RoostControlError> {
        let own = plume.map(|plume| self.find_builder(plume)).transpose()?;
        let mut known = self.known();
        let not_written = |error| RoostControlError::NotRecorded(full_reason(&error));
        if let Some(ledger) = own {
            ledger
                .change(|record| record.identity = identity.cloned())
                .map_err(not_written)?;
            ledger.asks.try_again();
        } else {
            self.ports
                .records()
                .set_identity(identity)
                .map_err(not_written)?;
            known.identity = identity.cloned();
            for ledger in known.plumes.values() {
                ledger.asks.try_again();
            }
        }
        Self::apply_identities(&self.ports, &known);
        Ok(())
    }

    /// Writes down that the roost is paused before anything is stopped, so that a roost killed
    /// meanwhile comes back paused. The keepers of builders then end their sessions side by side.
    /// Designers go on answering in projects' chat.
    pub async fn pause(&self) -> Result<(), RoostControlError> {
        let ledgers: Vec<(PlumeName, Arc<Ledger<P>>)> = {
            let mut known = self.known();
            if known.paused.is_none() {
                let now = self.ports.clock().now();
                self.set_paused(Some(now))?;
                known.paused = Some(now);
            }
            known
                .plumes
                .iter()
                .filter(|(_, ledger)| ledger.record().setup.role == Role::Builder)
                .map(|(plume, ledger)| {
                    ledger.asks.pause();
                    (plume.clone(), Arc::clone(ledger))
                })
                .collect()
        };
        Self::settle(&ledgers).await
    }

    async fn settle(ledgers: &[(PlumeName, Arc<Ledger<P>>)]) -> Result<(), RoostControlError> {
        let mut left = Vec::new();
        for (plume, ledger) in ledgers {
            match ledger.asks.rested().await {
                Rest::Quiet => {}
                Rest::Stuck(why) => left.push(format!("{plume}: {why}")),
                Rest::Resumed => return Err(RoostControlError::ResumedMeanwhile),
            }
        }
        if left.is_empty() {
            Ok(())
        } else {
            Err(RoostControlError::StillRunning(left.join("; ")))
        }
    }

    pub fn resume(&self) -> Result<(), RoostControlError> {
        let mut known = self.known();
        if known.paused.is_some() {
            self.set_paused(None)?;
            known.paused = None;
        }
        for ledger in known.plumes.values().filter(|one| one.asks.paused()) {
            ledger
                .change(|record| record.paused = false)
                .map_err(|error| RoostControlError::NotRecorded(full_reason(&error)))?;
            ledger.asks.resume();
        }
        Ok(())
    }

    /// Writes down that a person paused the plume before anything is ended, so that a roost
    /// killed meanwhile comes back with it paused. Returns once nothing of it is running.
    pub async fn pause_plume(&self, plume: &PlumeName) -> Result<(), RoostControlError> {
        let ledger = self.find_builder(plume)?;
        ledger
            .change(|record| record.paused = true)
            .map_err(|error| RoostControlError::NotRecorded(full_reason(&error)))?;
        ledger.asks.pause();
        Self::settle(&[(plume.clone(), ledger)]).await
    }

    /// The plume carries on from where it was, unless the whole roost is paused, which only
    /// resuming the roost ends.
    pub fn resume_plume(&self, plume: &PlumeName) -> Result<(), RoostControlError> {
        let known = self.known();
        let ledger = known
            .plumes
            .get(plume)
            .ok_or(RoostControlError::UnknownPlume)?;
        if ledger.record().setup.role == Role::Designer {
            return Err(RoostControlError::UnknownPlume);
        }
        if known.paused.is_some() {
            return Err(RoostControlError::RoostPaused);
        }
        ledger
            .change(|record| record.paused = false)
            .map_err(|error| RoostControlError::NotRecorded(full_reason(&error)))?;
        ledger.asks.resume();
        Ok(())
    }

    /// Has every plume finish what it holds and take nothing new, or take work again. A person's
    /// pause is not touched.
    pub fn set_intake_closed(&self, closed: bool) {
        let mut known = self.known();
        known.intake_closed = closed;
        for ledger in known.plumes.values() {
            ledger.asks.set_intake_closed(closed);
        }
    }

    /// Has every designer finish the answer it writes and start no other, or answer again. A
    /// person's pause is not touched.
    pub fn set_design_closed(&self, closed: bool) {
        let mut known = self.known();
        known.design_closed = closed;
        for ledger in known.plumes.values() {
            ledger.asks.set_design_closed(closed);
        }
    }

    fn set_paused(&self, since: Option<UnixMillis>) -> Result<(), RoostControlError> {
        let set = self.ports.records().set_paused(since);
        set.map_err(|error| RoostControlError::NotRecorded(full_reason(&error)))
    }

    pub fn watch(&self, plume: &PlumeName) -> Result<Transcript, RoostControlError> {
        Ok(self.find(plume)?.transcript())
    }

    pub fn read_session(
        &self,
        plume: &PlumeName,
        began: UnixMillis,
    ) -> Result<Transcript, RoostControlError> {
        Ok(self.find(plume)?.kept_session(began))
    }

    /// A plume that is being removed stays so, and its notices with it. That is tried again now.
    pub fn retry(&self, plume: &PlumeName) -> Result<(), RoostControlError> {
        let ledger = self.find_builder(plume)?;
        ledger
            .change(|record| {
                if record.removal.is_some() {
                    return;
                }
                record.faulty = None;
                record.tally = Tally::default();
                record.notices.clear();
            })
            .map_err(|error| RoostControlError::NotRecorded(full_reason(&error)))?;
        let mut known = self.known();
        known.limited.clear();
        known.set_aside.clear();
        drop(known);
        ledger.asks.try_again();
        ledger.tending.try_again();
        Ok(())
    }

    /// Writes down that the plume is to be removed before anything else happens, so that a roost
    /// killed meanwhile finishes it. The plume's keeper does the work. This waits a short while for
    /// it, whatever state the plume or the roost is in.
    pub async fn remove(
        &self,
        plume: &PlumeName,
        unsaved: UnsavedWork,
    ) -> Result<Removed, RoostControlError> {
        let ledger = self.find_builder(plume)?;
        ledger
            .change(|record| {
                let asked_before = record.removal.map(|removal| removal.unsaved);
                record.removal = Some(Removal {
                    unsaved: match (asked_before, unsaved) {
                        (Some(UnsavedWork::Delete), _) | (_, UnsavedWork::Delete) => {
                            UnsavedWork::Delete
                        }
                        (Some(UnsavedWork::Keep) | None, UnsavedWork::Keep) => UnsavedWork::Keep,
                    },
                });
            })
            .map_err(|error| RoostControlError::NotRecorded(full_reason(&error)))?;
        ledger.asks.leave();
        let patience = self.ports.clock().sleep(self.ports.pace().removal);
        let farewell = race(ledger.asks.farewell(), patience).await;
        let PlumeStatus { doing, notices, .. } = ledger.status();
        match farewell {
            First::Left(Farewell::Gone) => Ok(Removed::Gone { notes: notices }),
            First::Left(Farewell::Going) => Err(RoostControlError::Stopping),
            First::Left(Farewell::Stuck(trouble)) => Err(match trouble {
                Trouble::Unsaved(why) => RoostControlError::NotSaved(why),
                Trouble::Processes(why) => RoostControlError::NotEnded(why),
                Trouble::Record(why) => RoostControlError::NotRecorded(why),
                trouble @ (Trouble::Server(_)
                | Trouble::Remote(_)
                | Trouble::Allowance(_)
                | Trouble::Workspace(_)
                | Trouble::Damaged(_)
                | Trouble::Harness(_)
                | Trouble::UsageLimit(_)
                | Trouble::Checks(_)
                | Trouble::Deleting(_)) => RoostControlError::NotEnded(trouble.words()),
            }),
            First::Right(()) => Ok(Removed::GoesOn {
                waiting: match doing {
                    Doing::Removing { waiting } => waiting,
                    Doing::ClearingUp
                    | Doing::LookingForWork
                    | Doing::Idle
                    | Doing::Starting { .. }
                    | Doing::Working { .. }
                    | Doing::Answering { .. }
                    | Doing::AwaitingCheck { .. }
                    | Doing::Checking { .. }
                    | Doing::Merging { .. }
                    | Doing::Paused { .. }
                    | Doing::WaitingForUpdate
                    | Doing::WaitingForPlace { .. }
                    | Doing::Held { .. }
                    | Doing::Faulty { .. }
                    | Doing::Stopped => None,
                },
                notes: notices,
            }),
        }
    }

    /// Asks every keeper to end its session and return. Claims and workspaces stay as they are.
    pub fn stop(&self) {
        self.watching.stop();
        for ledger in self.known().plumes.values() {
            ledger.asks.stop();
        }
    }
}
