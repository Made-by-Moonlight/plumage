use plumage_client_app::{CiState, PullRequest, ReleaseRun, ReleaseState};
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
    #[serde(default)]
    pub html_url: Option<String>,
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
        let closed = !merged && !self.is_open();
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
            name: format!("pull request #{}", self.number),
            branch,
            head,
            merged,
            closed,
            merge_commit,
            url: self.html_url.unwrap_or_default(),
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
    #[serde(default)]
    pub started_at: Option<String>,
    #[serde(default)]
    pub completed_at: Option<String>,
}

impl JobDetail {
    pub fn failed_step(self) -> Option<JobStep> {
        self.steps.into_iter().find(|step| {
            step.conclusion.as_deref().is_some_and(|conclusion| {
                conclusion.eq_ignore_ascii_case("failure")
                    || conclusion.eq_ignore_ascii_case("timed_out")
            })
        })
    }
}

const TIMESTAMP_SECONDS: usize = 19;
const CLEANUP_MARKER: &str = "Post job cleanup.";

fn seconds(timestamp: &str) -> Option<&str> {
    timestamp.get(..TIMESTAMP_SECONDS)
}

impl JobStep {
    pub fn slice_of<'a>(&self, log: &'a str) -> Vec<&'a str> {
        let window = self
            .started_at
            .as_deref()
            .and_then(seconds)
            .zip(self.completed_at.as_deref().and_then(seconds));
        let Some((from, to)) = window else {
            return before_cleanup(log);
        };
        let mut inside = false;
        let mut kept = Vec::new();
        for line in log.lines() {
            if let Some(stamp) =
                seconds(line).filter(|stamp| stamp.as_bytes().get(4) == Some(&b'-'))
            {
                inside = stamp >= from && stamp <= to;
            }
            if inside {
                kept.push(line);
            }
        }
        if kept.is_empty() {
            before_cleanup(log)
        } else {
            kept
        }
    }
}

const ERROR_MARKER: &str = "##[error]";
const STAMP_SHAPE: &[u8] = b"0000-00-00T00:00:00";

pub fn is_error_line(line: &str) -> bool {
    line.starts_with(ERROR_MARKER)
}

pub fn cleaned_line(raw: &str) -> String {
    let line = without_stamp(raw);
    let mut kept = String::new();
    let mut letters = line.chars().peekable();
    while let Some(letter) = letters.next() {
        if letter == '\u{1b}' && letters.next_if_eq(&'[').is_some() {
            for part in letters.by_ref() {
                if ('@'..='~').contains(&part) {
                    break;
                }
            }
        } else {
            kept.push(letter);
        }
    }
    kept.trim_end_matches('\r').to_owned()
}

fn without_stamp(line: &str) -> &str {
    let bytes = line.as_bytes();
    let stamped = bytes.len() > STAMP_SHAPE.len()
        && bytes
            .iter()
            .zip(STAMP_SHAPE)
            .all(|(is, shape)| match shape {
                b'0' => is.is_ascii_digit(),
                shape => is == shape,
            });
    match line.split_once(' ') {
        Some((_, rest)) if stamped => rest,
        Some(_) | None => line,
    }
}

fn before_cleanup(log: &str) -> Vec<&str> {
    log.lines()
        .enumerate()
        .take_while(|(at, line)| *at == 0 || !line.contains(CLEANUP_MARKER))
        .map(|(_, line)| line)
        .collect()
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
    #[serde(default)]
    pub statuses: Vec<StatusEntry>,
}

#[derive(Debug, Deserialize)]
pub struct StatusEntry {
    #[serde(default)]
    pub context: String,
    #[serde(default)]
    pub state: String,
}

#[derive(Debug, Deserialize)]
pub struct BranchInfo {
    #[serde(default)]
    pub protected: bool,
    #[serde(default)]
    pub protection: Option<Protection>,
}

#[derive(Debug, Deserialize)]
pub struct Protection {
    #[serde(default)]
    pub required_status_checks: Option<RequiredStatusChecks>,
}

#[derive(Debug, Deserialize)]
pub struct RequiredStatusChecks {
    #[serde(default)]
    pub contexts: Vec<String>,
    #[serde(default)]
    pub checks: Vec<RequiredContext>,
}

#[derive(Debug, Deserialize)]
pub struct RequiredContext {
    pub context: String,
}

#[derive(Debug, Deserialize)]
pub struct Rule {
    #[serde(default, rename = "type")]
    pub kind: String,
    #[serde(default)]
    pub parameters: Option<RuleParameters>,
}

#[derive(Debug, Deserialize)]
pub struct RuleParameters {
    #[serde(default)]
    pub required_status_checks: Vec<RequiredContext>,
}

impl BranchInfo {
    pub fn required(self) -> Option<Vec<String>> {
        match self.protection {
            Some(protection) => {
                let named = protection.required_status_checks.map(|required| {
                    required
                        .contexts
                        .into_iter()
                        .chain(required.checks.into_iter().map(|check| check.context))
                });
                Some(named.into_iter().flatten().collect())
            }
            None if self.protected => None,
            None => Some(Vec::new()),
        }
    }
}

pub fn required_by_rules(rules: Vec<Rule>) -> Vec<String> {
    rules
        .into_iter()
        .filter(|rule| rule.kind == "required_status_checks")
        .filter_map(|rule| rule.parameters)
        .flat_map(|parameters| parameters.required_status_checks)
        .map(|check| check.context)
        .collect()
}

impl CheckRun {
    pub fn is_among(&self, required: &[String]) -> bool {
        self.name
            .as_deref()
            .is_none_or(|name| required.iter().any(|context| context == name))
    }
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

#[derive(Debug, Deserialize)]
pub struct WorkflowRunsResponse {
    #[serde(default)]
    pub workflow_runs: Vec<WorkflowRun>,
}

#[derive(Debug, Deserialize)]
pub struct WorkflowRun {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub conclusion: Option<String>,
    #[serde(default)]
    pub html_url: String,
    #[serde(default)]
    pub created_at: String,
}

pub const RELEASE_WORKFLOW: &str = "release";

impl WorkflowRunsResponse {
    pub fn release(self) -> Option<ReleaseRun> {
        self.workflow_runs
            .into_iter()
            .filter(|run| run.name == RELEASE_WORKFLOW)
            .max_by(|a, b| a.created_at.cmp(&b.created_at))
            .map(|run| ReleaseRun {
                state: run.state(),
                url: run.html_url,
            })
    }
}

impl WorkflowRun {
    fn state(&self) -> ReleaseState {
        if self.status != "completed" {
            return ReleaseState::Running;
        }
        match self.conclusion.as_deref() {
            Some("success" | "skipped" | "neutral") => ReleaseState::Passed,
            Some(_) | None => ReleaseState::Failed,
        }
    }
}

pub fn aggregate_ci(check_runs: &[CheckRun], status: &CombinedStatus) -> CiState {
    aggregate(check_runs.iter(), status.total_count > 0, &status.state)
}

pub fn aggregate_required(
    check_runs: &[CheckRun],
    status: &CombinedStatus,
    required: &[String],
) -> CiState {
    let statuses: Vec<&StatusEntry> = status
        .statuses
        .iter()
        .filter(|entry| required.contains(&entry.context))
        .collect();
    let state = if statuses
        .iter()
        .all(|entry| entry.state.eq_ignore_ascii_case("success"))
    {
        "success"
    } else if statuses.iter().any(|entry| {
        entry.state.eq_ignore_ascii_case("failure") || entry.state.eq_ignore_ascii_case("error")
    }) {
        "failure"
    } else {
        "pending"
    };
    let reported = |context: &String| {
        statuses.iter().any(|entry| entry.context == *context)
            || check_runs
                .iter()
                .any(|run| run.name.as_deref() == Some(context.as_str()))
    };
    let all_reported = required.iter().all(reported);
    match aggregate(
        check_runs.iter().filter(|run| run.is_among(required)),
        !statuses.is_empty(),
        state,
    ) {
        CiState::Passed | CiState::Unreported | CiState::Absent if !all_reported => {
            CiState::Pending
        }
        told @ (CiState::Passed
        | CiState::Unreported
        | CiState::Absent
        | CiState::Pending
        | CiState::Failed) => told,
    }
}

fn aggregate<'a>(
    check_runs: impl Iterator<Item = &'a CheckRun>,
    has_status: bool,
    status_state: &str,
) -> CiState {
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

    if has_status {
        signals += 1;
        if status_state.eq_ignore_ascii_case("success") {
        } else if status_state.eq_ignore_ascii_case("pending") {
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

#[cfg(test)]
mod release_tests {
    use plumage_client_app::{ReleaseRun, ReleaseState};

    use super::WorkflowRunsResponse;

    fn read(body: &str) -> Option<ReleaseRun> {
        serde_json::from_str::<WorkflowRunsResponse>(body)
            .unwrap()
            .release()
    }

    fn run(name: &str, status: &str, conclusion: &str, at: &str) -> String {
        format!(
            r#"{{"name":"{name}","status":"{status}","conclusion":{conclusion},"html_url":"https://github.com/o/r/actions/runs/{at}","created_at":"{at}"}}"#
        )
    }

    fn runs(each: &[String]) -> String {
        format!(
            r#"{{"total_count":{},"workflow_runs":[{}]}}"#,
            each.len(),
            each.join(",")
        )
    }

    #[test]
    fn a_repo_with_no_release_run_has_none() {
        assert_eq!(read(&runs(&[])), None);
        let others = [run("ci", "completed", r#""failure""#, "1")];
        assert_eq!(read(&runs(&others)), None);
    }

    #[test]
    fn only_the_release_workflow_counts_and_its_state_comes_from_its_conclusion() {
        let cases = [
            ("completed", r#""success""#, ReleaseState::Passed),
            ("completed", r#""skipped""#, ReleaseState::Passed),
            ("completed", r#""failure""#, ReleaseState::Failed),
            ("completed", r#""timed_out""#, ReleaseState::Failed),
            ("completed", r#""cancelled""#, ReleaseState::Failed),
            ("completed", "null", ReleaseState::Failed),
            ("in_progress", "null", ReleaseState::Running),
            ("queued", "null", ReleaseState::Running),
        ];
        for (status, conclusion, state) in cases {
            let each = [
                run("ci", "completed", r#""failure""#, "9"),
                run("release", status, conclusion, "2"),
            ];
            let found = read(&runs(&each)).unwrap();
            assert_eq!(found.state, state, "{status} {conclusion}");
            assert_eq!(found.url, "https://github.com/o/r/actions/runs/2");
        }
    }

    #[test]
    fn the_latest_release_run_of_a_commit_is_the_one_read() {
        let each = [
            run(
                "release",
                "completed",
                r#""failure""#,
                "2026-12-30T10:00:00Z",
            ),
            run(
                "release",
                "completed",
                r#""success""#,
                "2026-12-30T11:00:00Z",
            ),
        ];
        assert_eq!(read(&runs(&each)).unwrap().state, ReleaseState::Passed);
    }
}
