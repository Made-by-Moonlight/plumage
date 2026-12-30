use http::HeaderMap;
use plumage_backend_app::{SeenIdeas, TrackerError};
use plumage_backend_domain::{SeenEdit, SeenIdea, SeenLabel};
use plumage_kernel::{IdeaSource, TrackerName, UnixMillis};
use reqwest::{Method, StatusCode};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::time::instant;
use crate::{
    ACCEPT_JSON, GitLabTracker, MAX_RESPONSE_BYTES, PATH_SEGMENT, PRIVATE_TOKEN_HEADER,
    USER_AGENT_VALUE, to_unavailable,
};
use http::header::{ACCEPT, USER_AGENT};
use percent_encoding::utf8_percent_encode;

const MOST_PAGES: usize = 10;
const MOST_HISTORY_PAGES: usize = 5;
const PAGE: usize = 100;
const DESCRIPTION_EDIT: &str = "changed the description";
const TITLE_EDIT: &str = "changed title from";

#[derive(Debug, Deserialize)]
struct Person {
    username: String,
}

#[derive(Debug, Deserialize)]
struct Issue {
    iid: u64,
    title: String,
    #[serde(default)]
    description: Option<String>,
    created_at: String,
    updated_at: String,
    #[serde(default)]
    author: Option<Person>,
    #[serde(default)]
    labels: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct LabelEvent {
    created_at: String,
    #[serde(default)]
    user: Option<Person>,
    #[serde(default)]
    label: Option<Named>,
    action: String,
}

#[derive(Debug, Deserialize)]
struct Named {
    name: String,
}

#[derive(Debug, Deserialize)]
struct Note {
    created_at: String,
    #[serde(default)]
    author: Option<Person>,
    #[serde(default)]
    system: bool,
    #[serde(default)]
    body: String,
}

#[derive(Debug, Deserialize)]
struct Link {
    iid: u64,
    #[serde(default, rename = "link_type")]
    kind: Option<String>,
    #[serde(default)]
    references: Option<References>,
}

#[derive(Debug, Deserialize)]
struct References {
    #[serde(default)]
    full: Option<String>,
}

struct Reply {
    headers: HeaderMap,
    body: Vec<u8>,
}

impl Reply {
    fn next_page(&self) -> bool {
        self.headers
            .get("x-next-page")
            .is_some_and(|next| !next.as_bytes().is_empty())
    }

    fn total(&self) -> Option<String> {
        self.headers
            .get("x-total")
            .map(|total| String::from_utf8_lossy(total.as_bytes()).into_owned())
    }

    fn items<T: for<'de> Deserialize<'de>>(&self) -> Result<Vec<T>, TrackerError> {
        serde_json::from_slice(&self.body).map_err(to_unavailable)
    }
}

fn person(person: Option<Person>) -> Option<TrackerName> {
    let Ok(login) = TrackerName::parse(&person?.username) else {
        return None;
    };
    Some(login)
}

fn when(text: &str) -> Result<UnixMillis, TrackerError> {
    instant(text).ok_or(TrackerError::Unavailable)
}

fn edit_note(note: &Note) -> bool {
    note.system && (note.body.starts_with(DESCRIPTION_EDIT) || note.body.starts_with(TITLE_EDIT))
}

fn unreadable_history() -> SeenEdit {
    SeenEdit {
        by: None,
        at: UnixMillis::new(i64::MAX),
    }
}

fn blocked_by(links: Vec<Link>, here: &str) -> Vec<u64> {
    links
        .into_iter()
        .filter(|link| link.kind.as_deref() == Some("is_blocked_by"))
        .filter(|link| {
            link.references
                .as_ref()
                .and_then(|references| references.full.as_deref())
                .is_some_and(|full| full.eq_ignore_ascii_case(&format!("{here}#{}", link.iid)))
        })
        .map(|link| link.iid)
        .collect()
}

impl GitLabTracker {
    fn project_url(&self, source: &IdeaSource) -> String {
        let path = format!("{}/{}", source.owner, source.repo);
        let encoded = utf8_percent_encode(&path, PATH_SEGMENT);
        format!("{}/api/v4/projects/{encoded}", self.base_url)
    }

    async fn call(
        &self,
        method: Method,
        url: String,
        body: Option<Value>,
    ) -> Result<Reply, TrackerError> {
        let mut request = self
            .client
            .request(method, url)
            .header(PRIVATE_TOKEN_HEADER, self.token.clone())
            .header(ACCEPT, ACCEPT_JSON)
            .header(USER_AGENT, USER_AGENT_VALUE);
        if let Some(body) = body {
            request = request.json(&body);
        }
        tokio::time::timeout(self.timeout, async {
            let mut response = request.send().await.map_err(to_unavailable)?;
            let status = response.status();
            if status == StatusCode::UNAUTHORIZED || status == StatusCode::FORBIDDEN {
                return Err(TrackerError::NoAccess);
            }
            if status == StatusCode::NOT_FOUND || status == StatusCode::GONE {
                return Err(TrackerError::NotFound);
            }
            if !status.is_success() {
                return Err(TrackerError::Unavailable);
            }
            let headers = response.headers().clone();
            let mut body = Vec::new();
            while let Some(chunk) = response.chunk().await.map_err(to_unavailable)? {
                if body.len().saturating_add(chunk.len()) > MAX_RESPONSE_BYTES {
                    return Err(TrackerError::Unavailable);
                }
                body.extend_from_slice(&chunk);
            }
            Ok(Reply { headers, body })
        })
        .await
        .map_err(to_unavailable)?
    }

    async fn pages(&self, url: &str, most: usize) -> Result<(Vec<Reply>, bool), TrackerError> {
        let mut replies = Vec::new();
        for page in 1..=most {
            let reply = self
                .call(
                    Method::GET,
                    format!("{url}&per_page={PAGE}&page={page}"),
                    None,
                )
                .await?;
            let more = reply.next_page();
            replies.push(reply);
            if !more {
                return Ok((replies, false));
            }
        }
        Ok((replies, true))
    }

    async fn newest_tag(&self, project: &str) -> Result<String, TrackerError> {
        let reply = self
            .call(
                Method::GET,
                format!("{project}/issues?state=opened&order_by=updated_at&sort=desc&per_page=1"),
                None,
            )
            .await?;
        let newest: Vec<Issue> = reply.items()?;
        let total = reply.total().unwrap_or_default();
        Ok(newest.first().map_or_else(
            || format!("none|{total}"),
            |issue| format!("{}|{}|{total}", issue.iid, issue.updated_at),
        ))
    }

    async fn seen(
        &self,
        project: &str,
        here: &str,
        issue: Issue,
    ) -> Result<SeenIdea, TrackerError> {
        let issue_url = format!("{project}/issues/{}", issue.iid);
        let mut edits = Vec::new();
        let mut labelled: Vec<(String, Option<SeenLabel>)> = Vec::new();

        let (events, cut) = self
            .pages(
                &format!("{issue_url}/resource_label_events?sort=asc"),
                MOST_HISTORY_PAGES,
            )
            .await?;
        if cut {
            edits.push(unreadable_history());
        }
        for reply in events {
            for event in reply.items::<LabelEvent>()? {
                let Some(label) = event.label else {
                    continue;
                };
                labelled.retain(|(name, _)| name != &label.name);
                if event.action == "add" {
                    let seen = SeenLabel {
                        name: label.name.clone(),
                        by: person(event.user),
                        at: when(&event.created_at)?,
                    };
                    labelled.push((label.name, Some(seen)));
                } else {
                    labelled.push((label.name, None));
                }
            }
        }

        let (notes, cut) = self
            .pages(
                &format!("{issue_url}/notes?sort=asc&order_by=created_at"),
                MOST_HISTORY_PAGES,
            )
            .await?;
        if cut {
            edits.push(unreadable_history());
        }
        for reply in notes {
            for note in reply.items::<Note>()? {
                if edit_note(&note) {
                    edits.push(SeenEdit {
                        by: person(note.author),
                        at: when(&note.created_at)?,
                    });
                }
            }
        }

        let links = match self
            .call(Method::GET, format!("{issue_url}/links"), None)
            .await
        {
            Ok(reply) => blocked_by(reply.items()?, here),
            Err(TrackerError::NoAccess | TrackerError::NotFound) => Vec::new(),
            Err(TrackerError::Unavailable) => return Err(TrackerError::Unavailable),
        };

        let labels = issue
            .labels
            .into_iter()
            .map(|name| {
                labelled
                    .iter()
                    .find_map(|(label, seen)| seen.clone().filter(|_| label == &name))
                    .unwrap_or(SeenLabel {
                        name,
                        by: None,
                        at: UnixMillis::new(i64::MAX),
                    })
            })
            .collect();
        Ok(SeenIdea {
            number: issue.iid,
            title: issue.title,
            body: issue.description.unwrap_or_default(),
            author: person(issue.author),
            created_at: when(&issue.created_at)?,
            edits,
            labels,
            blocked_by: links,
        })
    }

    pub(crate) async fn open_ideas(
        &self,
        source: &IdeaSource,
        tag: Option<&str>,
    ) -> Result<SeenIdeas, TrackerError> {
        let project = self.project_url(source);
        let fresh = self.newest_tag(&project).await?;
        if tag == Some(fresh.as_str()) {
            return Ok(SeenIdeas::Unchanged);
        }
        let (replies, _) = self
            .pages(
                &format!("{project}/issues?state=opened&order_by=created_at&sort=asc"),
                MOST_PAGES,
            )
            .await?;
        let here = format!("{}/{}", source.owner, source.repo);
        let mut ideas = Vec::new();
        for reply in replies {
            for issue in reply.items::<Issue>()? {
                ideas.push(self.seen(&project, &here, issue).await?);
            }
        }
        Ok(SeenIdeas::Fresh {
            tag: Some(fresh),
            ideas,
        })
    }

    pub(crate) async fn write_comment(
        &self,
        source: &IdeaSource,
        number: u64,
        text: &str,
    ) -> Result<(), TrackerError> {
        let url = format!("{}/issues/{number}/notes", self.project_url(source));
        self.call(Method::POST, url, Some(json!({ "body": text })))
            .await
            .map(drop)
    }

    pub(crate) async fn close_issue(
        &self,
        source: &IdeaSource,
        number: u64,
    ) -> Result<(), TrackerError> {
        let url = format!("{}/issues/{number}", self.project_url(source));
        self.call(Method::PUT, url, Some(json!({ "state_event": "close" })))
            .await
            .map(drop)
    }
}
