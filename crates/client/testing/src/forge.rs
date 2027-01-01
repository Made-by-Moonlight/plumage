use std::collections::{HashMap, HashSet, VecDeque};
use std::future::{Future, ready};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use plumage_client_app::{
    Allowance, CiState, FailedCheck, Forge, HostUnfit, MergeError, MergeMethod,
    OpenPullRequestError, PullLook, PullLooks, PullRequest, PullState, ReadCiError, ReleaseRun,
    ReleaseState, RepoLookup, RepoSource, Toolchain,
};
use plumage_kernel::{BranchName, CommitId, Fault};

use crate::{FakeWorkspaces, InjectedFault};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FakeMerge {
    pub number: u64,
    pub head: CommitId,
    pub merge_commit: CommitId,
    pub method: MergeMethod,
}

#[derive(Debug, Default)]
struct World {
    toolchain: Toolchain,
    pulls: Vec<PullRequest>,
    titles: Vec<String>,
    branches: HashMap<BranchName, CommitId>,
    ci: HashMap<CommitId, CiState>,
    failures: Vec<FailedCheck>,
    failures_unreadable: bool,
    conflicting: HashSet<BranchName>,
    forbidden: HashSet<BranchName>,
    rebase_forbidden: HashSet<BranchName>,
    merges: Vec<FakeMerge>,
    open_failures: VecDeque<OpenPullRequestError>,
    ci_failures: VecDeque<ReadCiError>,
    rerun_failures: VecDeque<ReadCiError>,
    merge_failures: VecDeque<MergeError>,
    behind_until: VecDeque<CommitId>,
    moved_until: VecDeque<CommitId>,
    follows: Option<FakeWorkspaces>,
    new_commits_are: Option<CiState>,
    reruns: Vec<CommitId>,
    rerun_ends_as: Option<CiState>,
    opens_anything: bool,
    closed: HashSet<BranchName>,
    comments: Vec<(BranchName, String)>,
    unfit: Option<String>,
    asked: Vec<(&'static str, String)>,
    release_as: Option<ReleaseState>,
    allowance: Option<Allowance>,
    look_failures: VecDeque<OpenPullRequestError>,
}

#[derive(Debug, Clone, Default)]
pub struct FakeForge(Arc<Mutex<World>>);

impl FakeForge {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn cannot_finish_work(&self, why: &str) {
        self.world().unfit = Some(why.to_owned());
    }

    pub fn toolchain(&self) -> Toolchain {
        self.world().toolchain.clone()
    }

    pub fn titles(&self) -> Vec<String> {
        self.world().titles.clone()
    }

    pub fn following(workspaces: &FakeWorkspaces) -> Self {
        let forge = Self::default();
        {
            let mut world = forge.world();
            world.follows = Some(workspaces.clone());
            world.new_commits_are = Some(CiState::Passed);
        }
        forge
    }

    pub fn agreeing() -> Self {
        let forge = Self::default();
        {
            let mut world = forge.world();
            world.opens_anything = true;
            world.new_commits_are = Some(CiState::Passed);
        }
        forge
    }

    pub fn start_ci_as(&self, state: CiState) {
        self.world().new_commits_are = Some(state);
    }

    pub fn rerun_ends_as(&self, state: CiState) {
        self.world().rerun_ends_as = Some(state);
    }

    pub fn release_runs_as(&self, state: ReleaseState) {
        self.world().release_as = Some(state);
    }

    pub fn reruns(&self) -> Vec<CommitId> {
        self.world().reruns.clone()
    }

    fn world(&self) -> MutexGuard<'_, World> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn push(&self, branch: &BranchName, head: &CommitId) {
        let mut world = self.world();
        world.branches.insert(branch.clone(), head.clone());
        for pull in &mut world.pulls {
            if pull.branch == *branch && !pull.merged {
                pull.head = head.clone();
            }
        }
        world.ci.entry(head.clone()).or_insert(CiState::Pending);
    }

    pub fn open_pull(&self, branch: &BranchName) {
        let opened = self.opened(branch, "");
        debug_assert!(opened.is_ok(), "{opened:?}");
    }

    pub fn merge_pull(&self, branch: &BranchName, landed: &CommitId) {
        for pull in &mut self.world().pulls {
            if pull.branch == *branch {
                pull.merged = true;
                pull.merge_commit = Some(landed.clone());
            }
        }
    }

    pub fn asked(&self) -> Vec<(&'static str, String)> {
        self.world().asked.clone()
    }

    pub fn leave_allowance(&self, allowance: Allowance) {
        self.world().allowance = Some(allowance);
    }

    pub fn fail_next_look(&self, error: OpenPullRequestError) {
        self.world().look_failures.push_back(error);
    }

    pub fn pull_state(&self, branch: &BranchName) -> PullState {
        let world = self.world();
        let mut own = world.pulls.iter().filter(|pull| pull.branch == *branch);
        match own.next() {
            None => PullState::Missing,
            Some(pull) if pull.merged => PullState::Merged,
            Some(_) if world.closed.contains(branch) => PullState::Closed,
            Some(_) => PullState::Open,
        }
    }

    fn look(&self, branch: &BranchName) -> PullLook {
        let state = self.pull_state(branch);
        let world = self.world();
        let pull = world.pulls.iter().find(|pull| pull.branch == *branch);
        let head = pull.map(|pull| pull.head.clone());
        PullLook {
            state,
            checks: head.as_ref().and_then(|head| world.ci.get(head).copied()),
            head,
            mergeable: pull.map(|_| !world.conflicting.contains(branch)),
        }
    }

    fn open_branches(&self) -> Vec<BranchName> {
        let world = self.world();
        world
            .pulls
            .iter()
            .filter(|pull| !pull.merged && !world.closed.contains(&pull.branch))
            .map(|pull| pull.branch.clone())
            .collect()
    }

    fn note_asked(&self, what: &'static str, about: &str) {
        self.world().asked.push((what, about.to_owned()));
    }

    pub fn closed_with_comment(&self) -> Vec<(BranchName, String)> {
        self.world().comments.clone()
    }

    pub fn is_open(&self, branch: &BranchName) -> bool {
        let world = self.world();
        world
            .pulls
            .iter()
            .any(|pull| pull.branch == *branch && !pull.merged)
            && !world.closed.contains(branch)
    }

    pub fn close_pull(&self, branch: &BranchName) {
        self.world().closed.insert(branch.clone());
    }

    pub fn merge_by_hand(&self, branch: &BranchName, at: &CommitId) {
        for pull in &mut self.world().pulls {
            if pull.branch == *branch {
                pull.merged = true;
                pull.merge_commit = Some(at.clone());
            }
        }
    }

    pub fn reopen_pull(&self, branch: &BranchName) {
        self.world().closed.remove(branch);
    }

    pub fn report_ci(&self, commit: &CommitId, state: CiState) {
        self.world().ci.insert(commit.clone(), state);
    }

    pub fn report_failures(&self, failures: Vec<FailedCheck>) {
        self.world().failures = failures;
    }

    pub fn cannot_read_failures(&self) {
        self.world().failures_unreadable = true;
    }

    pub fn conflict(&self, branch: &BranchName) {
        self.world().conflicting.insert(branch.clone());
    }

    pub fn forbid_merging(&self, branch: &BranchName) {
        self.world().forbidden.insert(branch.clone());
    }

    pub fn forbid_rebasing(&self, branch: &BranchName) {
        self.world().rebase_forbidden.insert(branch.clone());
    }

    pub fn fail_next_open(&self, error: OpenPullRequestError) {
        self.world().open_failures.push_back(error);
    }

    pub fn fail_next_ci(&self, error: ReadCiError) {
        self.world().ci_failures.push_back(error);
    }

    pub fn fail_next_rerun(&self, error: ReadCiError) {
        self.world().rerun_failures.push_back(error);
    }

    pub fn fail_next_merge(&self, error: MergeError) {
        self.world().merge_failures.push_back(error);
    }

    pub fn fall_behind_on_next_merge(&self, updated_head: &CommitId) {
        self.world().behind_until.push_back(updated_head.clone());
    }

    pub fn move_branch_before_next_merge(&self, updated_head: &CommitId) {
        self.world().moved_until.push_back(updated_head.clone());
    }

    pub fn pulls(&self) -> Vec<PullRequest> {
        self.world().pulls.clone()
    }

    pub fn merges(&self) -> Vec<FakeMerge> {
        self.world().merges.clone()
    }
}

impl FakeForge {
    fn opened(
        &self,
        branch: &BranchName,
        title: &str,
    ) -> Result<PullRequest, OpenPullRequestError> {
        let mut world = self.world();
        if let Some(error) = world.open_failures.pop_front() {
            return Err(error);
        }
        let pushed = world
            .follows
            .as_ref()
            .and_then(|workspaces| workspaces.remote_head(branch));
        if let Some(pull) = world.pulls.iter_mut().find(|pull| pull.branch == *branch) {
            if let Some(head) = pushed.filter(|_| !pull.merged) {
                pull.head = head;
            }
            return Ok(pull.clone());
        }
        let head = world
            .follows
            .as_ref()
            .and_then(|workspaces| workspaces.remote_head(branch))
            .or_else(|| world.branches.get(branch).cloned())
            .or_else(|| match CommitId::parse(&"0".repeat(40)) {
                Ok(nowhere) if world.opens_anything => Some(nowhere),
                Ok(_) | Err(_) => None,
            })
            .ok_or_else(|| OpenPullRequestError::BranchNotPushed(branch.clone()))?;
        let pull = PullRequest {
            number: world.pulls.len() as u64 + 1,
            name: format!("pull request #{}", world.pulls.len() + 1),
            branch: branch.clone(),
            head,
            merged: false,
            closed: false,
            merge_commit: None,
            url: format!("https://forge.test/pull/{}", world.pulls.len() + 1),
        };
        world.pulls.push(pull.clone());
        world.titles.push(title.to_owned());
        Ok(pull)
    }

    fn read_ci(&self, commit: &CommitId) -> Result<CiState, ReadCiError> {
        let mut world = self.world();
        if let Some(error) = world.ci_failures.pop_front() {
            return Err(error);
        }
        world
            .ci
            .get(commit)
            .copied()
            .or(world.new_commits_are)
            .ok_or_else(|| ReadCiError::UnknownCommit(commit.clone()))
    }

    fn rerun(&self, commit: &CommitId) -> Result<(), ReadCiError> {
        let mut world = self.world();
        if let Some(error) = world
            .rerun_failures
            .pop_front()
            .or_else(|| world.ci_failures.pop_front())
        {
            return Err(error);
        }
        world.reruns.push(commit.clone());
        if let Some(state) = world.rerun_ends_as {
            world.ci.insert(commit.clone(), state);
        }
        Ok(())
    }

    fn merged(
        &self,
        repo: &RepoSource,
        number: u64,
        head: &CommitId,
        method: MergeMethod,
    ) -> Result<CommitId, MergeError> {
        let mut world = self.world();
        if let Some(error) = world.merge_failures.pop_front() {
            return Err(error);
        }
        if let Some(updated) = world.moved_until.pop_front() {
            for pull in &mut world.pulls {
                if pull.number == number && !pull.merged {
                    pull.head = updated.clone();
                }
            }
        }
        if let Some(updated) = world.behind_until.pop_front() {
            for pull in &mut world.pulls {
                if pull.number == number && !pull.merged {
                    pull.head = updated.clone();
                }
            }
            world.ci.entry(updated).or_insert(CiState::Pending);
            return Err(MergeError::Behind);
        }
        let fallback = CommitId::parse(&format!("{:040x}", world.merges.len() + 0xf0_0000))
            .map_err(|error| MergeError::Unavailable(Fault::new(error)))?;
        let World {
            pulls,
            conflicting,
            forbidden,
            rebase_forbidden,
            merges,
            follows,
            ..
        } = &mut *world;
        let pull = pulls
            .iter_mut()
            .find(|pull| pull.number == number)
            .ok_or(MergeError::MethodNotAllowed)?;
        if pull.merged {
            return Err(MergeError::AlreadyMerged);
        }
        if pull.head != *head {
            return Err(MergeError::HeadMoved {
                now_at: pull.head.clone(),
            });
        }
        if conflicting.contains(&pull.branch) {
            return Err(MergeError::Conflict);
        }
        if forbidden.contains(&pull.branch) {
            return Err(MergeError::MethodNotAllowed);
        }
        if method == MergeMethod::Rebase && rebase_forbidden.contains(&pull.branch) {
            return Err(MergeError::MethodNotAllowed);
        }
        let merge_commit = follows
            .as_ref()
            .and_then(|workspaces| workspaces.land_on_default(&repo.name, head))
            .unwrap_or(fallback);
        pull.merged = true;
        pull.merge_commit = Some(merge_commit.clone());
        merges.push(FakeMerge {
            method,
            number,
            head: head.clone(),
            merge_commit: merge_commit.clone(),
        });
        Ok(merge_commit)
    }
}

impl Forge for FakeForge {
    fn use_toolchain(&self, toolchain: &Toolchain) {
        self.world().toolchain = toolchain.clone();
    }

    fn finishes_on(
        &self,
        _repo: &RepoSource,
    ) -> impl Future<Output = Result<(), HostUnfit>> + Send {
        ready(
            self.world()
                .unfit
                .clone()
                .map_or(Ok(()), |why| Err(HostUnfit::Cannot(why))),
        )
    }

    fn find_or_open(
        &self,
        _repo: &RepoSource,
        branch: &BranchName,
        title: &str,
    ) -> impl Future<Output = Result<PullRequest, OpenPullRequestError>> + Send {
        self.note_asked("open", branch.as_str());
        ready(self.opened(branch, title))
    }

    fn find(
        &self,
        _repo: &RepoSource,
        branch: &BranchName,
    ) -> impl Future<Output = Result<Option<PullRequest>, OpenPullRequestError>> + Send {
        self.note_asked("find", branch.as_str());
        let known = {
            let world = self.world();
            world.opens_anything || world.pulls.iter().any(|pull| pull.branch == *branch)
        };
        let is_closed = self.world().closed.contains(branch);
        ready(if known {
            self.opened(branch, "").map(|pull| {
                Some(PullRequest {
                    closed: is_closed && !pull.merged,
                    ..pull
                })
            })
        } else {
            self.world().open_failures.pop_front().map_or(Ok(None), Err)
        })
    }

    fn look_at_pulls(
        &self,
        lookups: &[RepoLookup],
    ) -> impl Future<Output = Result<PullLooks, OpenPullRequestError>> + Send {
        let about: Vec<&str> = lookups
            .iter()
            .flat_map(|lookup| lookup.branches.iter().map(BranchName::as_str))
            .collect();
        self.note_asked("look", &about.join(" "));
        if let Some(error) = self.world().look_failures.pop_front() {
            return ready(Err(error));
        }
        let mut found = PullLooks {
            allowance: self.world().allowance,
            ..PullLooks::default()
        };
        for lookup in lookups {
            for branch in &lookup.branches {
                found.looks.insert(
                    (lookup.repo.name.clone(), branch.clone()),
                    self.look(branch),
                );
            }
            if lookup.open_ones {
                found
                    .open
                    .insert(lookup.repo.name.clone(), self.open_branches());
            }
        }
        ready(Ok(found))
    }

    fn close(
        &self,
        _repo: &RepoSource,
        branch: &BranchName,
        comment: &str,
    ) -> impl Future<Output = Result<(), OpenPullRequestError>> + Send {
        let mut world = self.world();
        let open = world
            .pulls
            .iter()
            .any(|pull| pull.branch == *branch && !pull.merged)
            && !world.closed.contains(branch);
        if open {
            world.closed.insert(branch.clone());
            world.comments.push((branch.clone(), comment.to_owned()));
        }
        ready(Ok(()))
    }

    fn ci_at(
        &self,
        _repo: &RepoSource,
        commit: &CommitId,
    ) -> impl Future<Output = Result<CiState, ReadCiError>> + Send {
        self.note_asked("ci", commit.as_str());
        ready(self.read_ci(commit))
    }

    fn failures_at(
        &self,
        _repo: &RepoSource,
        _commit: &CommitId,
    ) -> impl Future<Output = Result<Vec<FailedCheck>, ReadCiError>> + Send {
        let world = self.world();
        ready(if world.failures_unreadable {
            Err(ReadCiError::Unavailable(Fault::new(InjectedFault)))
        } else {
            Ok(world.failures.clone())
        })
    }

    fn release_at(
        &self,
        _repo: &RepoSource,
        commit: &CommitId,
    ) -> impl Future<Output = Result<Option<ReleaseRun>, ReadCiError>> + Send {
        self.note_asked("release", commit.as_str());
        let url = format!("https://forge.test/runs/{commit}");
        ready(Ok(self
            .world()
            .release_as
            .map(|state| ReleaseRun { state, url })))
    }

    fn rerun_failed(
        &self,
        _repo: &RepoSource,
        commit: &CommitId,
    ) -> impl Future<Output = Result<(), ReadCiError>> + Send {
        ready(self.rerun(commit))
    }

    fn merge(
        &self,
        repo: &RepoSource,
        number: u64,
        head: &CommitId,
        method: MergeMethod,
    ) -> impl Future<Output = Result<CommitId, MergeError>> + Send {
        self.note_asked("merge", head.as_str());
        ready(self.merged(repo, number, head, method))
    }
}
