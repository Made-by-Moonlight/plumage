use std::time::Duration;

mod ideas;
mod time;

use plumage_backend_app::{SeenIdeas, TrackedIssue, Tracker, TrackerError};
use plumage_kernel::{IdeaSource, IssueRef};
use reqwest::StatusCode;
use serde::Deserialize;
use serde_json::json;

pub const LINEAR_API: &str = "https://api.linear.app/graphql";

const QUERY: &str = "query($id: String!) { issue(id: $id) { title description state { name } } }";

#[derive(Debug, thiserror::Error)]
pub enum LinearSetupError {
    #[error("the HTTP client could not be built: {0}")]
    Client(String),
    #[error("the Linear key is empty")]
    EmptyKey,
}

pub struct LinearTracker {
    client: reqwest::Client,
    endpoint: String,
    key: String,
}

impl LinearTracker {
    pub fn new(endpoint: &str, key: &str) -> Result<Self, LinearSetupError> {
        if key.trim().is_empty() {
            return Err(LinearSetupError::EmptyKey);
        }
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(15))
            .build()
            .map_err(|error| LinearSetupError::Client(error.to_string()))?;
        Ok(Self {
            client,
            endpoint: endpoint.to_owned(),
            key: key.trim().to_owned(),
        })
    }
}

#[derive(Deserialize)]
struct Reply {
    data: Option<Data>,
    errors: Option<Vec<GraphqlError>>,
}

#[derive(Deserialize)]
struct Data {
    issue: Option<Issue>,
}

#[derive(Deserialize)]
struct Issue {
    title: String,
    description: Option<String>,
    state: State,
}

#[derive(Deserialize)]
struct State {
    name: String,
}

#[derive(Deserialize)]
struct GraphqlError {
    extensions: Option<Extensions>,
}

#[derive(Deserialize)]
struct Extensions {
    code: Option<String>,
    r#type: Option<String>,
}

fn status_error(status: StatusCode) -> Option<TrackerError> {
    match status {
        StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => Some(TrackerError::NoAccess),
        StatusCode::NOT_FOUND => Some(TrackerError::NotFound),
        status if status.is_success() => None,
        _ => Some(TrackerError::Unavailable),
    }
}

fn graphql_error(error: &GraphqlError) -> TrackerError {
    let Some(extensions) = &error.extensions else {
        return TrackerError::Unavailable;
    };
    let code = extensions.code.as_deref().unwrap_or_default();
    let kind = extensions.r#type.as_deref().unwrap_or_default();
    match (code, kind) {
        ("AUTHENTICATION_ERROR" | "FORBIDDEN", _) | (_, "authentication error" | "forbidden") => {
            TrackerError::NoAccess
        }
        ("ENTITY_NOT_FOUND", _) | (_, "invalid input" | "entity not found") => {
            TrackerError::NotFound
        }
        _ => TrackerError::Unavailable,
    }
}

fn identifier(issue: &IssueRef) -> Result<String, TrackerError> {
    match issue {
        IssueRef::Linear { team, number, .. } => Ok(format!("{team}-{number}")),
        IssueRef::GitHub { .. } | IssueRef::GitLab { .. } => Err(TrackerError::NotFound),
    }
}

fn into_issue(reply: Reply) -> Result<TrackedIssue, TrackerError> {
    if let Some(first) = reply.errors.as_deref().and_then(<[_]>::first) {
        return Err(graphql_error(first));
    }
    let issue = reply
        .data
        .and_then(|data| data.issue)
        .ok_or(TrackerError::NotFound)?;
    Ok(TrackedIssue {
        title: issue.title,
        body: issue.description.unwrap_or_default(),
        state: issue.state.name,
    })
}

impl Tracker for LinearTracker {
    async fn read(&self, issue: &IssueRef) -> Result<TrackedIssue, TrackerError> {
        let id = identifier(issue)?;
        let response = self
            .client
            .post(&self.endpoint)
            .header("Authorization", &self.key)
            .json(&json!({ "query": QUERY, "variables": { "id": id } }))
            .send()
            .await
            .map_err(unreachable_tracker)?;
        let status = response.status();
        let body = response.bytes().await.map_err(unreachable_tracker)?;
        match serde_json::from_slice::<Reply>(&body) {
            Ok(reply) if status.is_success() || reply.errors.is_some() => into_issue(reply),
            Ok(_) | Err(_) => Err(status_error(status).unwrap_or(TrackerError::Unavailable)),
        }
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

impl LinearTracker {
    pub(crate) async fn ask<T: serde::de::DeserializeOwned>(
        &self,
        query: &str,
        variables: serde_json::Value,
    ) -> Result<T, TrackerError> {
        #[derive(Deserialize)]
        struct Envelope<T> {
            data: Option<T>,
            errors: Option<Vec<GraphqlError>>,
        }
        let response = self
            .client
            .post(&self.endpoint)
            .header("Authorization", &self.key)
            .json(&json!({ "query": query, "variables": variables }))
            .send()
            .await
            .map_err(unreachable_tracker)?;
        let status = response.status();
        let body = response.bytes().await.map_err(unreachable_tracker)?;
        let envelope = serde_json::from_slice::<Envelope<T>>(&body);
        match envelope {
            Ok(envelope) => {
                if let Some(first) = envelope.errors.as_deref().and_then(<[_]>::first) {
                    return Err(graphql_error(first));
                }
                match (status_error(status), envelope.data) {
                    (None, Some(data)) => Ok(data),
                    (None, None) => Err(TrackerError::NotFound),
                    (Some(error), _) => Err(error),
                }
            }
            Err(_unreadable) => Err(status_error(status).unwrap_or(TrackerError::Unavailable)),
        }
    }
}

fn unreachable_tracker(_error: reqwest::Error) -> TrackerError {
    TrackerError::Unavailable
}
