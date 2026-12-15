use std::collections::{BTreeMap, BTreeSet};

use plumage_kernel::{ItemName, PlumeName, RepoName, Tag, UnixMillis};

use crate::{ClaimError, Item, ItemState, Lease, Task};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Assignee {
    pub plume: PlumeName,
    pub repo: RepoName,
    pub tags: BTreeSet<Tag>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum TagMatch {
    Shared,
    Unshared,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum TaskOrder {
    Verification,
    NewWork,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Rank {
    tags: TagMatch,
    task: TaskOrder,
    added_at: UnixMillis,
    name: ItemName,
}

impl Rank {
    fn of(item: &Item, assignee: &Assignee) -> Self {
        Self {
            tags: if item.tags.is_disjoint(&assignee.tags) {
                TagMatch::Unshared
            } else {
                TagMatch::Shared
            },
            task: match item.task {
                Task::Verify(_) => TaskOrder::Verification,
                Task::Work => TaskOrder::NewWork,
            },
            added_at: item.added_at,
            name: item.name.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Offer {
    pub rank: Rank,
    pub claimed: Item,
}

#[derive(Debug, Clone)]
pub struct Backlog<'a> {
    items: BTreeMap<&'a ItemName, &'a Item>,
    now: UnixMillis,
}

impl<'a> Backlog<'a> {
    pub fn new(items: impl IntoIterator<Item = &'a Item>, now: UnixMillis) -> Self {
        Self {
            items: items.into_iter().map(|item| (&item.name, item)).collect(),
            now,
        }
    }

    pub fn held_by(&self, plume: &PlumeName) -> Option<&'a Item> {
        self.items
            .values()
            .filter_map(|item| match item.state_at(self.now) {
                ItemState::Claimed(claim) if &claim.plume == plume => {
                    Some((claim.claimed_at, *item))
                }
                ItemState::Open | ItemState::Claimed(_) | ItemState::Done(_) => None,
            })
            .min_by_key(|(claimed_at, _)| *claimed_at)
            .map(|(_, item)| item)
    }

    pub fn offer(&self, item: &Item, assignee: &Assignee, lease: Lease) -> Option<Offer> {
        let verified = match &item.task {
            Task::Work => None,
            Task::Verify(work) => Some(self.done(work)?),
        };
        let repo = item
            .brief
            .repo
            .as_ref()
            .or_else(|| verified.and_then(|work| work.brief.repo.as_ref()));
        let waiting = item
            .links
            .needs
            .iter()
            .any(|need| self.done(need).is_none());
        if item.state_at(self.now) != ItemState::Open
            || repo != Some(&assignee.repo)
            || waiting
            || item.given_up_by.contains(&assignee.plume)
        {
            return None;
        }
        let builder = verified.and_then(Item::builder);
        match item.claim(&assignee.plume, self.now, lease, builder) {
            Ok(claimed) => Some(Offer {
                rank: Rank::of(item, assignee),
                claimed,
            }),
            Err(
                ClaimError::OwnWork | ClaimError::AlreadyDone | ClaimError::ClaimedByOther { .. },
            ) => None,
        }
    }

    fn done(&self, name: &ItemName) -> Option<&'a Item> {
        self.items
            .get(name)
            .copied()
            .filter(|item| matches!(item.state, ItemState::Done(_)))
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use plumage_kernel::{
        ItemName, Outcome, PlumeName, ReleaseReason, RepoName, Title, UnixMillis,
    };

    use super::{Assignee, Backlog};
    use crate::{Brief, Item, Lease, Links, Task};

    const LEASE: Lease = Lease {
        ttl: Duration::from_secs(60),
    };
    const NOW: UnixMillis = UnixMillis::new(1_000_000);

    fn plume(raw: &str) -> PlumeName {
        PlumeName::parse(raw).unwrap()
    }

    fn name(raw: &str) -> ItemName {
        ItemName::parse(raw).unwrap()
    }

    fn repo(raw: &str) -> RepoName {
        RepoName::parse(raw).unwrap()
    }

    fn assignee(tags: &[&str]) -> Assignee {
        Assignee {
            plume: plume("tawny"),
            repo: repo("plumage"),
            tags: tags.iter().map(|raw| raw.parse().unwrap()).collect(),
        }
    }

    fn work(raw: &str, added_at: i64) -> Item {
        Item::new(
            name(raw),
            Title::parse("Rotate plume tokens daily").unwrap(),
            Task::Work,
            [].into(),
            Brief {
                outcome: Some(Outcome::parse("No token lives longer than a day.").unwrap()),
                repo: Some(repo("plumage")),
                ..Brief::default()
            },
            Links::default(),
            UnixMillis::new(added_at),
        )
        .unwrap()
    }

    fn check_of(raw: &str, work: &str, added_at: i64) -> Item {
        Item {
            task: Task::Verify(name(work)),
            brief: Brief::default(),
            ..self::work(raw, added_at)
        }
    }

    fn tagged(item: Item, tags: &[&str]) -> Item {
        Item {
            tags: tags.iter().map(|raw| raw.parse().unwrap()).collect(),
            ..item
        }
    }

    fn held(item: &Item, who: &str, since: i64) -> Item {
        item.claim(&plume(who), UnixMillis::new(since), LEASE, None)
            .unwrap()
    }

    fn done(item: &Item, who: &str) -> Item {
        held(item, who, NOW.get())
            .complete(&plume(who), NOW)
            .unwrap()
    }

    fn offered(items: &[Item], assignee: &Assignee) -> Vec<String> {
        let backlog = Backlog::new(items, NOW);
        let mut offers: Vec<_> = items
            .iter()
            .filter_map(|item| backlog.offer(item, assignee, LEASE))
            .collect();
        offers.sort_by(|a, b| a.rank.cmp(&b.rank));
        offers
            .iter()
            .map(|offer| offer.claimed.name.to_string())
            .collect()
    }

    #[test]
    fn tags_come_first_then_verifications_then_age_then_name() {
        let built = done(&work("built", 0), "snowy");
        let items = [
            built,
            work("work-old", 1),
            work("work-new-b", 9),
            work("work-new-a", 9),
            check_of("check-plain", "built", 8),
            tagged(work("work-auth-old", 5), &["auth", "gui"]),
            tagged(work("work-auth-new", 7), &["auth"]),
            tagged(check_of("check-auth", "built", 8), &["auth"]),
            tagged(work("work-gui", 0), &["gui"]),
        ];

        assert_eq!(
            offered(&items, &assignee(&["auth", "db"])),
            [
                "check-auth",
                "work-auth-old",
                "work-auth-new",
                "check-plain",
                "work-gui",
                "work-old",
                "work-new-a",
                "work-new-b",
            ]
        );
        assert_eq!(
            offered(&items, &assignee(&[])),
            [
                "check-auth",
                "check-plain",
                "work-gui",
                "work-old",
                "work-auth-old",
                "work-auth-new",
                "work-new-a",
                "work-new-b",
            ]
        );
    }

    #[test]
    fn an_offer_is_a_claim_on_a_fresh_lease() {
        let open = work("x", 0);
        let offer = Backlog::new([&open], NOW)
            .offer(&open, &assignee(&[]), LEASE)
            .unwrap();

        assert_eq!(offer.claimed, held(&open, "tawny", NOW.get()));
    }

    #[test]
    fn only_open_or_lapsed_items_are_offered() {
        let lapsed = NOW.get() - 60_000;
        let items = [
            work("open", 0),
            done(&work("done", 0), "snowy"),
            held(&work("live", 0), "snowy", lapsed + 1),
            held(&work("lapsed", 1), "snowy", lapsed),
            held(&work("own-live", 1), "tawny", lapsed + 1),
            held(&work("own-lapsed", 2), "tawny", lapsed),
        ];

        assert_eq!(
            offered(&items, &assignee(&[])),
            ["open", "lapsed", "own-lapsed"]
        );
    }

    #[test]
    fn items_must_be_in_the_plumes_repo() {
        let in_repo = |item: Item, repo| Item {
            brief: Brief {
                repo,
                ..item.brief.clone()
            },
            ..item
        };
        let items = [
            work("here", 0),
            in_repo(work("elsewhere", 0), Some(repo("ninox"))),
            in_repo(work("nowhere", 0), None),
        ];

        assert_eq!(offered(&items, &assignee(&[])), ["here"]);
    }

    #[test]
    fn a_verification_without_a_repo_is_in_its_works_repo() {
        let in_repo = |item: Item, repo| Item {
            brief: Brief {
                repo,
                ..item.brief.clone()
            },
            ..item
        };
        let items = [
            done(&work("here", 0), "snowy"),
            done(&in_repo(work("elsewhere", 0), Some(repo("ninox"))), "snowy"),
            done(&in_repo(work("nowhere", 0), None), "snowy"),
            check_of("check-here", "here", 1),
            check_of("check-elsewhere", "elsewhere", 1),
            check_of("check-nowhere", "nowhere", 1),
            in_repo(
                check_of("moved-here", "elsewhere", 2),
                Some(repo("plumage")),
            ),
            in_repo(check_of("moved-away", "here", 2), Some(repo("ninox"))),
        ];

        assert_eq!(
            offered(&items, &assignee(&[])),
            ["check-here", "moved-here"]
        );
    }

    #[test]
    fn a_verification_waits_for_its_work_and_never_goes_to_the_builder() {
        let items = [
            held(&work("in-progress", 0), "snowy", NOW.get()),
            done(&work("by-tawny", 0), "tawny"),
            done(&work("by-snowy", 0), "snowy"),
            check_of("check-in-progress", "in-progress", 1),
            check_of("check-by-tawny", "by-tawny", 1),
            check_of("check-by-snowy", "by-snowy", 1),
            check_of("check-missing", "missing", 1),
        ];

        assert_eq!(offered(&items, &assignee(&[])), ["check-by-snowy"]);
    }

    #[test]
    fn items_wait_until_everything_they_need_is_done() {
        let needing = |raw, needs: &[&str]| Item {
            links: Links {
                needs: needs.iter().map(|raw| name(raw)).collect(),
                ..Links::default()
            },
            ..work(raw, 1)
        };
        let items = [
            done(&work("finished", 0), "snowy"),
            held(&work("started", 0), "snowy", NOW.get()),
            needing("ready", &["finished"]),
            needing("half-ready", &["finished", "started"]),
            needing("lost", &["missing"]),
        ];

        assert_eq!(offered(&items, &assignee(&[])), ["ready"]);
    }

    #[test]
    fn an_item_is_not_offered_again_to_a_plume_that_gave_it_up() {
        let given_back = |raw, who: &str, reason| {
            held(&work(raw, 0), who, NOW.get())
                .release(&plume(who), NOW, reason)
                .unwrap()
        };
        let items = [
            given_back("a-given-up", "tawny", ReleaseReason::GaveUp),
            given_back("b-by-snowy", "snowy", ReleaseReason::GaveUp),
            given_back("c-no-workspace", "tawny", ReleaseReason::WorkspaceFailed),
            given_back("d-split", "tawny", ReleaseReason::Split),
            given_back("e-asked", "tawny", ReleaseReason::AskedQuestion),
        ];

        assert_eq!(
            offered(&items, &assignee(&[])),
            ["b-by-snowy", "c-no-workspace", "d-split", "e-asked"]
        );
    }

    #[test]
    fn the_item_held_longest_is_the_one_a_plume_holds() {
        let lapsed = NOW.get() - 60_000;
        let items = [
            held(&work("a-lapsed", 0), "tawny", lapsed),
            held(&work("b-later", 0), "tawny", lapsed + 2),
            held(&work("c-first", 0), "tawny", lapsed + 1),
            held(&work("d-other", 0), "snowy", lapsed + 1),
        ];
        let backlog = Backlog::new(&items, NOW);

        assert_eq!(
            backlog.held_by(&plume("tawny")).map(|item| &item.name),
            Some(&name("c-first"))
        );
        assert_eq!(backlog.held_by(&plume("barn")), None);
    }
}
