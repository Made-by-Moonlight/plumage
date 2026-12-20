use plumage_backend_app::{TrackedIssue, Tracker, TrackerError};
use plumage_kernel::IssueRef;
use reqwest::{Client, StatusCode};
use serde::Deserialize;

pub const GITHUB_API: &str = "https://api.github.com";

#[derive(Debug, Deserialize)]
struct IssueBody {
    title: String,
    body: Option<String>,
    state: String,
}

#[derive(Debug, Clone)]
pub struct GitHubTracker {
    client: Client,
    api: String,
    token: String,
}

impl GitHubTracker {
    pub fn new(api: impl Into<String>, token: impl Into<String>) -> Self {
        Self {
            client: Client::new(),
            api: api.into().trim_end_matches('/').to_owned(),
            token: token.into(),
        }
    }
}

fn failure(status: StatusCode, rate_limited: bool) -> TrackerError {
    match status {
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
        let response = self
            .client
            .get(url)
            .bearer_auth(&self.token)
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
            return Err(failure(status, rate_limited));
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
}
