use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use plumage_kernel::PlumeName;

use super::ledger::Ledger;
use super::trouble::Trouble;
use crate::{
    Keeper, LoadRecordError, PlumeRecord, PlumeRecords, PlumeSetup, PlumeStatus, RoostControlError,
    RoostPorts, Tally, full_reason,
};

type Plumes<P> = BTreeMap<PlumeName, Arc<Ledger<P>>>;

/// The plumes of this machine.
pub struct Roost<P: RoostPorts> {
    ports: Arc<P>,
    plumes: Mutex<Plumes<P>>,
}

impl<P: RoostPorts> Roost<P> {
    /// Reads the plumes and ends whatever a previous run left behind, before anything touches a
    /// workspace. Run each keeper returned. A plume whose last session cannot be ended has one
    /// too, which keeps trying. Only one roost at a time may use the same records.
    pub async fn open(ports: P) -> Result<(Self, Vec<Keeper<P>>), LoadRecordError> {
        let ports = Arc::new(ports);
        let mut plumes = BTreeMap::new();
        for record in ports.records().load()? {
            let name = record.setup.plume.clone();
            plumes.insert(name, Arc::new(Ledger::new(Arc::clone(&ports), record)));
        }
        for ledger in plumes.values() {
            match ledger.clear_away().await {
                Ok(()) | Err(_) => {}
            }
        }
        let keepers = plumes
            .values()
            .map(|ledger| Keeper::new(Arc::clone(&ports), Arc::clone(ledger)))
            .collect();
        let plumes = Mutex::new(plumes);
        Ok((Self { ports, plumes }, keepers))
    }

    fn plumes(&self) -> MutexGuard<'_, Plumes<P>> {
        self.plumes.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn find(&self, plume: &PlumeName) -> Result<Arc<Ledger<P>>, RoostControlError> {
        let found = self.plumes().get(plume).cloned();
        found.ok_or(RoostControlError::UnknownPlume)
    }

    /// Adds a plume. It does nothing until the keeper returned is run.
    pub fn add(&self, setup: &PlumeSetup) -> Result<Keeper<P>, RoostControlError> {
        let definitions = self.ports.definitions();
        if !definitions.iter().any(|known| known.name == setup.harness) {
            let known = definitions.iter().map(|known| known.name.clone()).collect();
            return Err(RoostControlError::UnknownHarness { known });
        }
        let mut plumes = self.plumes();
        if plumes.contains_key(&setup.plume) {
            return Err(RoostControlError::AlreadyHere);
        }
        let elsewhere = plumes.values().any(|ledger| {
            let other = ledger.record().setup.repo;
            other.name == setup.repo.name && other.remote != setup.repo.remote
        });
        if elsewhere {
            return Err(RoostControlError::OtherAddress);
        }
        let record = PlumeRecord::new(setup.clone());
        self.ports
            .records()
            .store(&record)
            .map_err(|error| RoostControlError::NotRecorded(full_reason(&error)))?;
        let ledger = Arc::new(Ledger::new(Arc::clone(&self.ports), record));
        plumes.insert(setup.plume.clone(), Arc::clone(&ledger));
        Ok(Keeper::new(Arc::clone(&self.ports), ledger))
    }

    pub fn statuses(&self) -> Vec<PlumeStatus> {
        self.plumes()
            .values()
            .map(|ledger| ledger.status())
            .collect()
    }

    pub fn retry(&self, plume: &PlumeName) -> Result<(), RoostControlError> {
        let ledger = self.find(plume)?;
        ledger
            .change(|record| {
                record.faulty = None;
                record.tally = Tally::default();
                record.notices.clear();
            })
            .map_err(|error| RoostControlError::NotRecorded(full_reason(&error)))?;
        ledger.asks.try_again();
        Ok(())
    }

    /// Ends the plume's session and forgets the plume once nothing of it is running.
    pub async fn remove(&self, plume: &PlumeName) -> Result<(), RoostControlError> {
        let ledger = self.find(plume)?;
        ledger.asks.stop();
        ledger.asks.ended().await;
        ledger.clear_away().await.map_err(|trouble| match trouble {
            Trouble::Record(why) => RoostControlError::NotRecorded(why),
            trouble @ (Trouble::Server(_)
            | Trouble::Remote(_)
            | Trouble::Workspace(_)
            | Trouble::Damaged(_)
            | Trouble::Harness(_)
            | Trouble::Processes(_)) => RoostControlError::NotEnded(trouble.words()),
        })?;
        let mut plumes = self.plumes();
        self.ports
            .records()
            .remove(plume)
            .map_err(|error| RoostControlError::NotRecorded(full_reason(&error)))?;
        plumes.remove(plume);
        Ok(())
    }

    /// Asks every keeper to end its session and return. Claims and workspaces stay as they are.
    pub fn stop(&self) {
        for ledger in self.plumes().values() {
            ledger.asks.stop();
        }
    }
}
