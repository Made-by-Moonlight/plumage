use std::collections::{BTreeMap, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use plumage_kernel::ItemName;

use super::signal::Asks;
use super::trouble::Trouble;
use crate::{
    Clock as _, Doing, HarnessEvent, Harnesses as _, KnownProcess, PlumeRecord, PlumeRecords as _,
    PlumeStatus, RoostPorts, SaveRecordError, SessionMarker, SessionTrace, SessionWitness, Stage,
    Transcript, WaitingWork,
};
use plumage_kernel::UnixMillis;

const MOST_NOTICES: usize = 20;
const MOST_KEPT_SESSIONS: usize = 20;

/// One plume as the roost knows it now. What has to outlive the roost is on the disk before it is
/// true here.
pub struct Ledger<P> {
    ports: Arc<P>,
    record: Mutex<PlumeRecord>,
    doing: Mutex<Doing>,
    transcript: Mutex<Transcript>,
    kept: Mutex<VecDeque<(UnixMillis, Transcript)>>,
    stages: Mutex<BTreeMap<ItemName, Stage>>,
    pub asks: Asks,
    /// Wakes the plume's tender, which follows the orders in `asks`.
    pub tending: Asks,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl<P: RoostPorts> Ledger<P> {
    pub fn new(ports: Arc<P>, record: PlumeRecord) -> Self {
        Self {
            ports,
            record: Mutex::new(record),
            doing: Mutex::new(Doing::LookingForWork),
            transcript: Mutex::default(),
            kept: Mutex::default(),
            stages: Mutex::default(),
            asks: Asks::default(),
            tending: Asks::default(),
        }
    }

    pub fn record(&self) -> PlumeRecord {
        lock(&self.record).clone()
    }

    pub fn change(&self, change: impl FnOnce(&mut PlumeRecord)) -> Result<(), SaveRecordError> {
        let mut record = lock(&self.record);
        let mut changed = record.clone();
        change(&mut changed);
        let excess = changed.notices.len().saturating_sub(MOST_NOTICES);
        changed.notices.drain(..excess);
        if changed != *record {
            self.ports.records().store(&changed)?;
            *record = changed;
        }
        Ok(())
    }

    pub fn show(&self, doing: Doing) {
        *lock(&self.doing) = doing;
    }

    pub fn show_stage(&self, item: &ItemName, stage: Stage) {
        lock(&self.stages).insert(item.clone(), stage);
    }

    pub fn forget_stage(&self, item: &ItemName) {
        lock(&self.stages).remove(item);
    }

    pub fn hear(&self, event: &HarnessEvent) {
        let now = self.ports.clock().now();
        lock(&self.transcript).hear(event, now);
    }

    pub fn begin_transcript(&self) {
        *lock(&self.transcript) = Transcript::default();
    }

    pub fn transcript(&self) -> Transcript {
        lock(&self.transcript).clone()
    }

    pub fn keep_session(&self, began: UnixMillis) {
        let finished = lock(&self.transcript).clone();
        let mut kept = lock(&self.kept);
        kept.retain(|(earlier, _)| *earlier != began);
        kept.push_back((began, finished));
        while kept.len() > MOST_KEPT_SESSIONS {
            kept.pop_front();
        }
    }

    pub fn kept_session(&self, began: UnixMillis) -> Transcript {
        lock(&self.kept)
            .iter()
            .find(|(earlier, _)| *earlier == began)
            .map(|(_, transcript)| transcript.clone())
            .unwrap_or_default()
    }

    pub fn status(&self) -> PlumeStatus {
        let record = self.record();
        let doing = match (lock(&self.doing).clone(), record.removal) {
            (doing @ Doing::Removing { .. }, _) | (doing, None) => doing,
            (_, Some(_)) => Doing::Removing { waiting: None },
        };
        let stages = lock(&self.stages).clone();
        let waiting = record
            .waiting
            .iter()
            .map(|one| {
                let stage = stages.get(&one.item).unwrap_or(&Stage::Looking);
                WaitingWork::of(one, (!self.asks.paused()).then_some(stage))
            })
            .collect();
        PlumeStatus {
            waiting,
            plume: record.setup.plume,
            harness: record.setup.harness,
            repo: record.duty.holding().map(|(_, repo)| repo.clone()),
            doing,
            identity: None,
            notices: record.notices,
        }
    }

    /// Ends what is left of the plume's last session. Until this works, nothing may touch its
    /// workspace.
    pub async fn clear_away(&self) -> Result<(), Trouble> {
        let cleared = self.end_traced().await;
        self.asks
            .cleared(cleared.as_ref().err().map(Trouble::words));
        cleared
    }

    async fn end_traced(&self) -> Result<(), Trouble> {
        if let Some(trace) = self.record().session {
            let before = std::mem::replace(&mut *lock(&self.doing), Doing::ClearingUp);
            self.ports.harnesses().end_traced(&trace).await?;
            self.change(|record| record.session = None)?;
            let mut doing = lock(&self.doing);
            if *doing == Doing::ClearingUp {
                *doing = if before == Doing::ClearingUp {
                    Doing::LookingForWork
                } else {
                    before
                };
            }
        }
        Ok(())
    }
}

/// Writes one session into the plume's record.
pub struct Scribe<P> {
    ledger: Arc<Ledger<P>>,
    marker: Mutex<Option<SessionMarker>>,
}

impl<P: RoostPorts> Scribe<P> {
    pub fn new(ledger: Arc<Ledger<P>>) -> Self {
        Self {
            ledger,
            marker: Mutex::new(None),
        }
    }
}

impl<P: RoostPorts> SessionWitness for Scribe<P> {
    fn starting(&self, marker: &SessionMarker) -> Result<(), SaveRecordError> {
        *lock(&self.marker) = Some(marker.clone());
        self.ledger.change(|record| {
            record.session = Some(SessionTrace {
                marker: marker.clone(),
                processes: Vec::new(),
            });
        })
    }

    fn running(&self, processes: &[KnownProcess]) -> Result<(), SaveRecordError> {
        let marker = lock(&self.marker).clone();
        self.ledger.change(|record| {
            if let Some(session) = &mut record.session
                && Some(&session.marker) == marker.as_ref()
            {
                processes.clone_into(&mut session.processes);
            }
        })
    }
}
