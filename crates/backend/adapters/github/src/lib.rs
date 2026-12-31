mod ideas;
mod time;

use std::path::PathBuf;
use std::process::Stdio;
use std::time::Duration;

use plumage_backend_app::{SeenIdeas, TrackedIssue, Tracker, TrackerError};
use plumage_kernel::{IdeaSource, IssueRef};
use reqwest::{Client, Method, RequestBuilder, StatusCode};
use serde::Deserialize;
use tokio::process::Command;
use tokio::time::timeout;

pub const GITHUB_API: &str = "https://api.github.com";

const LOGIN_WAIT: Duration = Duration::from_secs(10);

#[derive(Debug, Deserialize)]
struct IssueBody {
    title: String,
    body: Option<String>,
    state: String,
}

#[derive(Clone)]
pub struct GitHubTracker {
    client: Client,
    api: String,
    token: Option<String>,
    gh: PathBuf,
}

impl std::fmt::Debug for GitHubTracker {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GitHubTracker")
            .field("api", &self.api)
            .finish_non_exhaustive()
    }
}

impl GitHubTracker {
    pub fn new(api: impl Into<String>, token: Option<String>, gh: impl Into<PathBuf>) -> Self {
        Self {
            client: Client::new(),
            api: api.into().trim_end_matches('/').to_owned(),
            token,
            gh: gh.into(),
        }
    }

    async fn login(&self) -> Option<String> {
        if let Some(token) = &self.token {
            return Some(token.clone());
        }
        let mut command = Command::new(&self.gh);
        command
            .args(["auth", "token", "--hostname", "github.com"])
            .env("GH_PROMPT_DISABLED", "1")
            .env("NO_COLOR", "1")
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        let Ok(Ok(output)) = timeout(LOGIN_WAIT, command.output()).await else {
            return None;
        };
        if !output.status.success() {
            return None;
        }
        let Ok(text) = String::from_utf8(output.stdout) else {
            return None;
        };
        let token = text.trim();
        (!token.is_empty()).then(|| token.to_owned())
    }

    pub(crate) async fn request(&self, method: Method, path: &str) -> (RequestBuilder, bool) {
        let login = self.login().await;
        let mut request = self.client.request(method, format!("{}{path}", self.api));
        if let Some(token) = &login {
            request = request.bearer_auth(token);
        }
        let request = request
            .header("Accept", "application/vnd.github+json")
            .header("X-GitHub-Api-Version", "2022-11-28")
            .header("User-Agent", "plumage");
        (request, login.is_some())
    }
}

pub(crate) fn failure(status: StatusCode, rate_limited: bool, signed_in: bool) -> TrackerError {
    match status {
        StatusCode::NOT_FOUND if !signed_in => TrackerError::NoAccess,
        StatusCode::NOT_FOUND | StatusCode::GONE => TrackerError::NotFound,
        StatusCode::FORBIDDEN if rate_limited => TrackerError::Unavailable,
        StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => TrackerError::NoAccess,
        _ => TrackerError::Unavailable,
    }
}

impl Tracker for GitHubTracker {
    async fn read(&self, issue: &IssueRef) -> Result<TrackedIssue, TrackerError> {
        let IssueRef::GitHub {
            owner,
            repo,
            number,
        } = issue
        else {
            return Err(TrackerError::NoAccess);
        };
        let url = format!("{}/repos/{owner}/{repo}/issues/{number}", self.api);
        let login = self.login().await;
        let mut request = self.client.get(url);
        if let Some(token) = &login {
            request = request.bearer_auth(token);
        }
        let response = request
            .header("Accept", "application/vnd.github+json")
            .header("X-GitHub-Api-Version", "2022-11-28")
            .header("User-Agent", "plumage")
            .send()
            .await
            .map_err(|_unreachable| TrackerError::Unavailable)?;
        let status = response.status();
        if !status.is_success() {
            let rate_limited = response
                .headers()
                .get("x-ratelimit-remaining")
                .is_some_and(|left| left.as_bytes() == b"0");
            return Err(failure(status, rate_limited, login.is_some()));
        }
        let read: IssueBody = response
            .json()
            .await
            .map_err(|_unreachable| TrackerError::Unavailable)?;
        Ok(TrackedIssue {
            title: read.title,
            body: read.body.unwrap_or_default(),
            state: read.state,
        })
    }

    async fn ideas(
        &self,
        source: &IdeaSource,
        tag: Option<&str>,
    ) -> Result<SeenIdeas, TrackerError> {
        self.open_ideas(source, tag).await
    }

    async fn comment(
        &self,
        source: &IdeaSource,
        number: u64,
        text: &str,
    ) -> Result<(), TrackerError> {
        self.write_comment(source, number, text).await
    }

    async fn close(&self, source: &IdeaSource, number: u64) -> Result<(), TrackerError> {
        self.close_issue(source, number).await
    }
}
