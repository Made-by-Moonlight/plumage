#[cfg(test)]
mod roost {
    use std::path::{Path, PathBuf};
    use std::process::{Child, Command, ExitStatus, Stdio};
    use std::time::{Duration, Instant};

    use plumage_backend_domain::{ClaimLimits, DefaultChecks, Lease, PauseLimit};
    use plumage_backend_testing::InMemoryItemStore;
    use plumage_client_api::GrpcBoardApi;
    use plumage_client_app::{
        BoardApi, Doing, Draft, PlumeSetup, RemoteAddress, RepoSource, RoostControl,
    };
    use plumage_client_control::RoostSocket;
    use plumage_client_domain::{Brief, CardState, ItemDetail, Links};
    use plumage_kernel::{ItemName, PlumeName, Title};
    use plumage_server::SystemClock;
    use tempfile::TempDir;
    use tonic::transport::server::TcpIncoming;

    const PATIENCE: Duration = Duration::from_secs(40);
    const LEFT_RUNNING: [&str; 4] = ["child", "orphan", "scrubbed", "harness"];
    const FOUND_BY_ITS_MARK: &str = "orphan";

    fn git(folder: &Path, args: &[&str]) -> String {
        let output = Command::new("git")
            .current_dir(folder)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .args(["-c", "user.name=Test", "-c", "user.email=test@localhost"])
            .args(args)
            .output()
            .unwrap();
        assert!(output.status.success(), "git {args:?}: {output:?}");
        String::from_utf8(output.stdout).unwrap().trim().to_owned()
    }

    fn helper() -> PathBuf {
        let test = std::env::current_exe().unwrap();
        let built = test.parent().unwrap().parent().unwrap();
        built.join("examples/roost_helper")
    }

    fn is_running(pid: &str) -> bool {
        let state = Command::new("ps")
            .args(["-o", "stat=", "-p", pid])
            .output()
            .unwrap();
        let state = String::from_utf8(state.stdout).unwrap();
        !state.trim().is_empty() && !state.trim().starts_with('Z')
    }

    async fn until(what: &str, mut holds: impl AsyncFnMut() -> bool) {
        let started = Instant::now();
        while !holds().await {
            assert!(started.elapsed() < PATIENCE, "still waiting until {what}");
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    struct RoostProcess(Child);

    impl RoostProcess {
        fn signal(&self, name: &str) {
            let pid = self.0.id().to_string();
            let sent = Command::new("kill").args([name, &pid]).status().unwrap();
            assert!(sent.success());
        }

        fn wait(mut self) -> ExitStatus {
            let started = Instant::now();
            loop {
                if let Some(status) = self.0.try_wait().unwrap() {
                    return status;
                }
                assert!(started.elapsed() < PATIENCE, "the roost did not stop");
                std::thread::sleep(Duration::from_millis(20));
            }
        }
    }

    impl Drop for RoostProcess {
        fn drop(&mut self) {
            if let Ok(None) = self.0.try_wait() {
                self.signal("-TERM");
                drop(self.0.wait());
            }
        }
    }

    struct World {
        home: TempDir,
        url: String,
        api: GrpcBoardApi,
        socket: RoostSocket,
    }

    impl World {
        async fn with_item() -> Self {
            Self::limiting_pauses_to(PauseLimit::default()).await
        }

        async fn limiting_pauses_to(pause: PauseLimit) -> Self {
            let incoming = TcpIncoming::bind("127.0.0.1:0".parse().unwrap()).unwrap();
            let url = format!("http://{}", incoming.local_addr().unwrap());
            let api = GrpcBoardApi::new(&url).unwrap();
            let limits = ClaimLimits {
                lease: Lease {
                    ttl: Duration::from_secs(60),
                },
                pause,
            };
            let checks = DefaultChecks::default();
            let store = InMemoryItemStore::new();
            tokio::spawn(plumage_server::serve(
                incoming,
                store,
                SystemClock,
                limits,
                checks,
            ));
            let home = tempfile::tempdir().unwrap();
            let at = home.path();
            git(at, &["init", "-q", "--bare", "-b", "main", "remote"]);
            git(at, &["init", "-q", "-b", "main", "author"]);
            let author = at.join("author");
            std::fs::write(author.join("readme"), "hello\n").unwrap();
            git(&author, &["add", "."]);
            git(&author, &["commit", "-qm", "Start"]);
            git(&author, &["push", "-q", "../remote", "main"]);
            std::fs::create_dir(at.join("pids")).unwrap();
            let draft = Draft {
                name: item(),
                title: Title::parse("Finish the draft").unwrap(),
                verifies: None,
                tags: Vec::new(),
                brief: Brief {
                    outcome: Some("The draft is finished.".parse().unwrap()),
                    repo: Some("greeter".parse().unwrap()),
                    ..Brief::default()
                },
                links: Links::default(),
            };
            api.add(&draft).await.unwrap();
            Self {
                socket: RoostSocket::of(&at.join("data")),
                home,
                url,
                api,
            }
        }

        fn command(&self) -> Command {
            let at = self.home.path();
            let mut command = Command::new(helper());
            command
                .arg("roost")
                .arg(&self.url)
                .args([at.join("data"), at.join("pids")])
                .stdin(Stdio::null());
            command
        }

        async fn start(&self) -> RoostProcess {
            let roost = RoostProcess(self.command().spawn().unwrap());
            until("the roost answers", async || {
                self.socket.status().await.is_ok()
            })
            .await;
            roost
        }

        async fn spawn_plume(&self) {
            let remote = self.home.path().join("remote");
            let setup = PlumeSetup {
                plume: tawny(),
                harness: "scripted".to_owned(),
                model: None,
                repo: RepoSource {
                    name: "greeter".parse().unwrap(),
                    remote: RemoteAddress::new(remote.to_str().unwrap()),
                },
                tags: Vec::new(),
            };
            self.socket.spawn(&setup).await.unwrap();
        }

        fn pid_of(&self, who: &str) -> Option<String> {
            std::fs::read_to_string(self.home.path().join("pids").join(who)).ok()
        }

        fn left_running(&self) -> Vec<String> {
            LEFT_RUNNING
                .iter()
                .filter_map(|who| self.pid_of(who))
                .collect()
        }

        async fn until_everything_is_recorded(&self) {
            let record = self.home.path().join("data/records/tawny.json");
            until("every process is in the record", async || {
                let record = std::fs::read_to_string(&record).unwrap();
                LEFT_RUNNING.iter().all(|who| {
                    self.pid_of(who).is_some_and(|pid| {
                        *who == FOUND_BY_ITS_MARK || record.contains(&format!("\"id\": {pid},"))
                    })
                })
            })
            .await;
            assert!(self.left_running().iter().all(|pid| is_running(pid)));
        }

        async fn item(&self) -> ItemDetail {
            self.api.detail(&item()).await.unwrap()
        }

        async fn until_submitted(&self) {
            until("the item waits for its check", async || {
                let plumes = self.socket.status().await.unwrap().plumes;
                plumes.iter().any(
                    |plume| matches!(&plume.doing, Doing::AwaitingCheck { item: on } if *on == item()),
                )
            })
            .await;
            let detail = self.item().await;
            assert!(
                matches!(&detail.card.state, CardState::Claimed { plume, .. } if *plume == tawny())
            );
            assert_eq!(detail.progress, [], "it was never given back");
            let commit = detail.result.unwrap().final_commit.unwrap();
            let show = |file: &str| {
                let tree = self.tree();
                git(&tree, &["show", &format!("{commit}:{file}")])
            };
            assert_eq!(show("draft"), "precious");
            assert_eq!(show("finished"), "by the second session");
        }

        fn begun(&self) -> Vec<String> {
            let log = std::fs::read_to_string(self.home.path().join("pids/begun")).unwrap();
            log.lines().map(ToOwned::to_owned).collect()
        }

        fn draft(&self) -> String {
            std::fs::read_to_string(self.tree().join("draft")).unwrap()
        }

        async fn pause(&self) {
            self.socket.pause().await.unwrap();
            for pid in self.left_running() {
                assert!(!is_running(&pid), "{pid} outlived the pause");
            }
            assert_eq!(self.draft(), "precious\n");
        }

        async fn until_the_server_knows_of_the_pause(&self) {
            until("the claim is paused", async || {
                let state = self.item().await.card.state;
                matches!(
                    state,
                    CardState::Claimed {
                        paused: Some(_),
                        ..
                    }
                )
            })
            .await;
        }

        fn mirror(&self) -> PathBuf {
            let mirrors = self.home.path().join("data/workspaces/mirrors");
            let entries = std::fs::read_dir(mirrors).unwrap();
            let mut folders = entries.map(|entry| entry.unwrap().path());
            folders.find(|path| path.is_dir()).unwrap()
        }

        fn tree(&self) -> PathBuf {
            let repos = self.home.path().join("data/workspaces/plumes/tawny");
            let mut repos = std::fs::read_dir(repos).unwrap();
            repos.next().unwrap().unwrap().path().join("tree")
        }
    }

    fn item() -> ItemName {
        "draft".parse().unwrap()
    }

    fn tawny() -> PlumeName {
        "tawny".parse().unwrap()
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_killed_roost_leaves_nothing_running_once_restarted_and_carries_on() {
        let world = World::with_item().await;
        let roost = world.start().await;
        world.spawn_plume().await;
        world.until_everything_is_recorded().await;

        roost.signal("-KILL");
        roost.wait();
        assert!(world.left_running().iter().any(|pid| is_running(pid)));
        let left = world.left_running();

        let roost = world.start().await;
        for pid in &left {
            assert!(!is_running(pid), "{pid} outlived the restart");
        }
        world.until_submitted().await;

        roost.signal("-TERM");
        assert!(roost.wait().success());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_roost_asked_to_stop_ends_everything_and_keeps_claim_and_files() {
        let world = World::with_item().await;
        let roost = world.start().await;
        world.spawn_plume().await;
        world.until_everything_is_recorded().await;

        let second = world.command().stderr(Stdio::piped()).output().unwrap();
        assert!(!second.status.success(), "two roosts on one folder");
        assert!(String::from_utf8_lossy(&second.stderr).contains("InUse"));

        roost.signal("-TERM");
        assert!(roost.wait().success());

        for pid in world.left_running() {
            assert!(!is_running(&pid), "{pid} outlived the roost");
        }
        assert!(matches!(
            world.item().await.card.state,
            CardState::Claimed { .. }
        ));
        let draft = std::fs::read_to_string(world.tree().join("draft")).unwrap();
        assert_eq!(draft, "precious\n");
        assert!(world.socket.status().await.is_err());

        let _roost = world.start().await;
        world.until_submitted().await;
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn pausing_ends_everything_and_lasts_through_a_kill_until_resumed() {
        let world = World::with_item().await;
        let roost = world.start().await;
        world.spawn_plume().await;
        world.until_everything_is_recorded().await;

        world.pause().await;
        world.until_the_server_knows_of_the_pause().await;
        world.socket.pause().await.unwrap();

        roost.signal("-KILL");
        roost.wait();
        let roost = world.start().await;
        tokio::time::sleep(Duration::from_secs(3)).await;
        let status = world.socket.status().await.unwrap();
        assert!(status.paused.is_some());
        assert!(
            matches!(&status.plumes[0].doing, Doing::Paused { item: Some(on), .. } if *on == item())
        );
        assert_eq!(world.begun(), ["session/new none"]);
        assert_eq!(world.draft(), "precious\n");

        world.socket.resume().await.unwrap();
        world.until_submitted().await;
        assert_eq!(world.begun(), ["session/new none"; 2]);
        roost.signal("-TERM");
        assert!(roost.wait().success());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn resuming_continues_the_session_of_a_harness_that_can() {
        let world = World::with_item().await;
        std::fs::write(world.home.path().join("pids/can-resume"), "").unwrap();
        let _roost = world.start().await;
        world.spawn_plume().await;
        world.until_everything_is_recorded().await;
        let record = world.home.path().join("data/records/tawny.json");
        until("the session is in the record", async || {
            let record = std::fs::read_to_string(&record).unwrap();
            record.contains("\"conversation\": {")
        })
        .await;

        world.pause().await;
        world.socket.resume().await.unwrap();

        world.until_submitted().await;
        assert_eq!(world.begun(), ["session/new none", "session/resume one"]);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn at_the_limit_the_work_is_on_a_branch_and_the_item_is_free() {
        let most = Duration::from_secs(5);
        let world = World::limiting_pauses_to(PauseLimit { most }).await;
        let _roost = world.start().await;
        world.spawn_plume().await;
        world.until_everything_is_recorded().await;

        world.pause().await;
        until("the item is given back", async || {
            world.item().await.card.state == CardState::Open
        })
        .await;

        let progress = world.item().await.progress;
        assert_eq!(progress.len(), 1);
        let branch = progress[0].branch.as_ref().unwrap();
        let saved = git(&world.mirror(), &["show", &format!("{branch}:draft")]);
        assert_eq!(saved, "precious");
        assert_eq!(world.begun().len(), 1, "no harness was started for it");
        assert_eq!(world.draft(), "precious\n");
    }
}
