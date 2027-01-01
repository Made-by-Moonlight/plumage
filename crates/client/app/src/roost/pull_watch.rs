use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use plumage_kernel::{BranchName, RepoName, UnixMillis};

use super::keeper::Desk;
use super::pulling::opened;
use super::trouble::Trouble;
use crate::{
    Allowance, Clock as _, Forge as _, MOST_PULLS_PER_LOOK, OpenPullRequestError,
    PlumeRecords as _, PullLook, PullLooks, PullState, RepoLookup, RepoSource, RoostPorts,
    SettledPull, age_label,
};

/// Below this part of the forge's allowance, in percent, pull requests are looked at less often.
pub(super) const SLOW_BELOW: u32 = 30;

/// Below this part, in percent, nothing is asked until the allowance is full again, so that agents'
/// own calls to the forge still work.
pub(super) const WAIT_BELOW: u32 = 10;

/// How many times longer a round waits while the allowance is low.
pub(super) const SLOWER: u32 = 4;

/// Rounds a branch stays looked at after nobody asked about it any more.
const FORGOTTEN_AFTER_ROUNDS: u32 = 20;

pub(super) type PullKey = (RepoName, BranchName);

/// What the roost knows of pull requests, for every plume at once. Plumes ask it, not the forge:
/// the branches any of them asked about are looked at together in batched rounds, at most one round
/// in a while however many plumes ask, and pull requests that settled are remembered over restarts
/// and not asked about again, unless they show up among the open ones of their repo.
#[derive(Debug, Default)]
pub struct PullWatch {
    seen: BTreeMap<PullKey, PullLook>,
    settled: BTreeMap<PullKey, PullState>,
    wanted: BTreeMap<PullKey, UnixMillis>,
    sources: BTreeMap<RepoName, RepoSource>,
    next_round: Option<UnixMillis>,
    looking: bool,
    allowance: Option<Allowance>,
    held_until: Option<UnixMillis>,
    detailed: BTreeMap<PullKey, PullLook>,
    asked: BTreeSet<PullKey>,
}

impl PullWatch {
    pub(super) fn remembering(settled: Vec<SettledPull>) -> Self {
        Self {
            settled: settled
                .into_iter()
                .map(|pull| ((pull.repo, pull.branch), pull.state))
                .collect(),
            ..Self::default()
        }
    }

    /// Notes what is asked about, and says what to ask the forge, in batches, if a round is due:
    /// one is due once the last is long enough ago, or when a branch nobody knows about yet is asked
    /// about. Nothing is due while another round runs, or while the allowance is too low.
    pub(super) fn plan(
        &mut self,
        asks: &[(RepoSource, BranchName)],
        now: UnixMillis,
        every: Duration,
    ) -> Option<Vec<Vec<RepoLookup>>> {
        for (repo, branch) in asks {
            self.sources.insert(repo.name.clone(), repo.clone());
            self.wanted.insert((repo.name.clone(), branch.clone()), now);
        }
        let forgotten = every.saturating_mul(FORGOTTEN_AFTER_ROUNDS);
        let kept: BTreeSet<PullKey> = self
            .wanted
            .iter()
            .filter(|(_, asked)| now < asked.plus(forgotten))
            .map(|(key, _)| key.clone())
            .collect();
        self.wanted.retain(|key, _| kept.contains(key));
        self.seen.retain(|key, _| kept.contains(key));
        self.detailed.retain(|key, _| kept.contains(key));
        self.asked.retain(|key| kept.contains(key));
        if self.looking || self.held_until.is_some_and(|until| now < until) {
            return None;
        }
        let unknown = asks.iter().any(|(repo, branch)| {
            let key = (repo.name.clone(), branch.clone());
            !self.seen.contains_key(&key)
                && !self.settled.contains_key(&key)
                && !self.asked.contains(&key)
        });
        if self.next_round.is_some_and(|next| now < next) && !unknown {
            return None;
        }
        let batches = self.batches();
        if batches.is_empty() {
            return None;
        }
        self.looking = true;
        for lookup in batches.iter().flatten() {
            for branch in &lookup.branches {
                self.asked
                    .insert((lookup.repo.name.clone(), branch.clone()));
            }
        }
        Some(batches)
    }

    fn batches(&self) -> Vec<Vec<RepoLookup>> {
        let mut asked: BTreeMap<&RepoName, Vec<&BranchName>> = BTreeMap::new();
        let mut with_settled: BTreeSet<&RepoName> = BTreeSet::new();
        for key in self.wanted.keys() {
            if self.settled.contains_key(key) {
                with_settled.insert(&key.0);
            } else {
                asked.entry(&key.0).or_default().push(&key.1);
            }
        }
        let mut batches: Vec<Vec<RepoLookup>> = Vec::new();
        let mut batch: Vec<RepoLookup> = Vec::new();
        let mut room = MOST_PULLS_PER_LOOK;
        let repos: BTreeSet<&RepoName> =
            asked.keys().copied().chain(with_settled.clone()).collect();
        for name in repos {
            let Some(source) = self.sources.get(name) else {
                continue;
            };
            let mut open_ones = with_settled.contains(name);
            let mut branches = asked.get(name).cloned().unwrap_or_default().into_iter();
            loop {
                let part: Vec<BranchName> = branches.by_ref().take(room).cloned().collect();
                if part.is_empty() && !open_ones {
                    break;
                }
                room -= part.len();
                batch.push(RepoLookup {
                    repo: source.clone(),
                    branches: part,
                    open_ones,
                });
                open_ones = false;
                if room == 0 {
                    batches.push(std::mem::take(&mut batch));
                    room = MOST_PULLS_PER_LOOK;
                }
            }
        }
        if !batch.is_empty() {
            batches.push(batch);
        }
        batches
    }

    /// Takes in what one batch found, and says whether what is settled changed.
    pub(super) fn heard(&mut self, looks: PullLooks) -> bool {
        let mut changed = false;
        for (key, look) in looks.looks {
            match look.state {
                PullState::Merged | PullState::Closed | PullState::Missing => {
                    self.seen.remove(&key);
                    changed |= self.settled.insert(key, look.state) != Some(look.state);
                }
                PullState::Open => {
                    changed |= self.settled.remove(&key).is_some();
                    self.seen.insert(key, look);
                }
            }
        }
        for (repo, open) in looks.open {
            let reopened: Vec<PullKey> = self
                .settled
                .keys()
                .filter(|key| key.0 == repo && open.contains(&key.1))
                .cloned()
                .collect();
            for key in reopened {
                self.settled.remove(&key);
                self.seen.insert(
                    key,
                    PullLook {
                        state: PullState::Open,
                        head: None,
                        checks: None,
                        mergeable: None,
                    },
                );
                changed = true;
            }
        }
        if looks.allowance.is_some() {
            self.allowance = looks.allowance;
        }
        changed
    }

    /// Ends a round that was answered, and sets when the next is due: later while the allowance is
    /// low, and only once it is full again while it is nearly used up.
    pub(super) fn round_over(&mut self, now: UnixMillis, every: Duration) {
        self.looking = false;
        self.held_until = None;
        self.next_round = Some(match self.allowance {
            Some(allowance) if now < allowance.resets_at && allowance.below(WAIT_BELOW) => {
                self.held_until = Some(allowance.resets_at);
                allowance.resets_at
            }
            Some(allowance) if now < allowance.resets_at && allowance.below(SLOW_BELOW) => {
                now.plus(every.saturating_mul(SLOWER))
            }
            Some(_) | None => now.plus(every),
        });
    }

    /// Ends a round the forge refused because its allowance is used up, and asks nothing for a while.
    pub(super) fn out_of_allowance(&mut self, now: UnixMillis, wait: Duration) {
        self.looking = false;
        let until = self
            .allowance
            .map(|allowance| allowance.resets_at)
            .filter(|resets| now < *resets)
            .unwrap_or_else(|| now.plus(wait));
        self.held_until = Some(until);
        self.next_round = Some(until);
    }

    /// Ends a round that failed, and tries again after the usual wait.
    pub(super) fn round_failed(&mut self, now: UnixMillis, every: Duration) {
        self.looking = false;
        self.next_round = Some(now.plus(every));
    }

    /// Where the pull request of the branch stands, as far as is known.
    pub(super) fn look_of(&self, key: &PullKey) -> Option<PullLook> {
        if let Some(state) = self.settled.get(key) {
            return Some(PullLook {
                state: *state,
                head: None,
                checks: None,
                mergeable: None,
            });
        }
        self.seen.get(key).cloned()
    }

    /// The repo in which the pull request of the branch settled, if it did.
    pub(super) fn settled_in(&self, branch: &BranchName) -> Option<RepoName> {
        self.settled
            .keys()
            .find(|key| key.1 == *branch)
            .map(|key| key.0.clone())
    }

    pub(super) fn settled(&self) -> Vec<SettledPull> {
        self.settled
            .iter()
            .map(|((repo, branch), state)| SettledPull {
                repo: repo.clone(),
                branch: branch.clone(),
                state: *state,
            })
            .collect()
    }

    /// Whether the checks of the branch are to be read in detail: only once for each light look,
    /// by whichever plume asks first.
    pub(super) fn detail_due(&mut self, key: &PullKey, look: &PullLook) -> bool {
        if self.detailed.get(key) == Some(look) {
            return false;
        }
        self.detailed.insert(key.clone(), look.clone());
        true
    }

    /// Has the checks of the branch read in detail again, whatever its light look says.
    pub(super) fn forget_detail(&mut self, key: &PullKey) {
        self.detailed.remove(key);
    }

    /// What a person should know about the forge's allowance, while it holds the roost back.
    pub(super) fn advice(&self, now: UnixMillis) -> Option<String> {
        if let Some(until) = self.held_until.filter(|until| now < *until) {
            let left = self
                .allowance
                .map(|allowance| format!(" ({}% left)", allowance.percent_left()))
                .unwrap_or_default();
            return Some(format!(
                "Plumage waits for GitHub: its hourly allowance of requests is nearly used up{left}, \
                 so pull requests are looked at again once it resets in {}, and agents' own gh \
                 calls still work; nothing is wrong with the login or the remote",
                age_label(until, now)
            ));
        }
        let allowance = self
            .allowance
            .filter(|allowance| now < allowance.resets_at && allowance.below(SLOW_BELOW))?;
        Some(format!(
            "GitHub's hourly allowance of requests is low ({}% left), so Plumage looks at pull \
             requests less often until it resets in {}",
            allowance.percent_left(),
            age_label(allowance.resets_at, now)
        ))
    }
}

impl<P: RoostPorts> Desk<P> {
    /// Where the pull requests of these branches stand, through the roost's one watch on them. The
    /// forge is asked only when a round is due, and then about every branch any plume asks about,
    /// in batches. A branch missing from the answer is not known yet; ask again later.
    pub(super) async fn pull_looks(
        &self,
        asks: &[(RepoSource, BranchName)],
    ) -> Result<BTreeMap<PullKey, PullLook>, Trouble> {
        let every = self.ports.pace().pull_poll;
        let planned = {
            let now = self.ports.clock().now();
            self.known().pulls.plan(asks, now, every)
        };
        if let Some(batches) = planned {
            self.look_at_pulls(batches, every).await?;
        }
        let known = self.known();
        Ok(asks
            .iter()
            .filter_map(|(repo, branch)| {
                let key = (repo.name.clone(), branch.clone());
                known.pulls.look_of(&key).map(|look| (key, look))
            })
            .collect())
    }

    async fn look_at_pulls(
        &self,
        batches: Vec<Vec<RepoLookup>>,
        every: Duration,
    ) -> Result<(), Trouble> {
        let mut failed = None;
        let mut changed = false;
        for batch in batches {
            match self.ports.forge().look_at_pulls(&batch).await {
                Ok(looks) => changed |= self.known().pulls.heard(looks),
                Err(error) => {
                    failed = Some(error);
                    break;
                }
            }
        }
        let now = self.ports.clock().now();
        let settled = {
            let mut known = self.known();
            match &failed {
                None => known.pulls.round_over(now, every),
                Some(OpenPullRequestError::OutOfAllowance(_)) => {
                    known.pulls.out_of_allowance(now, self.ports.pace().retry.1);
                }
                Some(
                    OpenPullRequestError::BranchNotPushed(_)
                    | OpenPullRequestError::ForgeUnreachable(_)
                    | OpenPullRequestError::Unavailable(_),
                ) => known.pulls.round_failed(now, every),
            }
            changed.then(|| known.pulls.settled())
        };
        if let Some(settled) = settled {
            self.ports.records().set_settled_pulls(&settled)?;
        }
        match failed {
            None | Some(OpenPullRequestError::OutOfAllowance(_)) => Ok(()),
            Some(error) => Err(opened(error)),
        }
    }

    /// Where the roost reaches the repo in which the pull request of the branch settled, if it did.
    pub(super) fn settled_source(&self, branch: &BranchName) -> Option<RepoSource> {
        let repo = self.known().pulls.settled_in(branch)?;
        self.repos().into_iter().find(|one| one.name == repo)
    }

    pub(super) fn forget_detail(&self, repo: &RepoSource, branch: &BranchName) {
        self.known()
            .pulls
            .forget_detail(&(repo.name.clone(), branch.clone()));
    }

    /// Whether the checks of the branch are to be read in detail now that its light look is this.
    pub(super) fn detail_due(
        &self,
        repo: &RepoSource,
        branch: &BranchName,
        look: &PullLook,
    ) -> bool {
        self.known()
            .pulls
            .detail_due(&(repo.name.clone(), branch.clone()), look)
    }
}
