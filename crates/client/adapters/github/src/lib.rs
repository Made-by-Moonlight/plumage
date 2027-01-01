mod fault;
mod gh;
mod looks;
mod releases;
mod remote;
mod wire;

pub use releases::GithubReleases;

use std::path::PathBuf;
use std::time::Duration;

use plumage_client_app::{
    CiState, FailedCheck, Forge, HostLogin, HostUnfit, MergeError, MergeMethod,
    OpenPullRequestError, PullLooks, PullRequest, ReadCiError, ReleaseRun, RepoLookup, RepoSource,
    Toolchain,
};
use plumage_client_domain::{excerpt_of, is_semantic};
use plumage_kernel::{BranchName, CommitId, Fault};

use crate::fault::GithubFault;
use crate::gh::{ApiErrorDetail, GhCli, GhFailure};
use crate::looks::{GRAPHQL, HostLook};
use crate::remote::{GITHUB, Repository, SSH_HOST};
use crate::wire::{
    Annotation, BranchInfo, CheckRun, CheckRunsResponse, CombinedStatus, Count, JobDetail,
    MergeResponse, PullRequestSummary, RepositoryInfo, Rule, WorkflowRunsResponse, aggregate_ci,
    aggregate_required, decode_json, has_no_runner_annotation, required_by_rules,
};

#[derive(Debug, Clone)]
pub struct GithubForge {
    gh: GhCli,
}

impl Default for GithubForge {
    fn default() -> Self {
        Self::new()
    }
}

impl GithubForge {
    pub fn new() -> Self {
        Self { gh: GhCli::new() }
    }

    pub fn with_program(program: impl Into<PathBuf>) -> Self {
        Self {
            gh: GhCli::with_program(program.into()),
        }
    }

    #[must_use]
    pub fn with_timeout(mut self, limit: Duration) -> Self {
        self.gh = self.gh.with_timeout(limit);
        self
    }

    pub fn is_home(host: &str) -> bool {
        host == GITHUB || host == SSH_HOST
    }

    pub async fn login_to(&self, host: &str) -> HostLogin {
        self.gh.login_to(host).await
    }

    async fn read_check_runs(
        &self,
        parsed: &Repository,
        commit: &CommitId,
    ) -> Result<CheckRunsResponse, ReadCiError> {
        let endpoint = format!("{}/commits/{}/check-runs", parsed.api_prefix(), commit);
        let stdout = self
            .gh
            .api(
                &parsed.host,
                &endpoint,
                [
                    "--paginate",
                    "--slurp",
                    "-X",
                    "GET",
                    endpoint.as_str(),
                    "-f",
                    "filter=latest",
                    "-f",
                    "per_page=100",
                ],
            )
            .await
            .map_err(|failure| map_ci_failure(failure, commit))?;
        decode_json(&endpoint, &stdout).map_err(ci_unavailable)
    }

    async fn required_checks(
        &self,
        parsed: &Repository,
        commit: &CommitId,
    ) -> Result<Vec<String>, ReadCiError> {
        let info_endpoint = parsed.api_prefix();
        let stdout = self
            .gh
            .api(
                &parsed.host,
                &info_endpoint,
                ["-X", "GET", info_endpoint.as_str()],
            )
            .await
            .map_err(|failure| map_ci_failure(failure, commit))?;
        let info: RepositoryInfo = decode_json(&info_endpoint, &stdout).map_err(ci_unavailable)?;
        let base = info.default_branch;

        let branch_endpoint = format!("{}/branches/{base}", parsed.api_prefix());
        let stdout = self
            .gh
            .api(
                &parsed.host,
                &branch_endpoint,
                ["-X", "GET", branch_endpoint.as_str()],
            )
            .await
            .map_err(|failure| map_ci_failure(failure, commit))?;
        let branch: BranchInfo = decode_json(&branch_endpoint, &stdout).map_err(ci_unavailable)?;
        let mut required = branch.required().ok_or_else(|| {
            ci_unavailable(GithubFault::RequiredChecksUnreadable {
                branch: base.clone(),
            })
        })?;

        let rules_endpoint = format!("{}/rules/branches/{base}", parsed.api_prefix());
        match self
            .gh
            .api(
                &parsed.host,
                &rules_endpoint,
                ["-X", "GET", rules_endpoint.as_str()],
            )
            .await
        {
            Ok(stdout) => {
                let rules: Vec<Rule> =
                    decode_json(&rules_endpoint, &stdout).map_err(ci_unavailable)?;
                required.extend(required_by_rules(rules));
            }
            Err(GhFailure::Api { status: 404, .. }) => {}
            Err(failure) => return Err(map_ci_failure(failure, commit)),
        }
        Ok(required)
    }

    async fn required_among(
        &self,
        parsed: &Repository,
        runs: Vec<CheckRun>,
        commit: &CommitId,
    ) -> Result<Vec<CheckRun>, ReadCiError> {
        if !runs.iter().any(CheckRun::failed) {
            return Ok(runs);
        }
        let required = self.required_checks(parsed, commit).await?;
        if required.is_empty() {
            return Ok(runs);
        }
        Ok(runs
            .into_iter()
            .filter(|run| run.is_among(&required))
            .collect())
    }

    async fn has_ci(&self, parsed: &Repository, commit: &CommitId) -> Result<bool, ReadCiError> {
        for path in [
            "actions/workflows",
            "commits/HEAD/check-runs",
            "commits/HEAD/status",
        ] {
            let endpoint = format!("{}/{path}", parsed.api_prefix());
            let stdout = self
                .gh
                .api(&parsed.host, &endpoint, ["-X", "GET", endpoint.as_str()])
                .await
                .map_err(|failure| map_ci_failure(failure, commit))?;
            let found: Count = decode_json(&endpoint, &stdout).map_err(ci_unavailable)?;
            if found.total_count > 0 {
                return Ok(true);
            }
        }
        Ok(false)
    }

    async fn failed_check(
        &self,
        parsed: &Repository,
        run: &CheckRun,
        commit: &CommitId,
    ) -> Result<FailedCheck, ReadCiError> {
        let job = run
            .name
            .clone()
            .unwrap_or_else(|| "unnamed check".to_owned());
        let Some(id) = run.job() else {
            return Ok(FailedCheck {
                job,
                step: None,
                first_error: Vec::new(),
                log_tail: Vec::new(),
            });
        };
        let detail_endpoint = format!("{}/actions/jobs/{id}", parsed.api_prefix());
        let detail_stdout = match self
            .gh
            .api(
                &parsed.host,
                &detail_endpoint,
                ["-X", "GET", detail_endpoint.as_str()],
            )
            .await
        {
            Ok(stdout) => stdout,
            Err(failure) => return unreadable_job(job, failure, commit),
        };
        let detail: JobDetail = match decode_json(&detail_endpoint, &detail_stdout) {
            Ok(detail) => detail,
            Err(_) => {
                return Ok(FailedCheck {
                    job,
                    step: None,
                    first_error: Vec::new(),
                    log_tail: Vec::new(),
                });
            }
        };
        let step = detail.failed_step();
        let log_endpoint = format!("{detail_endpoint}/logs");
        let log = match self
            .gh
            .api(
                &parsed.host,
                &log_endpoint,
                ["-X", "GET", log_endpoint.as_str()],
            )
            .await
        {
            Ok(log) => log,
            Err(failure) => {
                return unreadable_job(job, failure, commit).map(|check| FailedCheck {
                    step: step.map(|step| step.name),
                    ..check
                });
            }
        };
        let text = String::from_utf8_lossy(&log);
        let lines: Vec<String> = match &step {
            Some(step) => step.slice_of(&text),
            None => text.lines().collect(),
        }
        .into_iter()
        .map(wire::cleaned_line)
        .collect();
        let excerpt = excerpt_of(&lines, wire::is_error_line);
        Ok(FailedCheck {
            job,
            step: step.map(|step| step.name),
            first_error: excerpt.around_error,
            log_tail: excerpt.end,
        })
    }

    async fn is_stranded(
        &self,
        parsed: &Repository,
        run: &CheckRun,
        commit: &CommitId,
    ) -> Result<bool, ReadCiError> {
        let Some(id) = run.id.filter(|_| run.cancelled()) else {
            return Ok(false);
        };
        let endpoint = format!("{}/check-runs/{id}/annotations", parsed.api_prefix());
        let stdout = self
            .gh
            .api(
                &parsed.host,
                &endpoint,
                ["-X", "GET", endpoint.as_str(), "-f", "per_page=100"],
            )
            .await
            .map_err(|failure| map_ci_failure(failure, commit))?;
        let annotations: Vec<Annotation> =
            decode_json(&endpoint, &stdout).map_err(ci_unavailable)?;
        Ok(has_no_runner_annotation(&annotations))
    }

    async fn rerun_stranded(
        &self,
        parsed: &Repository,
        runs: Vec<CheckRun>,
        commit: &CommitId,
    ) -> Result<Vec<CheckRun>, ReadCiError> {
        let mut kept = Vec::new();
        let mut workflow_runs: Vec<u64> = Vec::new();
        for run in runs {
            if self.is_stranded(parsed, &run, commit).await? {
                workflow_runs.extend(run.workflow_run());
            } else {
                kept.push(run);
            }
        }
        workflow_runs.sort_unstable();
        workflow_runs.dedup();
        for workflow_run in &workflow_runs {
            let endpoint = format!(
                "{}/actions/runs/{workflow_run}/rerun-failed-jobs",
                parsed.api_prefix()
            );
            match self
                .gh
                .api(&parsed.host, &endpoint, ["-X", "POST", endpoint.as_str()])
                .await
            {
                Ok(_)
                | Err(GhFailure::Api {
                    status: 403 | 409, ..
                }) => {}
                Err(failure) => return Err(map_ci_failure(failure, commit)),
            }
        }
        if !workflow_runs.is_empty() {
            kept.push(CheckRun::queued());
        }
        Ok(kept)
    }

    async fn pulls_of(
        &self,
        repo: &Repository,
        branch: &BranchName,
    ) -> Result<Vec<PullRequestSummary>, OpenPullRequestError> {
        let endpoint = format!("{}/pulls", repo.api_prefix());
        let head_filter = format!("head={}:{}", repo.owner, branch.as_str());
        let stdout = self
            .gh
            .api(
                &repo.host,
                &endpoint,
                [
                    "-X",
                    "GET",
                    endpoint.as_str(),
                    "-f",
                    head_filter.as_str(),
                    "-f",
                    "state=all",
                    "-f",
                    "per_page=100",
                ],
            )
            .await
            .map_err(map_open_failure)?;
        let pulls: Vec<PullRequestSummary> =
            decode_json(&endpoint, &stdout).map_err(open_unavailable)?;
        Ok(pulls
            .into_iter()
            .filter(|pull| pull.head.branch == branch.as_str())
            .collect())
    }

    async fn find_existing_pull(
        &self,
        repo: &Repository,
        branch: &BranchName,
        title: &str,
    ) -> Result<Option<PullRequest>, OpenPullRequestError> {
        let mut matching = self.pulls_of(repo, branch).await?;
        if let Some(pos) = matching.iter().position(PullRequestSummary::is_open) {
            let open = matching.swap_remove(pos);
            if is_semantic(title) && open.title.as_deref().is_some_and(|is| !is_semantic(is)) {
                self.retitle(repo, open.number, title).await?;
            }
            return open.into_pull_request().map(Some).map_err(open_unavailable);
        }
        if let Some(pos) = matching.iter().position(PullRequestSummary::is_merged) {
            let merged = matching.swap_remove(pos);
            return merged
                .into_pull_request()
                .map(Some)
                .map_err(open_unavailable);
        }
        Ok(None)
    }

    async fn retitle(
        &self,
        repo: &Repository,
        number: u64,
        title: &str,
    ) -> Result<(), OpenPullRequestError> {
        let endpoint = format!("{}/pulls/{number}", repo.api_prefix());
        let field = format!("title={title}");
        self.gh
            .api(
                &repo.host,
                &endpoint,
                ["-X", "PATCH", endpoint.as_str(), "-f", field.as_str()],
            )
            .await
            .map_err(map_open_failure)?;
        Ok(())
    }

    async fn default_branch(&self, repo: &Repository) -> Result<String, OpenPullRequestError> {
        let endpoint = repo.api_prefix();
        let stdout = self
            .gh
            .api(&repo.host, &endpoint, ["-X", "GET", endpoint.as_str()])
            .await
            .map_err(map_open_failure)?;
        let info: RepositoryInfo = decode_json(&endpoint, &stdout).map_err(open_unavailable)?;
        if info.default_branch.trim().is_empty() {
            return Err(open_unavailable(GithubFault::EmptyDefaultBranch {
                repo: repo.slug(),
            }));
        }
        Ok(info.default_branch)
    }

    async fn create_pull(
        &self,
        repo: &Repository,
        branch: &BranchName,
        base: &str,
        title: &str,
    ) -> Result<PullRequest, OpenPullRequestError> {
        let endpoint = format!("{}/pulls", repo.api_prefix());
        let title_field = format!("title={title}");
        let head_field = format!("head={}", branch.as_str());
        let base_field = format!("base={base}");
        let created = self
            .gh
            .api(
                &repo.host,
                &endpoint,
                [
                    "-X",
                    "POST",
                    endpoint.as_str(),
                    "-f",
                    title_field.as_str(),
                    "-f",
                    head_field.as_str(),
                    "-f",
                    base_field.as_str(),
                    "-f",
                    "body=",
                ],
            )
            .await;
        match created {
            Ok(stdout) => {
                let pull: PullRequestSummary =
                    decode_json(&endpoint, &stdout).map_err(open_unavailable)?;
                pull.into_pull_request().map_err(open_unavailable)
            }
            Err(GhFailure::Api {
                status: 422,
                ref errors,
                ..
            }) if is_head_branch_missing(errors) => {
                Err(OpenPullRequestError::BranchNotPushed(branch.clone()))
            }
            Err(GhFailure::Api {
                status: 422,
                ref message,
                ref errors,
                ..
            }) if is_pull_already_exists(message, errors) => {
                if let Some(existing) = self.find_existing_pull(repo, branch, title).await? {
                    Ok(existing)
                } else {
                    Err(open_unavailable(GithubFault::Api {
                        endpoint,
                        status: 422,
                        message: message.clone(),
                    }))
                }
            }
            Err(failure) => Err(map_open_failure(failure)),
        }
    }

    async fn fetch_pull_for_merge(
        &self,
        repo: &Repository,
        number: u64,
    ) -> Result<PullRequestSummary, MergeError> {
        let endpoint = format!("{}/pulls/{number}", repo.api_prefix());
        let stdout = self
            .gh
            .api(&repo.host, &endpoint, ["-X", "GET", endpoint.as_str()])
            .await
            .map_err(map_merge_failure)?;
        decode_json(&endpoint, &stdout).map_err(merge_unavailable)
    }

    async fn diagnose_merge_refusal(
        &self,
        repo: &Repository,
        number: u64,
        expected_head: &CommitId,
        status: u16,
        endpoint: String,
        message: String,
    ) -> MergeError {
        let pull = match self.fetch_pull_for_merge(repo, number).await {
            Ok(pull) => pull,
            Err(error) => return error,
        };
        if pull.is_merged() {
            return MergeError::AlreadyMerged;
        }
        let actual_head = match pull.head_commit() {
            Ok(commit) => commit,
            Err(fault) => return merge_unavailable(fault),
        };
        if actual_head != *expected_head {
            return MergeError::HeadMoved {
                now_at: actual_head,
            };
        }
        if pull.has_conflict() || message.to_ascii_lowercase().contains("conflict") {
            return MergeError::Conflict;
        }
        if status == 405 {
            return MergeError::MethodNotAllowed;
        }
        merge_unavailable(GithubFault::Api {
            endpoint,
            status,
            message,
        })
    }

    async fn require_clean(
        &self,
        repo: &Repository,
        number: u64,
        expected_head: &CommitId,
    ) -> Result<(), MergeError> {
        let pull = self.fetch_pull_for_merge(repo, number).await?;
        if pull.is_merged() {
            return Err(MergeError::AlreadyMerged);
        }
        let actual_head = pull.head_commit().map_err(merge_unavailable)?;
        if actual_head != *expected_head {
            return Err(MergeError::HeadMoved {
                now_at: actual_head,
            });
        }
        if !pull.is_open() {
            return Err(MergeError::NotClean {
                state: pull.state.clone(),
            });
        }
        match pull.mergeable_state.as_deref() {
            Some(state) if state.eq_ignore_ascii_case("clean") => Ok(()),
            Some(state) if state.eq_ignore_ascii_case("behind") => {
                self.update_branch(repo, number, expected_head).await?;
                Err(MergeError::Behind)
            }
            Some(state) if state.eq_ignore_ascii_case("dirty") => Err(MergeError::Conflict),
            None => Err(MergeError::Computing),
            Some(state) if state.eq_ignore_ascii_case("unknown") => Err(MergeError::Computing),
            Some(state) => Err(MergeError::NotClean {
                state: state.to_owned(),
            }),
        }
    }

    async fn update_branch(
        &self,
        repo: &Repository,
        number: u64,
        expected_head: &CommitId,
    ) -> Result<(), MergeError> {
        let endpoint = format!("{}/pulls/{number}/update-branch", repo.api_prefix());
        let head_field = format!("expected_head_sha={expected_head}");
        let updated = self
            .gh
            .api(
                &repo.host,
                &endpoint,
                ["-X", "PUT", endpoint.as_str(), "-f", head_field.as_str()],
            )
            .await;
        match updated {
            Ok(_) => Ok(()),
            Err(GhFailure::Api {
                status: 422,
                endpoint,
                message,
                errors: _,
            }) => Err(self
                .diagnose_merge_refusal(repo, number, expected_head, 422, endpoint, message)
                .await),
            Err(failure) => Err(map_merge_failure(failure)),
        }
    }
}

impl Forge for GithubForge {
    fn use_toolchain(&self, toolchain: &Toolchain) {
        self.gh.use_toolchain(toolchain);
    }

    async fn finishes_on(&self, repo: &RepoSource) -> Result<(), HostUnfit> {
        let parsed = Repository::parse(&repo.remote)
            .map_err(|fault| HostUnfit::Cannot(fault.to_string()))?;
        let host = parsed.host;
        match self.login_to(&host).await {
            HostLogin::LoggedIn => Ok(()),
            HostLogin::NotLoggedIn => Err(HostUnfit::Cannot(format!(
                "gh is not logged in to {host}; run `gh auth login --hostname {host}`"
            ))),
            HostLogin::NoProgram => Err(HostUnfit::Cannot(
                "gh is not installed, or not in a folder Plumage looks in; install it or \
                 name its folder with `plumage toolchain --path DIR`"
                    .to_owned(),
            )),
            HostLogin::Unreachable(why) | HostLogin::Failed(why) => Err(HostUnfit::Cannot(
                format!("gh could not tell whether it is logged in to {host}: {why}"),
            )),
        }
    }

    async fn find_or_open(
        &self,
        repo: &RepoSource,
        branch: &BranchName,
        title: &str,
    ) -> Result<PullRequest, OpenPullRequestError> {
        let parsed = Repository::parse(&repo.remote).map_err(open_unavailable)?;
        if let Some(existing) = self.find_existing_pull(&parsed, branch, title).await? {
            return Ok(existing);
        }
        let base = self.default_branch(&parsed).await?;
        self.create_pull(&parsed, branch, &base, title).await
    }

    async fn find(
        &self,
        repo: &RepoSource,
        branch: &BranchName,
    ) -> Result<Option<PullRequest>, OpenPullRequestError> {
        let parsed = Repository::parse(&repo.remote).map_err(open_unavailable)?;
        let mut pulls = self.pulls_of(&parsed, branch).await?;
        pulls.sort_by_key(|pull| (!pull.is_open(), !pull.is_merged()));
        let found = pulls.into_iter().next();
        found
            .map(PullRequestSummary::into_pull_request)
            .transpose()
            .map_err(open_unavailable)
    }

    async fn look_at_pulls(
        &self,
        lookups: &[RepoLookup],
    ) -> Result<PullLooks, OpenPullRequestError> {
        let mut found = PullLooks::default();
        for host in HostLook::by_host(lookups).map_err(open_unavailable)? {
            let query = format!("query={}", host.query());
            let answer = self
                .gh
                .api(&host.host, GRAPHQL, [GRAPHQL, "-f", query.as_str()])
                .await
                .map_err(map_open_failure)?;
            host.read(&answer, &mut found).map_err(open_unavailable)?;
        }
        Ok(found)
    }

    async fn close(
        &self,
        repo: &RepoSource,
        branch: &BranchName,
        comment: &str,
    ) -> Result<(), OpenPullRequestError> {
        let parsed = Repository::parse(&repo.remote).map_err(open_unavailable)?;
        let pulls = self.pulls_of(&parsed, branch).await?;
        for pull in pulls.iter().filter(|pull| pull.is_open()) {
            let said = format!("{}/issues/{}/comments", parsed.api_prefix(), pull.number);
            let body = format!("body={comment}");
            self.gh
                .api(
                    &parsed.host,
                    &said,
                    ["-X", "POST", said.as_str(), "-f", body.as_str()],
                )
                .await
                .map_err(map_open_failure)?;
            let endpoint = format!("{}/pulls/{}", parsed.api_prefix(), pull.number);
            self.gh
                .api(
                    &parsed.host,
                    &endpoint,
                    ["-X", "PATCH", endpoint.as_str(), "-f", "state=closed"],
                )
                .await
                .map_err(map_open_failure)?;
        }
        Ok(())
    }

    async fn ci_at(&self, repo: &RepoSource, commit: &CommitId) -> Result<CiState, ReadCiError> {
        let parsed = Repository::parse(&repo.remote).map_err(ci_unavailable)?;
        let check_runs = self.read_check_runs(&parsed, commit).await?.into_runs();
        let check_runs = self.rerun_stranded(&parsed, check_runs, commit).await?;

        let status_endpoint = format!("{}/commits/{}/status", parsed.api_prefix(), commit);
        let status_stdout = self
            .gh
            .api(
                &parsed.host,
                &status_endpoint,
                ["-X", "GET", status_endpoint.as_str()],
            )
            .await
            .map_err(|failure| map_ci_failure(failure, commit))?;
        let combined: CombinedStatus =
            decode_json(&status_endpoint, &status_stdout).map_err(ci_unavailable)?;

        let mut state = aggregate_ci(&check_runs, &combined);
        if matches!(state, CiState::Failed | CiState::Pending) {
            let required = self.required_checks(&parsed, commit).await?;
            if !required.is_empty() {
                state = aggregate_required(&check_runs, &combined, &required);
            }
        }
        match state {
            CiState::Unreported if !self.has_ci(&parsed, commit).await? => Ok(CiState::Absent),
            state @ (CiState::Unreported
            | CiState::Absent
            | CiState::Pending
            | CiState::Passed
            | CiState::Failed) => Ok(state),
        }
    }

    async fn failures_at(
        &self,
        repo: &RepoSource,
        commit: &CommitId,
    ) -> Result<Vec<FailedCheck>, ReadCiError> {
        let parsed = Repository::parse(&repo.remote).map_err(ci_unavailable)?;
        let runs = self.read_check_runs(&parsed, commit).await?.into_runs();
        let runs = self.required_among(&parsed, runs, commit).await?;
        let mut failures = Vec::new();
        for run in runs.iter().filter(|run| run.failed()) {
            failures.push(self.failed_check(&parsed, run, commit).await?);
        }
        Ok(failures)
    }

    async fn rerun_failed(&self, repo: &RepoSource, commit: &CommitId) -> Result<(), ReadCiError> {
        let parsed = Repository::parse(&repo.remote).map_err(ci_unavailable)?;
        let runs = self.read_check_runs(&parsed, commit).await?.into_runs();
        let runs = self.required_among(&parsed, runs, commit).await?;
        let mut reruns: Vec<String> = runs
            .iter()
            .filter(|run| run.failed())
            .filter_map(CheckRun::rerun_path)
            .collect();
        reruns.sort_unstable();
        reruns.dedup();
        for rerun in reruns {
            let endpoint = format!("{}/{rerun}", parsed.api_prefix());
            match self
                .gh
                .api(&parsed.host, &endpoint, ["-X", "POST", endpoint.as_str()])
                .await
            {
                Ok(_)
                | Err(GhFailure::Api {
                    status: 403 | 409, ..
                }) => {}
                Err(failure) => return Err(map_ci_failure(failure, commit)),
            }
        }
        Ok(())
    }

    async fn release_at(
        &self,
        repo: &RepoSource,
        commit: &CommitId,
    ) -> Result<Option<ReleaseRun>, ReadCiError> {
        let parsed = Repository::parse(&repo.remote).map_err(ci_unavailable)?;
        let endpoint = format!(
            "{}/actions/runs?head_sha={commit}&event=push&per_page=100",
            parsed.api_prefix()
        );
        let stdout = self
            .gh
            .api(&parsed.host, &endpoint, ["-X", "GET", endpoint.as_str()])
            .await
            .map_err(|failure| map_ci_failure(failure, commit))?;
        let found: WorkflowRunsResponse =
            decode_json(&endpoint, &stdout).map_err(ci_unavailable)?;
        Ok(found.release())
    }

    async fn merge(
        &self,
        repo: &RepoSource,
        number: u64,
        head: &CommitId,
        method: MergeMethod,
    ) -> Result<CommitId, MergeError> {
        let method_field = match method {
            MergeMethod::Rebase => "merge_method=rebase",
            MergeMethod::Squash => "merge_method=squash",
        };
        let parsed = Repository::parse(&repo.remote).map_err(merge_unavailable)?;
        self.require_clean(&parsed, number, head).await?;
        let endpoint = format!("{}/pulls/{number}/merge", parsed.api_prefix());
        let sha_field = format!("sha={head}");
        let merged = self
            .gh
            .api(
                &parsed.host,
                &endpoint,
                [
                    "-X",
                    "PUT",
                    endpoint.as_str(),
                    "-f",
                    method_field,
                    "-f",
                    sha_field.as_str(),
                ],
            )
            .await;

        let stdout = match merged {
            Ok(stdout) => stdout,
            Err(GhFailure::Api {
                status: 405,
                endpoint,
                message,
                errors: _,
            }) => {
                let lower = message.to_ascii_lowercase();
                if lower.contains("already merged") {
                    return Err(MergeError::AlreadyMerged);
                }
                if lower.contains("not allowed on this repository")
                    || lower.contains("merge commits are not allowed")
                {
                    return Err(MergeError::MethodNotAllowed);
                }
                if lower.contains("not mergeable") {
                    return Err(self
                        .diagnose_merge_refusal(&parsed, number, head, 405, endpoint, message)
                        .await);
                }
                if lower.contains("conflict") {
                    return Err(MergeError::Conflict);
                }
                return Err(MergeError::MethodNotAllowed);
            }
            Err(GhFailure::Api {
                status: 409,
                endpoint,
                message,
                errors: _,
            }) => {
                return Err(self
                    .diagnose_merge_refusal(&parsed, number, head, 409, endpoint, message)
                    .await);
            }
            Err(GhFailure::Api {
                status: 422,
                endpoint,
                message,
                errors: _,
            }) => {
                let lower = message.to_ascii_lowercase();
                if lower.contains("merge queue")
                    || lower.contains("merge method")
                    || lower.contains("not allowed")
                {
                    return Err(MergeError::MethodNotAllowed);
                }
                return Err(merge_unavailable(GithubFault::Api {
                    endpoint,
                    status: 422,
                    message,
                }));
            }
            Err(failure) => return Err(map_merge_failure(failure)),
        };

        let response: MergeResponse = decode_json(&endpoint, &stdout).map_err(merge_unavailable)?;
        if !response.merged {
            return Err(merge_unavailable(GithubFault::MergeNotConfirmed {
                message: response.message,
            }));
        }
        CommitId::parse(&response.sha)
            .map_err(|source| GithubFault::BadCommitId {
                raw: response.sha,
                source,
            })
            .map_err(merge_unavailable)
    }
}

fn is_head_branch_missing(errors: &[ApiErrorDetail]) -> bool {
    errors.iter().any(|detail| {
        detail
            .field
            .as_deref()
            .is_some_and(|field| field.eq_ignore_ascii_case("head"))
            && detail.code.as_deref().is_some_and(|code| {
                code.eq_ignore_ascii_case("invalid") || code.eq_ignore_ascii_case("missing")
            })
    })
}

fn is_pull_already_exists(message: &str, errors: &[ApiErrorDetail]) -> bool {
    if message
        .to_ascii_lowercase()
        .contains("pull request already exists")
    {
        return true;
    }
    errors.iter().any(|detail| {
        detail.message.as_deref().is_some_and(|text| {
            text.to_ascii_lowercase()
                .contains("pull request already exists")
        })
    })
}

fn unreadable_job(
    job: String,
    failure: GhFailure,
    commit: &CommitId,
) -> Result<FailedCheck, ReadCiError> {
    match failure {
        GhFailure::Api { .. } => Ok(FailedCheck {
            job,
            step: None,
            first_error: Vec::new(),
            log_tail: Vec::new(),
        }),
        GhFailure::Unreachable(_) | GhFailure::RateLimited(_) | GhFailure::Fault(_) => {
            Err(map_ci_failure(failure, commit))
        }
    }
}

fn open_unavailable(fault: GithubFault) -> OpenPullRequestError {
    OpenPullRequestError::Unavailable(Fault::new(fault))
}

fn ci_unavailable(fault: GithubFault) -> ReadCiError {
    ReadCiError::Unavailable(Fault::new(fault))
}

fn merge_unavailable(fault: GithubFault) -> MergeError {
    MergeError::Unavailable(Fault::new(fault))
}

fn map_open_failure(failure: GhFailure) -> OpenPullRequestError {
    match failure {
        GhFailure::Unreachable(reason) => OpenPullRequestError::ForgeUnreachable(reason),
        GhFailure::RateLimited(reason) => OpenPullRequestError::OutOfAllowance(reason),
        GhFailure::Api {
            endpoint,
            status,
            message,
            errors: _,
        } => open_unavailable(GithubFault::Api {
            endpoint,
            status,
            message,
        }),
        GhFailure::Fault(fault) => open_unavailable(fault),
    }
}

fn map_ci_failure(failure: GhFailure, commit: &CommitId) -> ReadCiError {
    match failure {
        GhFailure::Unreachable(reason) => ReadCiError::ForgeUnreachable(reason),
        GhFailure::RateLimited(reason) => ReadCiError::OutOfAllowance(reason),
        GhFailure::Api {
            endpoint,
            status,
            message,
            errors: _,
        } => {
            let lower = message.to_ascii_lowercase();
            let unknown_commit = (status == 422 || status == 404)
                && (lower.contains("no commit found")
                    || (status == 422 && lower.contains("unprocessable")));
            if unknown_commit {
                ReadCiError::UnknownCommit(commit.clone())
            } else {
                ci_unavailable(GithubFault::Api {
                    endpoint,
                    status,
                    message,
                })
            }
        }
        GhFailure::Fault(fault) => ci_unavailable(fault),
    }
}

fn map_merge_failure(failure: GhFailure) -> MergeError {
    match failure {
        GhFailure::Unreachable(reason) => MergeError::ForgeUnreachable(reason),
        GhFailure::RateLimited(reason) => MergeError::OutOfAllowance(reason),
        GhFailure::Api {
            endpoint,
            status,
            message,
            errors: _,
        } => merge_unavailable(GithubFault::Api {
            endpoint,
            status,
            message,
        }),
        GhFailure::Fault(fault) => merge_unavailable(fault),
    }
}
