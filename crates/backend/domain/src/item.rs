use std::collections::BTreeSet;
use std::time::Duration;

use plumage_kernel::{ItemKind, ItemName, PlumeName, Tag, UnixMillis};

use plumage_kernel::Title;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Task {
    Work,
    Verify(ItemName),
}

impl Task {
    pub fn kind(&self) -> ItemKind {
        match self {
            Task::Work => ItemKind::Work,
            Task::Verify(_) => ItemKind::Verification,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Claim {
    pub plume: PlumeName,
    pub claimed_at: UnixMillis,
    pub renewed_at: UnixMillis,
    pub expires_at: UnixMillis,
}

impl Claim {
    fn is_live(&self, now: UnixMillis) -> bool {
        now < self.expires_at
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Completion {
    pub by: PlumeName,
    pub at: UnixMillis,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ItemState {
    Open,
    Claimed(Claim),
    Done(Completion),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Lease {
    pub ttl: Duration,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    pub name: ItemName,
    pub title: Title,
    pub task: Task,
    pub tags: BTreeSet<Tag>,
    pub added_at: UnixMillis,
    pub state: ItemState,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ClaimError {
    #[error("{by} holds this item")]
    ClaimedByOther { by: PlumeName },
    #[error("this item is done")]
    AlreadyDone,
    #[error("a plume cannot verify work it built")]
    OwnWork,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum HoldError {
    #[error("nobody holds this item")]
    NotClaimed,
    #[error("{by} holds this item")]
    ClaimedByOther { by: PlumeName },
    #[error("the claim lapsed before it was renewed")]
    LeaseExpired,
    #[error("this item is done")]
    AlreadyDone,
}

impl Item {
    pub fn new(
        name: ItemName,
        title: Title,
        task: Task,
        tags: BTreeSet<Tag>,
        added_at: UnixMillis,
    ) -> Self {
        Self {
            name,
            title,
            task,
            tags,
            added_at,
            state: ItemState::Open,
        }
    }

    pub fn state_at(&self, now: UnixMillis) -> ItemState {
        match &self.state {
            ItemState::Claimed(claim) if !claim.is_live(now) => ItemState::Open,
            ItemState::Open | ItemState::Claimed(_) | ItemState::Done(_) => self.state.clone(),
        }
    }

    pub fn builder(&self) -> Option<&PlumeName> {
        match &self.state {
            ItemState::Open => None,
            ItemState::Claimed(claim) => Some(&claim.plume),
            ItemState::Done(completion) => Some(&completion.by),
        }
    }

    pub fn claim(
        &self,
        plume: &PlumeName,
        now: UnixMillis,
        lease: Lease,
        builder_of_verified: Option<&PlumeName>,
    ) -> Result<Item, ClaimError> {
        if builder_of_verified == Some(plume) {
            return Err(ClaimError::OwnWork);
        }
        let claimed_at = match self.state_at(now) {
            ItemState::Open => now,
            ItemState::Claimed(claim) if &claim.plume == plume => claim.claimed_at,
            ItemState::Claimed(claim) => {
                return Err(ClaimError::ClaimedByOther { by: claim.plume });
            }
            ItemState::Done(_) => return Err(ClaimError::AlreadyDone),
        };
        Ok(self.with_state(ItemState::Claimed(Claim {
            plume: plume.clone(),
            claimed_at,
            renewed_at: now,
            expires_at: now.plus(lease.ttl),
        })))
    }

    pub fn renew(
        &self,
        plume: &PlumeName,
        now: UnixMillis,
        lease: Lease,
    ) -> Result<Item, HoldError> {
        let claim = self.held_by(plume, now)?;
        Ok(self.with_state(ItemState::Claimed(Claim {
            renewed_at: now,
            expires_at: now.plus(lease.ttl),
            ..claim.clone()
        })))
    }

    pub fn release(&self, plume: &PlumeName, now: UnixMillis) -> Result<Item, HoldError> {
        self.held_by(plume, now)?;
        Ok(self.with_state(ItemState::Open))
    }

    pub fn complete(&self, plume: &PlumeName, now: UnixMillis) -> Result<Item, HoldError> {
        self.held_by(plume, now)?;
        Ok(self.with_state(ItemState::Done(Completion {
            by: plume.clone(),
            at: now,
        })))
    }

    fn held_by(&self, plume: &PlumeName, now: UnixMillis) -> Result<&Claim, HoldError> {
        match &self.state {
            ItemState::Open => Err(HoldError::NotClaimed),
            ItemState::Done(_) => Err(HoldError::AlreadyDone),
            ItemState::Claimed(claim) if &claim.plume != plume => {
                if claim.is_live(now) {
                    Err(HoldError::ClaimedByOther {
                        by: claim.plume.clone(),
                    })
                } else {
                    Err(HoldError::NotClaimed)
                }
            }
            ItemState::Claimed(claim) if !claim.is_live(now) => Err(HoldError::LeaseExpired),
            ItemState::Claimed(claim) => Ok(claim),
        }
    }

    fn with_state(&self, state: ItemState) -> Item {
        Item {
            state,
            ..self.clone()
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::time::Duration;

    use plumage_kernel::{ItemKind, ItemName, PlumeName, UnixMillis};

    use super::{ClaimError, HoldError, Item, ItemState, Lease, Task};
    use plumage_kernel::Title;

    const LEASE: Lease = Lease {
        ttl: Duration::from_secs(60),
    };

    fn at(secs: i64) -> UnixMillis {
        UnixMillis::new(secs * 1000)
    }

    fn plume(name: &str) -> PlumeName {
        PlumeName::parse(name).unwrap()
    }

    fn work() -> Item {
        Item::new(
            ItemName::parse("token-rotation").unwrap(),
            Title::parse("Rotate plume tokens daily").unwrap(),
            Task::Work,
            BTreeSet::new(),
            at(0),
        )
    }

    #[test]
    fn task_kind_follows_the_task() {
        assert_eq!(Task::Work.kind(), ItemKind::Work);
        assert_eq!(
            Task::Verify(ItemName::parse("x").unwrap()).kind(),
            ItemKind::Verification
        );
    }

    #[test]
    fn claiming_an_open_item_starts_a_lease() {
        let claimed = work().claim(&plume("tawny"), at(10), LEASE, None).unwrap();

        let ItemState::Claimed(claim) = claimed.state else {
            panic!("expected a claim, got {:?}", claimed.state);
        };
        assert_eq!(claim.plume, plume("tawny"));
        assert_eq!(claim.claimed_at, at(10));
        assert_eq!(claim.expires_at, at(70));
    }

    #[test]
    fn a_live_claim_blocks_other_plumes() {
        let claimed = work().claim(&plume("tawny"), at(10), LEASE, None).unwrap();

        assert_eq!(
            claimed.claim(&plume("snowy"), at(69), LEASE, None),
            Err(ClaimError::ClaimedByOther { by: plume("tawny") })
        );
    }

    #[test]
    fn reclaiming_your_own_item_keeps_when_it_was_claimed() {
        let claimed = work().claim(&plume("tawny"), at(10), LEASE, None).unwrap();
        let again = claimed.claim(&plume("tawny"), at(30), LEASE, None).unwrap();

        let ItemState::Claimed(claim) = again.state else {
            panic!("expected a claim");
        };
        assert_eq!(claim.claimed_at, at(10));
        assert_eq!(claim.expires_at, at(90));
    }

    #[test]
    fn an_expired_claim_reads_as_open_and_can_be_taken() {
        let claimed = work().claim(&plume("tawny"), at(10), LEASE, None).unwrap();

        assert_eq!(claimed.state_at(at(70)), ItemState::Open);
        assert!(claimed.claim(&plume("snowy"), at(70), LEASE, None).is_ok());
    }

    #[test]
    fn done_items_cannot_be_claimed() {
        let done = work()
            .claim(&plume("tawny"), at(10), LEASE, None)
            .unwrap()
            .complete(&plume("tawny"), at(20))
            .unwrap();

        assert_eq!(
            done.claim(&plume("snowy"), at(30), LEASE, None),
            Err(ClaimError::AlreadyDone)
        );
        assert_eq!(done.builder(), Some(&plume("tawny")));
    }

    #[test]
    fn nobody_verifies_their_own_work() {
        assert_eq!(
            work().claim(&plume("tawny"), at(10), LEASE, Some(&plume("tawny"))),
            Err(ClaimError::OwnWork)
        );
        assert!(
            work()
                .claim(&plume("snowy"), at(10), LEASE, Some(&plume("tawny")))
                .is_ok()
        );
    }

    #[test]
    fn renewing_extends_the_lease() {
        let claimed = work().claim(&plume("tawny"), at(10), LEASE, None).unwrap();
        let renewed = claimed.renew(&plume("tawny"), at(50), LEASE).unwrap();

        assert_eq!(renewed.builder(), Some(&plume("tawny")));
        assert_eq!(renewed.state_at(at(100)), renewed.state);
    }

    #[test]
    fn renewing_after_the_lease_lapsed_fails() {
        let claimed = work().claim(&plume("tawny"), at(10), LEASE, None).unwrap();

        assert_eq!(
            claimed.renew(&plume("tawny"), at(70), LEASE),
            Err(HoldError::LeaseExpired)
        );
    }

    #[test]
    fn holding_needs_a_claim() {
        assert_eq!(
            work().renew(&plume("tawny"), at(1), LEASE),
            Err(HoldError::NotClaimed)
        );
        let claimed = work().claim(&plume("tawny"), at(10), LEASE, None).unwrap();
        assert_eq!(
            claimed.complete(&plume("snowy"), at(20)),
            Err(HoldError::ClaimedByOther { by: plume("tawny") })
        );
        assert_eq!(
            claimed.release(&plume("snowy"), at(80)),
            Err(HoldError::NotClaimed)
        );
    }

    #[test]
    fn done_items_cannot_be_held() {
        let done = work()
            .claim(&plume("tawny"), at(10), LEASE, None)
            .unwrap()
            .complete(&plume("tawny"), at(20))
            .unwrap();

        assert_eq!(
            done.release(&plume("tawny"), at(21)),
            Err(HoldError::AlreadyDone)
        );
    }

    #[test]
    fn releasing_reopens_the_item() {
        let claimed = work().claim(&plume("tawny"), at(10), LEASE, None).unwrap();

        assert_eq!(
            claimed.release(&plume("tawny"), at(20)).map(|i| i.state),
            Ok(ItemState::Open)
        );
    }
}
