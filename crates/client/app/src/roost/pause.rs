use std::sync::Arc;
use std::time::Duration;

use plumage_kernel::{ItemName, PlumeName, ReleaseReason, UnixMillis};

use super::keeper::{Desk, Hold, Keeper, Rest, suspended_because};
use super::signal::{First, race};
use super::trouble::Trouble;
use crate::agent::{Files, given_back};
use crate::{
    ActOnClaimError, CardState, ClaimAction, Doing, Duty, ItemDetail, Offered, Pausing, Place,
    RoostPorts, SaveProgressError, Workspaces as _, full_reason,
};

/// What becomes of the plume's claim for now.
enum Claim {
    /// There is none to look after until the roost resumes.
    NotOurs,
    /// The server keeps it. Look again after this long.
    Kept(Duration),
    /// The pause has reached the server's limit.
    Overdue(Box<ItemDetail>),
    /// Its project was suspended and its sessions are to end at once.
    Suspended(Box<ItemDetail>),
}

impl<P: RoostPorts> Keeper<P> {
    /// One round of being paused. What runs is ended first and without asking anyone, so that a
    /// server that cannot be reached holds nothing up.
    pub(super) async fn sit_out(&mut self) -> Result<Rest, Trouble> {
        self.ledger.clear_away().await?;
        let record = self.ledger.record();
        if let Some(why) = record.faulty {
            self.ledger.show(Doing::Faulty { why });
            return Ok(Rest::UntilAsked);
        }
        if !matches!(self.ledger.status().doing, Doing::Paused { .. }) {
            self.show_paused(None);
        }
        let ledger = Arc::clone(&self.ledger);
        let looking = race(self.look_after_claim(), ledger.asks.resumed()).await;
        let minded = match looking {
            First::Right(()) => return Ok(Rest::No),
            First::Left(Ok(Claim::Overdue(item))) => {
                let plume = self.ledger.record().setup.plume;
                let because = format!("{plume} was paused for too long");
                self.hand_back(&item, &because, ReleaseReason::PausedTooLong)
                    .await
            }
            First::Left(Ok(Claim::Suspended(item))) => {
                let because = suspended_because(&item.card);
                self.hand_back(&item, &because, ReleaseReason::ProjectSuspended)
                    .await
            }
            First::Left(Ok(Claim::NotOurs)) => Ok(Rest::UntilAsked),
            First::Left(Ok(Claim::Kept(wait))) => Ok(Rest::For(wait)),
            First::Left(Err(trouble)) => Err(trouble),
        };
        match minded {
            Ok(rest) => {
                self.retry.reset();
                self.show_paused(None);
                Ok(rest)
            }
            Err(trouble) => {
                self.show_paused(Some(trouble.words()));
                Ok(Rest::For(self.retry.step()))
            }
        }
    }

    pub(super) fn show_paused(&self, untold: Option<String>) {
        let item = match self.ledger.record().duty {
            Duty::Free | Duty::Merging { .. } => None,
            Duty::Working { item, .. } | Duty::Submitted { item, .. } => Some(item),
        };
        self.ledger.show(Doing::Paused { item, untold });
    }

    /// Tells the server about the pause, and finds out how long the claim will last.
    async fn look_after_claim(&mut self) -> Result<Claim, Trouble> {
        let (item, submitted) = match self.ledger.record().duty {
            Duty::Free | Duty::Merging { .. } => return Ok(Claim::NotOurs),
            Duty::Submitted { item, .. } => (self.read(&item).await?, true),
            Duty::Working {
                item,
                repo,
                submitted_before,
            } => {
                let item = self.read(&item).await?;
                let submitted = Offered::on(&item) != submitted_before;
                if submitted {
                    let item = item.card.name.clone();
                    self.ledger
                        .change(|record| record.duty = Duty::Submitted { item, repo })?;
                }
                (item, submitted)
            }
        };
        let (name, now) = (item.card.name.clone(), item.now);
        let plume = self.ledger.record().setup.plume;
        if !submitted
            && item.card.suspended_at_once().is_some()
            && matches!(&item.card.state, CardState::Claimed { plume: by, .. } if *by == plume)
        {
            return Ok(Claim::Suspended(Box::new(item)));
        }
        let pausing = match &item.card.state {
            CardState::Claimed {
                plume: by,
                paused: Some(pausing),
                ..
            } if *by == plume => Some(*pausing),
            CardState::Claimed { plume: by, .. } if *by == plume => {
                self.pause(&name, ClaimAction::Pause).await?
            }
            CardState::Open
            | CardState::Waiting(_)
            | CardState::Claimed { .. }
            | CardState::Done { .. } => {
                let reached_the_limit = self.pause_ends.is_some_and(|until| until <= now);
                if submitted {
                    self.pause_anew(&name, ClaimAction::Pause).await?
                } else if reached_the_limit && item.card.state == CardState::Open {
                    return Ok(Claim::Overdue(Box::new(item)));
                } else {
                    None
                }
            }
        };
        let Some(pausing) = pausing else {
            return Ok(Claim::NotOurs);
        };
        self.pause_ends = Some(pausing.until);
        match self.time_left(pausing, now) {
            Some(left) => Ok(Claim::Kept(left)),
            None if submitted => {
                let pausing = self.pause_anew(&name, ClaimAction::Pause).await?;
                let left = pausing.and_then(|pausing| self.time_left(pausing, now));
                Ok(left.map_or(Claim::NotOurs, Claim::Kept))
            }
            None => Ok(Claim::Overdue(Box::new(item))),
        }
    }

    /// Saves the work and gives the item back, so that a paused machine does not block the board.
    /// No harness is started for it. It runs to its end even if the roost resumes meanwhile, so
    /// that the item's log never names a release that did not happen.
    async fn hand_back(
        &self,
        item: &ItemDetail,
        because: &str,
        reason: ReleaseReason,
    ) -> Result<Rest, Trouble> {
        let name = &item.card.name;
        if item.card.state == CardState::Open && !self.keep_hold(name).await?.is_ours() {
            return Ok(Rest::UntilAsked);
        }
        let unsaved = self.part_with(item, because, None, reason).await?;
        self.ledger.change(|record| {
            record.duty = Duty::Free;
            record.conversation = None;
            record.notices.extend(unsaved);
        })?;
        Ok(Rest::UntilAsked)
    }

    /// Saves the work, says why in the item's log, and gives the item back. Repeating it is safe.
    /// The notice returned says that the files could not be saved.
    pub(super) async fn part_with(
        &self,
        item: &ItemDetail,
        because: &str,
        left: Option<&str>,
        reason: ReleaseReason,
    ) -> Result<Option<String>, Trouble> {
        let name = &item.card.name;
        let record = self.ledger.record();
        let repo = match record.duty.holding() {
            Some((_, repo)) => repo.clone(),
            None => self.repo_of(item).await?,
        };
        let place = Place {
            plume: record.setup.plume.clone(),
            repo,
        };
        let saved = match item.card.verifies {
            Some(_) => Ok(None),
            None => self.ports.workspaces().save(&place).await.map(|saved| {
                let from_here = |leftovers: &crate::Leftovers| leftovers.item == *name;
                saved.leftovers.filter(from_here)
            }),
        };
        let unsaved = saved.as_ref().err().map(|error| full_reason(error));
        let files = match &saved {
            Ok(saved) => Files::Saved(saved.as_ref()),
            Err(_) => Files::OnlyInTheWorkspace,
        };
        self.hand_over(item, because, left, files, reason).await?;
        Ok(unsaved.map(|why| {
            format!(
                "{name} was given back because {because}, but its files are only in the \
                 workspace: {why}"
            )
        }))
    }

    /// The part of [`part_with`](Self::part_with) that needs the server, once the files are dealt
    /// with. Repeating it is safe.
    pub(super) async fn hand_over(
        &self,
        item: &ItemDetail,
        because: &str,
        left: Option<&str>,
        files: Files<'_>,
        reason: ReleaseReason,
    ) -> Result<(), Trouble> {
        let name = &item.card.name;
        let plume = self.ledger.record().setup.plume;
        if let Some(note) = given_back(because, left, files, &plume)
            && !item.progress.iter().any(|entry| {
                entry.plume == plume && entry.done == note.done && entry.branch == note.branch
            })
        {
            let mut logged = self.board().save_progress(name, &plume, &note).await;
            if let Err(SaveProgressError::LeaseExpired) = logged
                && self.keep_hold(name).await?.is_ours()
            {
                logged = self.board().save_progress(name, &plume, &note).await;
            }
            if let Err(
                error @ (SaveProgressError::Contended
                | SaveProgressError::ServerUnreachable(_)
                | SaveProgressError::BoardUnavailable
                | SaveProgressError::ServerMisbehaved(_)),
            ) = logged
            {
                return Err(Trouble::server(&error));
            }
        }
        self.release(name, &plume, reason).await
    }

    /// An item the plume no longer holds counts as given back.
    async fn release(
        &self,
        item: &ItemName,
        plume: &PlumeName,
        reason: ReleaseReason,
    ) -> Result<(), Trouble> {
        let release = ClaimAction::Release(reason);
        match self.board().act(item, plume, release).await {
            Ok(_)
            | Err(
                ActOnClaimError::NotFound
                | ActOnClaimError::NotClaimed
                | ActOnClaimError::ClaimedByOther { .. }
                | ActOnClaimError::LeaseExpired
                | ActOnClaimError::AlreadyDone,
            ) => Ok(()),
            Err(
                error @ (ActOnClaimError::Contended
                | ActOnClaimError::InvalidFields(_)
                | ActOnClaimError::ServerUnreachable(_)
                | ActOnClaimError::BoardUnavailable
                | ActOnClaimError::ServerMisbehaved(_)),
            ) => Err(Trouble::server(&error)),
        }
    }
}

impl<P: RoostPorts> Desk<P> {
    /// Until something has to be done, or `None` if that is now. The last bit before the limit is
    /// for saving the work and giving the item back while the plume still holds it.
    pub(super) fn time_left(&self, pausing: Pausing, now: UnixMillis) -> Option<Duration> {
        let pace = self.ports.pace();
        let whole = pausing.until.since(pausing.since);
        let reserved = pace.before_pause_ends.min(whole / 10);
        let left = pausing.until.since(now).saturating_sub(reserved);
        (!left.is_zero()).then(|| left.min(pace.look_while_paused))
    }

    /// `None` if the plume no longer holds the item, which is dealt with when the roost resumes.
    pub(super) async fn pause(
        &self,
        item: &ItemName,
        how: ClaimAction,
    ) -> Result<Option<Pausing>, Trouble> {
        let plume = self.ledger.record().setup.plume;
        match self.board().act(item, &plume, how).await {
            Ok(card) => match card.state {
                CardState::Claimed { paused, .. } => Ok(paused),
                CardState::Open | CardState::Waiting(_) | CardState::Done { .. } => Ok(None),
            },
            Err(
                ActOnClaimError::NotFound
                | ActOnClaimError::NotClaimed
                | ActOnClaimError::ClaimedByOther { .. }
                | ActOnClaimError::LeaseExpired
                | ActOnClaimError::AlreadyDone,
            ) => Ok(None),
            Err(
                error @ (ActOnClaimError::Contended
                | ActOnClaimError::InvalidFields(_)
                | ActOnClaimError::ServerUnreachable(_)
                | ActOnClaimError::BoardUnavailable
                | ActOnClaimError::ServerMisbehaved(_)),
            ) => Err(Trouble::server(&error)),
        }
    }

    /// Starts a new pause on submitted work. It is done and only waits to be checked, so the limit
    /// must not offer it to another plume, who would do it again.
    pub(super) async fn pause_anew(
        &self,
        item: &ItemName,
        how: ClaimAction,
    ) -> Result<Option<Pausing>, Trouble> {
        match self.keep_hold(item).await? {
            Hold::Ours | Hold::OursToEnd => self.pause(item, how).await,
            Hold::Done | Hold::Lost => Ok(None),
        }
    }
}
