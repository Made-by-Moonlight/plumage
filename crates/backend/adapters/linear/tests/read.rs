use std::net::SocketAddr;
use std::sync::{Arc, Mutex};

use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::routing::post;
use axum::{Json, Router};
use plumage_backend_app::{Tracker, TrackerError};
use plumage_backend_linear::{LinearSetupError, LinearTracker};
use plumage_kernel::{IssueRef, IssueRefError};
use serde_json::{Value, json};

#[derive(Debug, thiserror::Error)]
enum Failed {
    #[error("setup: {0}")]
    Setup(LinearSetupError),
    #[error("tracker: {0}")]
    Tracker(TrackerError),
    #[error("issue ref: {0}")]
    Ref(IssueRefError),
    #[error("expected a failure")]
    NoFailure,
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

impl From<IssueRefError> for Failed {
    fn from(error: IssueRefError) -> Self {
        Self::Ref(error)
    }
}

type Seen = Arc<Mutex<Vec<(Option<String>, Value)>>>;

#[derive(Clone)]
struct Fake {
    status: StatusCode,
    body: String,
    seen: Seen,
}

async fn handle(
    State(fake): State<Fake>,
    headers: HeaderMap,
    Json(sent): Json<Value>,
) -> (StatusCode, String) {
    let key = headers
        .get("authorization")
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned);
    fake.seen
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .push((key, sent));
    (fake.status, fake.body.clone())
}

struct Served {
    tracker: LinearTracker,
    seen: Seen,
}

async fn serve(status: StatusCode, body: &str) -> Result<Served, LinearSetupError> {
    let seen = Arc::default();
    let fake = Fake {
        status,
        body: body.to_owned(),
        seen: Arc::clone(&seen),
    };
    let app = Router::new()
        .route("/graphql", post(handle))
        .with_state(fake);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .map_err(|error| LinearSetupError::Client(error.to_string()))?;
    let addr: SocketAddr = listener
        .local_addr()
        .map_err(|error| LinearSetupError::Client(error.to_string()))?;
    tokio::spawn(async move { axum::serve(listener, app).await });
    let tracker = LinearTracker::new(&format!("http://{addr}/graphql"), "lin_key")?;
    Ok(Served { tracker, seen })
}

fn issue() -> Result<IssueRef, IssueRefError> {
    IssueRef::parse("https://linear.app/acme/issue/ENG-42")
}

#[tokio::test]
async fn reads_title_body_and_state_with_the_key() -> Result<(), Failed> {
    let reply = json!({"data": {"issue": {"title": "Fix", "description": "Body", "state": {"name": "Todo"}}}});
    let served = serve(StatusCode::OK, &reply.to_string()).await?;
    let read = served.tracker.read(&issue()?).await?;
    assert_eq!(
        (read.title.as_str(), read.body.as_str(), read.state.as_str()),
        ("Fix", "Body", "Todo")
    );
    let seen = served
        .seen
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone();
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].0.as_deref(), Some("lin_key"));
    assert_eq!(seen[0].1["variables"]["id"], "ENG-42");
    Ok(())
}

#[tokio::test]
async fn a_missing_description_is_an_empty_body() -> Result<(), Failed> {
    let reply = json!({"data": {"issue": {"title": "Fix", "description": null, "state": {"name": "Done"}}}});
    let served = serve(StatusCode::OK, &reply.to_string()).await?;
    assert_eq!(served.tracker.read(&issue()?).await?.body, "");
    Ok(())
}

async fn failure(status: StatusCode, body: &str) -> Result<TrackerError, Failed> {
    let served = serve(status, body).await?;
    match served.tracker.read(&issue()?).await {
        Err(error) => Ok(error),
        Ok(_) => Err(Failed::NoFailure),
    }
}

#[tokio::test]
async fn a_null_issue_is_not_found() -> Result<(), Failed> {
    let error = failure(StatusCode::OK, r#"{"data":{"issue":null}}"#).await?;
    assert!(matches!(error, TrackerError::NotFound));
    Ok(())
}

#[tokio::test]
async fn an_entity_error_is_not_found() -> Result<(), Failed> {
    let body = r#"{"errors":[{"message":"x","extensions":{"type":"invalid input","code":"INVALID_INPUT"}}],"data":null}"#;
    let error = failure(StatusCode::OK, body).await?;
    assert!(matches!(error, TrackerError::NotFound));
    Ok(())
}

#[tokio::test]
async fn http_not_found_is_not_found() -> Result<(), Failed> {
    assert!(matches!(
        failure(StatusCode::NOT_FOUND, "").await?,
        TrackerError::NotFound
    ));
    Ok(())
}

#[tokio::test]
async fn a_rejected_key_is_no_access() -> Result<(), Failed> {
    assert!(matches!(
        failure(StatusCode::UNAUTHORIZED, "nope").await?,
        TrackerError::NoAccess
    ));
    Ok(())
}

#[tokio::test]
async fn an_authentication_error_in_the_body_is_no_access() -> Result<(), Failed> {
    let body = r#"{"errors":[{"message":"x","extensions":{"code":"AUTHENTICATION_ERROR"}}]}"#;
    assert!(matches!(
        failure(StatusCode::OK, body).await?,
        TrackerError::NoAccess
    ));
    assert!(matches!(
        failure(StatusCode::BAD_REQUEST, body).await?,
        TrackerError::NoAccess
    ));
    Ok(())
}

#[tokio::test]
async fn forbidden_is_no_access() -> Result<(), Failed> {
    assert!(matches!(
        failure(StatusCode::FORBIDDEN, "").await?,
        TrackerError::NoAccess
    ));
    Ok(())
}

#[tokio::test]
async fn server_errors_and_rate_limits_are_unavailable() -> Result<(), Failed> {
    assert!(matches!(
        failure(StatusCode::BAD_GATEWAY, "oops").await?,
        TrackerError::Unavailable
    ));
    assert!(matches!(
        failure(StatusCode::TOO_MANY_REQUESTS, "").await?,
        TrackerError::Unavailable
    ));
    let body = r#"{"errors":[{"message":"x","extensions":{"code":"RATELIMITED"}}]}"#;
    assert!(matches!(
        failure(StatusCode::OK, body).await?,
        TrackerError::Unavailable
    ));
    Ok(())
}

#[tokio::test]
async fn garbage_is_unavailable() -> Result<(), Failed> {
    assert!(matches!(
        failure(StatusCode::OK, "<html>").await?,
        TrackerError::Unavailable
    ));
    Ok(())
}

#[tokio::test]
async fn an_unreachable_server_is_unavailable() -> Result<(), Failed> {
    let tracker = LinearTracker::new("http://127.0.0.1:1/graphql", "lin_key")?;
    assert!(matches!(
        tracker.read(&issue()?).await,
        Err(TrackerError::Unavailable)
    ));
    Ok(())
}

#[tokio::test]
async fn other_trackers_are_not_found() -> Result<(), Failed> {
    let served = serve(StatusCode::OK, "{}").await?;
    let github = IssueRef::parse("https://github.com/a/b/issues/1")?;
    assert!(matches!(
        served.tracker.read(&github).await,
        Err(TrackerError::NotFound)
    ));
    assert!(
        served
            .seen
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .is_empty()
    );
    Ok(())
}

#[test]
fn an_empty_key_is_refused() {
    assert!(matches!(
        LinearTracker::new("http://x", " "),
        Err(LinearSetupError::EmptyKey)
    ));
}
