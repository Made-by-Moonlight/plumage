use std::collections::{BTreeMap, BTreeSet};

use plumage_backend_domain::{
    Backlog, DesignShare, DesignUsage, Item, Reading, RepoGap, SessionUsage, Taking, Task,
    WorkStep, design_cost, design_share, item_cost, steps_of, taking,
};
use plumage_kernel::{
    Decision, DecisionId, Fault, Given, ItemCost, ItemName, ProjectId, RepoName, SessionCost,
    UnixMillis, WorkId,
};

use crate::list_board::suspended_behind;
use crate::list_questions::agents;
use crate::signed_designs::signed_off_designs;
use crate::{
    ChatStore, Clock, Detail, ItemStore, ItemStoreError, PresenceStore, Stored, UsageStore,
    work_ideas,
};

/// Everything known about one item, with its state as of `now`: a lapsed claim reads as open, and
/// only the plumes it is still not offered to as having given it up.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItemView {
    pub now: UnixMillis,
    pub detail: Detail,
    /// The answer of each answered question in `detail`, with who gave it and whether an agent
    /// did.
    pub answers: Vec<Given>,
    /// The decision the item carries out, as it is worded now, if a piece of work sent it.
    pub decision: Option<Decision>,
    /// The items it needs that were withdrawn, so that it waits for good.
    pub waits_on_withdrawn: Vec<ItemName>,
    /// The work it needs that will not start because its project is suspended, with that project.
    pub waits_on_suspended: Vec<(ItemName, ProjectId)>,
    /// Whether it waits for a design that has no signed-off version yet.
    pub awaiting_design: bool,
    /// Every repo a roost needs to take the item: its own, or that of the work it verifies, and
    /// those it reads.
    pub repos: Vec<RepoWanted>,
    /// What keeps an open item from being offered to any plume for want of a repo, if anything.
    pub repo_gap: Option<RepoGap>,
    /// True once a verification of this item has passed.
    pub verified: bool,
    /// The work being done now, which a held-back item waits to end.
    pub in_progress: Vec<ItemName>,
    /// Every run of a session that worked on the item, oldest first, each priced from the price
    /// table as it stands now.
    pub sessions: Vec<PricedSession>,
    /// Every run of a designer's session in a piece of work that sent only this item, oldest first.
    pub design: Vec<PricedDesign>,
    /// The pieces of work that sent this item together with others. Their cost is not in `cost`.
    pub shared_design: Vec<SharedDesign>,
    /// Every step the item went through, with its reworks and verifications, oldest first: when
    /// it began and ended, what kind it was, who did it, on which harness and model, and what it
    /// cost. What was not kept is left out or open, so older work shows less. A designer's run in
    /// work that sent several items is listed without a cost, which `shared_design` holds once.
    pub steps: Vec<WorkStep>,
    /// What every session in `sessions` and `design` cost, which includes the verifications and
    /// reworks of the item.
    pub cost: ItemCost,
    /// How long the item took with its reworks and verifications, from the first pickup of any of
    /// them. `None` if none was ever picked up with its time kept.
    pub taking: Option<Taking>,
}

/// A run of a designer's session and what it cost.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PricedDesign {
    pub usage: DesignUsage,
    pub cost: SessionCost,
}

/// A piece of work that sent several items, and what its designers cost altogether.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SharedDesign {
    pub work: WorkId,
    /// How many items the work sent, this one among them.
    pub items: u32,
    pub cost: ItemCost,
}

/// A run of a session and what it cost.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PricedSession {
    pub usage: SessionUsage,
    pub cost: SessionCost,
}

/// A repo an item needs, and when some roost last asked for work in it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepoWanted {
    pub repo: RepoName,
    /// `None` if no roost ever did.
    pub asked_at: Option<UnixMillis>,
}

#[derive(Debug, thiserror::Error)]
pub enum GetItemError {
    #[error("there is no item with this name")]
    NotFound,
    #[error("the board is unavailable")]
    Unavailable(#[source] Fault),
}

/// Reads one item in full, so a plume can pick it up cold.
pub struct GetItem<'a, S, C> {
    pub store: &'a S,
    pub clock: &'a C,
}

impl<S: ItemStore + UsageStore + ChatStore + PresenceStore, C: Clock> GetItem<'_, S, C> {
    pub async fn run(&self, name: &ItemName) -> Result<ItemView, GetItemError> {
        let now = self.clock.now();
        let detail = self
            .store
            .detail(name)
            .await
            .map_err(unavailable)?
            .ok_or(GetItemError::NotFound)?;
        let decision = match &detail.item.links.decided_in {
            Some(id) => self.decision(id, name).await?,
            None => None,
        };
        let own = match (&detail.item.brief.repo, &detail.item.task) {
            (Some(repo), _) => Some(repo.clone()),
            (None, Task::Work) => None,
            (None, Task::Verify(work)) => self
                .store
                .get(work)
                .await
                .map_err(unavailable)?
                .and_then(|stored| stored.item.brief.repo),
        };
        let asked = self.store.work_asked().await.map_err(unavailable)?;
        let reads = detail.item.brief.reads.iter();
        let read_only = reads.filter(|read| own.as_ref() != Some(*read)).cloned();
        let repos = own
            .clone()
            .into_iter()
            .chain(read_only)
            .map(|repo| RepoWanted {
                asked_at: asked
                    .iter()
                    .find(|seen| seen.repo == repo)
                    .map(|seen| seen.at),
                repo,
            })
            .collect();
        let listed = self.store.list().await.map_err(unavailable)?;
        let signed_off = signed_off_designs(self.store, listed.iter().map(|stored| &stored.item))
            .await
            .map_err(unavailable)?;
        let backlog =
            Backlog::new(listed.iter().map(|stored| &stored.item), now).with_signed_off(signed_off);
        let awaiting_design = backlog.awaits_design(&detail.item);
        let verified = backlog.has_passed_verification(&detail.item.name);
        let seen: BTreeMap<RepoName, UnixMillis> = asked
            .iter()
            .map(|seen| (seen.repo.clone(), seen.at))
            .collect();
        let plumes = self.store.plumes().await.map_err(unavailable)?;
        let busy = backlog.busy_repos(&plumes);
        let free = backlog.free_repos(&plumes);
        let repo_gap = backlog.repo_gap(&detail.item, &seen, &busy, &free);
        let waits_on_withdrawn = withdrawn_behind(&backlog, &detail.item);
        let waits_on_suspended = suspended_behind(&backlog, &detail.item);
        let skipping = backlog.as_skipping(&detail.item);
        let costs = self.costs(name, &backlog, &listed).await?;
        let family = backlog.with_what_followed(name);
        let followed: Vec<&Item> = listed
            .iter()
            .map(|stored| &stored.item)
            .filter(|item| family.contains(&item.name))
            .collect();
        let taking = taking(&followed, now);
        let known_agents = agents(self.store).await.map_err(unavailable)?;
        let answers = detail
            .questions
            .iter()
            .filter_map(|question| question.given(&known_agents))
            .collect();
        Ok(ItemView {
            now,
            answers,
            steps: costs.steps,
            sessions: costs.sessions,
            design: costs.design,
            shared_design: costs.shared_design,
            cost: costs.cost,
            taking,
            decision,
            waits_on_withdrawn,
            waits_on_suspended,
            awaiting_design,
            repos,
            repo_gap,
            verified,
            in_progress: backlog.in_progress(),
            detail: Detail {
                item: Item {
                    state: detail.item.state_at(now),
                    ..skipping
                },
                ..detail
            },
        })
    }
}

impl<S: ItemStore + UsageStore + ChatStore + PresenceStore, C: Clock> GetItem<'_, S, C> {
    /// The decision as it is worded now, in the piece of work that recorded it.
    async fn decision(
        &self,
        id: &DecisionId,
        name: &ItemName,
    ) -> Result<Option<Decision>, GetItemError> {
        let work = id.work();
        let mut first = None;
        for project in ChatStore::projects(self.store).await.map_err(unavailable)? {
            let ideas = work_ideas(self.store, &project.id, work)
                .await
                .map_err(unavailable)?;
            let Some(found) = ideas.decision(id) else {
                continue;
            };
            if ideas.sent.iter().any(|sent| &sent.draft.name == name) {
                return Ok(Some(found.clone()));
            }
            first.get_or_insert_with(|| found.clone());
        }
        Ok(first)
    }
}

fn withdrawn_behind(backlog: &Backlog<'_>, item: &Item) -> Vec<ItemName> {
    let needs = item.links.needs.iter();
    let behind: BTreeSet<&ItemName> = needs
        .flat_map(|need| backlog.withdrawn_behind(need))
        .collect();
    behind.into_iter().cloned().collect()
}

struct Costs {
    steps: Vec<WorkStep>,
    sessions: Vec<PricedSession>,
    design: Vec<PricedDesign>,
    shared_design: Vec<SharedDesign>,
    cost: ItemCost,
}

impl<S: ItemStore + UsageStore + ChatStore + PresenceStore, C: Clock> GetItem<'_, S, C> {
    /// What the item cost: its own runs and those of what verified or reworked it, and the designers
    /// of work that sent only it. Work that sent it with other items is only listed.
    async fn costs(
        &self,
        name: &ItemName,
        backlog: &Backlog<'_>,
        listed: &[Stored],
    ) -> Result<Costs, GetItemError> {
        let family = backlog.with_what_followed(name);
        let mut runs = Vec::new();
        for worked in &family {
            runs.extend(self.store.usages(worked).await.map_err(unavailable)?);
        }
        runs.sort_by_key(|run| run.started_at);
        let all: Vec<&Item> = listed.iter().map(|stored| &stored.item).collect();
        let mut designs = Vec::new();
        let mut shared_design = Vec::new();
        let mut shared_runs = Vec::new();
        let prices = self.store.prices().await.map_err(unavailable)?;
        let mut works = Vec::new();
        for project in ChatStore::projects(self.store).await.map_err(unavailable)? {
            let work = self.store.project_work(&project.id).await;
            works.extend(work.map_err(unavailable)?.into_iter().map(|work| work.id));
        }
        works.sort();
        works.dedup();
        for work in &works {
            match design_share(work, &all) {
                DesignShare::Sole(sole) if family.contains(sole) => {
                    let kept = self.store.design_usages(work).await;
                    designs.extend(kept.map_err(unavailable)?);
                }
                DesignShare::Shared(sent) if sent.iter().any(|sent| family.contains(sent)) => {
                    let kept = self.store.design_usages(work).await;
                    let kept = kept.map_err(unavailable)?;
                    shared_runs.extend(kept.iter().cloned());
                    shared_design.push(SharedDesign {
                        work: work.clone(),
                        items: u32::try_from(sent.len()).unwrap_or(u32::MAX),
                        cost: design_cost(&kept, &prices),
                    });
                }
                DesignShare::Sole(_) | DesignShare::Shared(_) | DesignShare::Nobody => {}
            }
        }
        designs.sort_by_key(|run| run.started_at);
        shared_runs.sort_by_key(|run: &DesignUsage| run.started_at);
        let cost = item_cost(&runs, &designs, &prices);
        let mut marks = Vec::new();
        for worked in &family {
            let kept = self.store.marked_steps(worked).await.map_err(unavailable)?;
            marks.extend(kept.into_iter().map(|mark| ((*worked).clone(), mark)));
        }
        let members: Vec<&Item> = all
            .iter()
            .copied()
            .filter(|item| family.contains(&item.name))
            .collect();
        let signed = signed_off_designs(self.store, members.iter().copied())
            .await
            .map_err(unavailable)?;
        let steps = steps_of(
            &members,
            &runs,
            &designs,
            &shared_runs,
            &marks,
            &prices,
            &Reading {
                signed: &signed,
                now: self.clock.now(),
            },
        );
        Ok(Costs {
            steps,
            sessions: runs
                .into_iter()
                .map(|usage| PricedSession {
                    cost: usage.cost(&prices),
                    usage,
                })
                .collect(),
            design: designs
                .into_iter()
                .map(|usage| PricedDesign {
                    cost: usage.cost(&prices),
                    usage,
                })
                .collect(),
            shared_design,
            cost,
        })
    }
}

fn unavailable(error: ItemStoreError) -> GetItemError {
    match error {
        ItemStoreError::Unavailable(fault) => GetItemError::Unavailable(fault),
    }
}
