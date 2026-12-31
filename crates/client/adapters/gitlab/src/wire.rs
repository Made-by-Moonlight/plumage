use plumage_client_app::PullRequest;
use plumage_kernel::{BranchName, CommitId};
use serde::Deserialize;

use crate::fault::GitlabFault;

pub fn commit_id(raw: &str) -> Result<CommitId, GitlabFault> {
    CommitId::parse(raw).map_err(|source| GitlabFault::BadCommitId {
        raw: raw.to_owned(),
        source,
    })
}

#[derive(Debug, Clone, Deserialize)]
pub struct MergeRequest {
    pub iid: u64,
    pub state: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub draft: bool,
    #[serde(default)]
    pub sha: Option<String>,
    pub source_branch: String,
    pub target_branch: String,
    #[serde(default)]
    pub source_project_id: Option<u64>,
    #[serde(default)]
    pub target_project_id: Option<u64>,
    #[serde(default)]
    pub merge_commit_sha: Option<String>,
    #[serde(default)]
    pub squash_commit_sha: Option<String>,
    #[serde(default)]
    pub detailed_merge_status: Option<String>,
    #[serde(default)]
    pub merge_error: Option<String>,
    #[serde(default)]
    pub rebase_in_progress: Option<bool>,
    #[serde(default)]
    pub web_url: Option<String>,
}

impl MergeRequest {
    pub fn is_open(&self) -> bool {
        self.state == "opened" || self.is_locked()
    }

    pub fn is_locked(&self) -> bool {
        self.state == "locked"
    }

    pub fn is_merged(&self) -> bool {
        self.state == "merged"
    }

    pub fn is_from_the_project(&self) -> bool {
        self.source_project_id == self.target_project_id
    }

    pub fn is_rebasing(&self) -> bool {
        self.rebase_in_progress == Some(true)
    }

    pub fn head(&self) -> Result<CommitId, GitlabFault> {
        let raw = self
            .sha
            .as_deref()
            .ok_or(GitlabFault::NoHead { number: self.iid })?;
        commit_id(raw)
    }

    pub fn error(&self) -> Option<&str> {
        self.merge_error
            .as_deref()
            .map(str::trim)
            .filter(|error| !error.is_empty())
    }

    pub fn made_commit(&self) -> Option<&str> {
        self.merge_commit_sha
            .as_deref()
            .or(self.squash_commit_sha.as_deref())
            .filter(|sha| !sha.is_empty())
    }

    pub fn undrafted_title(&self) -> &str {
        if !self.draft {
            return &self.title;
        }
        ["Draft:", "[Draft]", "(Draft)"]
            .iter()
            .find_map(|mark| {
                let start = self.title.get(..mark.len())?;
                let rest = self.title.get(mark.len()..)?;
                start.eq_ignore_ascii_case(mark).then(|| rest.trim_start())
            })
            .unwrap_or(&self.title)
    }

    pub fn into_pull_request(
        self,
        head: CommitId,
        merge_commit: Option<CommitId>,
    ) -> Result<PullRequest, GitlabFault> {
        let merged = self.is_merged();
        let closed = !merged && !self.is_open();
        let branch = BranchName::parse(&self.source_branch).map_err(|source| {
            GitlabFault::BadBranchName {
                raw: self.source_branch,
                source,
            }
        })?;
        Ok(PullRequest {
            number: self.iid,
            name: format!("merge request !{}", self.iid),
            branch,
            head,
            merged,
            closed,
            merge_commit,
            url: self.web_url.unwrap_or_default(),
        })
    }
}

#[derive(Debug, Deserialize)]
pub struct ProjectInfo {
    #[serde(default)]
    pub default_branch: Option<String>,
    #[serde(default)]
    pub squash_option: Option<String>,
    #[serde(default)]
    pub ci_config_path: Option<String>,
    #[serde(default)]
    pub builds_access_level: Option<String>,
}

const DEFAULT_CI_CONFIG: &str = ".gitlab-ci.yml";

pub enum CiConfig<'a> {
    InRepo(&'a str),
    Elsewhere,
}

impl ProjectInfo {
    pub fn always_squashes(&self) -> bool {
        self.squash_option.as_deref() == Some("always")
    }

    pub fn never_squashes(&self) -> bool {
        self.squash_option.as_deref() == Some("never")
    }

    pub fn has_no_ci(&self) -> bool {
        self.builds_access_level.as_deref() == Some("disabled")
    }

    pub fn ci_config(&self) -> CiConfig<'_> {
        match self.ci_config_path.as_deref().map(str::trim) {
            Some(path) if path.contains('@') || path.contains("://") => CiConfig::Elsewhere,
            Some(path) if !path.is_empty() => CiConfig::InRepo(path),
            Some(_) | None => CiConfig::InRepo(DEFAULT_CI_CONFIG),
        }
    }
}

#[derive(Debug, Deserialize)]
pub struct Branch {
    pub commit: Commit,
}

#[derive(Debug, Deserialize)]
pub struct Commit {
    pub id: String,
    #[serde(default)]
    pub parent_ids: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PipelineState {
    Going,
    Passed,
    Failed,
    WaitsForAPerson,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Pipeline {
    pub id: u64,
    #[serde(default)]
    pub project_id: Option<u64>,
    #[serde(default)]
    pub sha: String,
    #[serde(default, rename = "ref")]
    pub branch: String,
    pub status: String,
    #[serde(default)]
    pub web_url: String,
    #[serde(default)]
    pub yaml_errors: Option<String>,
}

impl Pipeline {
    pub fn runs_on_a_merged_result(&self) -> bool {
        self.branch.starts_with("refs/merge-requests/")
            && (self.branch.ends_with("/merge") || self.branch.ends_with("/train"))
    }

    pub fn state(&self) -> PipelineState {
        match self.status.as_str() {
            "success" | "skipped" => PipelineState::Passed,
            "failed" | "canceled" => PipelineState::Failed,
            "manual" => PipelineState::WaitsForAPerson,
            _created_queued_running_or_unknown => PipelineState::Going,
        }
    }
}

pub fn latest_per_ref(mut pipelines: Vec<Pipeline>) -> Vec<Pipeline> {
    pipelines.sort_unstable_by_key(|pipeline| std::cmp::Reverse(pipeline.id));
    let mut latest: Vec<Pipeline> = Vec::new();
    for pipeline in pipelines {
        if latest.iter().all(|kept| kept.branch != pipeline.branch) {
            latest.push(pipeline);
        }
    }
    latest
}

#[derive(Debug, Deserialize)]
pub struct Job {
    pub id: u64,
    pub name: String,
    #[serde(default)]
    pub allow_failure: bool,
    #[serde(default)]
    pub downstream_pipeline: Option<Pipeline>,
}

#[derive(Debug, Deserialize)]
pub struct CommitStatus {
    pub name: String,
    pub status: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub allow_failure: bool,
}

impl CommitStatus {
    pub fn failed(&self) -> bool {
        !self.allow_failure && matches!(self.status.as_str(), "failed" | "canceled")
    }
}
