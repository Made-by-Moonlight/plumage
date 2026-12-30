use plumage_backend_app::{SeenIdeas, TrackerError};
use plumage_backend_domain::{SeenEdit, SeenIdea, SeenLabel};
use plumage_kernel::{IdeaSource, TrackerName, UnixMillis};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::LinearTracker;
use crate::time::instant;

const MOST_PAGES: usize = 10;

const LATEST: &str = "query($filter: IssueFilter!) { \
    issues(first: 1, orderBy: updatedAt, filter: $filter) { nodes { id updatedAt } } }";

const OPEN: &str = "query($filter: IssueFilter!, $after: String) { \
    issues(first: 50, after: $after, filter: $filter) { \
      pageInfo { hasNextPage endCursor } \
      nodes { \
        number title description createdAt \
        creator { displayName } \
        labels(first: 50) { nodes { name } } \
        history(first: 100) { \
          pageInfo { hasNextPage } \
          nodes { createdAt actor { displayName } updatedDescription \
                  descriptionUpdatedBy { displayName }  fromTitle toTitle \
                  addedLabels { name } removedLabels { name } } } \
        inverseRelations(first: 50) { nodes { type issue { number team { key } } } } \
      } } }";

const TO_CLOSE: &str = "query($id: String!) { issue(id: $id) { id \
    team { states(first: 20, filter: { type: { eq: \"completed\" } }) { nodes { id } } } } }";

const CLOSE: &str = "mutation($id: String!, $state: String!) { \
    issueUpdate(id: $id, input: { stateId: $state }) { success } }";

const COMMENT: &str = "mutation($issue: String!, $body: String!) { \
    commentCreate(input: { issueId: $issue, body: $body }) { success } }";

#[derive(Debug, Deserialize)]
struct Latest {
    issues: Nodes<Stamp>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Stamp {
    id: String,
    updated_at: String,
}

#[derive(Debug, Deserialize)]
struct Nodes<T> {
    nodes: Vec<T>,
}

#[derive(Debug, Deserialize)]
struct Open {
    issues: Page,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Page {
    page_info: PageInfo,
    nodes: Vec<Node>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PageInfo {
    has_next_page: bool,
    end_cursor: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct More {
    has_next_page: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Person {
    display_name: String,
}

#[derive(Debug, Deserialize)]
struct Named {
    name: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Node {
    number: u64,
    title: String,
    description: Option<String>,
    created_at: String,
    creator: Option<Person>,
    labels: Nodes<Named>,
    history: History,
    inverse_relations: Nodes<Relation>,
}

#[derive(Debug, Deserialize)]
struct History {
    nodes: Vec<Change>,
    #[serde(default, rename = "pageInfo")]
    page_info: More,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Change {
    created_at: String,
    actor: Option<Person>,
    #[serde(default)]
    updated_description: Option<bool>,
    #[serde(default)]
    description_updated_by: Option<Vec<Person>>,
    from_title: Option<String>,
    to_title: Option<String>,
    added_labels: Option<Vec<Named>>,
    removed_labels: Option<Vec<Named>>,
}

#[derive(Debug, Deserialize)]
struct Relation {
    #[serde(rename = "type")]
    kind: String,
    issue: Related,
}

#[derive(Debug, Deserialize)]
struct Related {
    number: u64,
    team: Team,
}

#[derive(Debug, Deserialize)]
struct Team {
    key: String,
}

fn person(person: Option<Person>) -> Option<TrackerName> {
    let Ok(name) = TrackerName::parse(&person?.display_name) else {
        return None;
    };
    Some(name)
}

fn when(text: &str) -> Result<UnixMillis, TrackerError> {
    instant(text).ok_or(TrackerError::Unavailable)
}

fn filter(source: &IdeaSource, open_only: bool) -> Value {
    let mut filter = serde_json::Map::new();
    filter.insert(
        "team".to_owned(),
        json!({ "key": { "eq": source.owner.as_str().to_uppercase() } }),
    );
    if !source.is_whole_team() {
        filter.insert(
            "project".to_owned(),
            json!({ "slugId": { "eq": source.repo.as_str() } }),
        );
    }
    if open_only {
        filter.insert(
            "state".to_owned(),
            json!({ "type": { "nin": ["completed", "canceled"] } }),
        );
    }
    Value::Object(filter)
}

impl Node {
    fn seen(self, source: &IdeaSource) -> Result<SeenIdea, TrackerError> {
        let truncated = self.history.page_info.has_next_page;
        let created_at = when(&self.created_at)?;
        let creator = person(self.creator);
        let mut changes = self
            .history
            .nodes
            .into_iter()
            .map(|change| when(&change.created_at).map(|at| (at, change)))
            .collect::<Result<Vec<_>, _>>()?;
        changes.sort_by_key(|(at, _)| *at);
        let mut edits = Vec::new();
        if truncated {
            edits.push(SeenEdit {
                by: None,
                at: UnixMillis::new(i64::MAX),
            });
        }
        let mut labelled: Vec<(String, Option<SeenLabel>)> = Vec::new();
        for (at, change) in changes {
            let by = person(change.actor);
            let describers: Vec<Option<TrackerName>> = change
                .description_updated_by
                .unwrap_or_default()
                .into_iter()
                .map(|editor| person(Some(editor)))
                .collect();
            if change.updated_description == Some(true) || !describers.is_empty() {
                edits.push(SeenEdit { by: by.clone(), at });
                for editor in describers {
                    if editor != by {
                        edits.push(SeenEdit { by: editor, at });
                    }
                }
            } else if change.from_title.is_some() && change.from_title != change.to_title {
                edits.push(SeenEdit { by: by.clone(), at });
            }
            for label in change.removed_labels.unwrap_or_default() {
                labelled.retain(|(name, _)| name != &label.name);
                labelled.push((label.name, None));
            }
            for label in change.added_labels.unwrap_or_default() {
                let seen = SeenLabel {
                    name: label.name.clone(),
                    by: by.clone(),
                    at,
                };
                labelled.retain(|(name, _)| name != &label.name);
                labelled.push((label.name, Some(seen)));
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
                        by: if truncated || labelled.iter().any(|(name, _)| name == &label.name) {
                            None
                        } else {
                            creator.clone()
                        },
                        at: if truncated {
                            UnixMillis::new(i64::MAX)
                        } else {
                            created_at
                        },
                        name: label.name,
                    })
            })
            .collect();
        let team = source.owner.as_str();
        Ok(SeenIdea {
            number: self.number,
            title: self.title,
            body: self.description.unwrap_or_default(),
            author: creator,
            created_at,
            edits,
            labels,
            blocked_by: self
                .inverse_relations
                .nodes
                .into_iter()
                .filter(|relation| {
                    relation.kind == "blocks" && relation.issue.team.key.eq_ignore_ascii_case(team)
                })
                .map(|relation| relation.issue.number)
                .collect(),
        })
    }
}

fn identifier(source: &IdeaSource, number: u64) -> String {
    format!("{}-{number}", source.owner.as_str().to_uppercase())
}

#[derive(Debug, Deserialize)]
struct ToClose {
    issue: Option<Closing>,
}

#[derive(Debug, Deserialize)]
struct Closing {
    id: String,
    team: States,
}

#[derive(Debug, Deserialize)]
struct States {
    states: Nodes<Identified>,
}

#[derive(Debug, Deserialize)]
struct Identified {
    id: String,
}

#[derive(Debug, Deserialize)]
struct Success {
    success: bool,
}

#[derive(Debug, Deserialize)]
struct Comment {
    #[serde(rename = "commentCreate")]
    done: Success,
}

#[derive(Debug, Deserialize)]
struct Update {
    #[serde(rename = "issueUpdate")]
    done: Success,
}

impl LinearTracker {
    pub(crate) async fn open_ideas(
        &self,
        source: &IdeaSource,
        tag: Option<&str>,
    ) -> Result<SeenIdeas, TrackerError> {
        let latest: Latest = self
            .ask(LATEST, json!({ "filter": filter(source, false) }))
            .await?;
        let fresh = latest
            .issues
            .nodes
            .first()
            .map(|stamp| format!("{}|{}", stamp.id, stamp.updated_at));
        if fresh.is_some() && fresh.as_deref() == tag {
            return Ok(SeenIdeas::Unchanged);
        }
        let mut ideas = Vec::new();
        let mut after: Option<String> = None;
        for _ in 0..MOST_PAGES {
            let open: Open = self
                .ask(
                    OPEN,
                    json!({ "filter": filter(source, true), "after": after }),
                )
                .await?;
            for node in open.issues.nodes {
                ideas.push(node.seen(source)?);
            }
            match (
                open.issues.page_info.has_next_page,
                open.issues.page_info.end_cursor,
            ) {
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
        let sent: Comment = self
            .ask(
                COMMENT,
                json!({ "issue": identifier(source, number), "body": text }),
            )
            .await?;
        sent.done
            .success
            .then_some(())
            .ok_or(TrackerError::Unavailable)
    }

    pub(crate) async fn close_issue(
        &self,
        source: &IdeaSource,
        number: u64,
    ) -> Result<(), TrackerError> {
        let found: ToClose = self
            .ask(TO_CLOSE, json!({ "id": identifier(source, number) }))
            .await?;
        let issue = found.issue.ok_or(TrackerError::NotFound)?;
        let state = issue
            .team
            .states
            .nodes
            .first()
            .ok_or(TrackerError::Unavailable)?;
        let sent: Update = self
            .ask(CLOSE, json!({ "id": issue.id, "state": state.id }))
            .await?;
        sent.done
            .success
            .then_some(())
            .ok_or(TrackerError::Unavailable)
    }
}
