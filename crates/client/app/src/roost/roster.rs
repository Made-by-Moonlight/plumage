use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use plumage_kernel::{PlumeName, UnixMillis};

use super::ledger::Ledger;
use super::signal::Rest;
use super::trouble::Trouble;
use crate::{
    BoardActions, ClaimAction, Clock as _, Duty, Keeper, LoadRecordError, PlumeRecord,
    PlumeRecords, PlumeSetup, RoostControlError, RoostPorts, RoostStatus, Tally, full_reason,
};

type Plumes<P> = BTreeMap<PlumeName, Arc<Ledger<P>>>;

struct Known<P> {
    plumes: Plumes<P>,
    paused: Option<UnixMillis>,
}

/// The plumes of this machine.
pub struct Roost<P: RoostPorts> {
    ports: Arc<P>,
    known: Mutex<Known<P>>,
}

impl<P: RoostPorts> Roost<P> {
    /// Reads the plumes and ends whatever a previous run left behind, before anything touches a
    /// workspace. Run each keeper returned. A plume whose last session cannot be ended has one
    /// too, which keeps trying. Only one roost at a time may use the same records.
    pub async fn open(ports: P) -> Result<(Self, Vec<Keeper<P>>), LoadRecordError> {
        let ports = Arc::new(ports);
        let paused = ports.records().paused_since()?;
        let mut plumes = BTreeMap::new();
        for record in ports.records().load()? {
            let name = record.setup.plume.clone();
            let ledger = Ledger::new(Arc::clone(&ports), record);
            if paused.is_some() {
                ledger.asks.pause();
            }
            plumes.insert(name, Arc::new(ledger));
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
        let known = Mutex::new(Known { plumes, paused });
        Ok((Self { ports, known }, keepers))
    }

    fn known(&self) -> MutexGuard<'_, Known<P>> {
        self.known.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn find(&self, plume: &PlumeName) -> Result<Arc<Ledger<P>>, RoostControlError> {
        let found = self.known().plumes.get(plume).cloned();
        found.ok_or(RoostControlError::UnknownPlume)
    }

    /// Adds a plume, paused if the roost is. It does nothing until the keeper returned is run.
    pub fn add(&self, setup: &PlumeSetup) -> Result<Keeper<P>, RoostControlError> {
        let definitions = self.ports.definitions();
        if !definitions.iter().any(|known| known.name == setup.harness) {
            let known = definitions.iter().map(|known| known.name.clone()).collect();
            return Err(RoostControlError::UnknownHarness { known });
        }
        let mut known = self.known();
        let paused = known.paused.is_some();
        let plumes = &mut known.plumes;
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
        if paused {
            ledger.asks.pause();
        }
        plumes.insert(setup.plume.clone(), Arc::clone(&ledger));
        Ok(Keeper::new(Arc::clone(&self.ports), ledger))
    }

    pub fn status(&self) -> RoostStatus {
        let known = self.known();
        RoostStatus {
            paused: known.paused,
            plumes: known.plumes.values().map(|one| one.status()).collect(),
        }
    }

    /// Writes down that the roost is paused before anything is stopped, so that a roost killed
    /// meanwhile comes back paused. The keepers then end their sessions side by side.
    pub async fn pause(&self) -> Result<(), RoostControlError> {
        let ledgers: Vec<(PlumeName, Arc<Ledger<P>>)> = {
            let mut known = self.known();
            if known.paused.is_none() {
                let now = self.ports.clock().now();
                self.set_paused(Some(now))?;
                known.paused = Some(now);
            }
            let plumes = known.plumes.iter();
            plumes
                .map(|(plume, ledger)| {
                    ledger.asks.pause();
                    (plume.clone(), Arc::clone(ledger))
                })
                .collect()
        };
        let mut left = Vec::new();
        for (plume, ledger) in &ledgers {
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
            ledger.asks.resume();
        }
        Ok(())
    }

    fn set_paused(&self, since: Option<UnixMillis>) -> Result<(), RoostControlError> {
        let set = self.ports.records().set_paused(since);
        set.map_err(|error| RoostControlError::NotRecorded(full_reason(&error)))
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
            | Trouble::Checks(_)
            | Trouble::Processes(_)) => RoostControlError::NotEnded(trouble.words()),
        })?;
        if self.known().paused.is_some() {
            self.let_claim_lapse(&ledger).await;
        }
        let mut known = self.known();
        self.ports
            .records()
            .remove(plume)
            .map_err(|error| RoostControlError::NotRecorded(full_reason(&error)))?;
        known.plumes.remove(plume);
        Ok(())
    }

    /// A paused claim would outlive its plume for hours. Renewing ends the pause, and the claim
    /// then lapses like that of any removed plume. If the server cannot be told, its limit applies.
    async fn let_claim_lapse(&self, ledger: &Ledger<P>) {
        let PlumeRecord { setup, duty, .. } = ledger.record();
        if let Duty::Working { item, .. } | Duty::Submitted { item } = duty {
            let board = BoardActions {
                api: self.ports.board(),
            };
            match board.act(&item, &setup.plume, ClaimAction::Renew).await {
                Ok(_) | Err(_) => {}
            }
        }
    }

    /// Asks every keeper to end its session and return. Claims and workspaces stay as they are.
    pub fn stop(&self) {
        for ledger in self.known().plumes.values() {
            ledger.asks.stop();
        }
    }
}
