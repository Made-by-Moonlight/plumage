use std::collections::BTreeMap;
use std::num::NonZeroU32;
use std::panic::resume_unwind;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use plumage_client_app::{
    GitIdentity, LoadRecordError, PlumeRecord, PlumeRecords, RepoSource, ResourceChoice,
    ResourceLimit, SaveRecordError, SettledPull, Toolchain,
};
use plumage_kernel::{Fault, PlumeName, UnixMillis};

use crate::InjectedFault;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kill {
    BeforeWriting(usize),
    AfterWriting(usize),
}

#[derive(Debug, PartialEq, Eq)]
pub struct Killed;

#[derive(Debug, Default)]
struct State {
    records: BTreeMap<PlumeName, PlumeRecord>,
    paused: Option<UnixMillis>,
    toolchain: Toolchain,
    identity: Option<GitIdentity>,
    repos: Vec<RepoSource>,
    settled_pulls: Vec<SettledPull>,
    work_limit: Option<NonZeroU32>,
    resource_limit: ResourceChoice,
    damaged: Option<String>,
    failures: usize,
    writes: usize,
    kill: Option<Kill>,
}

#[derive(Debug, Clone, Default)]
pub struct FakeRecords(Arc<Mutex<State>>);

impl FakeRecords {
    pub fn new() -> Self {
        Self::default()
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn damage(&self, why: &str) {
        self.state().damaged = Some(why.to_owned());
    }

    pub fn fail_next_writes(&self, count: usize) {
        self.state().failures = count;
    }

    pub fn kill_the_roost(&self, kill: Option<Kill>) {
        self.state().kill = kill;
    }

    pub fn writes(&self) -> usize {
        self.state().writes
    }

    pub fn get(&self, plume: &PlumeName) -> Option<PlumeRecord> {
        self.state().records.get(plume).cloned()
    }

    fn write(&self, change: impl FnOnce(&mut State)) -> Result<(), SaveRecordError> {
        let mut state = self.state();
        if state.failures > 0 {
            state.failures -= 1;
            return Err(SaveRecordError::Unavailable(Fault::new(InjectedFault)));
        }
        let number = state.writes;
        state.writes += 1;
        let kill = state.kill;
        if kill == Some(Kill::BeforeWriting(number)) {
            drop(state);
            resume_unwind(Box::new(Killed));
        }
        change(&mut state);
        if kill == Some(Kill::AfterWriting(number)) {
            drop(state);
            resume_unwind(Box::new(Killed));
        }
        Ok(())
    }
}

impl PlumeRecords for FakeRecords {
    fn load(&self) -> Result<Vec<PlumeRecord>, LoadRecordError> {
        let state = self.state();
        match &state.damaged {
            Some(why) => Err(LoadRecordError::Damaged {
                path: PathBuf::from("/records"),
                why: why.clone(),
            }),
            None => Ok(state.records.values().cloned().collect()),
        }
    }

    fn store(&self, record: &PlumeRecord) -> Result<(), SaveRecordError> {
        self.write(|state| {
            state
                .records
                .insert(record.setup.plume.clone(), record.clone());
        })
    }

    fn remove(&self, plume: &PlumeName) -> Result<(), SaveRecordError> {
        self.write(|state| {
            state.records.remove(plume);
        })
    }

    fn paused_since(&self) -> Result<Option<UnixMillis>, LoadRecordError> {
        Ok(self.state().paused)
    }

    fn set_paused(&self, since: Option<UnixMillis>) -> Result<(), SaveRecordError> {
        self.write(|state| state.paused = since)
    }

    fn toolchain(&self) -> Result<Toolchain, LoadRecordError> {
        Ok(self.state().toolchain.clone())
    }

    fn set_toolchain(&self, toolchain: &Toolchain) -> Result<(), SaveRecordError> {
        self.write(|state| state.toolchain = toolchain.clone())
    }

    fn work_limit(&self) -> Result<Option<NonZeroU32>, LoadRecordError> {
        Ok(self.state().work_limit)
    }

    fn set_work_limit(&self, limit: Option<NonZeroU32>) -> Result<(), SaveRecordError> {
        self.write(|state| state.work_limit = limit)
    }

    fn resource_limit(&self) -> Result<ResourceChoice, LoadRecordError> {
        Ok(self.state().resource_limit)
    }

    fn set_resource_limit(&self, limit: Option<ResourceLimit>) -> Result<(), SaveRecordError> {
        self.write(|state| state.resource_limit = ResourceChoice::from(limit))
    }

    fn identity(&self) -> Result<Option<GitIdentity>, LoadRecordError> {
        Ok(self.state().identity.clone())
    }

    fn set_identity(&self, identity: Option<&GitIdentity>) -> Result<(), SaveRecordError> {
        self.write(|state| state.identity = identity.cloned())
    }

    fn repos(&self) -> Result<Vec<RepoSource>, LoadRecordError> {
        Ok(self.state().repos.clone())
    }

    fn set_repos(&self, repos: &[RepoSource]) -> Result<(), SaveRecordError> {
        self.write(|state| state.repos = repos.to_vec())
    }

    fn settled_pulls(&self) -> Result<Vec<SettledPull>, LoadRecordError> {
        Ok(self.state().settled_pulls.clone())
    }

    fn set_settled_pulls(&self, settled: &[SettledPull]) -> Result<(), SaveRecordError> {
        self.write(|state| state.settled_pulls = settled.to_vec())
    }
}
