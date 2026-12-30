#[cfg(test)]
mod ideas {
    use std::sync::{Arc, Mutex};

    use plumage_backend_app::{SeenIdeas, Tracker, TrackerError};
    use plumage_backend_github::GitHubTracker;
    use plumage_kernel::{IdeaSource, TrackerName, UnixMillis};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    struct Route {
        needle: &'static str,
        status: &'static str,
        headers: &'static str,
        body: String,
    }

    fn route(
        needle: &'static str,
        status: &'static str,
        headers: &'static str,
        body: &str,
    ) -> Route {
        Route {
            needle,
            status,
            headers,
            body: body.to_owned(),
        }
    }

    struct Fake {
        url: String,
        seen: Arc<Mutex<Vec<String>>>,
    }

    impl Fake {
        fn requests(&self) -> Vec<String> {
            self.seen.lock().map_or_else(|_| Vec::new(), |s| s.clone())
        }
    }

    async fn fake(routes: Vec<Route>) -> Fake {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let seen = Arc::new(Mutex::new(Vec::new()));
        let log = Arc::clone(&seen);
        tokio::spawn(async move {
            while let Ok((mut socket, _)) = listener.accept().await {
                let mut buffer = vec![0u8; 65_536];
                let mut filled = 0;
                loop {
                    let read = socket.read(&mut buffer[filled..]).await.unwrap_or(0);
                    filled += read;
                    let text = String::from_utf8_lossy(&buffer[..filled]).into_owned();
                    let complete = text.split_once("\r\n\r\n").is_some_and(|(head, body)| {
                        let wanted = head
                            .lines()
                            .find_map(|line| {
                                line.to_lowercase()
                                    .strip_prefix("content-length: ")
                                    .and_then(|n| n.trim().parse::<usize>().ok())
                            })
                            .unwrap_or(0);
                        body.len() >= wanted
                    });
                    if read == 0 || complete {
                        break;
                    }
                }
                let request = String::from_utf8_lossy(&buffer[..filled]).into_owned();
                if let Ok(mut log) = log.lock() {
                    log.push(request.clone());
                }
                let chosen = routes
                    .iter()
                    .find(|route| request.contains(route.needle))
                    .unwrap_or(&routes[0]);
                let reply = format!(
                    "HTTP/1.1 {}\r\nContent-Length: {}\r\nContent-Type: application/json\r\nConnection: close\r\n{}\r\n{}",
                    chosen.status,
                    chosen.body.len(),
                    chosen.headers,
                    chosen.body
                );
                drop(socket.write_all(reply.as_bytes()).await);
            }
        });
        Fake { url, seen }
    }

    fn name(raw: &str) -> TrackerName {
        raw.parse().unwrap()
    }

    fn source() -> IdeaSource {
        IdeaSource {
            project: "shop".parse().unwrap(),
            tracker: plumage_kernel::IdeaTracker::GitHub,
            owner: name("Moon"),
            repo: name("shop"),
            people: vec![name("ada")],
            connected_at: UnixMillis::new(0),
        }
    }

    fn tracker(fake: &Fake) -> GitHubTracker {
        GitHubTracker::new(fake.url.clone(), Some("secret".into()), "gh")
    }

    const LIST: &str = "/repos/moon/shop/issues?state=open";

    fn page(nodes: &str, next: Option<&str>) -> String {
        let (has, cursor) = next.map_or(("false", "null".to_owned()), |c| {
            ("true", format!("\"{c}\""))
        });
        format!(
            r#"{{"data":{{"repository":{{"issues":{{"pageInfo":{{"hasNextPage":{has},"endCursor":{cursor}}},"nodes":[{nodes}]}}}}}}}}"#
        )
    }

    const ISSUE: &str = r#"{
        "number": 7, "title": "Dark mode", "body": "Add one.",
        "createdAt": "2026-12-29T20:45:23Z",
        "author": {"login": "Ada"},
        "labels": {"nodes": [{"name": "plumage:build-it"}, {"name": "bug"}]},
        "userContentEdits": {"nodes": [{"createdAt": "2026-12-30T00:00:00Z", "editor": {"login": "mallory"}}]},
        "timelineItems": {"nodes": [
            {"__typename": "LabeledEvent", "createdAt": "2026-12-29T21:00:00Z", "actor": {"login": "ada"}, "label": {"name": "plumage:keep"}},
            {"__typename": "UnlabeledEvent", "createdAt": "2026-12-29T21:30:00Z", "actor": {"login": "ada"}, "label": {"name": "plumage:keep"}},
            {"__typename": "LabeledEvent", "createdAt": "2026-12-29T22:00:00Z", "actor": {"login": "ada"}, "label": {"name": "plumage:build-it"}},
            {"__typename": "LabeledEvent", "createdAt": "2026-12-29T22:30:00Z", "actor": null, "label": {"name": "bug"}},
            {"__typename": "RenamedTitleEvent", "createdAt": "2026-12-31T00:00:00Z", "actor": {"login": "eve"}}
        ]},
        "blockedBy": {"nodes": [
            {"number": 3, "repository": {"nameWithOwner": "Moon/Shop"}},
            {"number": 9, "repository": {"nameWithOwner": "other/repo"}}
        ]}
    }"#;

    #[tokio::test]
    async fn asks_with_the_tag_and_an_unchanged_answer_is_one_free_request() {
        let server = fake(vec![route(LIST, "304 Not Modified", "", "")]).await;

        let seen = tracker(&server)
            .ideas(&source(), Some("\"abc\""))
            .await
            .unwrap();

        assert_eq!(seen, SeenIdeas::Unchanged);
        let requests = server.requests();
        assert_eq!(requests.len(), 1);
        let request = requests[0].to_lowercase();
        assert!(request.starts_with("get /repos/moon/shop/issues?state=open"));
        assert!(request.contains("if-none-match: \"abc\""));
        assert!(request.contains("authorization: bearer secret"));
    }

    #[tokio::test]
    async fn reads_who_wrote_edited_and_labelled_each_issue() {
        let server = fake(vec![
            route(LIST, "200 OK", "ETag: \"fresh\"\r\n", "[]"),
            route("/graphql", "200 OK", "", &page(ISSUE, None)),
        ])
        .await;

        let SeenIdeas::Fresh { tag, ideas } = tracker(&server)
            .ideas(&source(), Some("\"old\""))
            .await
            .unwrap()
        else {
            panic!("the repo changed");
        };

        assert_eq!(tag.as_deref(), Some("\"fresh\""));
        let idea = &ideas[0];
        assert_eq!(idea.number, 7);
        assert_eq!(idea.body, "Add one.");
        assert_eq!(idea.author, Some(name("ada")));
        let labels: Vec<_> = idea
            .labels
            .iter()
            .map(|label| (label.name.as_str(), label.by.clone()))
            .collect();
        assert_eq!(
            labels,
            vec![("plumage:build-it", Some(name("ada"))), ("bug", None)]
        );
        assert_eq!(idea.labels[0].at, UnixMillis::new(1_798_581_600_000));
        let editors: Vec<_> = idea.edits.iter().map(|edit| edit.by.clone()).collect();
        assert_eq!(editors, vec![Some(name("mallory")), Some(name("eve"))]);
        assert_eq!(idea.blocked_by, vec![3]);
        assert!(server.requests()[1].starts_with("POST /graphql"));
    }

    #[tokio::test]
    async fn history_cut_short_is_an_edit_nobody_can_approve_past() {
        let cut = ISSUE
            .replace(
                r#""userContentEdits": {"nodes""#,
                r#""userContentEdits": {"pageInfo": {"hasNextPage": true}, "nodes""#,
            )
            .replace(
                r#""timelineItems": {"nodes""#,
                r#""timelineItems": {"pageInfo": {"hasNextPage": true}, "nodes""#,
            );
        let server = fake(vec![
            route(LIST, "200 OK", "", "[]"),
            route("/graphql", "200 OK", "", &page(&cut, None)),
        ])
        .await;

        let SeenIdeas::Fresh { ideas, .. } = tracker(&server).ideas(&source(), None).await.unwrap()
        else {
            panic!("the repo changed");
        };

        let latest = ideas[0].edits.iter().max_by_key(|edit| edit.at).unwrap();
        assert_eq!(latest.by, None);
        assert_eq!(latest.at, UnixMillis::new(i64::MAX));
        assert!(server.requests()[1].contains("hasNextPage"));
    }

    #[tokio::test]
    async fn a_label_put_back_by_somebody_else_is_theirs() {
        let issue = r#"{
            "number": 8, "title": "T", "body": null, "createdAt": "2026-12-29T20:00:00Z",
            "author": null,
            "labels": {"nodes": [{"name": "plumage:build-it"}]},
            "userContentEdits": {"nodes": []},
            "timelineItems": {"nodes": [
                {"__typename": "LabeledEvent", "createdAt": "2026-12-29T21:00:00Z", "actor": {"login": "ada"}, "label": {"name": "plumage:build-it"}},
                {"__typename": "UnlabeledEvent", "createdAt": "2026-12-29T22:00:00Z", "actor": {"login": "ada"}, "label": {"name": "plumage:build-it"}},
                {"__typename": "LabeledEvent", "createdAt": "2026-12-29T23:00:00Z", "actor": {"login": "mallory"}, "label": {"name": "plumage:build-it"}}
            ]},
            "blockedBy": {"nodes": []}
        }"#;
        let server = fake(vec![
            route(LIST, "200 OK", "", "[]"),
            route("/graphql", "200 OK", "", &page(issue, None)),
        ])
        .await;

        let SeenIdeas::Fresh { ideas, .. } = tracker(&server).ideas(&source(), None).await.unwrap()
        else {
            panic!("the repo changed");
        };

        assert_eq!(ideas[0].author, None);
        assert_eq!(ideas[0].body, "");
        assert_eq!(ideas[0].labels[0].by, Some(name("mallory")));
    }

    #[tokio::test]
    async fn follows_the_pages_of_issues() {
        let second = ISSUE.replace("\"number\": 7", "\"number\": 8");
        let server = fake(vec![
            route(LIST, "200 OK", "", "[]"),
            route("\"after\":\"c1\"", "200 OK", "", &page(&second, None)),
            route("/graphql", "200 OK", "", &page(ISSUE, Some("c1"))),
        ])
        .await;

        let SeenIdeas::Fresh { ideas, .. } = tracker(&server).ideas(&source(), None).await.unwrap()
        else {
            panic!("the repo changed");
        };

        let numbers: Vec<_> = ideas.iter().map(|idea| idea.number).collect();
        assert_eq!(numbers, vec![7, 8]);
    }

    #[tokio::test]
    async fn says_why_the_issues_could_not_be_read() {
        let missing = fake(vec![route(LIST, "404 Not Found", "", "{}")]).await;
        let refused = fake(vec![route(LIST, "401 Unauthorized", "", "{}")]).await;
        let down = fake(vec![route(LIST, "502 Bad Gateway", "", "{}")]).await;
        let broken = fake(vec![
            route(LIST, "200 OK", "", "[]"),
            route(
                "/graphql",
                "200 OK",
                "",
                r#"{"data":null,"errors":[{"type":"NOT_FOUND"}]}"#,
            ),
        ])
        .await;
        let gone = fake(vec![
            route(LIST, "200 OK", "", "[]"),
            route(
                "/graphql",
                "200 OK",
                "",
                r#"{"data":null,"errors":[{"type":"X"}]}"#,
            ),
        ])
        .await;
        let unsigned = GitHubTracker::new(missing.url.clone(), None, "/no/such/gh");

        assert!(matches!(
            tracker(&missing).ideas(&source(), None).await,
            Err(TrackerError::NotFound)
        ));
        assert!(matches!(
            tracker(&refused).ideas(&source(), None).await,
            Err(TrackerError::NoAccess)
        ));
        assert!(matches!(
            tracker(&down).ideas(&source(), None).await,
            Err(TrackerError::Unavailable)
        ));
        assert!(matches!(
            tracker(&broken).ideas(&source(), None).await,
            Err(TrackerError::NotFound)
        ));
        assert!(matches!(
            tracker(&gone).ideas(&source(), None).await,
            Err(TrackerError::Unavailable)
        ));
        assert!(matches!(
            unsigned.ideas(&source(), None).await,
            Err(TrackerError::NoAccess)
        ));
    }

    #[tokio::test]
    async fn writes_a_short_comment_and_closes_the_issue() {
        let server = fake(vec![route("/repos/moon/shop/issues/7", "200 OK", "", "{}")]).await;
        let github = tracker(&server);

        github
            .comment(&source(), 7, "Plumage has started on this.")
            .await
            .unwrap();
        github.close(&source(), 7).await.unwrap();

        let requests = server.requests();
        assert!(requests[0].starts_with("POST /repos/moon/shop/issues/7/comments"));
        assert!(requests[0].contains(r#"{"body":"Plumage has started on this."}"#));
        assert!(requests[1].starts_with("PATCH /repos/moon/shop/issues/7 "));
        assert!(requests[1].contains(r#""state":"closed""#));
    }

    #[tokio::test]
    async fn a_refused_write_is_no_access() {
        let server = fake(vec![route("/repos", "403 Forbidden", "", "{}")]).await;

        assert!(matches!(
            tracker(&server).comment(&source(), 7, "Hi").await,
            Err(TrackerError::NoAccess)
        ));
        assert!(matches!(
            tracker(&server).close(&source(), 7).await,
            Err(TrackerError::NoAccess)
        ));
    }
}
