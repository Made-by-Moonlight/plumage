#[cfg(test)]
mod relay {
    use std::path::{Path, PathBuf};
    use std::process::Stdio;
    use std::time::Duration;

    use plumage_client_app::{
        Admittance, AgentDoor, AgentSession, BoardApi, Draft, EnvVar, McpServer, RemoteAddress,
        RepoSource, Seat, Standing,
    };
    use plumage_client_domain::{Brief, CardState, Links};
    use plumage_client_mcp::{Admitted, Door};
    use plumage_client_testing::workspace_contract::DEFAULT_BRANCH;
    use plumage_client_testing::workspace_contract::Hands;
    use plumage_client_testing::{FakeBoardApi, FakeWorkspaces};
    use plumage_kernel::{ItemName, Outcome, PlumeName, RepoName, Title, UnixMillis};
    use serde_json::{Value, json};
    use tempfile::TempDir;
    use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader, Lines};
    use tokio::net::{UnixListener, UnixStream};
    use tokio::process::{Child, ChildStdin, ChildStdout, Command};
    use tokio::time::timeout;

    const PATIENCE: Duration = Duration::from_secs(20);
    const SOCKET: &str = "PLUMAGE_RELAY_SOCKET";
    const TOKEN: &str = "PLUMAGE_RELAY_TOKEN";

    type Guest = Admitted<FakeBoardApi, FakeWorkspaces>;

    struct World {
        home: TempDir,
        board: FakeBoardApi,
        files: FakeWorkspaces,
    }

    impl World {
        fn new() -> Self {
            let files = FakeWorkspaces::new();
            files
                .push_from_elsewhere(&repo(), DEFAULT_BRANCH, "readme", "hello")
                .unwrap();
            Self {
                home: tempfile::tempdir().unwrap(),
                board: FakeBoardApi::new(UnixMillis::new(0)),
                files,
            }
        }

        fn folder(&self) -> PathBuf {
            self.home.path().join("run")
        }

        fn door(&self) -> Door {
            Door::open(&self.folder(), env!("CARGO_BIN_EXE_plumage-relay")).unwrap()
        }

        async fn add(&self, raw: &str) {
            let draft = Draft {
                name: ItemName::parse(raw).unwrap(),
                title: Title::parse("Rotate plume tokens daily").unwrap(),
                verifies: None,
                level: plumage_kernel::ItemLevel::Standard,
                tags: Vec::new(),
                brief: Brief {
                    outcome: Some(Outcome::parse("Tokens rotate.").unwrap()),
                    repo: Some(repo()),
                    ..Brief::default()
                },
                links: Links::default(),
            };
            self.board.add(&draft).await.unwrap();
        }

        async fn admit(&self, door: &Door, who: &str) -> Guest {
            let source = RepoSource {
                name: repo(),
                remote: RemoteAddress::new("fake"),
                checks: Vec::new(),
            };
            let seat = Seat {
                craft: None,
                plume: PlumeName::parse(who).unwrap(),
                tags: Vec::new(),
                repo: source.clone(),
                repos: vec![source],
                model: None,
            };
            let session = AgentSession::open(self.board.clone(), self.files.clone(), seat)
                .await
                .unwrap();
            door.admit(session).unwrap()
        }

        fn count(&self, call: &str) -> usize {
            let calls = self.board.calls();
            let files = self.files.calls();
            calls
                .iter()
                .chain(&files)
                .filter(|one| **one == call)
                .count()
        }
    }

    fn repo() -> RepoName {
        RepoName::parse("plumage").unwrap()
    }

    fn with_env(server: &McpServer, name: &str, value: &str) -> McpServer {
        let mut server = server.clone();
        server.env.retain(|variable| variable.name != name);
        server.env.push(EnvVar {
            name: name.to_owned(),
            value: value.to_owned(),
        });
        server
    }

    fn token(server: &McpServer) -> &str {
        let token = server.env.iter().find(|variable| variable.name == TOKEN);
        &token.unwrap().value
    }

    struct Harness {
        process: Child,
        to: ChildStdin,
        from: Lines<BufReader<ChildStdout>>,
        asked: u64,
    }

    impl Harness {
        async fn start(server: &McpServer) -> Self {
            let mut process = Command::new(&server.command)
                .args(&server.args)
                .env_clear()
                .envs(server.env.iter().map(|one| (&one.name, &one.value)))
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .kill_on_drop(true)
                .spawn()
                .unwrap();
            let mut harness = Self {
                to: process.stdin.take().unwrap(),
                from: BufReader::new(process.stdout.take().unwrap()).lines(),
                process,
                asked: 0,
            };
            let hello = json!({
                "protocolVersion": "2025-06-18",
                "capabilities": {},
                "clientInfo": {"name": "test", "version": "0"},
            });
            let welcome = harness.request("initialize", hello).await;
            assert_eq!(welcome["result"]["serverInfo"]["name"], "plumage");
            harness
                .write(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#)
                .await;
            harness
        }

        async fn write(&mut self, line: &str) {
            self.to.write_all(line.as_bytes()).await.unwrap();
            self.to.write_all(b"\n").await.unwrap();
            self.to.flush().await.unwrap();
        }

        async fn request(&mut self, method: &str, params: Value) -> Value {
            self.asked += 1;
            let id = self.asked;
            let params = params.to_string();
            self.write(&format!(
                r#"{{"method":"{method}","params":{params},"jsonrpc":"2.0","id":{id}}}"#
            ))
            .await;
            loop {
                let line = timeout(PATIENCE, self.from.next_line()).await.unwrap();
                let message: Value = serde_json::from_str(&line.unwrap().unwrap()).unwrap();
                if message["id"] == id {
                    return message;
                }
            }
        }

        async fn call(&mut self, tool: &str, arguments: Value) -> (bool, String) {
            let params = json!({"name": tool, "arguments": arguments});
            let answer = self.request("tools/call", params).await;
            let result = &answer["result"];
            let text = result["content"][0]["text"].as_str();
            (
                result["isError"].as_bool().unwrap_or(false),
                text.unwrap_or_else(|| panic!("{answer}")).to_owned(),
            )
        }

        async fn whoami(&mut self) -> (bool, String) {
            self.call("whoami", json!({})).await
        }

        async fn hang_up(self) -> String {
            let Self {
                mut process, to, ..
            } = self;
            drop(to);
            let mut said = String::new();
            let mut errors = process.stderr.take().unwrap();
            timeout(PATIENCE, errors.read_to_string(&mut said))
                .await
                .unwrap()
                .unwrap();
            let status = timeout(PATIENCE, process.wait()).await.unwrap().unwrap();
            assert!(status.success(), "{said}");
            said
        }
    }

    fn assert_refused((failed, text): (bool, String), part: &str) {
        assert!(failed && text.contains(part), "{text}");
    }

    #[tokio::test]
    async fn an_agent_gets_its_item_notes_progress_and_submits() {
        let world = World::new();
        world.add("token-rotation").await;
        let door = world.door();
        let guest = world.admit(&door, "tawny").await;
        let mut harness = Harness::start(guest.mcp_server()).await;
        let tools = harness.request("tools/list", json!({})).await;
        let names: Vec<&str> = tools["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|tool| tool["name"].as_str().unwrap())
            .collect();
        assert_eq!(
            names,
            [
                "whoami",
                "save_handoff",
                "status",
                "submit",
                "ask",
                "withdraw_question",
                "release",
                "split",
                "suggest",
                "read_repo",
                "reply",
                "recall",
                "learn",
                "confirm_entry",
                "retire_entry"
            ]
        );
        assert!(matches!(guest.standing(), Standing::NothingAsked));

        let (failed, text) = harness.whoami().await;
        assert!(!failed && text.contains("token-rotation"), "{text}");
        assert!(matches!(guest.standing(), Standing::Working { .. }));
        let (failed, text) = harness.call("save_handoff", json!({"done": "Half."})).await;
        assert!(!failed, "{text}");
        let (failed, text) = harness
            .call(
                "status",
                json!({"phase": "building", "line": "Writing the job."}),
            )
            .await;
        assert!(!failed && text.contains("Status kept"), "{text}");
        assert_refused(
            harness
                .call("status", json!({"phase": "dozing", "line": "x"}))
                .await,
            "`phase` is wrong",
        );
        assert_refused(harness.call("submit", json!({})).await, "missing field");
        world.files.write_in_every_desk("feature", "done");
        let (failed, text) = harness
            .call(
                "submit",
                json!({"summary": "All of it.", "commit": "feat: do it"}),
            )
            .await;
        assert!(!failed, "{text}");

        assert!(
            matches!(guest.standing(), Standing::Submitted { summary, .. } if summary.as_str() == "All of it.")
        );
        let item = ItemName::parse("token-rotation").unwrap();
        let item = world.board.detail(&item).await.unwrap();
        assert!(matches!(item.card.state, CardState::Claimed { .. }));
        assert_eq!(item.result.unwrap().summary.as_str(), "All of it.");
        assert_eq!(harness.hang_up().await, "");
    }

    #[tokio::test]
    async fn a_wrong_missing_or_expired_token_gets_nothing() {
        let world = World::new();
        world.add("a").await;
        let door = world.door();
        let guest = world.admit(&door, "tawny").await;
        let server = guest.mcp_server().clone();

        let wrong = with_env(&server, TOKEN, &"0".repeat(64));
        assert_refused(
            Harness::start(&wrong).await.whoami().await,
            "does not know this session",
        );
        let mut missing = server.clone();
        missing.env.retain(|variable| variable.name != TOKEN);
        assert_refused(
            Harness::start(&missing).await.whoami().await,
            "did not start this tool server properly",
        );
        assert_eq!(world.count("assign_item"), 0);

        let mut harness = Harness::start(&server).await;
        assert!(!harness.whoami().await.0);
        let session = guest.end().await.unwrap();
        assert!(matches!(session.standing(), Standing::Working { .. }));
        assert_refused(harness.whoami().await, "does not know this session");
        assert_refused(
            harness.call("submit", json!({"summary": "x"})).await,
            "does not know this session",
        );
        assert_eq!(world.count("submit"), 0);
        let said = harness.hang_up().await;
        assert!(!said.contains(token(&server)), "{said}");
    }

    #[tokio::test]
    async fn a_session_that_is_let_go_of_takes_its_token_along() {
        let world = World::new();
        let door = world.door();
        let guest = world.admit(&door, "tawny").await;
        let server = guest.mcp_server().clone();
        drop(guest);
        assert_refused(
            Harness::start(&server).await.whoami().await,
            "does not know this session",
        );
    }

    #[tokio::test]
    async fn the_token_stays_out_of_arguments_and_debug_output() {
        let world = World::new();
        let door = world.door();
        let guest = world.admit(&door, "tawny").await;
        let server = guest.mcp_server();
        let token = token(server);
        assert_eq!(server.args, [] as [String; 0]);
        assert!(!format!("{door:?} {guest:?} {server:?}").contains(token));
    }

    #[tokio::test]
    async fn several_relays_work_at_once_each_for_its_own_plume() {
        let world = World::new();
        for item in ["a", "b", "c"] {
            world.add(item).await;
        }
        let door = world.door();
        let mut working = Vec::new();
        for who in ["barn", "snowy", "tawny"] {
            let guest = world.admit(&door, who).await;
            let harness = Harness::start(guest.mcp_server()).await;
            working.push((who, guest, harness));
        }
        let mut running = Vec::new();
        for (who, guest, mut harness) in working {
            running.push(tokio::spawn(async move {
                let (failed, text) = harness.whoami().await;
                assert!(
                    !failed && text.contains(&format!("You are {who},")),
                    "{text}"
                );
                let Standing::Working { item, .. } = guest.standing() else {
                    panic!("{:?}", guest.standing());
                };
                item.to_string()
            }));
        }
        let mut items = Vec::new();
        for one in running {
            items.push(one.await.unwrap());
        }
        items.sort();
        assert_eq!(items, ["a", "b", "c"]);
    }

    #[tokio::test]
    async fn two_calls_at_the_same_moment_claim_and_prepare_once() {
        let world = World::new();
        world.add("a").await;
        world.add("b").await;
        let door = world.door();
        let guest = world.admit(&door, "tawny").await;
        let (mut one, mut other) = (
            Harness::start(guest.mcp_server()).await,
            Harness::start(guest.mcp_server()).await,
        );

        let (first, second) = tokio::join!(one.whoami(), other.whoami());

        assert!(!first.0 && !second.0);
        assert_eq!((world.count("assign_item"), world.count("prepare")), (1, 1));
        world.files.write_in_every_desk("feature", "done");
        let (first, second) = tokio::join!(
            one.call(
                "submit",
                json!({"summary": "One.", "commit": "feat: do it"})
            ),
            other.call("release", json!({"why": "Two."}))
        );
        assert!(first.1.contains("End your turn") && second.1.contains("End your turn"));
        assert_eq!(world.count("submit") + world.count("release"), 1);
    }

    #[tokio::test]
    async fn a_roost_that_is_gone_is_a_clear_error_and_a_new_one_is_found() {
        let world = World::new();
        let door = world.door();
        let guest = world.admit(&door, "tawny").await;
        let mut harness = Harness::start(guest.mcp_server()).await;
        drop(door);
        assert_refused(harness.whoami().await, "cannot be reached");
        tokio::time::sleep(Duration::from_millis(50)).await;
        let _door = world.door();
        assert_refused(harness.whoami().await, "does not know this session");
    }

    #[tokio::test]
    async fn a_roost_that_goes_away_during_a_call_is_a_clear_error() {
        let home = tempfile::tempdir().unwrap();
        let socket = home.path().join("s");
        let listener = UnixListener::bind(&socket).unwrap();
        let server = McpServer {
            name: "plumage".to_owned(),
            command: env!("CARGO_BIN_EXE_plumage-relay").to_owned(),
            args: Vec::new(),
            env: Vec::new(),
            always_allowed: true,
        };
        let server = with_env(&server, SOCKET, socket.to_str().unwrap());
        let mut harness = Harness::start(&with_env(&server, TOKEN, "x")).await;
        let dying = async {
            let (stream, _) = listener.accept().await.unwrap();
            let mut line = String::new();
            BufReader::new(stream).read_line(&mut line).await.unwrap();
        };
        let (answer, ()) = tokio::join!(harness.whoami(), dying);
        assert_refused(answer, "may or may not have worked");
    }

    #[tokio::test]
    async fn says_its_version_without_a_harness() {
        let output = Command::new(env!("CARGO_BIN_EXE_plumage-relay"))
            .arg("--version")
            .output()
            .await
            .unwrap();
        let version = format!("plumage-relay {}\n", env!("CARGO_PKG_VERSION"));
        assert_eq!(String::from_utf8(output.stdout).unwrap(), version);
    }

    #[tokio::test]
    async fn oversized_and_malformed_messages_do_not_end_the_session() {
        let world = World::new();
        world.add("a").await;
        let door = world.door();
        let guest = world.admit(&door, "tawny").await;
        let mut harness = Harness::start(guest.mcp_server()).await;

        let long = "x".repeat(2 * 1024 * 1024);
        assert_refused(
            harness.call("submit", json!({"summary": long})).await,
            "too long",
        );
        harness.write("{not json").await;
        harness.write("[]").await;
        assert!(!harness.whoami().await.0);

        let refused = raw(&world.folder(), b"{not json\n").await;
        assert!(refused.contains("could not be read"), "{refused}");
        let mut long = vec![b'x'; 1024 * 1024 + 10];
        long.push(b'\n');
        let refused = raw(&world.folder(), &long).await;
        assert!(refused.contains("too long"), "{refused}");
        assert!(!harness.whoami().await.0);
    }

    async fn raw(folder: &Path, bytes: &[u8]) -> String {
        let mut stream = UnixStream::connect(folder.join("roost.sock"))
            .await
            .unwrap();
        drop(stream.write_all(bytes).await);
        let mut line = String::new();
        let mut from = BufReader::new(stream);
        timeout(PATIENCE, from.read_line(&mut line))
            .await
            .unwrap()
            .unwrap();
        line
    }
}
