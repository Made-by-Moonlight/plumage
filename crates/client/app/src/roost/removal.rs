use std::collections::BTreeSet;
use std::sync::{Arc, PoisonError};

use plumage_kernel::{ItemName, ReleaseReason, RepoName};

use super::keeper::{Hold, Keeper, Rest, commits_on, left_behind, what_is_left};
use super::signal::{Farewell, First, race};
use super::trouble::Trouble;
use crate::agent::Files;
use crate::{
    CardState, Doing, Duty, Leftovers, Place, PlumeRecord, PlumeRecords as _, RoostPorts,
    SaveError, SharedCopy, ShowItemError, UnsavedWork, Workspaces as _, full_reason,
};

impl<P: RoostPorts> Keeper<P> {
    /// One try at removing the plume. Every step can be repeated, so a try that failed or was cut
    /// short, by a kill too, is simply made again from the start.
    pub(super) async fn leave(&mut self) -> Rest {
        let ledger = Arc::clone(&self.ledger);
        ledger.asks.trying();
        let left = match ledger.clear_away().await {
            Err(trouble) => Err(trouble),
            Ok(()) => match race(ledger.asks.stop_asked(), self.part()).await {
                First::Left(()) => return Rest::No,
                First::Right(parted) => parted,
            },
        };
        let Err(trouble) = left else {
            ledger.show(Doing::Stopped);
            ledger.asks.tell(Farewell::Gone);
            return Rest::Gone;
        };
        ledger.show(Doing::Removing {
            waiting: Some(trouble.words()),
        });
        ledger.asks.tell(match trouble {
            stuck @ (Trouble::Unsaved(_) | Trouble::Processes(_) | Trouble::Record(_)) => {
                Farewell::Stuck(stuck)
            }
            Trouble::Server(_)
            | Trouble::Remote(_)
            | Trouble::Allowance(_)
            | Trouble::Workspace(_)
            | Trouble::Damaged(_)
            | Trouble::Harness(_)
            | Trouble::UsageLimit(_)
            | Trouble::Checks(_)
            | Trouble::Deleting(_) => Farewell::Going,
        });
        Rest::For(self.retry.step())
    }

    /// Saves, gives back, deletes and forgets, in that order. Nothing of the plume is running.
    async fn part(&self) -> Result<(), Trouble> {
        let record = self.ledger.record();
        let places = self.places();
        let holding = match &record.duty {
            Duty::Free | Duty::Merging { .. } => None,
            Duty::Working { item, repo, .. } => Some((item, repo)),
            Duty::Submitted { item, repo } => match self.keep_hold(item).await {
                Ok(Hold::Done) => None,
                Ok(Hold::Ours | Hold::OursToEnd | Hold::Lost) | Err(_) => Some((item, repo)),
            },
        };
        let chosen = record.removal.map(|removal| removal.unsaved);
        let mut lost = None;
        let mut packed = Some(Vec::new());
        for place in &places {
            let unfinished = holding
                .filter(|(_, repo)| **repo == place.repo)
                .map(|(item, _)| item);
            match self.ports.workspaces().pack_up(place, unfinished).await {
                Ok(leftovers) => {
                    if let Some(all) = packed.as_mut() {
                        all.extend(leftovers);
                    }
                }
                Err(error @ (SaveError::Damaged(_) | SaveError::Unavailable(_)))
                    if chosen == Some(UnsavedWork::Delete) =>
                {
                    lost = Some(full_reason(&error));
                    packed = None;
                }
                Err(error) => return Err(Trouble::Unsaved(full_reason(&error))),
            }
        }
        for leftovers in packed.iter().flatten() {
            if let Some(what) = what_is_left(leftovers, &[]) {
                let place = if leftovers.saved.is_empty() {
                    ""
                } else {
                    " (branches are in the roost's copy of the repo)"
                };
                self.note(format!("work left on {}: {what}{place}", leftovers.item))?;
            }
        }
        self.pass_on_merges().await?;
        self.give_everything_back(packed.as_deref()).await?;
        if let Some(why) = lost {
            self.note(format!(
                "its work could not be saved and is deleted, as you asked: {why}"
            ))?;
        }
        let unsaved = match packed {
            Some(_) => UnsavedWork::Keep,
            None => UnsavedWork::Delete,
        };
        for place in &places {
            let discarded = self.ports.workspaces().discard(place, unsaved).await;
            discarded.map_err(|error| Trouble::Deleting(full_reason(&error)))?;
        }
        for place in &places {
            self.let_go_of_copy(&place.repo).await?;
        }
        self.forget()
    }

    /// The plume's workspace in each repo the roost has, the one of its item first.
    fn places(&self) -> Vec<Place> {
        let record = self.ledger.record();
        let held = record.duty.holding().map(|(_, repo)| repo.clone());
        let mut repos: Vec<RepoName> = held.into_iter().collect();
        for repo in self.repos() {
            if !repos.contains(&repo.name) {
                repos.push(repo.name);
            }
        }
        repos
            .into_iter()
            .map(|repo| Place {
                plume: record.setup.plume.clone(),
                repo,
            })
            .collect()
    }

    fn note(&self, notice: String) -> Result<(), Trouble> {
        self.ledger.change(|record| {
            if !record.notices.contains(&notice) {
                record.notices.push(notice);
            }
        })?;
        Ok(())
    }

    /// `None` if the files could not be saved and are to be deleted.
    async fn give_everything_back(&self, packed: Option<&[Leftovers]>) -> Result<(), Trouble> {
        let plume = self.ledger.record().setup.plume;
        for name in self.held_items().await? {
            let left = packed.and_then(|all| all.iter().rev().find(|left| left.item == name));
            if !self.keep_hold(&name).await?.is_ours() {
                if let Some(left) = left {
                    self.say_if_unknown(left).await?;
                }
                continue;
            }
            let item = self.read(&name).await?;
            let files = match packed {
                Some(_) => Files::Saved(left),
                None => Files::Deleted,
            };
            let because = format!("{plume} was removed");
            self.hand_over(&item, &because, None, files, ReleaseReason::PlumeRemoved)
                .await?;
        }
        self.ledger.change(|record| {
            record.duty = Duty::Free;
            record.waiting.clear();
            record.conversation = None;
        })?;
        Ok(())
    }

    /// For an item that the plume no longer holds, whose log it cannot add to.
    async fn say_if_unknown(&self, left: &Leftovers) -> Result<(), Trouble> {
        let known = match self.board().show(&left.item).await {
            Ok(item) => commits_on(&item),
            Err(ShowItemError::NotFound) => Vec::new(),
            Err(error) => return Err(Trouble::server(&error)),
        };
        match left_behind(left, &known) {
            Some(notice) => self.note(notice),
            None => Ok(()),
        }
    }

    /// The item written down, and any other that the server says the plume has. An idle plume has
    /// none, and can go without the server.
    async fn held_items(&self) -> Result<BTreeSet<ItemName>, Trouble> {
        let record = self.ledger.record();
        let written_down = match record.duty {
            Duty::Free | Duty::Merging { .. } => None,
            Duty::Working { item, .. } | Duty::Submitted { item, .. } => Some(item),
        };
        let handed_in: Vec<ItemName> = record
            .waiting
            .iter()
            .filter(|one| one.is_claimed())
            .map(|one| one.item.clone())
            .collect();
        if written_down.is_none() && handed_in.is_empty() && !self.may_hold {
            return Ok(BTreeSet::new());
        }
        let board = self.board().load().await;
        let board = board.map_err(|error| Trouble::server(&error))?;
        let cards = board.columns.into_iter().flat_map(|column| column.cards);
        let claimed = cards.filter(|card| {
            matches!(&card.state, CardState::Claimed { plume, .. } if *plume == record.setup.plume)
        });
        Ok(claimed
            .map(|card| card.name)
            .chain(written_down)
            .chain(handed_in)
            .collect())
    }

    /// A copy that cannot be looked at or deleted stays, and a person hears why. It holds up
    /// nothing, because the plume has no more use for it.
    async fn let_go_of_copy(&self, repo: &RepoName) -> Result<(), Trouble> {
        let others = self.others_of(repo);
        if others.iter().any(|other| other.removal.is_none()) {
            return Ok(());
        }
        let notice = match self.ports.workspaces().discard_copy(repo).await {
            Ok(SharedCopy::InUse) if others.is_empty() => format!(
                "the roost's copy of {repo} stays, because a workspace that no plume here has any \
                 more still needs it"
            ),
            Ok(SharedCopy::Deleted | SharedCopy::InUse) => return Ok(()),
            Ok(SharedCopy::HoldsSavedWork(place)) => format!(
                "the roost's copy of {repo} stays, because saved work is only there: {}",
                place.display()
            ),
            Err(error) => {
                let why = full_reason(&error);
                format!("the roost's copy of {repo} stays, because it could not be deleted: {why}")
            }
        };
        self.note(notice)
    }

    /// Every other plume may work in any repo of the roost. Of these, plumes that are being
    /// removed do not hold up the copy, or two that leave together would both leave it to the
    /// other. The one that is last finds no other workspace.
    fn others_of(&self, _repo: &RepoName) -> Vec<PlumeRecord> {
        let plume = self.ledger.record().setup.plume;
        let known = self.known.lock().unwrap_or_else(PoisonError::into_inner);
        let records = known.plumes.values().map(|ledger| ledger.record());
        records.filter(|other| other.setup.plume != plume).collect()
    }

    fn forget(&self) -> Result<(), Trouble> {
        let plume = self.ledger.record().setup.plume;
        let mut known = self.known.lock().unwrap_or_else(PoisonError::into_inner);
        self.ports.records().remove(&plume)?;
        known.plumes.remove(&plume);
        known.asking.remove(&plume);
        known.wake_others_waiting_for_place(&plume);
        Ok(())
    }
}
