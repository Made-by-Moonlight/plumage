use std::convert::Infallible;
use std::future::Future;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bytes::Bytes;
use http::{Method, Request, Response, StatusCode};
use http_body_util::Full;
use hyper::body::Incoming;
use hyper::service::service_fn;
use hyper_util::rt::TokioIo;
use hyper_util::server::conn::auto::Builder;
use plumage_backend_app::{TrackedIssue, Tracker, TrackerError};
use plumage_backend_gitlab::{ConfigError, GitLabTracker};
use plumage_kernel::{IssueRef, IssueRefError};
use tokio::net::TcpListener;
use tokio::task::JoinHandle;

#[derive(Debug, thiserror::Error)]
enum TestError {
    #[error("bad issue ref")]
    IssueRef(#[source] IssueRefError),
    #[error("bad tracker config")]
    Config(#[source] ConfigError),
    #[error("io failure")]
    Io(#[source] std::io::Error),
    #[error("tracker read failed")]
    Tracker(#[source] TrackerError),
}

#[derive(Debug, Clone)]
struct RecordedRequest {
    method: Method,
    path: String,
    token: Option<String>,
    accept: Option<String>,
    user_agent: Option<String>,
}

struct FakeServer {
    addr: SocketAddr,
    requests: Arc<Mutex<Vec<RecordedRequest>>>,
    task: JoinHandle<()>,
}

impl FakeServer {
    async fn start<F, Fut>(handler: F) -> Result<Self, TestError>
    where
        F: Fn(Request<Incoming>) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Response<Full<Bytes>>> + Send + 'static,
    {
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .map_err(TestError::Io)?;
        let addr = listener.local_addr().map_err(TestError::Io)?;
        let requests = Arc::new(Mutex::new(Vec::new()));
        let recorded = Arc::clone(&requests);
        let handler = Arc::new(handler);

        let task = tokio::spawn(async move {
            while let Ok((stream, _peer)) = listener.accept().await {
                let recorded = Arc::clone(&recorded);
                let handler = Arc::clone(&handler);
                tokio::spawn(async move {
                    let service = service_fn(move |req: Request<Incoming>| {
                        let recorded = Arc::clone(&recorded);
                        let handler = Arc::clone(&handler);
                        async move {
                            let entry = RecordedRequest {
                                method: req.method().clone(),
                                path: req.uri().path().to_owned(),
                                token: header_str(&req, "private-token"),
                                accept: header_str(&req, "accept"),
                                user_agent: header_str(&req, "user-agent"),
                            };
                            recorded
                                .lock()
                                .unwrap_or_else(std::sync::PoisonError::into_inner)
                                .push(entry);
                            Ok::<_, Infallible>(handler(req).await)
                        }
                    });
                    let io = TokioIo::new(stream);
                    drop(
                        Builder::new(hyper_util::rt::TokioExecutor::new())
                            .serve_connection(io, service)
                            .await,
                    );
                });
            }
        });

        Ok(Self {
            addr,
            requests,
            task,
        })
    }

    fn base_url(&self) -> String {
        format!("http://{}", self.addr)
    }

    fn recorded(&self) -> Vec<RecordedRequest> {
        self.requests
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }
}

impl Drop for FakeServer {
    fn drop(&mut self) {
        self.task.abort();
    }
}

fn header_str(req: &Request<Incoming>, name: &str) -> Option<String> {
    let value = req.headers().get(name)?;
    match value.to_str() {
        Ok(text) => Some(text.to_owned()),
        Err(_error) => None,
    }
}

fn json_response(status: StatusCode, body: &'static str) -> Response<Full<Bytes>> {
    Response::builder()
        .status(status)
        .header("content-type", "application/json")
        .body(Full::new(Bytes::from_static(body.as_bytes())))
        .unwrap_or_else(|_error| Response::new(Full::new(Bytes::new())))
}

fn issue(raw: &str) -> Result<IssueRef, TestError> {
    IssueRef::parse(raw).map_err(TestError::IssueRef)
}

#[tokio::test]
async fn reads_an_open_issue_and_sends_token_and_headers() -> Result<(), TestError> {
    let server = FakeServer::start(|_req| async {
        json_response(
            StatusCode::OK,
            r#"{"id":10,"iid":42,"title":"Fix login","description":"Users cannot sign in.","state":"opened"}"#,
        )
    })
    .await?;

    let tracker = GitLabTracker::with_base_url(server.base_url(), "glpat-secret-123")
        .map_err(TestError::Config)?;
    let reference = issue("https://gitlab.com/acme/widgets/-/issues/42")?;

    let actual = tracker.read(&reference).await.map_err(TestError::Tracker)?;
    assert_eq!(
        actual,
        TrackedIssue {
            title: "Fix login".into(),
            body: "Users cannot sign in.".into(),
            state: "opened".into(),
        }
    );

    let recorded = server.recorded();
    assert_eq!(recorded.len(), 1);
    let Some(first) = recorded.first() else {
        return Err(TestError::Tracker(TrackerError::Unavailable));
    };
    assert_eq!(first.method, Method::GET);
    assert_eq!(first.path, "/api/v4/projects/acme%2Fwidgets/issues/42");
    assert_eq!(first.token.as_deref(), Some("glpat-secret-123"));
    assert_eq!(first.accept.as_deref(), Some("application/json"));
    assert_eq!(first.user_agent.as_deref(), Some("plumage"));
    Ok(())
}

#[tokio::test]
async fn reads_a_closed_issue_in_a_subgroup_with_encoded_path() -> Result<(), TestError> {
    let server = FakeServer::start(|_req| async {
        json_response(
            StatusCode::OK,
            r#"{"title":"Ship v2","description":"Done","state":"closed"}"#,
        )
    })
    .await?;

    let tracker = GitLabTracker::with_base_url(format!("{}/", server.base_url()), "glpat-subgroup")
        .map_err(TestError::Config)?;
    let reference = issue("https://gitlab.com/acme/tools/widgets/-/issues/7")?;

    let actual = tracker.read(&reference).await.map_err(TestError::Tracker)?;
    assert_eq!(
        actual,
        TrackedIssue {
            title: "Ship v2".into(),
            body: "Done".into(),
            state: "closed".into(),
        }
    );

    let recorded = server.recorded();
    let Some(first) = recorded.first() else {
        return Err(TestError::Tracker(TrackerError::Unavailable));
    };
    assert_eq!(
        first.path,
        "/api/v4/projects/acme%2Ftools%2Fwidgets/issues/7"
    );
    Ok(())
}

#[tokio::test]
async fn treats_null_and_missing_description_as_empty_body() -> Result<(), TestError> {
    let server = FakeServer::start(|req| async move {
        if req.uri().path().ends_with("/1") {
            json_response(
                StatusCode::OK,
                r#"{"title":"Null body","description":null,"state":"opened"}"#,
            )
        } else {
            json_response(
                StatusCode::OK,
                r#"{"title":"Omitted body","state":"closed"}"#,
            )
        }
    })
    .await?;

    let tracker = GitLabTracker::with_base_url(server.base_url(), "glpat-token")
        .map_err(TestError::Config)?;

    let first = tracker
        .read(&issue("https://gitlab.com/acme/widgets/-/issues/1")?)
        .await
        .map_err(TestError::Tracker)?;
    assert_eq!(
        first,
        TrackedIssue {
            title: "Null body".into(),
            body: String::new(),
            state: "opened".into(),
        }
    );

    let second = tracker
        .read(&issue("https://gitlab.com/acme/widgets/-/issues/2")?)
        .await
        .map_err(TestError::Tracker)?;
    assert_eq!(
        second,
        TrackedIssue {
            title: "Omitted body".into(),
            body: String::new(),
            state: "closed".into(),
        }
    );
    Ok(())
}

#[tokio::test]
async fn maps_unauthorized_and_forbidden_to_no_access() -> Result<(), TestError> {
    let server = FakeServer::start(|req| async move {
        if header_str(&req, "private-token").as_deref() != Some("glpat-valid") {
            return json_response(
                StatusCode::UNAUTHORIZED,
                r#"{"message":"401 Unauthorized"}"#,
            );
        }
        if req.uri().path().ends_with("/2") {
            return json_response(StatusCode::FORBIDDEN, r#"{"message":"403 Forbidden"}"#);
        }
        json_response(
            StatusCode::OK,
            r#"{"title":"Allowed","description":"ok","state":"opened"}"#,
        )
    })
    .await?;

    let bad_token = GitLabTracker::with_base_url(server.base_url(), "glpat-wrong")
        .map_err(TestError::Config)?;
    assert!(matches!(
        bad_token
            .read(&issue("https://gitlab.com/acme/widgets/-/issues/1")?)
            .await,
        Err(TrackerError::NoAccess)
    ));

    let forbidden = GitLabTracker::with_base_url(server.base_url(), "glpat-valid")
        .map_err(TestError::Config)?;
    assert!(matches!(
        forbidden
            .read(&issue("https://gitlab.com/acme/widgets/-/issues/2")?)
            .await,
        Err(TrackerError::NoAccess)
    ));
    Ok(())
}

#[tokio::test]
async fn maps_not_found_and_gone_to_not_found() -> Result<(), TestError> {
    let server = FakeServer::start(|req| async move {
        if req.uri().path().ends_with("/404") {
            json_response(
                StatusCode::NOT_FOUND,
                r#"{"message":"404 Issue Not Found"}"#,
            )
        } else {
            json_response(StatusCode::GONE, r#"{"message":"410 Gone"}"#)
        }
    })
    .await?;

    let tracker = GitLabTracker::with_base_url(server.base_url(), "glpat-token")
        .map_err(TestError::Config)?;
    assert!(matches!(
        tracker
            .read(&issue("https://gitlab.com/acme/widgets/-/issues/404")?)
            .await,
        Err(TrackerError::NotFound)
    ));
    assert!(matches!(
        tracker
            .read(&issue("https://gitlab.com/acme/widgets/-/issues/410")?)
            .await,
        Err(TrackerError::NotFound)
    ));
    Ok(())
}

#[tokio::test]
async fn maps_rate_limit_server_errors_and_redirects_to_unavailable() -> Result<(), TestError> {
    let server = FakeServer::start(|req| async move {
        match req.uri().path() {
            path if path.ends_with("/429") => {
                json_response(StatusCode::TOO_MANY_REQUESTS, r#"{"message":"rate limit"}"#)
            }
            path if path.ends_with("/500") => json_response(
                StatusCode::INTERNAL_SERVER_ERROR,
                r#"{"message":"internal error"}"#,
            ),
            path if path.ends_with("/503") => {
                json_response(StatusCode::SERVICE_UNAVAILABLE, r#"{"message":"down"}"#)
            }
            _ => Response::builder()
                .status(StatusCode::FOUND)
                .header("location", "https://other.example/steal-token")
                .body(Full::new(Bytes::new()))
                .unwrap_or_else(|_error| Response::new(Full::new(Bytes::new()))),
        }
    })
    .await?;

    let tracker = GitLabTracker::with_base_url(server.base_url(), "glpat-token")
        .map_err(TestError::Config)?;
    for number in [429, 500, 503, 302] {
        let reference = issue(&format!(
            "https://gitlab.com/acme/widgets/-/issues/{number}"
        ))?;
        assert!(matches!(
            tracker.read(&reference).await,
            Err(TrackerError::Unavailable)
        ));
    }
    assert_eq!(server.recorded().len(), 4);
    Ok(())
}

#[tokio::test]
async fn maps_malformed_and_incomplete_json_to_unavailable() -> Result<(), TestError> {
    let server = FakeServer::start(|req| async move {
        if req.uri().path().ends_with("/1") {
            json_response(StatusCode::OK, "not json at all")
        } else if req.uri().path().ends_with("/2") {
            json_response(StatusCode::OK, r#"{"title":"Missing state"}"#)
        } else {
            json_response(StatusCode::OK, r#"{"state":"opened"}"#)
        }
    })
    .await?;

    let tracker = GitLabTracker::with_base_url(server.base_url(), "glpat-token")
        .map_err(TestError::Config)?;
    for number in [1, 2, 3] {
        let reference = issue(&format!(
            "https://gitlab.com/acme/widgets/-/issues/{number}"
        ))?;
        assert!(matches!(
            tracker.read(&reference).await,
            Err(TrackerError::Unavailable)
        ));
    }
    Ok(())
}

#[tokio::test]
async fn maps_abrupt_disconnect_to_unavailable() -> Result<(), TestError> {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .map_err(TestError::Io)?;
    let addr = listener.local_addr().map_err(TestError::Io)?;
    let task = tokio::spawn(async move {
        if let Ok((stream, _peer)) = listener.accept().await {
            drop(stream);
        }
    });

    let tracker = GitLabTracker::with_base_url(format!("http://{addr}"), "glpat-token")
        .map_err(TestError::Config)?;
    let result = tracker
        .read(&issue("https://gitlab.com/acme/widgets/-/issues/1")?)
        .await;
    task.abort();
    assert!(matches!(result, Err(TrackerError::Unavailable)));
    Ok(())
}

#[tokio::test]
async fn maps_connection_refused_to_unavailable() -> Result<(), TestError> {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .map_err(TestError::Io)?;
    let addr = listener.local_addr().map_err(TestError::Io)?;
    drop(listener);

    let tracker = GitLabTracker::with_base_url(format!("http://{addr}"), "glpat-token")
        .map_err(TestError::Config)?;
    assert!(matches!(
        tracker
            .read(&issue("https://gitlab.com/acme/widgets/-/issues/1")?)
            .await,
        Err(TrackerError::Unavailable)
    ));
    Ok(())
}

#[tokio::test]
async fn maps_timeout_to_unavailable() -> Result<(), TestError> {
    let server = FakeServer::start(|_req| async {
        tokio::time::sleep(Duration::from_millis(250)).await;
        json_response(
            StatusCode::OK,
            r#"{"title":"Too slow","description":"","state":"opened"}"#,
        )
    })
    .await?;

    let tracker = GitLabTracker::with_base_url(server.base_url(), "glpat-token")
        .map_err(TestError::Config)?
        .with_timeout(Duration::from_millis(40));
    assert!(matches!(
        tracker
            .read(&issue("https://gitlab.com/acme/widgets/-/issues/1")?)
            .await,
        Err(TrackerError::Unavailable)
    ));
    Ok(())
}

#[tokio::test]
async fn maps_oversized_response_body_to_unavailable() -> Result<(), TestError> {
    let server = FakeServer::start(|_req| async {
        let oversized = vec![b'a'; 5 * 1024 * 1024];
        Response::builder()
            .status(StatusCode::OK)
            .header("content-type", "application/json")
            .body(Full::new(Bytes::from(oversized)))
            .unwrap_or_else(|_error| Response::new(Full::new(Bytes::new())))
    })
    .await?;

    let tracker = GitLabTracker::with_base_url(server.base_url(), "glpat-token")
        .map_err(TestError::Config)?;
    assert!(matches!(
        tracker
            .read(&issue("https://gitlab.com/acme/widgets/-/issues/1")?)
            .await,
        Err(TrackerError::Unavailable)
    ));
    Ok(())
}

#[tokio::test]
async fn maps_non_gitlab_issue_refs_to_unavailable_without_http_call() -> Result<(), TestError> {
    let server = FakeServer::start(|_req| async {
        json_response(
            StatusCode::OK,
            r#"{"title":"Unexpected","description":"","state":"opened"}"#,
        )
    })
    .await?;

    let tracker = GitLabTracker::with_base_url(server.base_url(), "glpat-token")
        .map_err(TestError::Config)?;
    for raw in [
        "https://github.com/acme/widgets/issues/1",
        "https://linear.app/acme/issue/ENG-1",
    ] {
        assert!(matches!(
            tracker.read(&issue(raw)?).await,
            Err(TrackerError::Unavailable)
        ));
    }
    assert!(server.recorded().is_empty());
    Ok(())
}

#[test]
fn rejects_invalid_config_and_redacts_token_in_debug() -> Result<(), TestError> {
    assert!(matches!(
        GitLabTracker::new(""),
        Err(ConfigError::EmptyToken)
    ));
    assert!(matches!(
        GitLabTracker::new("   "),
        Err(ConfigError::EmptyToken)
    ));
    assert!(matches!(
        GitLabTracker::new("bad\ntoken"),
        Err(ConfigError::InvalidToken(_))
    ));
    for bad_url in [
        "",
        "not-a-url",
        "ftp://gitlab.com",
        "https://gitlab.com?q=1",
    ] {
        assert!(matches!(
            GitLabTracker::with_base_url(bad_url, "glpat-token"),
            Err(ConfigError::InvalidBaseUrl { .. })
        ));
    }

    let tracker = GitLabTracker::new("glpat-super-secret").map_err(TestError::Config)?;
    let debug = format!("{tracker:?}");
    assert!(!debug.contains("glpat-super-secret"));
    assert!(debug.contains("<redacted>"));
    Ok(())
}
