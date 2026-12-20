use std::collections::{HashMap, HashSet, VecDeque};
use std::future::{Future, ready};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use plumage_client_app::{
    CiState, Forge, MergeError, OpenPullRequestError, PullRequest, ReadCiError, RepoSource,
};
use plumage_kernel::{BranchName, CommitId, Fault};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FakeMerge {
    pub number: u64,
    pub head: CommitId,
    pub merge_commit: CommitId,
}

#[derive(Debug, Default)]
struct World {
    pulls: Vec<PullRequest>,
    branches: HashMap<BranchName, CommitId>,
    ci: HashMap<CommitId, CiState>,
    conflicting: HashSet<BranchName>,
    forbidden: HashSet<BranchName>,
    merges: Vec<FakeMerge>,
    open_failures: VecDeque<OpenPullRequestError>,
    ci_failures: VecDeque<ReadCiError>,
    merge_failures: VecDeque<MergeError>,
}

#[derive(Debug, Clone, Default)]
pub struct FakeForge(Arc<Mutex<World>>);

impl FakeForge {
    pub fn new() -> Self {
        Self::default()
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

    pub fn report_ci(&self, commit: &CommitId, state: CiState) {
        self.world().ci.insert(commit.clone(), state);
    }

    pub fn conflict(&self, branch: &BranchName) {
        self.world().conflicting.insert(branch.clone());
    }

    pub fn forbid_merging(&self, branch: &BranchName) {
        self.world().forbidden.insert(branch.clone());
    }

    pub fn fail_next_open(&self, error: OpenPullRequestError) {
        self.world().open_failures.push_back(error);
    }

    pub fn fail_next_ci(&self, error: ReadCiError) {
        self.world().ci_failures.push_back(error);
    }

    pub fn fail_next_merge(&self, error: MergeError) {
        self.world().merge_failures.push_back(error);
    }

    pub fn pulls(&self) -> Vec<PullRequest> {
        self.world().pulls.clone()
    }

    pub fn merges(&self) -> Vec<FakeMerge> {
        self.world().merges.clone()
    }
}

impl FakeForge {
    fn opened(&self, branch: &BranchName) -> Result<PullRequest, OpenPullRequestError> {
        let mut world = self.world();
        if let Some(error) = world.open_failures.pop_front() {
            return Err(error);
        }
        if let Some(pull) = world.pulls.iter().find(|pull| pull.branch == *branch) {
            return Ok(pull.clone());
        }
        let head = world
            .branches
            .get(branch)
            .cloned()
            .ok_or_else(|| OpenPullRequestError::BranchNotPushed(branch.clone()))?;
        let pull = PullRequest {
            number: world.pulls.len() as u64 + 1,
            branch: branch.clone(),
            head,
            merged: false,
        };
        world.pulls.push(pull.clone());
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
            .ok_or_else(|| ReadCiError::UnknownCommit(commit.clone()))
    }

    fn merged(&self, number: u64, head: &CommitId) -> Result<CommitId, MergeError> {
        let mut world = self.world();
        if let Some(error) = world.merge_failures.pop_front() {
            return Err(error);
        }
        let merge_commit = CommitId::parse(&format!("{:040x}", world.merges.len() + 0xf0_0000))
            .map_err(|error| MergeError::Unavailable(Fault::new(error)))?;
        let World {
            pulls,
            conflicting,
            forbidden,
            merges,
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
        pull.merged = true;
        merges.push(FakeMerge {
            number,
            head: head.clone(),
            merge_commit: merge_commit.clone(),
        });
        Ok(merge_commit)
    }
}

impl Forge for FakeForge {
    fn find_or_open(
        &self,
        _repo: &RepoSource,
        branch: &BranchName,
        _title: &str,
    ) -> impl Future<Output = Result<PullRequest, OpenPullRequestError>> + Send {
        ready(self.opened(branch))
    }

    fn ci_at(
        &self,
        _repo: &RepoSource,
        commit: &CommitId,
    ) -> impl Future<Output = Result<CiState, ReadCiError>> + Send {
        ready(self.read_ci(commit))
    }

    fn merge(
        &self,
        _repo: &RepoSource,
        number: u64,
        head: &CommitId,
    ) -> impl Future<Output = Result<CommitId, MergeError>> + Send {
        ready(self.merged(number, head))
    }
}
