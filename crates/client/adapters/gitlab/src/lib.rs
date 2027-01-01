mod fault;
mod glab;
mod remote;
mod standing;
mod trace;
mod wire;

use std::future::Future;
use std::path::PathBuf;
use std::time::Duration;

use plumage_client_app::{
    CiState, FailedCheck, Forge, HostLogin, HostUnfit, MergeError, MergeMethod,
    OpenPullRequestError, PullLook, PullLooks, PullRequest, PullState, ReadCiError, ReleaseRun,
    RepoLookup, RepoSource, Toolchain,
};
use plumage_client_domain::{LogExcerpt, is_semantic};
use plumage_kernel::{BranchName, CommitId, Fault};
use serde::de::DeserializeOwned;

use crate::fault::GitlabFault;
use crate::glab::{GlabCli, GlabFailure, Unmet};
use crate::remote::{GITLAB, Project, SSH_HOST, encoded};
use crate::standing::{Standing, not_clean};
use crate::wire::{
    Branch, CiConfig, Commit, CommitStatus, Job, MergeRequest, Pipeline, PipelineState,
    ProjectInfo, commit_id, latest_per_ref,
};

const REBASE_LOOKS: u32 = 10;
const REBASE_LOOK_EVERY: Duration = Duration::from_secs(1);
const MANY: &str = "per_page=100";
const NOTHING: [&str; 0] = [];

#[derive(Debug, Clone)]
pub struct GitlabForge {
    glab: GlabCli,
    rebase_look_every: Duration,
}

impl Default for GitlabForge {
    fn default() -> Self {
        Self::new()
    }
}

impl GitlabForge {
    pub fn new() -> Self {
        Self::with_program("glab")
    }

    pub fn with_program(program: impl Into<PathBuf>) -> Self {
        Self {
            glab: GlabCli::new(program.into()),
            rebase_look_every: REBASE_LOOK_EVERY,
        }
    }

    #[must_use]
    pub fn with_timeout(mut self, limit: Duration) -> Self {
        self.glab = self.glab.with_timeout(limit);
        self
    }

    #[must_use]
    pub fn looking_at_rebases_every(mut self, pause: Duration) -> Self {
        self.rebase_look_every = pause;
        self
    }

    pub fn is_home(host: &str) -> bool {
        host == GITLAB || host == SSH_HOST
    }

    pub async fn login_to(&self, host: &str) -> HostLogin {
        self.glab.login_to(host).await
    }

    async fn send<T: DeserializeOwned>(
        &self,
        project: &Project,
        method: &str,
        endpoint: &str,
        fields: &[&str],
    ) -> Result<T, GlabFailure> {
        let stdout = self
            .glab
            .api(&project.host, method, endpoint, fields)
            .await?;
        serde_json::from_slice(&stdout).map_err(|source| {
            GlabFailure::Fault(GitlabFault::BadJson {
                endpoint: endpoint.to_owned(),
                source,
            })
        })
    }

    async fn get<T: DeserializeOwned>(
        &self,
        project: &Project,
        path: &str,
        fields: &[&str],
    ) -> Result<T, GlabFailure> {
        let endpoint = format!("{}/{path}", project.api());
        self.send(project, "GET", &endpoint, fields).await
    }

    async fn info(&self, project: &Project) -> Result<ProjectInfo, GlabFailure> {
        self.send(project, "GET", &project.api(), &[]).await
    }

    async fn branch_head(&self, project: &Project, branch: &str) -> Result<CommitId, GlabFailure> {
        let path = format!("repository/branches/{}", encoded(branch));
        let found: Branch = self.get(project, &path, &[]).await?;
        commit_id(&found.commit.id).map_err(GlabFailure::Fault)
    }

    async fn requests_of(
        &self,
        project: &Project,
        branch: &BranchName,
    ) -> Result<Vec<MergeRequest>, GlabFailure> {
        let source = format!("source_branch={branch}");
        let found: Vec<MergeRequest> = self
            .get(project, "merge_requests", &[&source, "state=all", MANY])
            .await?;
        Ok(found
            .into_iter()
            .filter(|request| {
                request.source_branch == branch.as_str() && request.is_from_the_project()
            })
            .collect())
    }

    async fn open_branches(&self, project: &Project) -> Result<Vec<BranchName>, GlabFailure> {
        let found: Vec<MergeRequest> = self
            .get(
                project,
                "merge_requests",
                &["state=opened", "order_by=updated_at", MANY],
            )
            .await?;
        Ok(found
            .iter()
            .filter(|request| request.is_from_the_project())
            .flat_map(|request| BranchName::parse(&request.source_branch))
            .collect())
    }

    async fn find_or_retitle(
        &self,
        project: &Project,
        branch: &BranchName,
        title: &str,
    ) -> Result<Option<PullRequest>, GlabFailure> {
        let requests = self.requests_of(project, branch).await?;
        self.live_one(project, branch, requests, title).await
    }

    async fn live_one(
        &self,
        project: &Project,
        branch: &BranchName,
        requests: Vec<MergeRequest>,
        title: &str,
    ) -> Result<Option<PullRequest>, GlabFailure> {
        if let Some(open) = requests.iter().find(|request| request.is_open()) {
            self.make_semantic(project, open, title).await?;
            let head = match self.branch_head(project, branch.as_str()).await {
                Err(gone) if gone.has_status(404) => open.head().map_err(GlabFailure::Fault)?,
                read => read?,
            };
            return open
                .clone()
                .into_pull_request(head, None)
                .map(Some)
                .map_err(GlabFailure::Fault);
        }
        let Some(merged) = requests.into_iter().find(MergeRequest::is_merged) else {
            return Ok(None);
        };
        let landed = self.landed(project, &merged).await?;
        let head = merged.head().map_err(GlabFailure::Fault)?;
        merged
            .into_pull_request(head, Some(landed))
            .map(Some)
            .map_err(GlabFailure::Fault)
    }

    async fn make_semantic(
        &self,
        project: &Project,
        open: &MergeRequest,
        title: &str,
    ) -> Result<(), GlabFailure> {
        if !is_semantic(title) || is_semantic(open.undrafted_title()) {
            return Ok(());
        }
        let mark = if open.draft { "Draft: " } else { "" };
        let endpoint = format!("{}/merge_requests/{}", project.api(), open.iid);
        self.glab
            .api(
                &project.host,
                "PUT",
                &endpoint,
                [format!("title={mark}{title}")],
            )
            .await?;
        Ok(())
    }

    async fn landed(
        &self,
        project: &Project,
        merged: &MergeRequest,
    ) -> Result<CommitId, GlabFailure> {
        if let Some(made) = merged.made_commit() {
            return commit_id(made).map_err(GlabFailure::Fault);
        }
        let head = merged.head().map_err(GlabFailure::Fault)?;
        let refs = [
            format!("refs[]={head}"),
            format!("refs[]={}", merged.target_branch),
        ];
        let base: Commit = self
            .get(
                project,
                "repository/merge_base",
                &refs.each_ref().map(String::as_str),
            )
            .await?;
        if base.id == head.as_str() {
            Ok(head)
        } else {
            self.branch_head(project, &merged.target_branch).await
        }
    }

    async fn open(
        &self,
        project: &Project,
        branch: &BranchName,
        title: &str,
    ) -> Result<PullRequest, OpenPullRequestError> {
        let info = self.info(project).await.map_err(opening)?;
        let base = info
            .default_branch
            .filter(|name| !name.trim().is_empty())
            .ok_or_else(|| GitlabFault::NoDefaultBranch {
                repo: project.path.clone(),
            })
            .map_err(open_unavailable)?;
        let head = match self.branch_head(project, branch.as_str()).await {
            Err(missing) if missing.has_status(404) => {
                return Err(OpenPullRequestError::BranchNotPushed(branch.clone()));
            }
            read => read.map_err(opening)?,
        };
        let endpoint = format!("{}/merge_requests", project.api());
        let fields = [
            format!("source_branch={branch}"),
            format!("target_branch={base}"),
            format!("title={title}"),
        ];
        let created: Result<MergeRequest, GlabFailure> = self
            .send(
                project,
                "POST",
                &endpoint,
                &fields.each_ref().map(String::as_str),
            )
            .await;
        match created {
            Ok(request) => request
                .into_pull_request(head, None)
                .map_err(open_unavailable),
            Err(taken) if taken.has_status(409) => self
                .find_or_retitle(project, branch, title)
                .await
                .map_err(opening)?
                .ok_or_else(|| opening(taken)),
            Err(failure) => Err(opening(failure)),
        }
    }

    async fn pipelines_at(
        &self,
        project: &Project,
        commit: &CommitId,
    ) -> Result<Vec<Pipeline>, GlabFailure> {
        let at = format!("sha={commit}");
        let mut found: Vec<Pipeline> = match self.get(project, "pipelines", &[&at, MANY]).await {
            Err(refused) if refused.has_status(403) && self.info(project).await?.has_no_ci() => {
                return Ok(Vec::new());
            }
            read => read?,
        };
        let path = format!("repository/commits/{commit}/merge_requests");
        let requests: Vec<MergeRequest> = self.get(project, &path, &[MANY]).await?;
        for request in requests.iter().filter(|request| {
            request.is_from_the_project() && request.sha.as_deref() == Some(commit.as_str())
        }) {
            let path = format!("merge_requests/{}/pipelines", request.iid);
            let of_request: Vec<Pipeline> = self.get(project, &path, &[MANY]).await?;
            for pipeline in latest_per_ref(of_request) {
                if pipeline.runs_on_a_merged_result()
                    && self.merges_in(project, &pipeline.sha, commit).await?
                {
                    found.push(pipeline);
                }
            }
        }
        Ok(latest_per_ref(found))
    }

    async fn merges_in(
        &self,
        project: &Project,
        merged: &str,
        commit: &CommitId,
    ) -> Result<bool, GlabFailure> {
        let path = format!("repository/commits/{}", encoded(merged));
        match self.get::<Commit>(project, &path, &[]).await {
            Ok(found) => Ok(found
                .parent_ids
                .iter()
                .any(|parent| parent == commit.as_str())),
            Err(gone) if gone.has_status(404) => Ok(false),
            Err(failure) => Err(failure),
        }
    }

    async fn has_ci(&self, project: &Project, commit: &CommitId) -> Result<bool, GlabFailure> {
        let info = self.info(project).await?;
        if info.has_no_ci() {
            return Ok(false);
        }
        let CiConfig::InRepo(config) = info.ci_config() else {
            return Ok(true);
        };
        let path = format!("repository/files/{}", encoded(config));
        let at = format!("ref={commit}");
        if self.exists(project, &path, &[&at], &[404]).await? {
            return Ok(true);
        }
        self.exists(project, "pipelines/latest", &[], &[403, 404])
            .await
    }

    async fn exists(
        &self,
        project: &Project,
        path: &str,
        fields: &[&str],
        missing: &[u16],
    ) -> Result<bool, GlabFailure> {
        let endpoint = format!("{}/{path}", project.api());
        match self.glab.api(&project.host, "GET", &endpoint, fields).await {
            Ok(_) => Ok(true),
            Err(failure) if missing.iter().any(|status| failure.has_status(*status)) => Ok(false),
            Err(failure) => Err(failure),
        }
    }

    async fn has_jobs_behind_manual_ones(
        &self,
        project: &Project,
        pipeline: &Pipeline,
    ) -> Result<bool, GlabFailure> {
        let path = format!("pipelines/{}/jobs", pipeline.id);
        let waiting: Vec<Job> = self
            .get(project, &path, &["scope[]=created", "per_page=1"])
            .await?;
        Ok(!waiting.is_empty())
    }

    async fn fails_for_real(
        &self,
        project: &Project,
        failed: &Pipeline,
    ) -> Result<bool, GlabFailure> {
        let failing = ["scope[]=failed", "scope[]=canceled", MANY];
        let owner = project.api();
        let mut allowed_ones = false;
        let mut left = vec![failed.id];
        while let Some(id) = left.pop() {
            let jobs = format!("{owner}/pipelines/{id}/jobs");
            let jobs: Vec<Job> = self.send(project, "GET", &jobs, &failing).await?;
            if jobs.iter().any(|job| !job.allow_failure) {
                return Ok(true);
            }
            allowed_ones |= !jobs.is_empty();
            let bridges = format!("{owner}/pipelines/{id}/bridges");
            let bridges: Vec<Job> = self.send(project, "GET", &bridges, &failing).await?;
            for bridge in bridges {
                allowed_ones |= bridge.allow_failure;
                if bridge.allow_failure {
                    continue;
                }
                match bridge
                    .downstream_pipeline
                    .filter(|child| child.project_id == failed.project_id)
                {
                    Some(child) => left.push(child.id),
                    None => return Ok(true),
                }
            }
        }
        Ok(!allowed_ones)
    }

    async fn failures_of(
        &self,
        project: &Project,
        failed: Pipeline,
    ) -> Result<Vec<FailedCheck>, GlabFailure> {
        let failing = ["scope[]=failed", "scope[]=canceled", MANY];
        let mut failures = Vec::new();
        let owner = project.api();
        let mut left = vec![failed.id];
        while let Some(id) = left.pop() {
            let jobs = format!("{owner}/pipelines/{id}/jobs");
            let jobs: Vec<Job> = self.send(project, "GET", &jobs, &failing).await?;
            for job in jobs.into_iter().filter(|job| !job.allow_failure) {
                let trace = format!("{owner}/jobs/{}/trace", job.id);
                let log = match self.glab.api(&project.host, "GET", &trace, NOTHING).await {
                    Ok(log) => trace::excerpt(&String::from_utf8_lossy(&log)),
                    Err(GlabFailure::Api { .. }) => LogExcerpt::default(),
                    Err(failure) => return Err(failure),
                };
                failures.push(FailedCheck {
                    job: job.name,
                    step: None,
                    first_error: log.around_error,
                    log_tail: log.end,
                });
            }
            let bridges = format!("{owner}/pipelines/{id}/bridges");
            let bridges: Vec<Job> = self.send(project, "GET", &bridges, &failing).await?;
            for bridge in bridges.into_iter().filter(|bridge| !bridge.allow_failure) {
                let own = bridge
                    .downstream_pipeline
                    .filter(|child| child.project_id == failed.project_id);
                match own {
                    Some(child) => left.push(child.id),
                    None => failures.push(FailedCheck {
                        job: bridge.name,
                        step: None,
                        first_error: Vec::new(),
                        log_tail: Vec::new(),
                    }),
                }
            }
        }
        if failures.is_empty() {
            self.failures_without_jobs(project, failed).await
        } else {
            Ok(failures)
        }
    }

    async fn failures_without_jobs(
        &self,
        project: &Project,
        failed: Pipeline,
    ) -> Result<Vec<FailedCheck>, GlabFailure> {
        let path = format!("pipelines/{}", failed.id);
        let detail: Pipeline = self.get(project, &path, &[]).await?;
        if let Some(errors) = detail.yaml_errors.filter(|errors| !errors.is_empty()) {
            return Ok(vec![FailedCheck {
                job: "the pipeline's configuration".to_owned(),
                step: None,
                first_error: Vec::new(),
                log_tail: trace::tail(&errors),
            }]);
        }
        let path = format!("repository/commits/{}/statuses", encoded(&failed.sha));
        let statuses: Vec<CommitStatus> = self.get(project, &path, &[MANY]).await?;
        let reported: Vec<FailedCheck> = statuses
            .into_iter()
            .filter(CommitStatus::failed)
            .map(|status| FailedCheck {
                job: status.name,
                step: None,
                first_error: Vec::new(),
                log_tail: status.description.into_iter().collect(),
            })
            .collect();
        if reported.is_empty() {
            Ok(vec![FailedCheck {
                job: format!("pipeline {}", failed.web_url),
                step: None,
                first_error: Vec::new(),
                log_tail: Vec::new(),
            }])
        } else {
            Ok(reported)
        }
    }

    async fn failed_pipelines(
        &self,
        project: &Project,
        commit: &CommitId,
    ) -> Result<Vec<Pipeline>, GlabFailure> {
        let mut pipelines = self.pipelines_at(project, commit).await?;
        pipelines.retain(|pipeline| pipeline.state() == PipelineState::Failed);
        Ok(pipelines)
    }

    async fn request(&self, project: &Project, number: u64) -> Result<MergeRequest, MergeError> {
        let path = format!("merge_requests/{number}");
        self.get(project, &path, &["include_rebase_in_progress=true"])
            .await
            .map_err(merging)
    }

    async fn require_mergeable(
        &self,
        project: &Project,
        number: u64,
        head: &CommitId,
    ) -> Result<MergeRequest, MergeError> {
        let request = self.request(project, number).await?;
        if request.is_merged() {
            return Err(MergeError::AlreadyMerged);
        }
        if !request.is_open() {
            return Err(not_clean("it was closed"));
        }
        if request.is_locked() || request.sha.is_none() {
            return Err(MergeError::Computing);
        }
        let now_at = request.head().map_err(merge_unavailable)?;
        if now_at != *head {
            return Err(MergeError::HeadMoved { now_at });
        }
        if request.is_rebasing() {
            return Err(MergeError::Computing);
        }
        let status = request.detailed_merge_status.as_deref();
        match status.map_or(Standing::Computing, Standing::of) {
            Standing::Mergeable => Ok(request),
            Standing::NeedsRebase => Err(self.rebase(project, number, head).await),
            Standing::Conflicts => Err(MergeError::Conflict),
            Standing::Computing => Err(MergeError::Computing),
            Standing::Held(why) => Err(not_clean(why)),
            Standing::Unknown => Err(not_clean(status.unwrap_or("GitLab does not say why"))),
        }
    }

    async fn rebase(&self, project: &Project, number: u64, head: &CommitId) -> MergeError {
        let endpoint = format!("{}/merge_requests/{number}/rebase", project.api());
        let asked = self
            .glab
            .api(&project.host, "PUT", &endpoint, NOTHING)
            .await;
        match asked {
            Ok(_) => {}
            Err(GlabFailure::Api {
                status: 403,
                message,
                ..
            }) => {
                return not_clean(format!(
                    "it is behind its target branch and GitLab may not rebase it: {message}"
                ));
            }
            Err(busy) if busy.has_status(409) => return MergeError::Computing,
            Err(failure) => return merging(failure),
        }
        for _ in 0..REBASE_LOOKS {
            tokio::time::sleep(self.rebase_look_every).await;
            let request = match self.request(project, number).await {
                Ok(request) => request,
                Err(error) => return error,
            };
            if request.is_rebasing() {
                continue;
            }
            if request.sha.as_deref() == Some(head.as_str())
                && let Some(error) = request.error()
            {
                let lower = error.to_ascii_lowercase();
                return if lower.contains("rebase locally") || lower.contains("conflict") {
                    MergeError::Conflict
                } else {
                    not_clean(format!("GitLab could not rebase it: {error}"))
                };
            }
            break;
        }
        MergeError::Behind
    }

    async fn why_refused(
        &self,
        project: &Project,
        number: u64,
        head: &CommitId,
        status: u16,
        message: String,
    ) -> MergeError {
        let request = match self.require_mergeable(project, number, head).await {
            Ok(request) => request,
            Err(error) => return error,
        };
        match status {
            405 => MergeError::MethodNotAllowed,
            409 => MergeError::Computing,
            _other => {
                let why = request.error().map_or(message, ToOwned::to_owned);
                not_clean(format!("GitLab could not merge it: {why}"))
            }
        }
    }
}

impl Forge for GitlabForge {
    fn use_toolchain(&self, toolchain: &Toolchain) {
        self.glab.use_toolchain(toolchain);
    }

    async fn finishes_on(&self, repo: &RepoSource) -> Result<(), HostUnfit> {
        let parsed =
            Project::parse(&repo.remote).map_err(|fault| HostUnfit::Cannot(fault.to_string()))?;
        let host = parsed.host;
        match self.login_to(&host).await {
            HostLogin::LoggedIn => Ok(()),
            HostLogin::NotLoggedIn => Err(HostUnfit::Cannot(format!(
                "glab is not logged in to {host}; run `glab auth login --hostname {host}`"
            ))),
            HostLogin::NoProgram => Err(HostUnfit::Cannot(
                "glab is not installed, or not in a folder Plumage looks in; install it or \
                 name its folder with `plumage toolchain --path DIR`"
                    .to_owned(),
            )),
            HostLogin::Unreachable(why) | HostLogin::Failed(why) => Err(HostUnfit::Cannot(
                format!("glab could not tell whether it is logged in to {host}: {why}"),
            )),
        }
    }

    async fn find_or_open(
        &self,
        repo: &RepoSource,
        branch: &BranchName,
        title: &str,
    ) -> Result<PullRequest, OpenPullRequestError> {
        let project = Project::parse(&repo.remote).map_err(open_unavailable)?;
        let found = self.find_or_retitle(&project, branch, title).await;
        if let Some(found) = found.map_err(opening)? {
            return Ok(found);
        }
        self.open(&project, branch, title).await
    }

    async fn find(
        &self,
        repo: &RepoSource,
        branch: &BranchName,
    ) -> Result<Option<PullRequest>, OpenPullRequestError> {
        let project = Project::parse(&repo.remote).map_err(open_unavailable)?;
        let requests = self.requests_of(&project, branch).await.map_err(opening)?;
        let closed = requests.first().cloned();
        let live = self.live_one(&project, branch, requests, "").await;
        if let Some(live) = live.map_err(opening)? {
            return Ok(Some(live));
        }
        let Some(closed) = closed else {
            return Ok(None);
        };
        let head = closed.head().map_err(open_unavailable)?;
        closed
            .into_pull_request(head, None)
            .map(Some)
            .map_err(open_unavailable)
    }

    async fn look_at_pulls(
        &self,
        lookups: &[RepoLookup],
    ) -> Result<PullLooks, OpenPullRequestError> {
        let mut found = PullLooks::default();
        for lookup in lookups {
            let project = Project::parse(&lookup.repo.remote).map_err(open_unavailable)?;
            for branch in &lookup.branches {
                let requests = self.requests_of(&project, branch).await.map_err(opening)?;
                found.looks.insert(
                    (lookup.repo.name.clone(), branch.clone()),
                    look_of(&requests).map_err(open_unavailable)?,
                );
            }
            if lookup.open_ones {
                let open = self.open_branches(&project).await.map_err(opening)?;
                found.open.insert(lookup.repo.name.clone(), open);
            }
        }
        Ok(found)
    }

    async fn close(
        &self,
        repo: &RepoSource,
        branch: &BranchName,
        comment: &str,
    ) -> Result<(), OpenPullRequestError> {
        let project = Project::parse(&repo.remote).map_err(open_unavailable)?;
        let requests = self.requests_of(&project, branch).await.map_err(opening)?;
        for request in requests.iter().filter(|request| request.is_open()) {
            let endpoint = format!("{}/merge_requests/{}", project.api(), request.iid);
            self.glab
                .api(
                    &project.host,
                    "POST",
                    &format!("{endpoint}/notes"),
                    [format!("body={comment}")],
                )
                .await
                .map_err(opening)?;
            self.glab
                .api(&project.host, "PUT", &endpoint, ["state_event=close"])
                .await
                .map_err(opening)?;
        }
        Ok(())
    }

    async fn ci_at(&self, repo: &RepoSource, commit: &CommitId) -> Result<CiState, ReadCiError> {
        let project = Project::parse(&repo.remote).map_err(ci_unavailable)?;
        let reading = |failure| reading(failure, commit);
        let pipelines = self.pipelines_at(&project, commit).await.map_err(reading)?;
        if pipelines.is_empty() {
            let has_ci = self.has_ci(&project, commit).await.map_err(reading)?;
            return Ok(if has_ci {
                CiState::Unreported
            } else {
                CiState::Absent
            });
        }
        let any = |wanted| pipelines.iter().any(|pipeline| pipeline.state() == wanted);
        for pipeline in pipelines
            .iter()
            .filter(|pipeline| pipeline.state() == PipelineState::Failed)
        {
            if self
                .fails_for_real(&project, pipeline)
                .await
                .map_err(reading)?
            {
                return Ok(CiState::Failed);
            }
        }
        if any(PipelineState::Going) {
            return Ok(CiState::Pending);
        }
        for pipeline in pipelines
            .iter()
            .filter(|pipeline| pipeline.state() == PipelineState::WaitsForAPerson)
        {
            if self
                .has_jobs_behind_manual_ones(&project, pipeline)
                .await
                .map_err(reading)?
            {
                return Err(ci_unavailable(GitlabFault::WaitsForManualJob {
                    url: pipeline.web_url.clone(),
                }));
            }
        }
        Ok(CiState::Passed)
    }

    async fn failures_at(
        &self,
        repo: &RepoSource,
        commit: &CommitId,
    ) -> Result<Vec<FailedCheck>, ReadCiError> {
        let project = Project::parse(&repo.remote).map_err(ci_unavailable)?;
        let mut failures = Vec::new();
        for failed in self
            .failed_pipelines(&project, commit)
            .await
            .map_err(|failure| reading(failure, commit))?
        {
            failures.extend(
                self.failures_of(&project, failed)
                    .await
                    .map_err(|failure| reading(failure, commit))?,
            );
        }
        Ok(failures)
    }

    fn release_at(
        &self,
        _repo: &RepoSource,
        _commit: &CommitId,
    ) -> impl Future<Output = Result<Option<ReleaseRun>, ReadCiError>> + Send {
        std::future::ready(Ok(None))
    }

    async fn rerun_failed(&self, repo: &RepoSource, commit: &CommitId) -> Result<(), ReadCiError> {
        let project = Project::parse(&repo.remote).map_err(ci_unavailable)?;
        for failed in self
            .failed_pipelines(&project, commit)
            .await
            .map_err(|failure| reading(failure, commit))?
        {
            let endpoint = format!("{}/pipelines/{}/retry", project.api(), failed.id);
            match self
                .glab
                .api(&project.host, "POST", &endpoint, NOTHING)
                .await
            {
                Ok(_) => {}
                Err(refused) if refused.has_status(409) || refused.has_status(403) => {}
                Err(failure) => return Err(reading(failure, commit)),
            }
        }
        Ok(())
    }

    async fn merge(
        &self,
        repo: &RepoSource,
        number: u64,
        head: &CommitId,
        method: MergeMethod,
    ) -> Result<CommitId, MergeError> {
        let project = Project::parse(&repo.remote).map_err(merge_unavailable)?;
        let request = self.require_mergeable(&project, number, head).await?;
        let info = self.info(&project).await.map_err(merging)?;
        let (refused, squash) = match method {
            MergeMethod::Rebase => (info.always_squashes(), "squash=false"),
            MergeMethod::Squash => (info.never_squashes(), "squash=true"),
        };
        if refused {
            return Err(MergeError::MethodNotAllowed);
        }
        let endpoint = format!("{}/merge_requests/{number}/merge", project.api());
        let only_at = format!("sha={head}");
        let merged: Result<MergeRequest, GlabFailure> = self
            .send(&project, "PUT", &endpoint, &[&only_at, squash])
            .await;
        match merged {
            Ok(merged) if merged.is_merged() => {
                self.landed(&project, &merged).await.map_err(merging)
            }
            Ok(unmerged) => Err(merge_unavailable(GitlabFault::MergeNotConfirmed {
                number,
                message: unmerged.error().unwrap_or(&unmerged.state).to_owned(),
            })),
            Err(GlabFailure::Api {
                status: 401 | 403, ..
            }) => Err(not_clean(format!(
                "the GitLab login on this machine may not merge into {}, so someone who may has \
                 to merge it",
                request.target_branch
            ))),
            Err(GlabFailure::Api {
                status: status @ (405 | 409 | 422),
                message,
                ..
            }) => Err(self
                .why_refused(&project, number, head, status, message)
                .await),
            Err(failure) => Err(merging(failure)),
        }
    }
}

fn open_unavailable(fault: GitlabFault) -> OpenPullRequestError {
    OpenPullRequestError::Unavailable(Fault::new(fault))
}

fn ci_unavailable(fault: GitlabFault) -> ReadCiError {
    ReadCiError::Unavailable(Fault::new(fault))
}

fn merge_unavailable(fault: GitlabFault) -> MergeError {
    MergeError::Unavailable(Fault::new(fault))
}

fn look_of(requests: &[MergeRequest]) -> Result<PullLook, GitlabFault> {
    let chosen = requests
        .iter()
        .find(|request| request.is_open())
        .or_else(|| requests.iter().find(|request| request.is_merged()))
        .or_else(|| requests.first());
    let state = match chosen {
        None => PullState::Missing,
        Some(request) if request.is_open() => PullState::Open,
        Some(request) if request.is_merged() => PullState::Merged,
        Some(_) => PullState::Closed,
    };
    let head = chosen
        .and_then(|request| request.sha.as_deref())
        .map(commit_id)
        .transpose()?;
    Ok(PullLook {
        state,
        head,
        checks: None,
        mergeable: None,
    })
}

fn opening(failure: GlabFailure) -> OpenPullRequestError {
    match failure.into_unmet() {
        Unmet::Unreachable(reason) => OpenPullRequestError::ForgeUnreachable(reason),
        Unmet::Fault(fault) => open_unavailable(fault),
    }
}

fn reading(failure: GlabFailure, commit: &CommitId) -> ReadCiError {
    if failure.is_unknown_commit() {
        return ReadCiError::UnknownCommit(commit.clone());
    }
    match failure.into_unmet() {
        Unmet::Unreachable(reason) => ReadCiError::ForgeUnreachable(reason),
        Unmet::Fault(fault) => ci_unavailable(fault),
    }
}

fn merging(failure: GlabFailure) -> MergeError {
    match failure.into_unmet() {
        Unmet::Unreachable(reason) => MergeError::ForgeUnreachable(reason),
        Unmet::Fault(fault) => merge_unavailable(fault),
    }
}
