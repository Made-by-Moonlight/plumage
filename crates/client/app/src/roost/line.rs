use std::sync::{Arc, Mutex, PoisonError};

use plumage_kernel::{CommitId, ItemName, RepoName, UnixMillis};

use super::keeper::Desk;
use super::roster::Known;
use super::signal::Order;
use super::trouble::Trouble;
use crate::{Awaited, Clock as _, Conversation, Duty, RoostPorts, Tally, Waiting};

/// Green work that wants to go on the default branch of its repo.
pub(super) struct Queued {
    /// The verification that passed, or the item itself if it is verified after its merge.
    pub item: ItemName,
    pub work: ItemName,
    pub repo: RepoName,
    pub priority: bool,
}

/// The one place at the head of a repo's line. It is given up when this is dropped, whether the
/// work merged or not, or was halted on the way.
pub(super) struct Turn<P> {
    known: Arc<Mutex<Known<P>>>,
    repo: RepoName,
}

impl<P> Drop for Turn<P> {
    fn drop(&mut self) {
        let mut known = self.known.lock().unwrap_or_else(PoisonError::into_inner);
        known.landing.remove(&self.repo);
    }
}

/// Lowest first: work whose last look met trouble lets the others by, then priority work comes
/// before other work, and then what waits longest.
type Place = (bool, bool, UnixMillis, ItemName);

impl<P: RoostPorts> Known<P> {
    /// The work in front of this one in the repo's line, if there is any. Plumes that are paused
    /// or leave merge nothing, so what waits with them holds nobody up.
    pub fn ahead_of(
        &self,
        item: &ItemName,
        repo: &RepoName,
        priority: bool,
        now: UnixMillis,
    ) -> Option<ItemName> {
        let line: Vec<(Place, ItemName)> = self
            .plumes
            .values()
            .filter(|ledger| ledger.asks.order() == Order::Run)
            .flat_map(|ledger| ledger.record().waiting)
            .filter(|one| one.repo == *repo)
            .filter_map(|one| {
                let work = match &one.what {
                    Awaited::Merge { work } => work.clone(),
                    Awaited::Checks { .. } if self.ready.contains(&one.item) => one.item.clone(),
                    Awaited::Checks { .. } | Awaited::PutRight { .. } | Awaited::Rework => {
                        return None;
                    }
                };
                let stumbled = self.stumbled.contains(&one.item);
                Some(((stumbled, !one.priority, one.since, one.item), work))
            })
            .collect();
        let mine = line
            .iter()
            .find(|((.., name), _)| name == item)
            .map_or_else(
                || (false, !priority, now, item.clone()),
                |(place, _)| place.clone(),
            );
        line.into_iter()
            .filter(|(place, _)| *place < mine)
            .min()
            .map(|(_, work)| work)
    }

    pub fn nudge_tenders(&self) {
        for ledger in self.plumes.values() {
            ledger.tending.try_again();
        }
    }
}

impl<P: RoostPorts> Desk<P> {
    /// Takes the head of the repo's line for as long as the turn is kept, or says which work is in
    /// front.
    pub(super) fn take_turn(&self, queued: &Queued) -> Result<Result<Turn<P>, ItemName>, Trouble> {
        self.ledger.change(|record| {
            for one in &mut record.waiting {
                if one.item == queued.item {
                    one.priority = queued.priority;
                }
            }
        })?;
        let now = self.ports.clock().now();
        let mut known = self.known();
        if let Some(landing) = known.landing.get(&queued.repo) {
            return Ok(Err(landing.clone()));
        }
        if let Some(ahead) = known.ahead_of(&queued.item, &queued.repo, queued.priority, now) {
            return Ok(Err(ahead));
        }
        known
            .landing
            .insert(queued.repo.clone(), queued.work.clone());
        Ok(Ok(Turn {
            known: Arc::clone(&self.known),
            repo: queued.repo.clone(),
        }))
    }

    /// Notes that the forge was asked to bring the item's branch up to date from this commit, and
    /// returns how often it was. Asking again before the branch moved counts once.
    pub(super) fn count_update(&self, item: &ItemName, from: &CommitId) -> Result<u32, Trouble> {
        let before = self.updates_of(item);
        let times = {
            let mut signs = self.signs();
            let asked_already = signs
                .updated
                .get(item)
                .is_some_and(|(commit, _)| commit == from);
            let times = if asked_already { before } else { before + 1 };
            signs.updated.insert(item.clone(), (from.clone(), times));
            times
        };
        self.ledger.change(|record| {
            for one in &mut record.waiting {
                if one.item == *item {
                    one.updates = times;
                }
            }
        })?;
        Ok(times)
    }

    pub(super) fn updates_of(&self, item: &ItemName) -> u32 {
        let seen = self.signs().updated.get(item).map(|(_, times)| *times);
        let record = self.ledger.record();
        let written = record.waiting.iter().find(|one| one.item == *item);
        seen.into_iter()
            .chain(written.map(|one| one.updates))
            .max()
            .unwrap_or_default()
    }

    /// Whether anything of this plume waits for an answer of the forge.
    pub(super) fn asks_the_forge(&self) -> bool {
        self.ledger
            .record()
            .waiting
            .iter()
            .any(Waiting::is_with_the_forge)
    }

    /// Forgets the item, which waits for nothing here any more, and lets the next in line go.
    pub(super) fn over(&self, item: &ItemName) -> Result<(), Trouble> {
        self.ledger.change(|record| {
            record.waiting.retain(|one| one.item != *item);
            if matches!(&record.duty, Duty::Merging { item: merging, .. } if merging == item) {
                record.tally = Tally::default();
                record.conversation = None;
                record.duty = Duty::Free;
            }
        })?;
        self.signs().updated.remove(item);
        self.ledger.forget_stage(item);
        self.ledger.asks.try_again();
        let mut known = self.known();
        known.ready.remove(item);
        known.stumbled.remove(item);
        known.nudge_tenders();
        Ok(())
    }

    /// Has the plume take the rework before anything new.
    pub(super) fn take_next(&self, judged: &ItemName, rework: ItemName) -> Result<(), Trouble> {
        let now = self.ports.clock().now();
        self.ledger.change(|record| {
            let merging = record
                .waiting
                .iter()
                .find(|one| one.item == *judged)
                .map(|one| one.repo.clone());
            let repo = match (&record.duty, merging) {
                (_, Some(repo)) => repo,
                (Duty::Merging { repo, .. }, None) => repo.clone(),
                (Duty::Free | Duty::Working { .. } | Duty::Submitted { .. }, None) => return,
            };
            if !record.waiting.iter().any(|one| one.item == rework) {
                record.waiting.push(Waiting {
                    item: rework,
                    repo,
                    since: now,
                    priority: false,
                    updates: 0,
                    what: Awaited::Rework,
                });
            }
        })?;
        Ok(())
    }

    /// Has the plume that handed the item in take it back before anything new. Without facts its
    /// submission is only looked at again.
    pub(super) fn put_right(&self, item: &ItemName, facts: &[String]) -> Result<(), Trouble> {
        self.ledger.change(|record| {
            for one in &mut record.waiting {
                if one.item != *item {
                    continue;
                }
                let kept: Option<(u32, Option<Conversation>)> = match &one.what {
                    Awaited::Checks {
                        failed_checks,
                        conversation,
                        ..
                    } => Some((*failed_checks, conversation.clone())),
                    Awaited::PutRight { .. } | Awaited::Merge { .. } | Awaited::Rework => None,
                };
                if let Some((failed_checks, conversation)) = kept {
                    one.what = Awaited::PutRight {
                        facts: facts.to_vec(),
                        failed_checks,
                        conversation,
                    };
                }
            }
        })?;
        self.ledger.asks.try_again();
        let mut known = self.known();
        known.ready.remove(item);
        known.stumbled.remove(item);
        known.nudge_tenders();
        Ok(())
    }
}
