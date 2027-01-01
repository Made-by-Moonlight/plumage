use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use plumage_kernel::{
    CommitId, Craft, DesignWait, ItemName, MOST_REWORKS_TO_LAND, PlumeName, PlumePresence,
    PlumeRole, ProjectId, Prose, ROOST_SILENT, RepoName, ReworkReason, Tag, Title, UnixMillis,
    Verdict, VerifyAgainReason,
};

use crate::hold::still_failing;
use crate::{
    Brief, ClaimError, FailedVerdict, Item, ItemState, Lease, Links, Listing, ProgressEntry,
    ProgressNote, Task, Term, WorkResult,
};

pub const REWORKS_WITHOUT_ASKING: usize = 3;

pub const MOST_VERIFICATIONS: usize = 3;

pub const GIVING_UP_LASTS: Duration = Duration::from_hours(1);

pub const HELD_BACK_LASTS: Duration = Duration::from_mins(5);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RepoGap {
    NamesNone,
    Unserved(Vec<RepoName>),
    Busy { paused: bool },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Assignee {
    pub plume: PlumeName,
    pub repos: BTreeSet<RepoName>,
    pub tags: BTreeSet<Tag>,
    pub explains_questions: bool,
    pub craft: Option<Craft>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Urgency {
    Priority,
    Ordinary,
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
    urgency: Urgency,
    explain: ExplainOrder,
    tags: TagMatch,
    task: TaskOrder,
    added_at: UnixMillis,
    name: ItemName,
}

impl Rank {
    fn of(item: &Item, assignee: &Assignee, priority: bool) -> Self {
        Self {
            urgency: if priority {
                Urgency::Priority
            } else {
                Urgency::Ordinary
            },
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
    signed_off: BTreeSet<DesignWait>,
}

impl<'a> Backlog<'a> {
    pub fn new(items: impl IntoIterator<Item = &'a Item>, now: UnixMillis) -> Self {
        Self {
            items: items.into_iter().map(|item| (&item.name, item)).collect(),
            now,
            signed_off: BTreeSet::new(),
        }
    }

    #[must_use]
    pub fn with_signed_off(self, signed_off: BTreeSet<DesignWait>) -> Self {
        Self { signed_off, ..self }
    }

    pub fn awaits_design(&self, item: &Item) -> bool {
        item.links
            .design
            .as_ref()
            .is_some_and(|design| !self.signed_off.contains(design))
    }

    pub fn held_by(&self, plume: &PlumeName) -> Option<&'a Item> {
        self.items
            .values()
            .filter_map(|item| match item.state_at(self.now) {
                ItemState::Claimed(claim)
                    if &claim.plume == plume && claim.keeps_from_other_work() =>
                {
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
        let waiting = item.links.needs.iter().any(|need| !self.has_landed(need));
        if item.state_at(self.now) != ItemState::Open
            || !in_reach
            || waiting
            || self.awaits_design(item)
            || (item.to_explain.is_some() && !assignee.explains_questions)
            || self.skips_until(item, &assignee.plume).is_some()
        {
            return None;
        }
        match item.claim(&assignee.plume, self.now, lease) {
            Ok(claimed) => Some(Offer {
                rank: Rank::of(item, assignee, self.is_priority(item)),
                claimed: claimed.crafted_with(assignee.craft.as_ref()),
            }),
            Err(
                ClaimError::AlreadyDone
                | ClaimError::NeedsPerson
                | ClaimError::AwaitsAnswer { .. }
                | ClaimError::Withdrawn { .. }
                | ClaimError::Suspended { .. }
                | ClaimError::ClaimedByOther { .. },
            ) => None,
        }
    }

    fn is_priority(&self, item: &Item) -> bool {
        match &item.task {
            Task::Work => item.priority,
            Task::Verify(work) => {
                item.priority || self.items.get(work).is_some_and(|work| work.priority)
            }
        }
    }

    pub fn skips_until(&self, item: &Item, plume: &PlumeName) -> Option<UnixMillis> {
        let gave_up = self.skip_after_giving_up(item, plume);
        let held_back = self.skip_after_holding_back(item, plume);
        gave_up.into_iter().chain(held_back).max()
    }

    fn skip_after_giving_up(&self, item: &Item, plume: &PlumeName) -> Option<UnixMillis> {
        let gave_up_at = *item.given_up_by.get(plume)?;
        let gave_up_at = gave_up_at.plus(item.stood_still(gave_up_at, self.now));
        let until = gave_up_at.plus(GIVING_UP_LASTS);
        let needs_moved = item
            .links
            .needs
            .iter()
            .any(|need| self.moved_since(need, gave_up_at));
        (self.now < until && !needs_moved).then_some(until)
    }

    fn skip_after_holding_back(&self, item: &Item, plume: &PlumeName) -> Option<UnixMillis> {
        let held_at = *item.held_back_by.get(plume)?;
        let held_at = held_at.plus(item.stood_still(held_at, self.now));
        let until = held_at.plus(HELD_BACK_LASTS);
        let work_ended = self
            .items
            .values()
            .any(|other| matches!(&other.state, ItemState::Done(done) if done.at > held_at));
        (self.now < until && !work_ended).then_some(until)
    }

    #[must_use]
    pub fn in_progress(&self) -> Vec<ItemName> {
        self.items
            .values()
            .filter(|item| matches!(item.state_at(self.now), ItemState::Claimed(_)))
            .map(|item| item.name.clone())
            .collect()
    }

    #[must_use]
    pub fn as_skipping(&self, item: &Item) -> Item {
        let mut given_up_by = item.given_up_by.clone();
        given_up_by.retain(|plume, _| self.skip_after_giving_up(item, plume).is_some());
        for at in given_up_by.values_mut() {
            *at = at.plus(item.stood_still(*at, self.now));
        }
        let mut held_back_by = item.held_back_by.clone();
        held_back_by.retain(|plume, _| self.skip_after_holding_back(item, plume).is_some());
        for at in held_back_by.values_mut() {
            *at = at.plus(item.stood_still(*at, self.now));
        }
        Item {
            given_up_by,
            held_back_by,
            ..item.clone()
        }
    }

    fn moved_since(&self, need: &ItemName, since: UnixMillis) -> bool {
        let Some(need) = self.items.get(need).copied() else {
            return false;
        };
        let first = self.first_in_chain(need);
        let in_chain = |work: &'a Item| self.first_in_chain(work) == first;
        self.items.values().copied().any(|item| {
            let ours = match &item.task {
                Task::Work => in_chain(item),
                Task::Verify(work) => self.items.get(work).is_some_and(|work| in_chain(work)),
            };
            ours && matches!(&item.state, ItemState::Done(done) if done.at > since)
        })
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

    pub fn has_landed(&self, name: &ItemName) -> bool {
        self.is_finished(name) && !self.is_held_at_a_gate(name, &mut BTreeSet::new())
    }

    fn is_held_at_a_gate(&self, name: &'a ItemName, seen: &mut BTreeSet<&'a ItemName>) -> bool {
        let Some((name, item)) = self.items.get_key_value(name) else {
            return false;
        };
        if !seen.insert(name) {
            return false;
        }
        match &item.task {
            Task::Work => {
                let mut reworks = self.reworks_of(name).peekable();
                if reworks.peek().is_some() {
                    return reworks.any(|rework| self.is_held_at_a_gate(&rework.name, seen));
                }
                item.merge_wait.is_some()
            }
            Task::Verify(work) => self.is_held_at_a_gate(work, seen),
        }
    }

    pub fn is_given_up(&self, name: &ItemName) -> bool {
        self.is_given_up_seen(name, &mut BTreeSet::new())
    }

    fn is_given_up_seen(&self, name: &ItemName, seen: &mut BTreeSet<ItemName>) -> bool {
        let Some(item) = self.items.get(name) else {
            return false;
        };
        if !seen.insert(name.clone()) {
            return false;
        }
        match &item.task {
            Task::Work => {
                let reworks: Vec<&ItemName> =
                    self.reworks_of(name).map(|rework| &rework.name).collect();
                if reworks.is_empty() {
                    return item.withdrawn.is_some();
                }
                reworks
                    .into_iter()
                    .all(|rework| self.is_given_up_seen(rework, seen))
            }
            Task::Verify(work) => item.withdrawn.is_some() || self.is_given_up_seen(work, seen),
        }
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
                if item.withdrawn.is_some() {
                    return false;
                }
                let verdicts: BTreeSet<bool> = self
                    .verifications_of(name)
                    .filter_map(verdict_on)
                    .map(|verdict| verdict == Verdict::Pass)
                    .collect();
                verdicts == [true].into()
            }
            Task::Verify(_) if item.withdrawn.is_some() => false,
            Task::Verify(work) => match done.verdict {
                Some(Verdict::Pass) => true,
                Some(Verdict::Fail) => self.is_finished(work),
                None => false,
            },
        }
    }

    fn first_in_chain(&self, work: &'a Item) -> &'a ItemName {
        self.chain_from(work)
            .last()
            .map_or(&work.name, |first| &first.name)
    }

    pub fn with_what_followed(&self, name: &ItemName) -> BTreeSet<&'a ItemName> {
        let mut found = BTreeSet::new();
        let mut pending: Vec<&'a Item> = self
            .items
            .get_key_value(name)
            .map(|(_, item)| *item)
            .into_iter()
            .collect();
        while let Some(item) = pending.pop() {
            if !found.insert(&item.name) {
                continue;
            }
            pending.extend(self.verifications_of(&item.name));
            pending.extend(self.reworks_of(&item.name));
        }
        found
    }

    pub fn busy_repos(&self, presence: &[PlumePresence]) -> BTreeMap<RepoName, bool> {
        let mut busy: BTreeMap<RepoName, bool> = BTreeMap::new();
        for item in self.items.values().copied() {
            let ItemState::Claimed(claim) = item.state_at(self.now) else {
                continue;
            };
            if !claim.keeps_from_other_work() {
                continue;
            }
            let paused = matches!(claim.term, Term::Paused { .. });
            let needed = self.repos_needed(item).into_iter().flatten();
            let known = presence
                .iter()
                .filter(|seen| seen.plume == claim.plume)
                .flat_map(|seen| seen.repos.iter().cloned());
            for repo in needed.chain(known) {
                busy.entry(repo)
                    .and_modify(|all_paused| *all_paused &= paused)
                    .or_insert(paused);
            }
        }
        busy
    }

    pub fn free_repos(&self, presence: &[PlumePresence]) -> BTreeSet<RepoName> {
        let holding: BTreeSet<PlumeName> = self
            .items
            .values()
            .copied()
            .filter_map(|item| match item.state_at(self.now) {
                ItemState::Claimed(claim) => Some(claim.plume),
                ItemState::Open | ItemState::Waiting(_) | ItemState::Done(_) => None,
            })
            .collect();
        presence
            .iter()
            .filter(|seen| {
                seen.role == PlumeRole::Builder
                    && !holding.contains(&seen.plume)
                    && self.now.since(seen.asked_at) <= ROOST_SILENT
            })
            .flat_map(|seen| seen.repos.iter().cloned())
            .collect()
    }

    pub fn repo_gap(
        &self,
        item: &'a Item,
        asked: &BTreeMap<RepoName, UnixMillis>,
        busy: &BTreeMap<RepoName, bool>,
        free: &BTreeSet<RepoName>,
    ) -> Option<RepoGap> {
        if item.state_at(self.now) != ItemState::Open || item.withdrawn.is_some() {
            return None;
        }
        let Some(needed) = self.repos_needed(item) else {
            return Some(RepoGap::NamesNone);
        };
        let asked_lately = |repo: &RepoName| {
            asked
                .get(repo)
                .is_some_and(|at| self.now.since(*at) <= ROOST_SILENT)
        };
        let reachable = |repo: &RepoName| {
            (asked_lately(repo) && !busy.contains_key(repo)) || free.contains(repo)
        };
        if needed.iter().all(reachable) {
            return None;
        }
        let unserved: Vec<RepoName> = needed
            .iter()
            .filter(|repo| !asked_lately(repo) && !busy.contains_key(*repo))
            .cloned()
            .collect();
        if !unserved.is_empty() {
            return Some(RepoGap::Unserved(unserved));
        }
        let paused = needed
            .iter()
            .filter(|repo| !reachable(repo))
            .all(|repo| busy.get(repo).is_some_and(|all_paused| *all_paused));
        Some(RepoGap::Busy { paused })
    }

    pub fn withdrawn_behind(&self, need: &ItemName) -> Vec<&'a ItemName> {
        if self.is_finished(need) {
            return Vec::new();
        }
        let family = self.with_what_followed(need);
        family
            .into_iter()
            .filter(|name| {
                self.items
                    .get(*name)
                    .is_some_and(|item| item.withdrawn.is_some())
            })
            .collect()
    }

    pub fn withdrawn_by(&self, name: &ItemName) -> Option<&'a PlumeName> {
        let item = self.items.get(name)?;
        item.withdrawn.as_ref().map(|withdrawal| &withdrawal.by)
    }

    pub fn suspended_behind(&self, item: &Item) -> BTreeSet<(&'a ItemName, &'a ProjectId)> {
        if item.suspended.is_some() {
            return BTreeSet::new();
        }
        item.links
            .needs
            .iter()
            .filter(|need| !self.has_landed(need))
            .flat_map(|need| self.with_what_followed(need))
            .filter_map(|name| {
                let behind = self.items.get(name).copied()?;
                let idle = match behind.state_at(self.now) {
                    ItemState::Open | ItemState::Waiting(_) => behind.withdrawn.is_none(),
                    ItemState::Claimed(_) | ItemState::Done(_) => false,
                };
                (behind.suspended.is_some() && idle)
                    .then_some((name, behind.links.project.as_ref()?))
            })
            .collect()
    }

    pub fn has_passed_verification(&self, work: &ItemName) -> bool {
        self.items.get_key_value(work).is_some_and(|(name, _)| {
            self.verifications_of(name)
                .any(|item| verdict_on(item) == Some(Verdict::Pass))
        })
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
            level: built.level,
            priority: false,
            tags: built.tags.clone(),
            brief: Brief {
                repo: built.brief.repo.clone(),
                base_commit: commit.cloned(),
                reads: built.brief.reads.clone(),
                ..Brief::default()
            },
            links: Links {
                project: built.links.project.clone(),
                ..Links::default()
            },
            added_at: self.now,
            state: ItemState::Open,
            given_up_by: BTreeMap::new(),
            held_back_by: BTreeMap::new(),
            built_by: BTreeSet::new(),
            needs_person: false,
            to_explain: None,
            withdrawn: None,
            claimed_before: false,
            listing: Listing::Listed,
            first_claimed_at: None,
            worked: Some(Duration::ZERO),
            merge_wait: None,
            suspended: None,
        }
    }

    pub fn reworked_by(&self, rework: &ItemName) -> Option<&'a ItemName> {
        let rework = self.items.get(rework).copied()?;
        self.work_put_right_by(rework).map(|work| &work.name)
    }

    pub fn rework_for(
        &self,
        failed: &Item,
        verification: &ItemName,
        earlier: &[FailedVerdict<'_>],
        judged: &WorkResult,
        by: &PlumeName,
    ) -> (Item, ProgressEntry) {
        let judged_what = Prose::judged_and_failed(by, &failed.name, verification);
        let failing = judged
            .results
            .as_ref()
            .map(|results| still_failing(&failed.brief.judge, earlier, (verification, results)))
            .unwrap_or_default();
        let told = if failing.iter().any(|fault| fault.said.len() > 1) {
            Prose::judged_again(&judged.summary, &failing)
        } else {
            judged.summary.clone()
        };
        let entry = ProgressEntry {
            by: by.clone(),
            at: self.now,
            note: ProgressNote {
                done: Prose::parse(&judged_what).unwrap_or_else(|_too_long| judged.summary.clone()),
                learned: Some(told),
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
        let (rework, reworks_so_far) = self.next_rework(failed, judged.final_commit.clone());
        if reworks_so_far < REWORKS_WITHOUT_ASKING {
            return (rework, entry);
        }
        let verdicts = match earlier.last() {
            Some(earlier) => Prose::side_by_side(
                (earlier.verification, earlier.reasons),
                (verification, &judged.summary),
            ),
            None => judged.summary.clone(),
        };
        let waiting = rework.waiting_for_news(by, self.now, &failing, verdicts);
        (waiting, entry)
    }

    fn next_rework(&self, failed: &Item, base_commit: Option<CommitId>) -> (Item, usize) {
        let known = self.items.get(&failed.name).copied();
        let chain: Vec<&Item> = known
            .into_iter()
            .flat_map(|it| self.chain_from(it))
            .collect();
        let first = chain.last().copied().unwrap_or(failed);
        let reworks_so_far = chain
            .iter()
            .take(chain.len().saturating_sub(1))
            .filter(|rework| !self.opened_to_land(rework))
            .count();
        let number = u32::try_from(chain.len()).unwrap_or(u32::MAX).max(1);
        let rework = Item {
            name: self.first_free(|number| ItemName::for_rework(&first.name, number), number),
            title: titled("Rework: ", &first.title),
            task: Task::Work,
            level: failed.level,
            priority: failed.priority,
            tags: failed.tags.clone(),
            brief: Brief {
                base_commit,
                ..failed.brief.clone()
            },
            links: Links {
                reworks: Some(failed.name.clone()),
                ..failed.links.clone()
            },
            added_at: self.now,
            state: ItemState::Open,
            given_up_by: BTreeMap::new(),
            held_back_by: BTreeMap::new(),
            built_by: BTreeSet::new(),
            needs_person: false,
            to_explain: None,
            withdrawn: None,
            claimed_before: false,
            listing: Listing::Listed,
            first_claimed_at: None,
            worked: Some(Duration::ZERO),
            merge_wait: None,
            suspended: None,
        };
        (rework, reworks_so_far)
    }

    pub fn is_verified_and_not_reworked(&self, work: &ItemName) -> bool {
        let is_work = self
            .items
            .get(work)
            .is_some_and(|item| matches!(item.task, Task::Work));
        is_work && self.is_finished(work) && self.latest_rework_of(work).is_none()
    }

    pub fn reworks_listed(&self, work: &ItemName) -> Vec<&'a ItemName> {
        self.items
            .get_key_value(work)
            .map_or_else(Vec::new, |(work, _)| {
                self.reworks_of(work).map(|item| &item.name).collect()
            })
    }

    pub fn reworks_too_often(&self, work: &Item) -> bool {
        self.landing_tries(work) >= MOST_REWORKS_TO_LAND
    }

    pub fn landing_tries(&self, work: &Item) -> usize {
        self.chain_from(work)
            .take_while(|item| self.opened_to_land(item))
            .count()
    }

    fn opened_to_land(&self, rework: &Item) -> bool {
        self.work_put_right_by(rework)
            .and_then(|before| self.latest_verification_of(&before.name))
            .and_then(|verification| self.items.get(verification))
            .is_some_and(|verification| verdict_on(verification) == Some(Verdict::Pass))
    }

    pub fn rework_after(
        &self,
        verified: &Item,
        commit: &CommitId,
        reason: ReworkReason,
        why: &Prose,
        by: &PlumeName,
    ) -> (Item, ProgressEntry) {
        let (rework, _) = self.next_rework(verified, Some(commit.clone()));
        let entry = ProgressEntry {
            by: by.clone(),
            at: self.now,
            note: ProgressNote {
                learned: Some(why.clone()),
                ..Self::rework_note(commit, reason)
            },
        };
        (rework, entry)
    }

    pub fn verifications_listed(&self, work: &ItemName) -> Vec<&'a ItemName> {
        self.items
            .get_key_value(work)
            .map_or_else(Vec::new, |(work, _)| {
                self.verifications_of(work).map(|item| &item.name).collect()
            })
    }

    pub fn can_verify_again(&self, work: &ItemName) -> bool {
        let settled = self.items.get_key_value(work).is_some_and(|(work, _)| {
            self.verifications_of(work)
                .all(|item| matches!(item.state, ItemState::Done(_)))
        });
        settled && self.is_verified_and_not_reworked(work) && self.has_passed_verification(work)
    }

    pub fn verifies_too_often(&self, work: &ItemName) -> bool {
        self.verifications_listed(work).len() >= MOST_VERIFICATIONS
    }

    pub fn verification_again(
        &self,
        verified: &Item,
        commit: &CommitId,
        reason: VerifyAgainReason,
        by: &PlumeName,
    ) -> (Item, ProgressEntry) {
        let verification = self.verification_for(verified, Some(commit));
        let entry = ProgressEntry {
            by: by.clone(),
            at: self.now,
            note: Self::verify_again_note(commit, reason),
        };
        (verification, entry)
    }

    pub fn verify_again_note(commit: &CommitId, reason: VerifyAgainReason) -> ProgressNote {
        ProgressNote {
            done: Prose::verification_opened_again(reason, commit),
            learned: None,
            left: None,
            branch: None,
            commit: Some(commit.clone()),
        }
    }

    pub fn rework_note(commit: &CommitId, reason: ReworkReason) -> ProgressNote {
        ProgressNote {
            done: Prose::rework_opened(reason),
            learned: None,
            left: None,
            branch: None,
            commit: Some(commit.clone()),
        }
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

    use std::time::Duration;

    use plumage_kernel::{
        CommitId, Finding, GateKind, ItemName, Line, MergeWait, Outcome, PlumeName, PointResult,
        Prose, QuestionText, ReleaseReason, Remark, RepoName, Results, Settled, Stage, Title,
        UnixMillis, Verdict, Withdrawal,
    };

    use super::{Assignee, Backlog, GIVING_UP_LASTS, HELD_BACK_LASTS, REWORKS_WITHOUT_ASKING};
    use crate::{
        Brief, Completion, FailedVerdict, Item, ItemState, Lease, Links, ProgressEntry, Task,
        WorkResult,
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
            craft: None,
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
        item.claim(&plume(who), UnixMillis::new(since), LEASE)
            .unwrap()
    }

    fn closed(item: &Item, who: &str, verdict: Option<Verdict>) -> Item {
        Item {
            state: ItemState::Done(Completion {
                craft: None,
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
    fn priority_work_and_the_verification_of_it_come_before_everything_else() {
        let built = done(&work("built", 0), "snowy");
        let urgent = done(&work("urgent", 0), "snowy").at_priority(true);
        let items = [
            built,
            urgent,
            work("plain", 1),
            tagged(work("tagged", 1), &["auth"]),
            check_of("check-plain", "built", 2),
            check_of("check-urgent", "urgent", 9),
            work("work-urgent", 9).at_priority(true),
        ];

        assert_eq!(
            offered(&items, &assignee(&["auth"])),
            [
                "check-urgent",
                "work-urgent",
                "tagged",
                "check-plain",
                "plain"
            ]
        );
    }

    #[test]
    fn a_plume_holding_work_keeps_it_when_priority_work_appears() {
        let items = [
            held(&work("under-way", 5), "tawny", NOW.get()),
            work("urgent", 9).at_priority(true),
        ];

        let backlog = Backlog::new(&items, NOW);
        assert_eq!(
            backlog.held_by(&plume("tawny")).map(|item| &item.name),
            Some(&name("under-way"))
        );
    }

    #[test]
    fn reworks_keep_their_works_priority() {
        let urgent = work("urgent", 0).at_priority(true);
        let backlog = Backlog::new([&urgent], NOW);
        let verification = backlog.verification_for(&urgent, None);
        let judged = crate::WorkResult {
            by: Some(plume("snowy")),
            summary: Prose::parse("Missed a case.").unwrap(),
            final_commit: None,
            checked: None,
            results: None,
        };
        let (rework, _) =
            backlog.rework_for(&urgent, &verification.name, &[], &judged, &plume("snowy"));
        assert!(rework.priority);
    }

    #[test]
    fn an_item_awaiting_a_design_is_offered_only_once_it_is_signed_off() {
        let wait = plumage_kernel::DesignWait {
            project: plumage_kernel::ProjectId::parse("shop").unwrap(),
            name: Line::parse("checkout").unwrap(),
        };
        let waiting = Item {
            links: Links {
                design: Some(wait.clone()),
                ..Links::default()
            },
            ..work("waiting", 0)
        };
        let before = Backlog::new([&waiting], NOW);
        let after =
            Backlog::new([&waiting], NOW).with_signed_off(std::collections::BTreeSet::from([wait]));

        assert!(before.awaits_design(&waiting));
        assert_eq!(before.offer(&waiting, &assignee(&[]), LEASE), None);
        assert!(!after.awaits_design(&waiting));
        assert!(after.offer(&waiting, &assignee(&[]), LEASE).is_some());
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
    fn a_verification_waits_for_its_work_whoever_built_it() {
        let items = [
            held(&work("in-progress", 0), "snowy", NOW.get()),
            done(&work("by-tawny", 0), "tawny"),
            done(&work("by-snowy", 0), "snowy"),
            check_of("check-in-progress", "in-progress", 1),
            check_of("check-by-tawny", "by-tawny", 1),
            check_of("check-by-snowy", "by-snowy", 1),
            check_of("check-missing", "missing", 1),
        ];

        assert_eq!(
            offered(&items, &assignee(&[])),
            ["check-by-snowy", "check-by-tawny"]
        );
    }

    #[test]
    fn items_wait_until_everything_they_need_is_built_and_verified() {
        let items = vec![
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

    fn withdrawn(item: &Item) -> Item {
        Item {
            withdrawn: Some(Withdrawal {
                by: plume("kit"),
                at: NOW,
                reason: Remark::parse("Not worth redoing.").unwrap(),
            }),
            ..item.clone()
        }
    }

    #[test]
    fn what_needs_work_whose_rework_was_withdrawn_says_which() {
        let items = vec![
            done(&work("x", 0), "snowy"),
            judged("verify-x", "x", Verdict::Fail),
            withdrawn(&rework("x-rework-1", "x")),
            needing("on-x", &["x"]),
        ];
        let backlog = Backlog::new(&items, NOW);
        assert_eq!(backlog.withdrawn_behind(&name("x")), [&name("x-rework-1")]);
        assert_eq!(offered(&items, &assignee(&[])), Vec::<String>::new());

        let finished = vec![
            done(&work("x", 0), "snowy"),
            judged("verify-x", "x", Verdict::Pass),
        ];
        assert_eq!(
            Backlog::new(&finished, NOW).withdrawn_behind(&name("x")),
            Vec::<&ItemName>::new()
        );
    }

    #[test]
    fn work_whose_latest_version_landed_frees_what_needs_it_though_an_earlier_one_was_withdrawn() {
        let items = vec![
            withdrawn(&done(&work("x", 0), "snowy")),
            withdrawn(&done(&rework("x-rework-1", "x"), "snowy")),
            done(&rework("x-rework-2", "x-rework-1"), "snowy"),
            judged("verify-x-rework-2", "x-rework-2", Verdict::Pass),
            needing("on-x", &["x"]),
        ];
        let backlog = Backlog::new(&items, NOW);
        assert!(backlog.is_finished(&name("x")));
        assert_eq!(
            backlog.withdrawn_behind(&name("x")),
            Vec::<&ItemName>::new()
        );
        assert_eq!(offered(&items, &assignee(&[])), ["on-x"]);
    }

    #[test]
    fn a_version_held_at_a_gate_does_not_hold_up_what_needs_it_once_its_rework_landed() {
        let items = vec![
            held_at(&done(&work("x", 0), "snowy"), GateKind::YourApproval),
            judged("verify-x", "x", Verdict::Pass),
            done(&rework("x-rework-1", "x"), "snowy"),
            judged("verify-x-rework-1", "x-rework-1", Verdict::Pass),
            needing("on-x", &["x"]),
        ];
        let backlog = Backlog::new(&items, NOW);
        assert!(backlog.has_landed(&name("x")));
        assert_eq!(offered(&items, &assignee(&[])), ["on-x"]);
    }

    #[test]
    fn work_withdrawn_with_no_later_version_is_not_finished() {
        let items = vec![
            withdrawn(&done(&work("x", 0), "snowy")),
            judged("verify-x", "x", Verdict::Pass),
        ];
        assert!(!Backlog::new(&items, NOW).is_finished(&name("x")));
    }

    fn held_at(item: &Item, gate: GateKind) -> Item {
        Item {
            merge_wait: Some(Box::new(MergeWait {
                why: Line::parse("a person must approve").unwrap(),
                pull_request: Line::parse("pull request #7").unwrap(),
                gate: Some(gate),
            })),
            ..item.clone()
        }
    }

    #[test]
    fn what_needs_work_held_at_a_gate_waits_for_its_merge_and_unrelated_work_goes_on() {
        let mut items = vec![
            held_at(&done(&work("x", 0), "snowy"), GateKind::YourApproval),
            judged("verify-x", "x", Verdict::Pass),
            needing("on-x", &["x"]),
            needing("on-check", &["verify-x"]),
            work("unrelated", 1),
        ];
        assert_eq!(offered(&items, &assignee(&[])), ["unrelated"]);
        assert!(Backlog::new(&items, NOW).is_finished(&name("x")));

        items[0] = done(&work("x", 0), "snowy");
        assert_eq!(
            offered(&items, &assignee(&[])),
            ["on-check", "on-x", "unrelated"]
        );
    }

    #[test]
    fn what_needs_work_whose_rework_is_held_at_a_gate_waits_for_the_rework_to_merge() {
        let items = vec![
            done(&work("x", 0), "snowy"),
            judged("verify-x", "x", Verdict::Fail),
            held_at(
                &done(&rework("x-rework-1", "x"), "snowy"),
                GateKind::YourApproval,
            ),
            judged("verify-x-rework-1", "x-rework-1", Verdict::Pass),
            needing("on-x", &["x"]),
        ];
        assert_eq!(offered(&items, &assignee(&[])), Vec::<String>::new());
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
    fn one_plume_builds_verifies_and_reworks_the_same_work() {
        let owl = assignee(&[]);
        let by_owl = |item: &Item, verdict| closed(item, owl.plume.as_str(), verdict);
        let mut items = vec![by_owl(&work("x", 0), None), check_of("verify-x", "x", 1)];
        assert_eq!(offered(&items, &owl), ["verify-x"]);

        items[1] = by_owl(&items[1], Some(Verdict::Fail));
        items.push(rework("x-rework-1", "x"));
        assert_eq!(offered(&items, &owl), ["x-rework-1"]);

        items[2] = by_owl(&items[2], None);
        items.push(check_of("verify-x-rework-1", "x-rework-1", 3));
        assert_eq!(offered(&items, &owl), ["verify-x-rework-1"]);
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
            results: None,
        };
        let earlier = Prose::parse("The tokens never rotate.").unwrap();
        let earlier = FailedVerdict {
            verification: &name("verify-before"),
            reasons: &earlier,
            results: None,
        };
        Backlog::new(items, NOW).rework_for(
            failed,
            &name("verify-it"),
            &[earlier],
            &judged,
            &plume("barn"),
        )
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

    fn judging(raw: &str) -> Item {
        let mut item = work(raw, 0);
        item.brief.judge = vec![
            Line::parse("Tokens rotate").unwrap(),
            Line::parse("Docs name the new limit").unwrap(),
            Line::parse("Expiry follows the clock").unwrap(),
        ];
        item
    }

    fn result_of(failed: &[usize], of: usize) -> Results {
        let points = (1..=of)
            .map(|point| PointResult {
                point,
                finding: if failed.contains(&point) {
                    Finding::Failed {
                        wrong: Prose::parse("The tokens never rotate.").unwrap(),
                        to_do: Prose::parse("Rotate them.").unwrap(),
                    }
                } else {
                    Finding::Passed
                },
            })
            .collect();
        Results::new(points, None).unwrap()
    }

    fn failing_with(items: &[Item], failed: &str, earlier: &[&[usize]], now: &[usize]) -> Item {
        failing_told(items, failed, earlier, now).0
    }

    fn failing_told(
        items: &[Item],
        failed: &str,
        earlier: &[&[usize]],
        now: &[usize],
    ) -> (Item, ProgressEntry) {
        let failed = items.iter().find(|item| item.name == name(failed)).unwrap();
        let failed = Item {
            brief: Brief {
                judge: judging("x").brief.judge,
                ..failed.brief.clone()
            },
            ..failed.clone()
        };
        let now = result_of(now, 3);
        let judged = WorkResult {
            by: Some(plume("barn")),
            summary: Prose::parse("Verdict.").unwrap(),
            final_commit: Some(commit()),
            checked: None,
            results: Some(now),
        };
        let before: Vec<Results> = earlier.iter().map(|failed| result_of(failed, 3)).collect();
        let reasons = Prose::parse("Before.").unwrap();
        let verifications: Vec<ItemName> = (1..=before.len())
            .map(|number| name(&format!("verify-{number}")))
            .collect();
        let earlier: Vec<FailedVerdict<'_>> = before
            .iter()
            .zip(&verifications)
            .map(|(results, verification)| FailedVerdict {
                verification,
                reasons: &reasons,
                results: Some(results),
            })
            .collect();
        Backlog::new(items, NOW).rework_for(
            &failed,
            &name("verify-it"),
            &earlier,
            &judged,
            &plume("barn"),
        )
    }

    fn reworked_times(times: u32) -> Vec<Item> {
        let mut items = vec![done(&work("x", 0), "snowy")];
        for number in 1..=times {
            let raw = format!("x-rework-{number}");
            let failed = if number == 1 {
                "x".to_owned()
            } else {
                format!("x-rework-{}", number - 1)
            };
            items.push(done(&rework(&raw, &failed), "snowy"));
        }
        items
    }

    #[test]
    fn a_second_failure_of_other_points_is_reworked_without_asking() {
        assert_eq!(REWORKS_WITHOUT_ASKING, 3);
        let items = reworked_times(1);
        let next = failing_with(&items, "x-rework-1", &[&[1]], &[2, 3]);
        assert_eq!(next.name, name("x-rework-2"));
        assert!(!next.needs_person);
        assert_eq!(next.state, ItemState::Open);
        assert_eq!(offered(&[next], &assignee(&[])).len(), 1);
    }

    #[test]
    fn the_same_point_failing_twice_goes_on_with_a_rework_told_both_verdicts() {
        let items = reworked_times(1);
        let (second, entry) = failing_told(&items, "x-rework-1", &[&[1, 2]], &[2, 3]);
        assert_eq!(second.name, name("x-rework-2"));
        assert!(!second.needs_person);
        assert_eq!(second.state, ItemState::Open);
        assert_eq!(offered(&[second], &assignee(&[])).len(), 1);
        let told = entry.note.learned.unwrap();
        let told = told.as_str();
        assert!(told.starts_with("Verdict."));
        assert!(told.contains("2. Docs name the new limit (failed in 2 verifications)"));
        assert!(told.contains("verify-1: wrong: The tokens never rotate. To do: Rotate them."));
        assert!(told.contains("verify-it: wrong: The tokens never rotate. To do: Rotate them."));
        assert!(told.contains("do it differently"));
        assert!(!told.contains("1. Tokens rotate (failed"));
        assert!(!told.contains("3. Expiry follows the clock (failed"));
    }

    #[test]
    fn a_point_failing_a_third_time_is_told_every_verdict_on_it() {
        let items = reworked_times(2);
        let (_, entry) = failing_told(&items, "x-rework-2", &[&[2], &[1, 2]], &[2]);
        let told = entry.note.learned.unwrap();
        let told = told.as_str();
        assert!(told.contains("2. Docs name the new limit (failed in 3 verifications)"));
        assert!(told.contains("verify-1:") && told.contains("verify-2:"));
    }

    #[test]
    fn a_verdict_on_new_points_is_told_nothing_about_before() {
        let items = reworked_times(1);
        let (_, entry) = failing_told(&items, "x-rework-1", &[&[1]], &[2, 3]);
        assert!(
            !entry
                .note
                .learned
                .unwrap()
                .as_str()
                .contains("failed before")
        );
    }

    #[test]
    fn the_words_for_a_point_failing_again_stay_valid_text_however_long() {
        let items = reworked_times(2);
        let failed = items.iter().find(|item| item.name == name("x-rework-2"));
        let long = Prose::parse(&"é".repeat(9_000)).unwrap();
        let point = Line::parse(&"é".repeat(250)).unwrap();
        let hard = |points: &[usize]| {
            Results::new(
                points
                    .iter()
                    .map(|point| PointResult {
                        point: *point,
                        finding: Finding::Failed {
                            wrong: long.clone(),
                            to_do: long.clone(),
                        },
                    })
                    .collect(),
                None,
            )
            .unwrap()
        };
        let before = hard(&[1, 2, 3]);
        let verifications = [name("verify-1"), name("verify-2")];
        let earlier: Vec<FailedVerdict<'_>> = verifications
            .iter()
            .map(|verification| FailedVerdict {
                verification,
                reasons: &long,
                results: Some(&before),
            })
            .collect();
        let judged = WorkResult {
            by: Some(plume("barn")),
            summary: long.clone(),
            final_commit: Some(commit()),
            checked: None,
            results: Some(hard(&[1, 2, 3])),
        };
        let failed = Item {
            brief: Brief {
                judge: vec![point; 3],
                ..failed.unwrap().brief.clone()
            },
            ..failed.unwrap().clone()
        };
        let (_, entry) = Backlog::new(&items, NOW).rework_for(
            &failed,
            &name("verify-it"),
            &earlier,
            &judged,
            &plume("barn"),
        );
        let told = entry.note.learned.unwrap();
        assert!(told.as_str().contains("failed in 3 verifications"));
        assert_eq!(Prose::parse(told.as_str()), Ok(told));
    }

    #[test]
    fn a_different_point_failing_is_not_the_same_fault_however_alike_the_texts() {
        let items = reworked_times(1);
        let next = failing_with(&items, "x-rework-1", &[&[1]], &[2]);
        assert!(!next.needs_person);
        assert_eq!(next.state, ItemState::Open);
    }

    #[test]
    fn verdicts_without_results_never_have_a_fault_come_back() {
        let items = reworked_times(1);
        let failed = items.iter().find(|item| item.name == name("x-rework-1"));
        let judged = WorkResult {
            by: Some(plume("barn")),
            summary: Prose::parse("The tokens never rotate.").unwrap(),
            final_commit: Some(commit()),
            checked: None,
            results: None,
        };
        let reasons = Prose::parse("The tokens never rotate.").unwrap();
        let earlier = FailedVerdict {
            verification: &name("verify-before"),
            reasons: &reasons,
            results: None,
        };
        let (next, _) = Backlog::new(&items, NOW).rework_for(
            failed.unwrap(),
            &name("verify-it"),
            &[earlier],
            &judged,
            &plume("barn"),
        );
        assert!(!next.needs_person);
        assert_eq!(next.state, ItemState::Open);
    }

    #[test]
    fn a_rework_keeps_the_whole_verdict_for_its_builder() {
        let failed = done(&work("x", 0), "snowy");
        let long = format!(
            "{}\nThe expiry check ignores the clock.",
            "Fine. ".repeat(200)
        );
        let judged = WorkResult {
            by: Some(plume("barn")),
            summary: Prose::parse(&long).unwrap(),
            final_commit: Some(commit()),
            checked: None,
            results: None,
        };
        let items = [failed.clone()];
        let (_, entry) = Backlog::new(&items, NOW).rework_for(
            &failed,
            &name("verify-it"),
            &[],
            &judged,
            &plume("barn"),
        );
        assert_eq!(entry.note.learned, Some(judged.summary));
    }

    #[test]
    fn the_third_failed_rework_waits_for_a_person_and_names_each_point_and_how_often_it_failed() {
        let items = reworked_times(3);
        let third = failing_with(&items, "x-rework-3", &[&[1, 2], &[2], &[2, 3]], &[2, 3]);
        assert_eq!(third.name, name("x-rework-4"));
        assert!(third.is_waiting_for_news());
        let asked = third.open_question().unwrap();
        assert_eq!(
            asked.opening.statement.question,
            QuestionText::failed_again()
        );
        let why = asked.opening.statement.why_it_matters.as_str();
        assert!(why.contains("\"2. Docs name the new limit\" in 4 verifications"));
        assert!(why.contains("\"3. Expiry follows the clock\" in 2 verifications"));
        assert!(!why.contains("Tokens rotate"));
        let fresh = failing_with(&reworked_times(2), "x-rework-2", &[&[2], &[2]], &[2]);
        assert!(!fresh.needs_person);
    }

    #[test]
    fn the_third_failed_rework_waits_whatever_the_verdicts_say() {
        let items = reworked_times(3);
        let third = failing_with(&items, "x-rework-3", &[], &[1]);
        assert!(third.is_waiting_for_news());
        let why = third
            .open_question()
            .unwrap()
            .opening
            .statement
            .why_it_matters
            .clone();
        assert!(
            why.as_str()
                .contains("\"1. Tokens rotate\" in 1 verification")
        );
    }

    #[test]
    fn a_waiting_rework_is_offered_again_once_something_new_is_known() {
        let items = reworked_times(3);
        let waiting = failing_with(&items, "x-rework-3", &[&[1]], &[1]);
        let edited = "The item was edited.".parse().unwrap();
        let learned = waiting.learned(&plume("ethan"), NOW, &edited).unwrap();
        assert_eq!(learned.item.state, ItemState::Open);
        assert!(!learned.item.needs_person);
        assert_eq!(
            learned.question.stage(),
            Stage::Settled(Settled::Withdrawn { by: plume("ethan") })
        );
        assert_eq!(
            offered(std::slice::from_ref(&learned.item), &assignee(&[])).len(),
            1
        );
        assert_eq!(learned.item.learned(&plume("ethan"), NOW, &edited), None);
        assert_eq!(work("y", 0).learned(&plume("ethan"), NOW, &edited), None);
    }

    #[test]
    fn a_rework_handed_in_at_its_starting_commit_waits_for_a_person() {
        let rework = Item {
            brief: Brief {
                base_commit: Some(commit()),
                ..rework("x-rework-1", "x").brief
            },
            ..rework("x-rework-1", "x")
        };
        let other = CommitId::parse(&"d".repeat(40)).unwrap();
        assert!(rework.hands_in_unchanged(Some(&commit())));
        assert!(!rework.hands_in_unchanged(Some(&other)));
        assert!(!rework.hands_in_unchanged(None));
        let fresh = Item {
            links: Links::default(),
            ..rework.clone()
        };
        assert!(!fresh.hands_in_unchanged(Some(&commit())));

        let held = held(&rework, "tawny", NOW.get());
        let summary = Prose::parse("It was right already.").unwrap();
        let noted = held
            .wait_unchanged(&plume("tawny"), NOW, (&commit(), &summary), 0)
            .unwrap();
        assert!(noted.item.is_waiting_for_news());
        assert_eq!(noted.question.opening.statement.facts, summary);
        assert_eq!(noted.question.id.as_str(), "x-rework-1-q1");
        assert_eq!(offered(&[noted.item], &assignee(&[])), Vec::<String>::new());
    }

    fn given_back(raw: &str, who: &str, at: UnixMillis) -> Item {
        held(&work(raw, 0), who, at.get())
            .release(&plume(who), at, ReleaseReason::GaveUp)
            .unwrap()
    }

    #[test]
    fn giving_an_item_back_lapses_after_a_while() {
        let gave_up = UnixMillis::new(NOW.get() - 1_000);
        let items = [given_back("a", "tawny", gave_up)];
        let backlog = Backlog::new(&items, NOW);
        let until = gave_up.plus(GIVING_UP_LASTS);
        assert_eq!(backlog.skips_until(&items[0], &plume("tawny")), Some(until));
        assert_eq!(backlog.skips_until(&items[0], &plume("snowy")), None);
        assert_eq!(
            backlog.as_skipping(&items[0]).given_up_by,
            [(plume("tawny"), gave_up)].into()
        );
        assert_eq!(offered(&items, &assignee(&[])), Vec::<String>::new());

        let later = Backlog::new(&items, until);
        assert_eq!(later.skips_until(&items[0], &plume("tawny")), None);
        assert!(later.as_skipping(&items[0]).given_up_by.is_empty());
        let assignee = assignee(&[]);
        assert!(later.offer(&items[0], &assignee, LEASE).is_some());
    }

    #[test]
    fn holding_an_item_back_lapses_after_a_while_or_when_other_work_ends() {
        let held_at = UnixMillis::new(NOW.get() - 1_000);
        let held_back = held(&work("a", 0), "tawny", held_at.get())
            .release(&plume("tawny"), held_at, ReleaseReason::Overlapping)
            .unwrap();
        let items = [held_back.clone()];
        let until = held_at.plus(HELD_BACK_LASTS);
        let backlog = Backlog::new(&items, NOW);
        assert_eq!(
            backlog.skips_until(&held_back, &plume("tawny")),
            Some(until)
        );
        assert_eq!(backlog.skips_until(&held_back, &plume("snowy")), None);
        assert_eq!(offered(&items, &assignee(&[])), Vec::<String>::new());
        assert_eq!(
            backlog.as_skipping(&held_back).held_back_by,
            [(plume("tawny"), held_at)].into()
        );
        assert_eq!(
            Backlog::new(&items, until).skips_until(&held_back, &plume("tawny")),
            None
        );
        assert!(
            Backlog::new(&items, until)
                .as_skipping(&held_back)
                .held_back_by
                .is_empty()
        );

        let ended = Item {
            state: ItemState::Done(Completion {
                craft: None,
                by: plume("snowy"),
                at: UnixMillis::new(held_at.get() + 1),
                verdict: None,
            }),
            ..work("other", 0)
        };
        let after = [held_back.clone(), ended];
        assert!(
            Backlog::new(&after, NOW)
                .as_skipping(&held_back)
                .held_back_by
                .is_empty()
        );
        assert_eq!(
            Backlog::new(&after, NOW).skips_until(&held_back, &plume("tawny")),
            None
        );
    }

    #[test]
    fn giving_an_item_back_lapses_when_what_it_needs_moves() {
        let gave_up = UnixMillis::new(NOW.get() - 1_000);
        let needs = Item {
            links: Links {
                needs: [name("dep")].into(),
                ..Links::default()
            },
            ..given_back("a", "tawny", gave_up)
        };
        let finished_at = |at: UnixMillis, item: Item| Item {
            state: ItemState::Done(Completion {
                craft: None,
                by: plume("snowy"),
                at,
                verdict: None,
            }),
            ..item
        };
        let before = finished_at(UnixMillis::new(gave_up.get() - 1), work("dep", 0));
        let unmoved = [needs.clone(), before.clone()];
        assert!(
            Backlog::new(&unmoved, NOW)
                .skips_until(&needs, &plume("tawny"))
                .is_some()
        );

        let after = UnixMillis::new(gave_up.get() + 1);
        let finished = [needs.clone(), finished_at(after, work("dep", 0))];
        assert_eq!(
            Backlog::new(&finished, NOW).skips_until(&needs, &plume("tawny")),
            None
        );
        let verified = [
            needs.clone(),
            before.clone(),
            finished_at(after, check_of("dep-verify-1", "dep", 1)),
        ];
        assert_eq!(
            Backlog::new(&verified, NOW).skips_until(&needs, &plume("tawny")),
            None
        );
        let reworked = [
            needs.clone(),
            before,
            finished_at(after, rework("dep-rework-1", "dep")),
        ];
        assert_eq!(
            Backlog::new(&reworked, NOW).skips_until(&needs, &plume("tawny")),
            None
        );
        let unknown = [needs.clone()];
        assert!(
            Backlog::new(&unknown, NOW)
                .skips_until(&needs, &plume("tawny"))
                .is_some()
        );
    }

    #[test]
    fn a_person_allowing_an_item_offers_it_again_to_whoever_gave_it_back() {
        let item = given_back("a", "tawny", NOW);
        assert!(!item.is_allowed());
        let allowed = item.allowed();
        assert!(allowed.is_allowed());
        assert_eq!(offered(&[allowed], &assignee(&[])), ["a"]);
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
    fn a_lapsed_claim_is_not_work_in_progress() {
        let lapsed = NOW.get() - 60_000;
        let items = [
            held(&work("live", 0), "snowy", lapsed + 1),
            held(&work("lapsed", 1), "tawny", lapsed),
            work("open", 2),
        ];

        assert_eq!(Backlog::new(&items, NOW).in_progress(), [name("live")]);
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

    #[test]
    fn verifications_and_reworks_keep_their_works_level() {
        let deep = work("deep-work", 0).at_level(plumage_kernel::ItemLevel::Deep);
        let backlog = Backlog::new([&deep], NOW);
        let verification = backlog.verification_for(&deep, None);
        assert_eq!(verification.level, plumage_kernel::ItemLevel::Deep);
        let judged = crate::WorkResult {
            by: Some(plume("snowy")),
            summary: Prose::parse("Missed a case.").unwrap(),
            final_commit: None,
            checked: None,
            results: None,
        };
        let (rework, _) =
            backlog.rework_for(&deep, &verification.name, &[], &judged, &plume("snowy"));
        assert_eq!(rework.level, plumage_kernel::ItemLevel::Deep);
    }
    #[test]
    fn work_is_given_up_only_when_every_version_of_it_was_withdrawn() {
        let mut items = vec![withdrawn(&done(&work("x", 0), "snowy"))];
        assert!(Backlog::new(&items, NOW).is_given_up(&name("x")));
        assert!(!Backlog::new(&items, NOW).is_given_up(&name("nothing")));

        items.push(rework("x-rework-1", "x"));
        assert!(!Backlog::new(&items, NOW).is_given_up(&name("x")));

        items[1] = withdrawn(&items[1]);
        assert!(Backlog::new(&items, NOW).is_given_up(&name("x")));
        assert!(!Backlog::new(&items, NOW).is_given_up(&name("verify-x")));
    }

    #[test]
    fn an_item_given_back_for_a_missing_base_is_not_given_up_and_is_kept_from_that_plume() {
        let at = UnixMillis::new(NOW.get() - 1_000);
        let back = |who: &str| {
            held(&work("a", 0), who, at.get())
                .release(&plume(who), at, ReleaseReason::BaseMissing)
                .unwrap()
        };
        let first = back("tawny");
        let second = back("snowy");
        let twice = Item {
            held_back_by: [(plume("tawny"), at), (plume("snowy"), at)].into(),
            ..first.clone()
        };
        assert!(first.given_up_by.is_empty() && !first.needs_person);
        assert!(second.given_up_by.is_empty() && !second.needs_person);
        assert!(twice.given_up_by.is_empty() && !twice.needs_person);

        let items = [first];
        assert_eq!(offered(&items, &assignee(&[])), Vec::<String>::new());
        let backlog = Backlog::new(&items, NOW);
        assert!(backlog.skips_until(&items[0], &plume("tawny")).is_some());
        assert_eq!(backlog.skips_until(&items[0], &plume("snowy")), None);

        let later = [items[0].clone(), done(&work("other", 0), "barn")];
        let later = Backlog::new(&later, NOW);
        assert_eq!(later.skips_until(&items[0], &plume("tawny")), None);
    }
}
