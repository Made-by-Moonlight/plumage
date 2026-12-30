use std::future::pending;
use std::sync::Arc;
use std::time::Duration;

use plumage_kernel::{BranchName, CommitId, ItemEdit, ItemField, ItemName, PlumeName};

use super::keeper::Desk;
use super::line::Queued;
use super::merging::Merge;
use super::pulling::Ready;
use super::signal::{Order, race};
use super::trouble::Trouble;
use crate::{
    Awaited, CardState, CheckRun, ClaimAction, Clock as _, ItemDetail, ReportChecksError, Role,
    RoostPorts, Stage, Waiting,
};

/// Looks after what a plume handed in or has to merge while the forge takes its time, so that the
/// plume can do other work meanwhile. It runs beside the plume's keeper and ends with it.
///
/// It can be stopped at any moment. What waits is in the plume's record, and what became of it is
/// asked of the board and the forge, so nothing is merged or reported twice.
pub(super) struct Tender<P: RoostPorts> {
    desk: Desk<P>,
    /// What the forge was asked about last, so that all take turns.
    looked_at: Option<ItemName>,
}

impl<P: RoostPorts> Tender<P> {
    pub(super) fn new(desk: Desk<P>) -> Self {
        Self {
            desk,
            looked_at: None,
        }
    }

    /// Never returns.
    pub(super) async fn run(mut self) {
        let ledger = Arc::clone(&self.desk.ledger);
        if ledger.record().setup.role == Role::Designer {
            pending::<()>().await;
        }
        loop {
            match ledger.asks.order() {
                Order::Run => {
                    let Some(rest) = ledger.asks.unless_halted(self.round()).await else {
                        continue;
                    };
                    let nudged = ledger.tending.anything_asked(Order::Run);
                    let rested = async {
                        match rest {
                            Some(wait) => {
                                race(self.desk.ports.clock().sleep(wait), nudged).await;
                            }
                            None => nudged.await,
                        }
                    };
                    ledger.asks.unless_halted(rested).await;
                }
                Order::Pause => {
                    let kept = async {
                        self.desk.keep_claims().await;
                        let wait = self.desk.ports.pace().look_while_paused;
                        self.desk.ports.clock().sleep(wait).await;
                    };
                    race(ledger.asks.resumed(), kept).await;
                }
                Order::Leave | Order::Stop => pending::<()>().await,
            }
        }
    }

    /// Asks the forge about at most one piece of work, and says when to ask again. Work that is
    /// behind other work of its repo is passed over, because nothing can come of asking.
    async fn round(&mut self) -> Option<Duration> {
        let desk = &self.desk;
        let mut waiting: Vec<Waiting> = desk
            .ledger
            .record()
            .waiting
            .into_iter()
            .filter(Waiting::is_with_the_forge)
            .collect();
        if waiting.is_empty() {
            return None;
        }
        let now = desk.ports.clock().now();
        let poll = desk.ports.pace().pull_poll;
        let asked = desk.signs().forge_asked_at;
        if let Some(due) = asked.map(|asked| asked.plus(poll))
            && now < due
        {
            return Some(due.since(now));
        }
        if let Some(last) = waiting
            .iter()
            .position(|one| Some(&one.item) == self.looked_at.as_ref())
        {
            waiting.rotate_left(last + 1);
        }
        for one in waiting {
            let looked = desk.look_at(&one).await;
            let asked_the_forge = match looked {
                Ok(Look::PassedOver) => false,
                Ok(Look::Asked) => {
                    desk.known().stumbled.remove(&one.item);
                    true
                }
                Err(trouble) => {
                    let why = trouble.words();
                    desk.ledger.show_stage(&one.item, Stage::Trouble { why });
                    let mut known = desk.known();
                    if known.stumbled.insert(one.item.clone()) {
                        known.nudge_tenders();
                    }
                    true
                }
            };
            if asked_the_forge {
                desk.signs().forge_asked_at = Some(now);
                self.looked_at = Some(one.item);
                break;
            }
        }
        Some(poll)
    }
}

enum Look {
    PassedOver,
    Asked,
}

impl<P: RoostPorts> Desk<P> {
    async fn look_at(&self, one: &Waiting) -> Result<Look, Trouble> {
        match &one.what {
            Awaited::Merge { .. } => match self.merge_verified(&one.item, &one.repo).await? {
                Merge::Over => Ok(Look::Asked),
                Merge::Waits { stage, .. } => Ok(self.passes(&one.item, stage)),
            },
            Awaited::Checks { commit, runs, .. } => {
                let Some(item) = self.still_handed_in(one, commit, runs).await? else {
                    return Ok(Look::PassedOver);
                };
                let is_green = self.known().ready.contains(&one.item);
                let queued = Queued {
                    item: one.item.clone(),
                    work: one.item.clone(),
                    repo: one.repo.clone(),
                    priority: item.card.priority,
                };
                if is_green && let Some(behind) = self.is_behind(&queued) {
                    return Ok(self.passes(&one.item, Stage::InLine { behind }));
                }
                match self.pull_request_ready(&item, commit).await? {
                    Ready::Yes(landed) => {
                        self.report_waiting(&item, commit, runs, landed.as_ref())
                            .await?;
                        Ok(Look::Asked)
                    }
                    Ready::Waiting(stage) => {
                        self.passes(&one.item, stage);
                        Ok(Look::Asked)
                    }
                    Ready::Blocked(facts) => {
                        self.put_right(&one.item, &facts)?;
                        Ok(Look::Asked)
                    }
                }
            }
            Awaited::PutRight { .. } | Awaited::Rework => Ok(Look::PassedOver),
        }
    }

    fn passes(&self, item: &ItemName, stage: Stage) -> Look {
        let look = match stage {
            Stage::InLine { .. } => Look::PassedOver,
            Stage::Looking
            | Stage::Checks
            | Stage::Updating { .. }
            | Stage::Person
            | Stage::Trouble { .. } => Look::Asked,
        };
        self.ledger.show_stage(item, stage);
        look
    }

    /// Keeps the claims on handed in work of a paused plume. Trouble is met again on the next try.
    async fn keep_claims(&self) {
        for one in self.ledger.record().waiting {
            if let Awaited::Checks { commit, runs, .. } = &one.what
                && let Err(trouble) = self.still_handed_in(&one, commit, runs).await
            {
                let why = trouble.words();
                self.ledger.show_stage(&one.item, Stage::Trouble { why });
            }
        }
    }

    /// The item, if it is still this plume's and handed in as it was, with its claim kept for a
    /// while longer. Work that was withdrawn, finished or taken elsewhere is let go of, and work
    /// that somebody reported on or changed goes back to the plume.
    async fn still_handed_in(
        &self,
        one: &Waiting,
        commit: &CommitId,
        runs: &[CheckRun],
    ) -> Result<Option<ItemDetail>, Trouble> {
        let item = self.read(&one.item).await?;
        let me = self.ledger.record().setup.plume;
        if is_changed(one, &item, &me) {
            self.over(&one.item)?;
            return Ok(None);
        }
        let kept = match &item.card.state {
            CardState::Claimed { plume, paused, .. } if *plume == me => {
                let lasts = paused.is_some_and(|pausing| {
                    pausing.for_checks && self.time_left(pausing, item.now).is_some()
                });
                lasts || self.wait_anew(&one.item).await?
            }
            CardState::Open => self.wait_anew(&one.item).await?,
            CardState::Claimed { .. } | CardState::Waiting(_) | CardState::Done { .. } => false,
        };
        if !kept {
            self.over(&one.item)?;
            return Ok(None);
        }
        let as_it_was = item.result.as_ref().is_some_and(|result| {
            result.checked.is_none() && result.final_commit.as_ref() == Some(commit)
        }) && covers(runs, &item);
        if !as_it_was {
            self.put_right(&one.item, &[])?;
            return Ok(None);
        }
        Ok(Some(item))
    }

    /// Starts the wait for the item's checks anew. `false` if the plume no longer holds it.
    async fn wait_anew(&self, item: &ItemName) -> Result<bool, Trouble> {
        let kept = self.pause_anew(item, ClaimAction::AwaitChecks).await?;
        Ok(kept.is_some())
    }

    async fn report_waiting(
        &self,
        item: &ItemDetail,
        commit: &CommitId,
        runs: &[CheckRun],
        landed: Option<&CommitId>,
    ) -> Result<(), Trouble> {
        let name = &item.card.name;
        let plume = self.ledger.record().setup.plume;
        let reported = self
            .board()
            .report_checks(name, &plume, Some(commit), runs, landed)
            .await;
        match reported {
            Ok(report) if report.passed => {
                self.ledger.change(|record| record.tally.given_back = 0)?;
                self.over(name)
            }
            Ok(_)
            | Err(
                ReportChecksError::NotSubmitted
                | ReportChecksError::OtherCommit
                | ReportChecksError::ChecksDiffer,
            ) => self.put_right(name, &[]),
            Err(
                ReportChecksError::NotFound
                | ReportChecksError::NotClaimed
                | ReportChecksError::ClaimedByOther { .. }
                | ReportChecksError::AlreadyDone,
            ) => self.over(name),
            Err(
                error @ (ReportChecksError::LeaseExpired
                | ReportChecksError::ChecksOnVerification
                | ReportChecksError::InvalidFields(_)
                | ReportChecksError::Contended
                | ReportChecksError::ServerUnreachable(_)
                | ReportChecksError::BoardUnavailable
                | ReportChecksError::ServerMisbehaved(_)),
            ) => Err(Trouble::server(&error)),
        }
    }

    /// Hands what this plume had to merge to another one here, because it leaves. Without one it
    /// is left for a person, so that no verified work is forgotten.
    pub(super) async fn pass_on_merges(&self) -> Result<(), Trouble> {
        let record = self.ledger.record();
        let mut merges: Vec<Waiting> = record
            .waiting
            .into_iter()
            .filter(|one| matches!(one.what, Awaited::Merge { .. }))
            .collect();
        if let crate::Duty::Merging { item, repo } = &record.duty {
            let judged = self.read(item).await?;
            if let Some(work) = judged.card.verifies {
                merges.push(Waiting {
                    item: item.clone(),
                    repo: repo.clone(),
                    since: self.ports.clock().now(),
                    priority: judged.card.priority,
                    updates: self.updates_of(item),
                    what: Awaited::Merge { work },
                });
            }
        }
        let heir = {
            let known = self.known();
            let staying = known.plumes.values().find(|other| {
                let other = other.record();
                other.setup.plume != record.setup.plume
                    && other.setup.role == Role::Builder
                    && other.removal.is_none()
            });
            staying.cloned()
        };
        for one in merges {
            let Awaited::Merge { work } = &one.what else {
                continue;
            };
            if let Some(heir) = &heir {
                heir.change(|record| {
                    if !record.waiting.iter().any(|other| other.item == one.item) {
                        record.waiting.push(one.clone());
                    }
                })?;
            } else {
                let why = format!(
                    "{} was removed before it could merge it",
                    record.setup.plume
                );
                let branch = BranchName::for_item(work);
                self.tell_a_person(work, &why, branch.as_str(), None)
                    .await?;
            }
            self.over(&one.item)?;
        }
        Ok(())
    }

    /// Whether other work of the repo goes first, so that there is no use in asking the forge.
    pub(super) fn is_behind(&self, queued: &Queued) -> Option<ItemName> {
        let now = self.ports.clock().now();
        self.known()
            .ahead_of(&queued.item, &queued.repo, queued.priority, now)
    }
}

/// Whether somebody else changed what the item asks for since it was handed in, which takes it from
/// its plume. What was handed in is not that, so the item starts again with whoever is given it.
/// A move to another project asks for nothing else and leaves the item with its plume.
pub(super) fn is_changed(one: &Waiting, item: &ItemDetail, me: &PlumeName) -> bool {
    let asks_anew = |edit: &ItemEdit| {
        let mut changes = edit.changes.iter();
        changes.any(|change| change.field != ItemField::Project)
    };
    item.edits
        .iter()
        .any(|edit| edit.at > one.since && edit.by != *me && asks_anew(edit))
}

fn covers(runs: &[CheckRun], item: &ItemDetail) -> bool {
    runs.len() == item.brief.checks.len()
        && item
            .brief
            .checks
            .iter()
            .all(|check| runs.iter().any(|run| run.command == *check))
}
