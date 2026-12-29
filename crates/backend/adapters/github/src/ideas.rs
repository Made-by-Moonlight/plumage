use plumage_backend_app::{SeenIdeas, TrackerError};
use plumage_backend_domain::{SeenEdit, SeenIdea, SeenLabel};
use plumage_kernel::{IdeaSource, TrackerName, UnixMillis};
use reqwest::{Response, StatusCode};
use serde::Deserialize;
use serde_json::json;

use crate::time::instant;
use crate::{GitHubTracker, failure};

const MOST_PAGES: usize = 10;

const QUERY: &str = "query($owner: String!, $repo: String!, $after: String) { \
    repository(owner: $owner, name: $repo) { \
      issues(states: OPEN, first: 50, after: $after) { \
        pageInfo { hasNextPage endCursor } \
        nodes { \
          number title body createdAt \
          author { login } \
          labels(first: 50) { nodes { name } } \
          userContentEdits(first: 50) { pageInfo { hasNextPage } nodes { createdAt editor { login } } } \
          timelineItems(first: 100, itemTypes: [LABELED_EVENT, UNLABELED_EVENT, RENAMED_TITLE_EVENT]) { \
            pageInfo { hasNextPage } \
            nodes { __typename \
              ... on LabeledEvent { createdAt actor { login } label { name } } \
              ... on UnlabeledEvent { createdAt actor { login } label { name } } \
              ... on RenamedTitleEvent { createdAt actor { login } } } } \
          blockedBy(first: 50) { nodes { number repository { nameWithOwner } } } \
        } } } }";

#[derive(Debug, Deserialize)]
struct Answer {
    data: Option<Data>,
    errors: Option<Vec<Complaint>>,
}

#[derive(Debug, Deserialize)]
struct Complaint {
    #[serde(rename = "type")]
    kind: Option<String>,
}

#[derive(Debug, Deserialize)]
struct Data {
    repository: Option<Repository>,
}

#[derive(Debug, Deserialize)]
struct Repository {
    issues: Issues,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Issues {
    page_info: PageInfo,
    nodes: Vec<Node>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PageInfo {
    has_next_page: bool,
    end_cursor: Option<String>,
}

#[derive(Debug, Deserialize)]
struct Actor {
    login: String,
}

#[derive(Debug, Deserialize)]
struct Named {
    name: String,
}

#[derive(Debug, Deserialize)]
struct Nodes<T> {
    nodes: Vec<T>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct History<T> {
    nodes: Vec<T>,
    #[serde(default)]
    page_info: More,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct More {
    has_next_page: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Node {
    number: u64,
    title: String,
    body: Option<String>,
    created_at: String,
    author: Option<Actor>,
    labels: Nodes<Named>,
    user_content_edits: History<Edit>,
    timeline_items: History<Event>,
    blocked_by: Nodes<Blocker>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Edit {
    created_at: String,
    editor: Option<Actor>,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "__typename", rename_all = "camelCase")]
enum Event {
    #[serde(rename = "LabeledEvent", rename_all = "camelCase")]
    Labeled {
        created_at: String,
        actor: Option<Actor>,
        label: Named,
    },
    #[serde(rename = "UnlabeledEvent", rename_all = "camelCase")]
    Unlabeled { label: Named },
    #[serde(rename = "RenamedTitleEvent", rename_all = "camelCase")]
    Renamed {
        created_at: String,
        actor: Option<Actor>,
    },
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Blocker {
    number: u64,
    repository: BlockerRepo,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct BlockerRepo {
    name_with_owner: String,
}

fn person(actor: Option<Actor>) -> Option<TrackerName> {
    let Ok(login) = TrackerName::parse(&actor?.login) else {
        return None;
    };
    Some(login)
}

fn when(text: &str) -> Result<UnixMillis, TrackerError> {
    instant(text).ok_or(TrackerError::Unavailable)
}

impl Node {
    fn seen(self, source: &IdeaSource) -> Result<SeenIdea, TrackerError> {
        let mut labelled: Vec<(String, Option<SeenLabel>)> = Vec::new();
        let mut edits = Vec::new();
        if self.user_content_edits.page_info.has_next_page
            || self.timeline_items.page_info.has_next_page
        {
            edits.push(SeenEdit {
                by: None,
                at: UnixMillis::new(i64::MAX),
            });
        }
        for edit in self.user_content_edits.nodes {
            edits.push(SeenEdit {
                by: person(edit.editor),
                at: when(&edit.created_at)?,
            });
        }
        for event in self.timeline_items.nodes {
            match event {
                Event::Labeled {
                    created_at,
                    actor,
                    label,
                } => {
                    let seen = SeenLabel {
                        name: label.name.clone(),
                        by: person(actor),
                        at: when(&created_at)?,
                    };
                    labelled.retain(|(name, _)| name != &label.name);
                    labelled.push((label.name, Some(seen)));
                }
                Event::Unlabeled { label } => {
                    labelled.retain(|(name, _)| name != &label.name);
                    labelled.push((label.name, None));
                }
                Event::Renamed { created_at, actor } => edits.push(SeenEdit {
                    by: person(actor),
                    at: when(&created_at)?,
                }),
            }
        }
        let labels = self
            .labels
            .nodes
            .into_iter()
            .map(|label| {
                labelled
                    .iter()
                    .find_map(|(name, seen)| seen.clone().filter(|_| name == &label.name))
                    .unwrap_or(SeenLabel {
                        name: label.name,
                        by: None,
                        at: UnixMillis::new(i64::MAX),
                    })
            })
            .collect();
        let here = format!("{}/{}", source.owner, source.repo);
        Ok(SeenIdea {
            number: self.number,
            title: self.title,
            body: self.body.unwrap_or_default(),
            author: person(self.author),
            created_at: when(&self.created_at)?,
            edits,
            labels,
            blocked_by: self
                .blocked_by
                .nodes
                .into_iter()
                .filter(|blocker| {
                    blocker
                        .repository
                        .name_with_owner
                        .eq_ignore_ascii_case(&here)
                })
                .map(|blocker| blocker.number)
                .collect(),
        })
    }
}

fn complaint(answer: &Answer) -> Option<TrackerError> {
    let errors = answer.errors.as_ref().filter(|errors| !errors.is_empty())?;
    Some(
        if errors
            .iter()
            .any(|error| error.kind.as_deref() == Some("NOT_FOUND"))
        {
            TrackerError::NotFound
        } else {
            TrackerError::Unavailable
        },
    )
}

fn checked(response: Response, signed_in: bool) -> Result<Response, TrackerError> {
    let status = response.status();
    if status.is_success() || status == StatusCode::NOT_MODIFIED {
        return Ok(response);
    }
    let rate_limited = response
        .headers()
        .get("x-ratelimit-remaining")
        .is_some_and(|left| left.as_bytes() == b"0");
    Err(failure(status, rate_limited, signed_in))
}

impl GitHubTracker {
    pub(crate) async fn open_ideas(
        &self,
        source: &IdeaSource,
        tag: Option<&str>,
    ) -> Result<SeenIdeas, TrackerError> {
        let (owner, repo) = (&source.owner, &source.repo);
        let (request, signed_in) = self
            .request(
                reqwest::Method::GET,
                &format!(
                    "/repos/{owner}/{repo}/issues?state=open&sort=updated&direction=desc&per_page=1"
                ),
            )
            .await;
        let request = match tag {
            Some(tag) => request.header("If-None-Match", tag),
            None => request,
        };
        let response = checked(send(request).await?, signed_in)?;
        if response.status() == StatusCode::NOT_MODIFIED {
            return Ok(SeenIdeas::Unchanged);
        }
        let fresh = response
            .headers()
            .get("etag")
            .map(|value| String::from_utf8_lossy(value.as_bytes()).into_owned());
        let mut ideas = Vec::new();
        let mut after: Option<String> = None;
        for _ in 0..MOST_PAGES {
            let (request, signed_in) = self.request(reqwest::Method::POST, "/graphql").await;
            let response = send(request.json(&json!({
                "query": QUERY,
                "variables": { "owner": owner.as_str(), "repo": repo.as_str(), "after": after },
            })))
            .await?;
            let response = checked(response, signed_in)?;
            let answer: Answer = response
                .json()
                .await
                .map_err(|_unreadable| TrackerError::Unavailable)?;
            if let Some(error) = complaint(&answer) {
                return Err(error);
            }
            let page = answer
                .data
                .and_then(|data| data.repository)
                .ok_or(TrackerError::NotFound)?
                .issues;
            for node in page.nodes {
                ideas.push(node.seen(source)?);
            }
            match (page.page_info.has_next_page, page.page_info.end_cursor) {
                (true, Some(cursor)) => after = Some(cursor),
                (true, None) | (false, _) => break,
            }
        }
        Ok(SeenIdeas::Fresh { tag: fresh, ideas })
    }

    pub(crate) async fn write_comment(
        &self,
        source: &IdeaSource,
        number: u64,
        text: &str,
    ) -> Result<(), TrackerError> {
        let (owner, repo) = (&source.owner, &source.repo);
        let (request, signed_in) = self
            .request(
                reqwest::Method::POST,
                &format!("/repos/{owner}/{repo}/issues/{number}/comments"),
            )
            .await;
        checked(
            send(request.json(&json!({ "body": text }))).await?,
            signed_in,
        )
        .map(drop)
    }

    pub(crate) async fn close_issue(
        &self,
        source: &IdeaSource,
        number: u64,
    ) -> Result<(), TrackerError> {
        let (owner, repo) = (&source.owner, &source.repo);
        let (request, signed_in) = self
            .request(
                reqwest::Method::PATCH,
                &format!("/repos/{owner}/{repo}/issues/{number}"),
            )
            .await;
        checked(
            send(request.json(&json!({ "state": "closed", "state_reason": "completed" }))).await?,
            signed_in,
        )
        .map(drop)
    }
}

async fn send(request: reqwest::RequestBuilder) -> Result<Response, TrackerError> {
    request
        .send()
        .await
        .map_err(|_unreachable| TrackerError::Unavailable)
}
