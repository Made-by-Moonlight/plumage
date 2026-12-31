#[cfg(test)]
mod ideas {
    use std::sync::{Arc, Mutex};

    use plumage_backend_app::{SeenIdeas, Tracker, TrackerError};
    use plumage_backend_gitlab::GitLabTracker;
    use plumage_kernel::{IdeaHost, IdeaSource, TrackerName, UnixMillis};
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
                let first = request.lines().next().unwrap_or_default().to_owned();
                let chosen = routes
                    .iter()
                    .find(|route| first.contains(route.needle))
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
            host: IdeaHost::GitLab,
            owner: TrackerName::parse_namespace("Moon/Tools").unwrap(),
            repo: name("shop"),
            people: vec![name("ada")],
            connected_at: UnixMillis::new(0),
        }
    }

    fn tracker(fake: &Fake) -> GitLabTracker {
        GitLabTracker::with_base_url(&fake.url, "secret").unwrap()
    }

    const PROJECT: &str = "/api/v4/projects/moon%2Ftools%2Fshop";
    const PROBE: &str = "sort=desc&per_page=1 ";
    const LIST: &str = "order_by=created_at";
    const EVENTS: &str = "/issues/7/resource_label_events";
    const NOTES: &str = "/issues/7/notes?";
    const LINKS: &str = "/issues/7/links";
    const NEWEST: &str = r#"[{"iid":7,"title":"x","created_at":"2026-12-29T20:45:23.000Z","updated_at":"2026-12-30T00:00:00.000Z"}]"#;
    const TAG: &str = "7|2026-12-30T00:00:00.000Z|1";

    const ISSUE: &str = r#"{
        "iid": 7, "title": "Dark mode", "description": "Add one.",
        "created_at": "2026-12-29T20:45:23.000Z", "updated_at": "2026-12-30T00:00:00.000Z",
        "author": {"username": "Ada"},
        "labels": ["plumage:build-it", "bug"]
    }"#;

    const LABEL_EVENTS: &str = r#"[
        {"created_at": "2026-12-29T21:00:00.000Z", "user": {"username": "ada"}, "label": {"name": "plumage:keep"}, "action": "add"},
        {"created_at": "2026-12-29T21:30:00.000Z", "user": {"username": "ada"}, "label": {"name": "plumage:keep"}, "action": "remove"},
        {"created_at": "2026-12-29T22:00:00.000Z", "user": {"username": "ada"}, "label": {"name": "plumage:build-it"}, "action": "add"},
        {"created_at": "2026-12-29T22:30:00.000Z", "user": null, "label": {"name": "bug"}, "action": "add"}
    ]"#;

    const NOTES_BODY: &str = r#"[
        {"created_at": "2026-12-30T00:00:00.000Z", "author": {"username": "mallory"}, "system": true, "body": "changed the description"},
        {"created_at": "2026-12-30T12:00:00.000Z", "author": {"username": "eve"}, "system": false, "body": "changed the description"},
        {"created_at": "2026-12-30T13:00:00.000Z", "author": {"username": "ada"}, "system": true, "body": "added ~bug label"},
        {"created_at": "2026-12-31T00:00:00.000Z", "author": {"username": "eve"}, "system": true, "body": "changed title from **a** to **b**"}
    ]"#;

    const LINKS_BODY: &str = r#"[
        {"iid": 3, "link_type": "is_blocked_by", "references": {"full": "Moon/Tools/shop#3"}},
        {"iid": 4, "link_type": "blocks", "references": {"full": "moon/tools/shop#4"}},
        {"iid": 5, "link_type": "relates_to", "references": {"full": "moon/tools/shop#5"}},
        {"iid": 9, "link_type": "is_blocked_by", "references": {"full": "other/repo#9"}},
        {"iid": 6, "references": {"full": "moon/tools/shop#6"}}
    ]"#;

    fn one_issue(list: &str, events: &str, notes: &str, links: Route) -> Vec<Route> {
        vec![
            route(PROBE, "200 OK", "X-Total: 1\r\n", NEWEST),
            route(EVENTS, "200 OK", "", events),
            route(NOTES, "200 OK", "", notes),
            links,
            route(LIST, "200 OK", "X-Total: 1\r\n", list),
        ]
    }

    async fn read(fake: &Fake) -> Vec<plumage_backend_domain::SeenIdea> {
        let SeenIdeas::Fresh { ideas, .. } = tracker(fake).ideas(&source(), None).await.unwrap()
        else {
            panic!("the project changed");
        };
        ideas
    }

    fn list(issues: &[&str]) -> String {
        format!("[{}]", issues.join(","))
    }

    #[tokio::test]
    async fn an_unchanged_project_costs_the_one_small_question() {
        let server = fake(vec![route(PROBE, "200 OK", "X-Total: 1\r\n", NEWEST)]).await;

        let seen = tracker(&server).ideas(&source(), Some(TAG)).await.unwrap();

        assert_eq!(seen, SeenIdeas::Unchanged);
        let requests = server.requests();
        assert_eq!(requests.len(), 1);
        assert!(requests[0].starts_with(&format!("GET {PROJECT}/issues?state=opened")));
        assert!(requests[0].to_lowercase().contains("private-token: secret"));
    }

    #[tokio::test]
    async fn an_issue_closed_or_added_changes_the_tag_even_when_the_newest_does_not() {
        let server = fake(vec![route(PROBE, "200 OK", "X-Total: 2\r\n", NEWEST)]).await;

        drop(tracker(&server).ideas(&source(), Some(TAG)).await);

        assert!(server.requests().len() > 1);
    }

    #[tokio::test]
    async fn reads_who_wrote_edited_and_labelled_each_issue() {
        let server = fake(one_issue(
            &list(&[ISSUE]),
            LABEL_EVENTS,
            NOTES_BODY,
            route(LINKS, "200 OK", "", LINKS_BODY),
        ))
        .await;

        let SeenIdeas::Fresh { tag, ideas } = tracker(&server)
            .ideas(&source(), Some("old"))
            .await
            .unwrap()
        else {
            panic!("the project changed");
        };

        assert_eq!(tag.as_deref(), Some(TAG));
        let idea = &ideas[0];
        assert_eq!((idea.number, idea.body.as_str()), (7, "Add one."));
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
    }

    #[tokio::test]
    async fn a_free_plan_with_no_blocking_links_still_brings_the_issue_in() {
        let refused = fake(one_issue(
            &list(&[ISSUE]),
            LABEL_EVENTS,
            NOTES_BODY,
            route(LINKS, "403 Forbidden", "", "{}"),
        ))
        .await;
        let missing = fake(one_issue(
            &list(&[ISSUE]),
            LABEL_EVENTS,
            NOTES_BODY,
            route(LINKS, "404 Not Found", "", "{}"),
        ))
        .await;
        let plain = fake(one_issue(
            &list(&[ISSUE]),
            LABEL_EVENTS,
            NOTES_BODY,
            route(
                LINKS,
                "200 OK",
                "",
                r#"[{"iid": 3, "link_type": "relates_to", "references": {"full": "moon/tools/shop#3"}}, {"iid": 4}]"#,
            ),
        ))
        .await;

        for server in [&refused, &missing, &plain] {
            let ideas = read(server).await;
            assert_eq!(ideas.len(), 1);
            assert_eq!(ideas[0].number, 7);
            assert_eq!(ideas[0].blocked_by, Vec::<u64>::new());
            assert_eq!(ideas[0].labels[0].by, Some(name("ada")));
        }
    }

    #[tokio::test]
    async fn links_that_cannot_be_read_for_a_server_fault_stop_the_read() {
        let server = fake(one_issue(
            &list(&[ISSUE]),
            LABEL_EVENTS,
            NOTES_BODY,
            route(LINKS, "502 Bad Gateway", "", "{}"),
        ))
        .await;

        assert!(matches!(
            tracker(&server).ideas(&source(), None).await,
            Err(TrackerError::Unavailable)
        ));
    }

    #[tokio::test]
    async fn history_cut_short_is_an_edit_nobody_can_approve_past() {
        let server = fake(one_issue(
            &list(&[ISSUE]),
            LABEL_EVENTS,
            NOTES_BODY,
            route(LINKS, "200 OK", "", "[]"),
        ))
        .await;
        let mut routes = vec![route(NOTES, "200 OK", "X-Next-Page: 2\r\n", "[]")];
        routes.extend(one_issue(
            &list(&[ISSUE]),
            "[]",
            "[]",
            route(LINKS, "200 OK", "", "[]"),
        ));
        let cut = fake(routes).await;

        let whole = read(&server).await;
        let ideas = read(&cut).await;

        assert!(whole[0].edits.iter().all(|edit| edit.by.is_some()));
        let latest = ideas[0].edits.iter().max_by_key(|edit| edit.at).unwrap();
        assert_eq!(
            (latest.by.clone(), latest.at),
            (None, UnixMillis::new(i64::MAX))
        );
    }

    #[tokio::test]
    async fn a_label_put_back_by_somebody_else_is_theirs() {
        let events = r#"[
            {"created_at": "2026-12-29T21:00:00.000Z", "user": {"username": "ada"}, "label": {"name": "plumage:build-it"}, "action": "add"},
            {"created_at": "2026-12-29T22:00:00.000Z", "user": {"username": "ada"}, "label": {"name": "plumage:build-it"}, "action": "remove"},
            {"created_at": "2026-12-29T23:00:00.000Z", "user": {"username": "mallory"}, "label": {"name": "plumage:build-it"}, "action": "add"}
        ]"#;
        let bare = r#"{"iid": 7, "title": "T", "description": null,
            "created_at": "2026-12-29T20:00:00.000Z", "updated_at": "2026-12-29T20:00:00.000Z",
            "author": null, "labels": ["plumage:build-it"]}"#;
        let server = fake(one_issue(
            &list(&[bare]),
            events,
            "[]",
            route(LINKS, "200 OK", "", "[]"),
        ))
        .await;

        let ideas = read(&server).await;

        assert_eq!(
            (ideas[0].author.clone(), ideas[0].body.as_str()),
            (None, "")
        );
        assert_eq!(ideas[0].labels[0].by, Some(name("mallory")));
    }

    #[tokio::test]
    async fn a_label_with_no_history_belongs_to_nobody() {
        let server = fake(one_issue(
            &list(&[ISSUE]),
            "[]",
            "[]",
            route(LINKS, "200 OK", "", "[]"),
        ))
        .await;

        let ideas = read(&server).await;

        assert!(ideas[0].labels.iter().all(|label| label.by.is_none()));
    }

    #[tokio::test]
    async fn follows_the_pages_of_issues() {
        let second = ISSUE.replace("\"iid\": 7", "\"iid\": 8");
        let mut routes = vec![
            route("/issues/8/", "200 OK", "", "[]"),
            route("page=2", "200 OK", "", &list(&[&second])),
            route(PROBE, "200 OK", "X-Total: 2\r\n", NEWEST),
            route(LIST, "200 OK", "X-Next-Page: 2\r\n", &list(&[ISSUE])),
        ];
        routes.insert(0, route(EVENTS, "200 OK", "", "[]"));
        let server = fake(routes).await;

        let ideas = read(&server).await;

        let numbers: Vec<_> = ideas.iter().map(|idea| idea.number).collect();
        assert_eq!(numbers, vec![7, 8]);
    }

    #[tokio::test]
    async fn says_why_the_issues_could_not_be_read() {
        let missing = fake(vec![route(PROBE, "404 Not Found", "", "{}")]).await;
        let refused = fake(vec![route(PROBE, "401 Unauthorized", "", "{}")]).await;
        let down = fake(vec![route(PROBE, "502 Bad Gateway", "", "{}")]).await;
        let garbled = fake(vec![route(PROBE, "200 OK", "", "not json")]).await;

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
            tracker(&garbled).ideas(&source(), None).await,
            Err(TrackerError::Unavailable)
        ));
    }

    #[tokio::test]
    async fn writes_a_short_comment_and_closes_the_issue() {
        let server = fake(vec![route("/issues/7", "200 OK", "", "{}")]).await;
        let gitlab = tracker(&server);

        gitlab
            .comment(&source(), 7, "Plumage has started on this.")
            .await
            .unwrap();
        gitlab.close(&source(), 7).await.unwrap();

        let requests = server.requests();
        assert!(requests[0].starts_with(&format!("POST {PROJECT}/issues/7/notes ")));
        assert!(requests[0].contains(r#"{"body":"Plumage has started on this."}"#));
        assert!(requests[1].starts_with(&format!("PUT {PROJECT}/issues/7 ")));
        assert!(requests[1].contains(r#""state_event":"close""#));
    }

    #[tokio::test]
    async fn a_refused_write_is_no_access() {
        let server = fake(vec![route("/api", "403 Forbidden", "", "{}")]).await;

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
