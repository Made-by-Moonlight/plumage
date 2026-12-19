use std::collections::{BTreeMap, BTreeSet};

use plumage_kernel::{
    CommitId, ItemName, PlumeName, Prose, RepoName, Tag, Title, UnixMillis, Verdict,
};

use crate::{
    Brief, ClaimError, Item, ItemState, Lease, Links, ProgressEntry, ProgressNote, Task, WorkResult,
};

pub const MOST_REWORKS: usize = 3;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Assignee {
    pub plume: PlumeName,
    pub repos: BTreeSet<RepoName>,
    pub tags: BTreeSet<Tag>,
    pub explains_questions: bool,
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum ExplainOrder {
    Own,
    Others,
    Nothing,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Rank {
    explain: ExplainOrder,
    tags: TagMatch,
    task: TaskOrder,
    added_at: UnixMillis,
    name: ItemName,
}

impl Rank {
    fn of(item: &Item, assignee: &Assignee) -> Self {
        Self {
            explain: match &item.to_explain {
                None => ExplainOrder::Nothing,
                Some(question) if question.asked_by() == &assignee.plume => ExplainOrder::Own,
                Some(_) => ExplainOrder::Others,
            },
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
                ItemState::Open
                | ItemState::Waiting(_)
                | ItemState::Claimed(_)
                | ItemState::Done(_) => None,
            })
            .min_by_key(|(claimed_at, _)| *claimed_at)
            .map(|(_, item)| item)
    }

    pub fn offer(&self, item: &Item, assignee: &Assignee, lease: Lease) -> Option<Offer> {
        if let Task::Verify(work) = &item.task {
            self.done(work)?;
        }
        let in_reach = self
            .repos_needed(item)
            .is_some_and(|needed| needed.is_subset(&assignee.repos));
        let waiting = item.links.needs.iter().any(|need| !self.is_finished(need));
        if item.state_at(self.now) != ItemState::Open
            || !in_reach
            || waiting
            || (item.to_explain.is_some() && !assignee.explains_questions)
            || item.given_up_by.contains(&assignee.plume)
            || self.has_judged_chain_of(item, &assignee.plume)
        {
            return None;
        }
        let builders = self.builders_of_verified(item);
        match item.claim(&assignee.plume, self.now, lease, &builders) {
            Ok(claimed) => Some(Offer {
                rank: Rank::of(item, assignee),
                claimed,
            }),
            Err(
                ClaimError::OwnWork
                | ClaimError::AlreadyDone
                | ClaimError::NeedsPerson
                | ClaimError::AwaitsAnswer { .. }
                | ClaimError::Withdrawn { .. }
                | ClaimError::ClaimedByOther { .. },
            ) => None,
        }
    }

    pub fn repo_of(&self, item: &'a Item) -> Option<&'a RepoName> {
        item.brief.repo.as_ref().or_else(|| match &item.task {
            Task::Work => None,
            Task::Verify(work) => self.items.get(work)?.brief.repo.as_ref(),
        })
    }

    pub fn repos_needed(&self, item: &'a Item) -> Option<BTreeSet<RepoName>> {
        let mut needed = item.brief.reads.clone();
        needed.insert(self.repo_of(item)?.clone());
        Some(needed)
    }

    fn done(&self, name: &ItemName) -> Option<&'a Item> {
        self.items
            .get(name)
            .copied()
            .filter(|item| matches!(item.state, ItemState::Done(_)))
    }

    fn verifications_of(&self, work: &'a ItemName) -> impl Iterator<Item = &'a Item> + '_ {
        let checks = move |item: &&Item| matches!(&item.task, Task::Verify(name) if name == work);
        self.items.values().copied().filter(checks)
    }

    fn work_put_right_by(&self, item: &'a Item) -> Option<&'a Item> {
        let named = self.items.get(item.links.reworks.as_ref()?).copied()?;
        match &named.task {
            Task::Work => Some(named),
            Task::Verify(work) => self.items.get(work).copied(),
        }
    }

    fn reworks_of(&self, work: &'a ItemName) -> impl Iterator<Item = &'a Item> + '_ {
        self.items.values().copied().filter(move |item| {
            self.work_put_right_by(item)
                .is_some_and(|before| &before.name == work)
        })
    }

    fn chain_from(&self, work: &'a Item) -> impl Iterator<Item = &'a Item> + '_ {
        std::iter::successors(Some(work), |item| self.work_put_right_by(item))
            .take(self.items.len())
    }

    pub fn is_finished(&self, name: &ItemName) -> bool {
        let Some((name, item)) = self.items.get_key_value(name) else {
            return false;
        };
        let ItemState::Done(done) = &item.state else {
            return false;
        };
        match &item.task {
            Task::Work => {
                let mut reworks = self.reworks_of(name).peekable();
                if reworks.peek().is_some() {
                    return reworks.all(|rework| self.is_finished(&rework.name));
                }
                let verdicts: BTreeSet<bool> = self
                    .verifications_of(name)
                    .filter_map(verdict_on)
                    .map(|verdict| verdict == Verdict::Pass)
                    .collect();
                verdicts == [true].into()
            }
            Task::Verify(work) => match done.verdict {
                Some(Verdict::Pass) => true,
                Some(Verdict::Fail) => self.is_finished(work),
                None => false,
            },
        }
    }

    fn has_judged_chain_of(&self, rework: &Item, plume: &PlumeName) -> bool {
        self.items
            .get(&rework.name)
            .and_then(|rework| self.work_put_right_by(rework))
            .is_some_and(|before| {
                self.chain_from(before)
                    .flat_map(|work| self.verifications_of(&work.name))
                    .any(|check| matches!(&check.state, ItemState::Done(done) if &done.by == plume))
            })
    }

    fn first_in_chain(&self, work: &'a Item) -> &'a ItemName {
        self.chain_from(work)
            .last()
            .map_or(&work.name, |first| &first.name)
    }

    pub fn builders(&self, work: &ItemName) -> BTreeSet<PlumeName> {
        let Some(first) = self.items.get(work).map(|work| self.first_in_chain(work)) else {
            return BTreeSet::new();
        };
        self.items
            .values()
            .filter(|item| matches!(item.task, Task::Work) && self.first_in_chain(item) == first)
            .flat_map(|item| item.builders())
            .cloned()
            .collect()
    }

    pub fn builders_of_verified(&self, item: &Item) -> BTreeSet<PlumeName> {
        match &item.task {
            Task::Work => BTreeSet::new(),
            Task::Verify(work) => self.builders(work),
        }
    }

    pub fn latest_verification_of(&self, work: &ItemName) -> Option<&'a ItemName> {
        let (work, _) = self.items.get_key_value(work)?;
        self.verifications_of(work)
            .max_by_key(|item| item.added_at)
            .map(|item| &item.name)
    }

    pub fn latest_rework_of(&self, work: &ItemName) -> Option<&'a ItemName> {
        let (work, _) = self.items.get_key_value(work)?;
        self.reworks_of(work)
            .max_by_key(|item| item.added_at)
            .map(|item| &item.name)
    }

    fn first_free(&self, name: impl Fn(u32) -> ItemName, from: u32) -> ItemName {
        (from..u32::MAX)
            .map(&name)
            .find(|name| !self.items.contains_key(name))
            .unwrap_or_else(|| name(u32::MAX))
    }

    pub fn verification_for(&self, built: &Item, commit: Option<&CommitId>) -> Item {
        let waiting = self.items.get_key_value(&built.name).and_then(|(name, _)| {
            self.verifications_of(name)
                .find(|item| !matches!(item.state, ItemState::Done(_)))
        });
        if let Some(waiting) = waiting {
            let mut waiting = waiting.clone();
            waiting.brief.base_commit = commit.cloned();
            return waiting;
        }
        Item {
            name: self.first_free(|number| ItemName::for_verification(&built.name, number), 1),
            title: titled("Verify: ", &built.title),
            task: Task::Verify(built.name.clone()),
            tags: built.tags.clone(),
            brief: Brief {
                repo: built.brief.repo.clone(),
                base_commit: commit.cloned(),
                reads: built.brief.reads.clone(),
                ..Brief::default()
            },
            links: Links::default(),
            added_at: self.now,
            state: ItemState::Open,
            given_up_by: BTreeSet::new(),
            built_by: BTreeSet::new(),
            needs_person: false,
            to_explain: None,
            withdrawn: None,
            claimed_before: false,
        }
    }

    pub fn rework_for(
        &self,
        failed: &Item,
        verification: &ItemName,
        judged: &WorkResult,
        by: &PlumeName,
    ) -> (Item, ProgressEntry) {
        let judged_what = format!(
            "{by} judged {} for {verification}, and it failed.",
            failed.name
        );
        let entry = ProgressEntry {
            by: by.clone(),
            at: self.now,
            note: ProgressNote {
                done: Prose::parse(&judged_what).unwrap_or_else(|_too_long| judged.summary.clone()),
                learned: Some(judged.summary.clone()),
                left: None,
                branch: None,
                commit: judged.final_commit.clone(),
            },
        };
        let known = self.items.get(&failed.name).copied();
        let under_way = known.and_then(|known| {
            self.reworks_of(&known.name)
                .find(|item| !matches!(item.state, ItemState::Done(_)))
        });
        if let Some(under_way) = under_way {
            return (under_way.clone(), entry);
        }
        let chain: Vec<&Item> = known
            .into_iter()
            .flat_map(|it| self.chain_from(it))
            .collect();
        let first = chain.last().copied().unwrap_or(failed);
        let reworks_so_far = chain.len().saturating_sub(1);
        let number = u32::try_from(chain.len()).unwrap_or(u32::MAX).max(1);
        let rework = Item {
            name: self.first_free(|number| ItemName::for_rework(&first.name, number), number),
            title: titled("Rework: ", &first.title),
            task: Task::Work,
            tags: failed.tags.clone(),
            brief: Brief {
                base_commit: judged.final_commit.clone(),
                ..failed.brief.clone()
            },
            links: Links {
                reworks: Some(failed.name.clone()),
                ..failed.links.clone()
            },
            added_at: self.now,
            state: ItemState::Open,
            given_up_by: BTreeSet::new(),
            built_by: BTreeSet::new(),
            needs_person: reworks_so_far >= MOST_REWORKS,
            to_explain: None,
            withdrawn: None,
            claimed_before: false,
        };
        (rework, entry)
    }
}

fn verdict_on(item: &Item) -> Option<Verdict> {
    match &item.state {
        ItemState::Done(done) => done.verdict,
        ItemState::Open | ItemState::Waiting(_) | ItemState::Claimed(_) => None,
    }
}

fn titled(prefix: &str, title: &Title) -> Title {
    Title::parse(&format!("{prefix}{}", title.as_str())).unwrap_or_else(|_too_long| title.clone())
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::time::Duration;

    use plumage_kernel::{
        CommitId, ItemName, Outcome, PlumeName, Prose, ReleaseReason, RepoName, Title, UnixMillis,
        Verdict,
    };

    use super::{Assignee, Backlog, MOST_REWORKS};
    use crate::{
        Brief, Completion, Item, ItemState, Lease, Links, ProgressEntry, Task, WorkResult,
    };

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
            repos: [repo("plumage")].into(),
            tags: tags.iter().map(|raw| raw.parse().unwrap()).collect(),
            explains_questions: true,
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
        item.claim(&plume(who), UnixMillis::new(since), LEASE, &BTreeSet::new())
            .unwrap()
    }

    fn closed(item: &Item, who: &str, verdict: Option<Verdict>) -> Item {
        Item {
            state: ItemState::Done(Completion {
                by: plume(who),
                at: NOW,
                verdict,
            }),
            ..item.clone()
        }
    }

    fn done(item: &Item, who: &str) -> Item {
        closed(item, who, None)
    }

    fn judged(raw: &str, work: &str, verdict: Verdict) -> Item {
        closed(&check_of(raw, work, 1), "barn", Some(verdict))
    }

    fn needing(raw: &str, needs: &[&str]) -> Item {
        Item {
            links: Links {
                needs: needs.iter().map(|raw| name(raw)).collect(),
                ..Links::default()
            },
            ..work(raw, 1)
        }
    }

    fn rework(raw: &str, of: &str) -> Item {
        Item {
            links: Links {
                reworks: Some(name(of)),
                ..Links::default()
            },
            ..work(raw, 2)
        }
    }

    fn commit() -> CommitId {
        CommitId::parse(&"c".repeat(40)).unwrap()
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
    fn a_plume_is_offered_items_of_any_repo_its_roost_has_and_reads() {
        let with = |item: Item, own: &str, reads: &[&str]| Item {
            brief: Brief {
                repo: Some(repo(own)),
                reads: reads.iter().map(|one| repo(one)).collect(),
                ..item.brief.clone()
            },
            ..item
        };
        let items = [
            with(work("in-plumage", 0), "plumage", &[]),
            with(work("in-ninox", 1), "ninox", &[]),
            with(work("reads-ninox", 2), "plumage", &["ninox"]),
            with(work("reads-design", 3), "ninox", &["design"]),
            with(work("in-design", 4), "design", &[]),
        ];
        let roost = Assignee {
            repos: [repo("plumage"), repo("ninox")].into(),
            ..assignee(&[])
        };

        assert_eq!(
            offered(&items, &roost),
            ["in-plumage", "in-ninox", "reads-ninox"]
        );
        let backlog = Backlog::new(&items, NOW);
        assert_eq!(
            backlog.repos_needed(&items[3]),
            Some([repo("ninox"), repo("design")].into())
        );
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
    fn items_wait_until_everything_they_need_is_built_and_verified() {
        let items = [
            done(&work("finished", 0), "snowy"),
            judged("verify-finished", "finished", Verdict::Pass),
            done(&work("unseen", 0), "snowy"),
            done(&work("vague", 0), "snowy"),
            done(&check_of("verify-vague", "vague", 1), "barn"),
            done(&work("failed", 0), "snowy"),
            judged("verify-failed", "failed", Verdict::Fail),
            done(&work("doubted", 0), "snowy"),
            judged("verify-doubted", "doubted", Verdict::Pass),
            judged("verify-doubted-2", "doubted", Verdict::Fail),
            held(&work("started", 0), "snowy", NOW.get()),
            needing("ready", &["finished", "verify-finished"]),
            needing("half-ready", &["finished", "started"]),
            needing("lost", &["missing"]),
            needing("on-unseen", &["unseen"]),
            needing("on-vague", &["vague"]),
            needing("on-vague-check", &["verify-vague"]),
            needing("on-failed", &["failed"]),
            needing("on-failed-check", &["verify-failed"]),
            needing("on-doubted", &["doubted"]),
        ];

        assert_eq!(offered(&items, &assignee(&[])), ["ready"]);
    }

    #[test]
    fn what_needs_failed_work_waits_for_the_end_of_its_rework() {
        let mut items = vec![
            done(&work("x", 0), "snowy"),
            judged("verify-x", "x", Verdict::Fail),
            needing("on-x", &["x"]),
            needing("on-check", &["verify-x"]),
        ];
        let waiting = |items: &[Item]| {
            let backlog = Backlog::new(items, NOW);
            assert_eq!(
                backlog.is_finished(&name("x")),
                backlog.is_finished(&name("verify-x"))
            );
            !backlog.is_finished(&name("x"))
        };
        assert!(waiting(&items));

        items.push(done(&rework("x-rework-1", "x"), "snowy"));
        assert!(waiting(&items));
        items.push(judged("verify-x-rework-1", "x-rework-1", Verdict::Fail));
        assert!(waiting(&items));
        items.push(done(&rework("x-rework-2", "x-rework-1"), "snowy"));
        assert!(waiting(&items));
        items.push(judged("verify-x-rework-2", "x-rework-2", Verdict::Pass));
        assert!(!waiting(&items));
        assert_eq!(offered(&items, &assignee(&[])), ["on-check", "on-x"]);

        items.push(rework("by-hand", "verify-x"));
        assert!(waiting(&items), "a link to the verification counts too");
    }

    #[test]
    fn nobody_verifies_a_chain_they_built_any_part_of() {
        let helped = Item {
            built_by: [plume("owl")].into(),
            ..done(&work("x", 0), "tawny")
        };
        let items = [
            helped,
            judged("verify-x", "x", Verdict::Fail),
            done(&rework("x-rework-1", "x"), "snowy"),
            judged("verify-x-rework-1", "x-rework-1", Verdict::Fail),
            done(&rework("x-rework-2", "x-rework-1"), "heron"),
            check_of("verify-x-rework-2", "x-rework-2", 3),
        ];
        assert_eq!(offered(&items, &assignee(&[])), Vec::<String>::new());
        let backlog = Backlog::new(&items, NOW);
        for part in ["x", "x-rework-1", "x-rework-2"] {
            assert_eq!(
                backlog.builders(&name(part)),
                ["tawny", "owl", "snowy", "heron"].map(plume).into(),
                "{part}"
            );
        }

        let barn = Assignee {
            plume: plume("barn"),
            ..assignee(&[])
        };
        assert_eq!(offered(&items, &barn), ["verify-x-rework-2"]);
    }

    #[test]
    fn two_plumes_are_enough_because_a_judge_is_not_offered_the_rework() {
        let judge = assignee(&[]);
        let builder = Assignee {
            plume: plume("snowy"),
            ..assignee(&[])
        };
        let failed_by = |raw: &str, work: &str| {
            let check = check_of(raw, work, 1);
            closed(&check, judge.plume.as_str(), Some(Verdict::Fail))
        };
        let mut items = vec![
            done(&work("x", 0), "snowy"),
            failed_by("verify-x", "x"),
            rework("x-rework-1", "x"),
        ];
        assert_eq!(offered(&items, &judge), [] as [&str; 0]);
        assert_eq!(offered(&items, &builder), ["x-rework-1"]);

        items.pop();
        items.push(done(&rework("x-rework-1", "x"), "snowy"));
        items.push(check_of("verify-x-rework-1", "x-rework-1", 3));
        assert_eq!(offered(&items, &judge), ["verify-x-rework-1"]);
        assert_eq!(offered(&items, &builder), [] as [&str; 0]);

        items.pop();
        items.push(done(
            &check_of("verify-x-rework-1", "x-rework-1", 3),
            "barn",
        ));
        items.push(rework("x-rework-2", "x-rework-1"));
        assert_eq!(offered(&items, &judge), [] as [&str; 0]);
        assert_eq!(offered(&items, &builder), ["x-rework-2"]);
    }

    #[test]
    fn built_work_gets_one_verification_naming_its_commit() {
        let built = tagged(done(&work("x", 0), "tawny"), &["auth"]);
        let items = [built.clone(), done(&check_of("verify-x", "x", 1), "barn")];
        let new = Backlog::new(&items, NOW).verification_for(&built, Some(&commit()));
        assert_eq!(new.name, name("verify-x-2"), "a closed one is not reused");
        assert_eq!(new.task, Task::Verify(name("x")));
        assert_eq!(new.title.as_str(), "Verify: Rotate plume tokens daily");
        assert_eq!((&new.tags, new.added_at), (&built.tags, NOW));
        assert_eq!(new.brief.base_commit, Some(commit()));
        assert_eq!(new.brief.repo, built.brief.repo);
        assert_eq!(new.state, ItemState::Open);

        let by_hand = held(&check_of("look-at-x", "x", 1), "snowy", NOW.get());
        let items = [built.clone(), by_hand.clone()];
        let reused = Backlog::new(&items, NOW).verification_for(&built, Some(&commit()));
        assert_eq!(reused.brief.base_commit, Some(commit()));
        assert_eq!(
            Item {
                brief: by_hand.brief.clone(),
                ..reused
            },
            by_hand
        );
    }

    fn failing(items: &[Item], failed: &str) -> (Item, ProgressEntry) {
        let failed = items.iter().find(|item| item.name == name(failed)).unwrap();
        let judged = WorkResult {
            by: Some(plume("barn")),
            summary: Prose::parse("Old tokens still work.").unwrap(),
            final_commit: Some(commit()),
            checked: None,
        };
        Backlog::new(items, NOW).rework_for(failed, &name("verify-it"), &judged, &plume("barn"))
    }

    #[test]
    fn a_rework_starts_from_the_failed_work_with_the_reasons() {
        let mut original = tagged(needing("x", &["y"]), &["auth"]);
        original.brief.checks = vec!["just test".parse().unwrap()];
        let original = done(&original, "tawny");
        let (rework, entry) = failing(std::slice::from_ref(&original), "x");

        assert_eq!(rework.name, name("x-rework-1"));
        assert_eq!(rework.title.as_str(), "Rework: Rotate plume tokens daily");
        assert_eq!(
            (&rework.task, &rework.state),
            (&Task::Work, &ItemState::Open)
        );
        assert_eq!(rework.tags, original.tags);
        assert_eq!(rework.brief.outcome, original.brief.outcome);
        assert_eq!(rework.brief.checks, original.brief.checks);
        assert_eq!(rework.brief.base_commit, Some(commit()));
        assert_eq!(rework.links.reworks, Some(name("x")));
        assert_eq!(rework.links.needs, original.links.needs);
        assert!(!rework.needs_person);
        assert_eq!((entry.by, entry.at), (plume("barn"), NOW));
        assert_eq!(
            entry.note.learned.unwrap().as_str(),
            "Old tokens still work."
        );
        assert_eq!(entry.note.commit, Some(commit()));
    }

    #[test]
    fn a_second_failure_joins_the_rework_under_way() {
        let under_way = held(&rework("x-rework-1", "x"), "snowy", NOW.get());
        let items = [done(&work("x", 0), "tawny"), under_way.clone()];
        assert_eq!(failing(&items, "x").0, under_way);

        let items = [
            done(&work("x", 0), "tawny"),
            done(&under_way, "snowy"),
            work("x-rework-2", 0),
        ];
        assert_eq!(failing(&items, "x").0.name, name("x-rework-3"));
    }

    #[test]
    fn a_chain_of_reworks_ends_with_a_person() {
        let mut items = vec![done(&work("x", 0), "snowy")];
        let mut last = name("x");
        for number in 1..=MOST_REWORKS + 2 {
            let (rework, _) = failing(&items, last.as_str());
            assert_eq!(rework.name, name(&format!("x-rework-{number}")));
            assert_eq!(rework.needs_person, number > MOST_REWORKS);
            let alone = std::slice::from_ref(&rework);
            assert_eq!(
                offered(alone, &assignee(&[])).is_empty(),
                rework.needs_person
            );
            assert_eq!(offered(&[rework.allowed()], &assignee(&[])).len(), 1);
            last = rework.name.clone();
            items.push(done(&rework, "snowy"));
        }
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
