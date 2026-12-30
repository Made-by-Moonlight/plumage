mod ideas;
mod time;

use std::fmt;
use std::time::Duration;

use http::Uri;
use http::header::{ACCEPT, HeaderName, HeaderValue, InvalidHeaderValue, USER_AGENT};
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};
use plumage_backend_app::{SeenIdeas, TrackedIssue, Tracker, TrackerError};
use plumage_kernel::{IdeaSource, IssueRef};
use reqwest::{Client, StatusCode, redirect};
use serde::Deserialize;

const DEFAULT_BASE_URL: &str = "https://gitlab.com";
const DEFAULT_TIMEOUT: Duration = Duration::from_secs(15);
const MAX_RESPONSE_BYTES: usize = 4 * 1024 * 1024;
const PRIVATE_TOKEN_HEADER: HeaderName = HeaderName::from_static("private-token");
const ACCEPT_JSON: HeaderValue = HeaderValue::from_static("application/json");
const USER_AGENT_VALUE: HeaderValue = HeaderValue::from_static("plumage");
const PATH_SEGMENT: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'_')
    .remove(b'.')
    .remove(b'~');

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("GitLab token must not be empty")]
    EmptyToken,
    #[error("GitLab token cannot be sent as an HTTP header")]
    InvalidToken(#[source] InvalidHeaderValue),
    #[error("GitLab base URL {url:?} is not a valid http:// or https:// URL")]
    InvalidBaseUrl { url: String },
    #[error("could not build the HTTP client for GitLab")]
    Client(#[source] reqwest::Error),
}

#[derive(Clone)]
pub struct GitLabTracker {
    client: Client,
    base_url: String,
    token: HeaderValue,
    timeout: Duration,
}

impl fmt::Debug for GitLabTracker {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GitLabTracker")
            .field("base_url", &self.base_url)
            .field("token", &"<redacted>")
            .field("timeout", &self.timeout)
            .finish_non_exhaustive()
    }
}

#[derive(Deserialize)]
struct GitLabIssue {
    title: String,
    #[serde(default)]
    description: Option<String>,
    state: String,
}

impl GitLabTracker {
    pub fn new(token: impl AsRef<str>) -> Result<Self, ConfigError> {
        Self::with_base_url(DEFAULT_BASE_URL, token)
    }

    pub fn with_base_url(
        base_url: impl AsRef<str>,
        token: impl AsRef<str>,
    ) -> Result<Self, ConfigError> {
        let base_url = normalize_base_url(base_url.as_ref())?;
        let token = parse_token(token.as_ref())?;
        let client = Client::builder()
            .redirect(redirect::Policy::none())
            .build()
            .map_err(ConfigError::Client)?;
        Ok(Self {
            client,
            base_url,
            token,
            timeout: DEFAULT_TIMEOUT,
        })
    }

    #[must_use]
    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    fn issue_url(&self, project: &str, number: u64) -> String {
        let encoded = utf8_percent_encode(project, PATH_SEGMENT);
        format!(
            "{}/api/v4/projects/{encoded}/issues/{number}",
            self.base_url
        )
    }

    async fn fetch(&self, url: String) -> Result<TrackedIssue, TrackerError> {
        let mut response = self
            .client
            .get(url)
            .header(PRIVATE_TOKEN_HEADER, self.token.clone())
            .header(ACCEPT, ACCEPT_JSON)
            .header(USER_AGENT, USER_AGENT_VALUE)
            .send()
            .await
            .map_err(to_unavailable)?;
        let status = response.status();
        if status == StatusCode::UNAUTHORIZED || status == StatusCode::FORBIDDEN {
            return Err(TrackerError::NoAccess);
        }
        if status == StatusCode::NOT_FOUND || status == StatusCode::GONE {
            return Err(TrackerError::NotFound);
        }
        if status != StatusCode::OK {
            return Err(TrackerError::Unavailable);
        }

        let mut collected = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(to_unavailable)? {
            if collected.len().saturating_add(chunk.len()) > MAX_RESPONSE_BYTES {
                return Err(TrackerError::Unavailable);
            }
            collected.extend_from_slice(&chunk);
        }
        let payload: GitLabIssue = serde_json::from_slice(&collected).map_err(to_unavailable)?;
        Ok(TrackedIssue {
            title: payload.title,
            body: payload.description.unwrap_or_default(),
            state: payload.state,
        })
    }
}

impl Tracker for GitLabTracker {
    async fn read(&self, issue: &IssueRef) -> Result<TrackedIssue, TrackerError> {
        let (project, number) = match issue {
            IssueRef::GitLab { project, number } => (project.as_str(), *number),
            IssueRef::GitHub { .. } | IssueRef::Linear { .. } => {
                return Err(TrackerError::Unavailable);
            }
        };
        let url = self.issue_url(project, number);
        tokio::time::timeout(self.timeout, self.fetch(url))
            .await
            .map_err(to_unavailable)?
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

fn normalize_base_url(raw: &str) -> Result<String, ConfigError> {
    let trimmed = raw.trim().trim_end_matches('/');
    let Ok(uri) = trimmed.parse::<Uri>() else {
        return Err(ConfigError::InvalidBaseUrl {
            url: raw.to_owned(),
        });
    };
    let valid_scheme = matches!(uri.scheme_str(), Some("http" | "https"));
    if valid_scheme && uri.authority().is_some() && uri.query().is_none() {
        Ok(trimmed.to_owned())
    } else {
        Err(ConfigError::InvalidBaseUrl {
            url: raw.to_owned(),
        })
    }
}

fn parse_token(raw: &str) -> Result<HeaderValue, ConfigError> {
    if raw.trim().is_empty() {
        return Err(ConfigError::EmptyToken);
    }
    let mut value = HeaderValue::from_str(raw).map_err(ConfigError::InvalidToken)?;
    value.set_sensitive(true);
    Ok(value)
}

fn to_unavailable<E>(_error: E) -> TrackerError {
    TrackerError::Unavailable
}
