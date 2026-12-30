use std::net::SocketAddr;
use std::sync::{Arc, Mutex};

use axum::extract::State;
use axum::routing::post;
use axum::{Json, Router};
use plumage_backend_app::{SeenIdeas, Tracker, TrackerError};
use plumage_backend_linear::{LinearSetupError, LinearTracker};
use plumage_kernel::{IdeaSource, IdeaTracker, TrackerName, UnixMillis};
use serde_json::{Value, json};

#[derive(Debug, thiserror::Error)]
enum Failed {
    #[error("setup: {0}")]
    Setup(LinearSetupError),
    #[error("tracker: {0}")]
    Tracker(TrackerError),
    #[error("name: {0}")]
    Name(plumage_kernel::TrackerNameError),
    #[error("project: {0}")]
    Project(plumage_kernel::NameError),
    #[error("expected fresh ideas")]
    NotFresh,
}

impl From<LinearSetupError> for Failed {
    fn from(error: LinearSetupError) -> Self {
        Self::Setup(error)
    }
}

impl From<TrackerError> for Failed {
    fn from(error: TrackerError) -> Self {
        Self::Tracker(error)
    }
}

impl From<plumage_kernel::TrackerNameError> for Failed {
    fn from(error: plumage_kernel::TrackerNameError) -> Self {
        Self::Name(error)
    }
}

impl From<plumage_kernel::NameError> for Failed {
    fn from(error: plumage_kernel::NameError) -> Self {
        Self::Project(error)
    }
}

type Sent = Arc<Mutex<Vec<Value>>>;

#[derive(Clone)]
struct Fake {
    replies: Arc<Vec<(&'static str, Value)>>,
    sent: Sent,
}

async fn handle(State(fake): State<Fake>, Json(sent): Json<Value>) -> Json<Value> {
    let query = sent
        .get("query")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    fake.sent
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .push(sent);
    let reply = fake
        .replies
        .iter()
        .find(|(needle, _)| query.contains(needle))
        .map_or_else(|| json!({"errors": [{}]}), |(_, reply)| reply.clone());
    Json(reply)
}

async fn serve(replies: Vec<(&'static str, Value)>) -> Result<(LinearTracker, Sent), Failed> {
    let sent = Sent::default();
    let app = Router::new()
        .route("/graphql", post(handle))
        .with_state(Fake {
            replies: Arc::new(replies),
            sent: Arc::clone(&sent),
        });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .map_err(|error| LinearSetupError::Client(error.to_string()))?;
    let addr: SocketAddr = listener
        .local_addr()
        .map_err(|error| LinearSetupError::Client(error.to_string()))?;
    tokio::spawn(async move { axum::serve(listener, app).await });
    let tracker = LinearTracker::new(&format!("http://{addr}/graphql"), "lin_key")?;
    Ok((tracker, sent))
}

fn source(repo: &str) -> Result<IdeaSource, Failed> {
    Ok(IdeaSource {
        project: "shop".parse()?,
        tracker: IdeaTracker::Linear,
        owner: TrackerName::parse("eng")?,
        repo: TrackerName::parse(repo)?,
        people: vec![TrackerName::parse("ada")?],
        connected_at: UnixMillis::new(0),
    })
}

fn sent_of(sent: &Sent) -> Vec<Value> {
    sent.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone()
}

fn latest() -> Value {
    json!({"data": {"issues": {"nodes": [{"id": "abc", "updatedAt": "2026-12-29T10:00:00.000Z"}]}}})
}

fn open() -> Value {
    json!({"data": {"issues": {
        "pageInfo": {"hasNextPage": false, "endCursor": null},
        "nodes": [{
            "number": 7,
            "title": "Dark mode",
            "description": "Add one.",
            "createdAt": "2026-12-20T10:00:00.000Z",
            "creator": {"displayName": "Ada"},
            "labels": {"nodes": [{"name": "plumage:build-it"}, {"name": "plumage:keep"}, {"name": "bug"}]},
            "history": {
                "pageInfo": {"hasNextPage": false},
                "nodes": [
                    {"createdAt": "2026-12-22T10:00:00.000Z", "actor": {"displayName": "mallory"},
                     "updatedDescription": true, "fromTitle": null, "toTitle": null,
                     "addedLabels": [], "removedLabels": []},
                    {"createdAt": "2026-12-23T10:00:00.000Z", "actor": {"displayName": "bo"},
                     "updatedDescription": null, "fromTitle": "Dark", "toTitle": "Dark mode",
                     "addedLabels": [{"name": "plumage:build-it"}], "removedLabels": []},
                    {"createdAt": "2026-12-24T10:00:00.000Z", "actor": {"displayName": "ada"},
                     "updatedDescription": null, "fromTitle": null, "toTitle": null,
                     "addedLabels": [{"name": "plumage:keep"}], "removedLabels": []}
                ]
            },
            "inverseRelations": {"nodes": [
                {"type": "blocks", "issue": {"number": 3, "team": {"key": "ENG"}}},
                {"type": "blocks", "issue": {"number": 4, "team": {"key": "OPS"}}},
                {"type": "related", "issue": {"number": 5, "team": {"key": "ENG"}}}
            ]}
        }]
    }}})
}

#[tokio::test]
async fn reads_who_wrote_edited_and_labelled_each_open_issue() -> Result<(), Failed> {
    let (tracker, sent) = serve(vec![("issues(first: 1", latest()), ("nodes {", open())]).await?;

    let SeenIdeas::Fresh { tag, ideas } = tracker.ideas(&source("all")?, None).await? else {
        return Err(Failed::NotFresh);
    };

    assert_eq!(tag.as_deref(), Some("abc|2026-12-29T10:00:00.000Z"));
    let [idea] = ideas.as_slice() else {
        return Err(Failed::NotFresh);
    };
    assert_eq!((idea.number, idea.title.as_str()), (7, "Dark mode"));
    assert_eq!(idea.body, "Add one.");
    assert_eq!(idea.author, Some(TrackerName::parse("ada")?));
    assert_eq!(idea.blocked_by, vec![3]);
    let edited: Vec<(Option<String>, i64)> = idea
        .edits
        .iter()
        .map(|edit| (edit.by.as_ref().map(ToString::to_string), edit.at.get()))
        .collect();
    assert_eq!(
        edited,
        vec![
            (Some("mallory".to_owned()), 1_797_933_600_000),
            (Some("bo".to_owned()), 1_798_020_000_000),
        ]
    );
    let labelled: Vec<(String, Option<String>)> = idea
        .labels
        .iter()
        .map(|label| {
            (
                label.name.clone(),
                label.by.as_ref().map(ToString::to_string),
            )
        })
        .collect();
    assert_eq!(
        labelled,
        vec![
            ("plumage:build-it".to_owned(), Some("bo".to_owned())),
            ("plumage:keep".to_owned(), Some("ada".to_owned())),
            ("bug".to_owned(), Some("ada".to_owned())),
        ]
    );
    let first = sent_of(&sent);
    assert_eq!(
        first[0]["variables"]["filter"],
        json!({"team": {"key": {"eq": "ENG"}}})
    );
    assert_eq!(
        first[1]["variables"]["filter"]["state"],
        json!({"type": {"nin": ["completed", "canceled"]}})
    );
    Ok(())
}

#[tokio::test]
async fn an_unchanged_answer_costs_one_small_request_and_no_issues() -> Result<(), Failed> {
    let (tracker, sent) = serve(vec![("issues(first: 1", latest()), ("nodes {", open())]).await?;

    let seen = tracker
        .ideas(&source("all")?, Some("abc|2026-12-29T10:00:00.000Z"))
        .await?;

    assert!(matches!(seen, SeenIdeas::Unchanged));
    assert_eq!(sent_of(&sent).len(), 1);
    Ok(())
}

#[tokio::test]
async fn a_project_source_filters_to_that_project() -> Result<(), Failed> {
    let (tracker, sent) = serve(vec![("issues(first: 1", latest()), ("nodes {", open())]).await?;

    tracker.ideas(&source("a1b2c3d4e5f6")?, None).await?;

    assert_eq!(
        sent_of(&sent)[1]["variables"]["filter"]["project"],
        json!({"slugId": {"eq": "a1b2c3d4e5f6"}})
    );
    Ok(())
}

#[tokio::test]
async fn a_label_nobody_is_recorded_as_adding_belongs_to_the_creator() -> Result<(), Failed> {
    let mut reply = open();
    reply["data"]["issues"]["nodes"][0]["history"]["nodes"] = json!([]);
    let (tracker, _sent) = serve(vec![("issues(first: 1", latest()), ("nodes {", reply)]).await?;

    let SeenIdeas::Fresh { ideas, .. } = tracker.ideas(&source("all")?, None).await? else {
        return Err(Failed::NotFresh);
    };

    let [idea] = ideas.as_slice() else {
        return Err(Failed::NotFresh);
    };
    assert_eq!(idea.edits.len(), 0);
    let ada = Some(TrackerName::parse("ada")?);
    assert!(idea.labels.iter().all(|label| label.by == ada));
    Ok(())
}

#[tokio::test]
async fn a_history_too_long_to_read_holds_the_issue_back() -> Result<(), Failed> {
    let mut reply = open();
    reply["data"]["issues"]["nodes"][0]["history"]["pageInfo"]["hasNextPage"] = json!(true);
    let (tracker, _sent) = serve(vec![("issues(first: 1", latest()), ("nodes {", reply)]).await?;

    let SeenIdeas::Fresh { ideas, .. } = tracker.ideas(&source("all")?, None).await? else {
        return Err(Failed::NotFresh);
    };

    let [idea] = ideas.as_slice() else {
        return Err(Failed::NotFresh);
    };
    assert!(
        idea.edits
            .iter()
            .any(|edit| edit.by.is_none() && edit.at.get() == i64::MAX)
    );
    Ok(())
}

#[tokio::test]
async fn a_comment_is_written_on_the_issue_by_its_identifier() -> Result<(), Failed> {
    let (tracker, sent) = serve(vec![(
        "commentCreate",
        json!({"data": {"commentCreate": {"success": true}}}),
    )])
    .await?;

    tracker
        .comment(&source("all")?, 7, "Work has started.")
        .await?;

    let seen = sent_of(&sent);
    assert_eq!(seen[0]["variables"]["issue"], "ENG-7");
    assert_eq!(seen[0]["variables"]["body"], "Work has started.");
    Ok(())
}

#[tokio::test]
async fn closing_moves_the_issue_to_a_completed_state_of_its_team() -> Result<(), Failed> {
    let (tracker, sent) = serve(vec![
        (
            "team { states",
            json!({"data": {"issue": {"id": "uuid-7", "team": {"states": {"nodes": [{"id": "done-state"}]}}}}}),
        ),
        (
            "issueUpdate",
            json!({"data": {"issueUpdate": {"success": true}}}),
        ),
    ])
    .await?;

    tracker.close(&source("all")?, 7).await?;

    let seen = sent_of(&sent);
    assert_eq!(seen[0]["variables"]["id"], "ENG-7");
    assert_eq!(
        seen[1]["variables"],
        json!({"id": "uuid-7", "state": "done-state"})
    );
    Ok(())
}

#[tokio::test]
async fn a_failed_update_is_unavailable() -> Result<(), Failed> {
    let (tracker, _sent) = serve(vec![(
        "commentCreate",
        json!({"data": {"commentCreate": {"success": false}}}),
    )])
    .await?;

    let error = tracker.comment(&source("all")?, 7, "Hi").await;

    assert!(matches!(error, Err(TrackerError::Unavailable)));
    Ok(())
}

#[tokio::test]
async fn an_unknown_issue_to_close_is_not_found() -> Result<(), Failed> {
    let (tracker, _sent) = serve(vec![("team { states", json!({"data": {"issue": null}}))]).await?;

    let error = tracker.close(&source("all")?, 7).await;

    assert!(matches!(error, Err(TrackerError::NotFound)));
    Ok(())
}

#[tokio::test]
async fn a_stranger_in_a_grouped_description_edit_holds_the_issue_back() -> Result<(), Failed> {
    let mut reply = open();
    reply["data"]["issues"]["nodes"][0]["history"]["nodes"] = json!([
        {"createdAt": "2026-12-22T10:00:00.000Z", "actor": {"displayName": "ada"},
         "updatedDescription": true,
         "descriptionUpdatedBy": [{"displayName": "ada"}, {"displayName": "mallory"}],
         "fromTitle": null, "toTitle": null, "addedLabels": [], "removedLabels": []}
    ]);
    let (tracker, _) = serve(vec![("issues(first: 1", latest()), ("nodes {", reply)]).await?;

    let SeenIdeas::Fresh { ideas, .. } = tracker.ideas(&source("all")?, None).await? else {
        return Err(Failed::NotFresh);
    };

    let editors: Vec<Option<String>> = ideas[0]
        .edits
        .iter()
        .map(|edit| edit.by.as_ref().map(ToString::to_string))
        .collect();
    assert_eq!(
        editors,
        vec![Some("ada".to_owned()), Some("mallory".to_owned())]
    );
    Ok(())
}
