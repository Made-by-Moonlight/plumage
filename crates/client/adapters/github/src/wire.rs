use plumage_client_app::{CiState, PullRequest};
use plumage_kernel::{BranchName, CommitId};
use serde::Deserialize;

use crate::fault::GithubFault;

#[derive(Debug, Deserialize)]
pub struct PullRequestSummary {
    pub number: u64,
    pub state: String,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub merged: Option<bool>,
    #[serde(default)]
    pub merged_at: Option<String>,
    #[serde(default)]
    pub merge_commit_sha: Option<String>,
    #[serde(default)]
    pub mergeable: Option<bool>,
    #[serde(default)]
    pub mergeable_state: Option<String>,
    pub head: PullRequestRef,
}

#[derive(Debug, Deserialize)]
pub struct PullRequestRef {
    #[serde(rename = "ref")]
    pub branch: String,
    pub sha: String,
}

impl PullRequestSummary {
    pub fn is_merged(&self) -> bool {
        self.merged == Some(true) || self.merged_at.is_some()
    }

    pub fn is_open(&self) -> bool {
        self.state.eq_ignore_ascii_case("open")
    }

    pub fn has_conflict(&self) -> bool {
        self.is_open()
            && (self.mergeable == Some(false)
                || self
                    .mergeable_state
                    .as_deref()
                    .is_some_and(|state| state.eq_ignore_ascii_case("dirty")))
    }

    pub fn head_commit(&self) -> Result<CommitId, GithubFault> {
        CommitId::parse(&self.head.sha).map_err(|source| GithubFault::BadCommitId {
            raw: self.head.sha.clone(),
            source,
        })
    }

    pub fn into_pull_request(self) -> Result<PullRequest, GithubFault> {
        let merged = self.is_merged();
        let branch =
            BranchName::parse(&self.head.branch).map_err(|source| GithubFault::BadBranchName {
                raw: self.head.branch,
                source,
            })?;
        let head = CommitId::parse(&self.head.sha).map_err(|source| GithubFault::BadCommitId {
            raw: self.head.sha,
            source,
        })?;
        let merge_commit = if merged {
            self.merge_commit_sha
                .filter(|raw| !raw.trim().is_empty())
                .map(|raw| {
                    CommitId::parse(&raw).map_err(|source| GithubFault::BadCommitId { raw, source })
                })
                .transpose()?
        } else {
            None
        };
        Ok(PullRequest {
            number: self.number,
            branch,
            head,
            merged,
            merge_commit,
        })
    }
}

#[derive(Debug, Deserialize)]
pub struct RepositoryInfo {
    pub default_branch: String,
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
pub enum CheckRunsResponse {
    Pages(Vec<CheckRunsPage>),
    Single(CheckRunsPage),
}

impl CheckRunsResponse {
    pub fn into_runs(self) -> Vec<CheckRun> {
        match self {
            Self::Pages(pages) => pages.into_iter().flat_map(|page| page.check_runs).collect(),
            Self::Single(page) => page.check_runs,
        }
    }
}

#[derive(Debug, Deserialize)]
pub struct CheckRunsPage {
    #[serde(default)]
    pub check_runs: Vec<CheckRun>,
}

#[derive(Debug, Deserialize)]
pub struct CheckRun {
    #[serde(default)]
    pub id: Option<u64>,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub details_url: Option<String>,
    pub status: String,
    #[serde(default)]
    pub conclusion: Option<String>,
    #[serde(default)]
    pub check_suite: Option<CheckSuite>,
}

#[derive(Debug, Deserialize)]
pub struct CheckSuite {
    pub id: u64,
}

#[derive(Debug, Deserialize)]
pub struct JobDetail {
    #[serde(default)]
    pub steps: Vec<JobStep>,
}

#[derive(Debug, Deserialize)]
pub struct JobStep {
    pub name: String,
    #[serde(default)]
    pub conclusion: Option<String>,
}

impl JobDetail {
    pub fn failed_step(self) -> Option<String> {
        self.steps
            .into_iter()
            .find(|step| {
                step.conclusion.as_deref().is_some_and(|conclusion| {
                    conclusion.eq_ignore_ascii_case("failure")
                        || conclusion.eq_ignore_ascii_case("timed_out")
                })
            })
            .map(|step| step.name)
    }
}

#[derive(Debug, Deserialize)]
pub struct Annotation {
    #[serde(default)]
    pub message: Option<String>,
}

pub fn has_no_runner_annotation(annotations: &[Annotation]) -> bool {
    annotations.iter().any(|annotation| {
        annotation
            .message
            .as_deref()
            .is_some_and(|text| text.to_ascii_lowercase().contains("not acquired by runner"))
    })
}

impl CheckRun {
    pub fn queued() -> Self {
        Self {
            id: None,
            name: None,
            details_url: None,
            status: "queued".to_owned(),
            conclusion: None,
            check_suite: None,
        }
    }

    pub fn cancelled(&self) -> bool {
        self.status.eq_ignore_ascii_case("completed")
            && self
                .conclusion
                .as_deref()
                .is_some_and(|conclusion| conclusion.eq_ignore_ascii_case("cancelled"))
    }

    pub fn workflow_run(&self) -> Option<u64> {
        let url = self.details_url.as_deref()?;
        let (_, after) = url.split_once("/actions/runs/")?;
        after.split('/').next()?.parse::<u64>().into_iter().next()
    }

    pub fn job(&self) -> Option<u64> {
        let url = self.details_url.as_deref()?;
        let (_, after) = url.split_once("/actions/runs/")?;
        let (_, job) = after.split_once("/job/")?;
        job.split(['/', '?'])
            .next()?
            .parse::<u64>()
            .into_iter()
            .next()
    }

    pub fn rerun_path(&self) -> Option<String> {
        match (self.workflow_run(), &self.check_suite) {
            (Some(run), _) => Some(format!("actions/runs/{run}/rerun-failed-jobs")),
            (None, Some(suite)) => Some(format!("check-suites/{}/rerequest", suite.id)),
            (None, None) => None,
        }
    }

    pub fn failed(&self) -> bool {
        self.status.eq_ignore_ascii_case("completed")
            && self.conclusion.as_deref().is_some_and(|conclusion| {
                !(conclusion.eq_ignore_ascii_case("success")
                    || conclusion.eq_ignore_ascii_case("neutral")
                    || conclusion.eq_ignore_ascii_case("skipped"))
            })
    }
}

#[derive(Debug, Deserialize)]
pub struct CombinedStatus {
    pub state: String,
    pub total_count: u64,
}

#[derive(Debug, Deserialize)]
pub struct MergeResponse {
    #[serde(default)]
    pub sha: String,
    #[serde(default)]
    pub merged: bool,
    #[serde(default)]
    pub message: String,
}

#[derive(Debug, Deserialize)]
pub struct Count {
    pub total_count: u64,
}

pub fn aggregate_ci(check_runs: &[CheckRun], status: &CombinedStatus) -> CiState {
    let mut signals: usize = 0;
    let mut any_pending = false;
    let mut any_failed = false;

    for run in check_runs {
        signals += 1;
        if !run.status.eq_ignore_ascii_case("completed") {
            any_pending = true;
            continue;
        }
        match run.conclusion.as_deref() {
            Some(conclusion)
                if conclusion.eq_ignore_ascii_case("success")
                    || conclusion.eq_ignore_ascii_case("neutral")
                    || conclusion.eq_ignore_ascii_case("skipped") => {}
            None => any_pending = true,
            Some(_failed_or_unknown) => any_failed = true,
        }
    }

    if status.total_count > 0 {
        signals += 1;
        if status.state.eq_ignore_ascii_case("success") {
        } else if status.state.eq_ignore_ascii_case("pending") {
            any_pending = true;
        } else {
            any_failed = true;
        }
    }

    if any_failed {
        CiState::Failed
    } else if any_pending {
        CiState::Pending
    } else if signals == 0 {
        CiState::Unreported
    } else {
        CiState::Passed
    }
}

pub fn decode_json<T: for<'de> Deserialize<'de>>(
    endpoint: &str,
    bytes: &[u8],
) -> Result<T, GithubFault> {
    serde_json::from_slice(bytes).map_err(|source| GithubFault::BadJson {
        endpoint: endpoint.to_owned(),
        source,
    })
}
