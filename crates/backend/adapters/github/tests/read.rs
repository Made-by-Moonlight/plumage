#[cfg(test)]
mod github {
    use std::sync::{Arc, Mutex};

    use plumage_backend_app::{TrackedIssue, Tracker, TrackerError};
    use plumage_backend_github::GitHubTracker;
    use plumage_kernel::IssueRef;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    struct Fake {
        url: String,
        seen: Arc<Mutex<Vec<String>>>,
    }

    async fn fake(status: &'static str, headers: &'static str, body: &'static str) -> Fake {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let seen = Arc::new(Mutex::new(Vec::new()));
        let log = Arc::clone(&seen);
        tokio::spawn(async move {
            while let Ok((mut socket, _)) = listener.accept().await {
                let mut buffer = vec![0u8; 8192];
                let read = socket.read(&mut buffer).await.unwrap_or(0);
                let request = String::from_utf8_lossy(buffer.get(..read).unwrap_or_default());
                if let Ok(mut log) = log.lock() {
                    log.push(request.into_owned());
                }
                let reply = format!(
                    "HTTP/1.1 {status}\r\nContent-Length: {}\r\nContent-Type: application/json\r\nConnection: close\r\n{headers}\r\n{body}",
                    body.len()
                );
                let sent = socket.write_all(reply.as_bytes()).await;
                drop(sent);
            }
        });
        Fake { url, seen }
    }

    fn issue() -> IssueRef {
        IssueRef::parse("https://github.com/acme/widgets/issues/7").unwrap()
    }

    async fn read_with(
        status: &'static str,
        headers: &'static str,
        body: &'static str,
    ) -> Result<TrackedIssue, TrackerError> {
        let server = fake(status, headers, body).await;
        GitHubTracker::new(server.url, Some("secret".into()), "gh")
            .read(&issue())
            .await
    }

    #[tokio::test]
    async fn reads_title_body_and_state_with_the_token() {
        let server = fake(
            "200 OK",
            "",
            r#"{"title":"Crash","body":"It fell over","state":"open"}"#,
        )
        .await;
        let read = GitHubTracker::new(server.url.clone(), Some("secret".into()), "gh")
            .read(&issue())
            .await;
        assert_eq!(
            read.map_err(|e| e.to_string()),
            Ok(TrackedIssue {
                title: "Crash".into(),
                body: "It fell over".into(),
                state: "open".into()
            })
        );
        let seen = server
            .seen
            .lock()
            .map_or_else(|_| Vec::new(), |s| s.clone());
        let request = seen.join("").to_lowercase();
        assert!(request.starts_with("get /repos/acme/widgets/issues/7 "));
        assert!(request.contains("authorization: bearer secret"));
    }

    #[tokio::test]
    async fn an_issue_without_a_body_reads_as_empty() {
        let read = read_with(
            "200 OK",
            "",
            r#"{"title":"T","body":null,"state":"closed"}"#,
        )
        .await;
        assert_eq!(
            read.map(|r| (r.body, r.state)).map_err(|e| e.to_string()),
            Ok((String::new(), "closed".into()))
        );
    }

    #[tokio::test]
    async fn a_missing_issue_is_not_found() {
        assert!(matches!(
            read_with("404 Not Found", "", "{}").await,
            Err(TrackerError::NotFound)
        ));
        assert!(matches!(
            read_with("410 Gone", "", "{}").await,
            Err(TrackerError::NotFound)
        ));
    }

    #[tokio::test]
    async fn a_refused_token_is_no_access() {
        assert!(matches!(
            read_with("401 Unauthorized", "", "{}").await,
            Err(TrackerError::NoAccess)
        ));
        assert!(matches!(
            read_with("403 Forbidden", "", "{}").await,
            Err(TrackerError::NoAccess)
        ));
    }

    #[tokio::test]
    async fn a_spent_rate_limit_is_unavailable() {
        assert!(matches!(
            read_with("403 Forbidden", "X-RateLimit-Remaining: 0\r\n", "{}").await,
            Err(TrackerError::Unavailable)
        ));
        assert!(matches!(
            read_with("429 Too Many Requests", "", "{}").await,
            Err(TrackerError::Unavailable)
        ));
    }

    #[tokio::test]
    async fn a_failing_server_or_odd_reply_is_unavailable() {
        assert!(matches!(
            read_with("502 Bad Gateway", "", "{}").await,
            Err(TrackerError::Unavailable)
        ));
        assert!(matches!(
            read_with("200 OK", "", "not json").await,
            Err(TrackerError::Unavailable)
        ));
    }

    #[tokio::test]
    async fn a_server_that_is_not_listening_is_unavailable() {
        let gone = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", gone.local_addr().unwrap());
        drop(gone);
        assert!(matches!(
            GitHubTracker::new(url, Some("secret".into()), "gh")
                .read(&issue())
                .await,
            Err(TrackerError::Unavailable)
        ));
    }

    #[tokio::test]
    async fn an_issue_of_another_tracker_is_no_access() {
        let other = IssueRef::parse("https://gitlab.com/acme/widgets/-/issues/3").unwrap();
        assert!(matches!(
            GitHubTracker::new("http://127.0.0.1:1", Some("secret".into()), "gh")
                .read(&other)
                .await,
            Err(TrackerError::NoAccess)
        ));
    }

    fn fake_gh(name: &str, script: &str) -> std::path::PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("plumage-gh-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("gh");
        std::fs::write(&path, format!("#!/bin/sh\n{script}\n")).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        path
    }

    const OPEN: &str = r#"{"title":"T","body":"b","state":"open"}"#;

    async fn request_seen(tracker: GitHubTracker, server: &Fake) -> (bool, String) {
        let read = tracker.read(&issue()).await;
        let seen = server
            .seen
            .lock()
            .map_or_else(|_| Vec::new(), |s| s.clone());
        (read.is_ok(), seen.join("").to_lowercase())
    }

    #[tokio::test]
    async fn the_token_wins_over_the_gh_login() {
        let server = fake("200 OK", "", OPEN).await;
        let gh = fake_gh("wins", "echo from-gh");
        let tracker = GitHubTracker::new(server.url.clone(), Some("env-token".into()), gh);
        let (ok, request) = request_seen(tracker, &server).await;
        assert!(ok);
        assert!(request.contains("authorization: bearer env-token"));
        assert!(!request.contains("from-gh"));
    }

    #[tokio::test]
    async fn the_gh_login_is_used_when_there_is_no_token() {
        let server = fake("200 OK", "", OPEN).await;
        let gh = fake_gh("login", "echo from-gh");
        let tracker = GitHubTracker::new(server.url.clone(), None, gh);
        let (ok, request) = request_seen(tracker, &server).await;
        assert!(ok);
        assert!(request.contains("authorization: bearer from-gh"));
    }

    #[tokio::test]
    async fn a_public_issue_is_read_without_a_login() {
        let server = fake("200 OK", "", OPEN).await;
        let gh = fake_gh("none", "exit 1");
        let tracker = GitHubTracker::new(server.url.clone(), None, gh);
        let (ok, request) = request_seen(tracker, &server).await;
        assert!(ok);
        assert!(!request.contains("authorization"));
    }

    #[tokio::test]
    async fn no_gh_program_reads_without_a_login() {
        let server = fake("200 OK", "", OPEN).await;
        let tracker = GitHubTracker::new(server.url.clone(), None, "/nonexistent/gh");
        let (ok, request) = request_seen(tracker, &server).await;
        assert!(ok);
        assert!(!request.contains("authorization"));
    }

    #[tokio::test]
    async fn no_way_in_is_no_access_not_missing() {
        let gh = fake_gh("noway", "exit 1");
        for status in ["404 Not Found", "401 Unauthorized", "403 Forbidden"] {
            let server = fake(status, "", "{}").await;
            let tracker = GitHubTracker::new(server.url.clone(), None, gh.clone());
            assert!(matches!(
                tracker.read(&issue()).await,
                Err(TrackerError::NoAccess)
            ));
        }
    }

    #[test]
    fn the_token_is_not_in_debug_output() {
        let tracker = GitHubTracker::new("http://x", Some("hush-hush".into()), "gh");
        assert!(!format!("{tracker:?}").contains("hush-hush"));
    }
}
