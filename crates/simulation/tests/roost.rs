#[cfg(test)]
mod roost {
    use std::path::{Path, PathBuf};
    use std::process::{Child, Command, ExitStatus, Stdio};
    use std::time::{Duration, Instant};

    use plumage_backend_domain::{ClaimLimits, DefaultChecks, Lease, PauseLimit};
    use plumage_backend_testing::InMemoryItemStore;
    use plumage_client_api::GrpcBoardApi;
    use plumage_client_app::{
        BoardApi, Doing, Draft, GitIdentity, IdentitySource, NO_IDENTITY, PlumeSetup, PlumeStatus,
        ProjectApi, RemoteAddress, Removed, RepoSource, Role, RoostControl, RoostStatus, Toolchain,
        ToolchainVariable, UnsavedWork,
    };
    use plumage_client_control::RoostSocket;
    use plumage_client_domain::{Brief, CardState, ItemDetail, Links};
    use plumage_kernel::{Craft, ItemName, PlumeName, PlumeRole, Prose, Tag, Title, Verdict};
    use plumage_server::SystemClock;
    use tempfile::TempDir;
    use tonic::transport::server::TcpIncoming;

    const PATIENCE: Duration = Duration::from_secs(40);
    const LEFT_RUNNING: [&str; 4] = ["child", "orphan", "scrubbed", "harness"];
    const FOUND_BY_ITS_MARK: &str = "orphan";
    const GLOBAL_IDENTITY: &str = "[user]\n\tname = Global Person\n\temail = global@example.com\n";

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

    fn commit_identities(repo: &Path, rev: &str) -> String {
        git(repo, &["log", "-1", "--format=%an <%ae> | %cn <%ce>", rev])
    }

    fn local_identity(workspace: &Path) -> (String, String) {
        let read = |key: &str| {
            let output = Command::new("git")
                .current_dir(workspace)
                .env("GIT_CONFIG_GLOBAL", "/dev/null")
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .args(["config", "--local", "--get-all", key])
                .output()
                .unwrap();
            String::from_utf8(output.stdout).unwrap().trim().to_owned()
        };
        (read("user.name"), read("user.email"))
    }

    fn helper() -> PathBuf {
        let test = std::env::current_exe().unwrap();
        test.ancestors()
            .map(|built| built.join("examples/roost_helper"))
            .find(|helper| helper.is_file())
            .unwrap()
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

    fn outside_pid(inside: &str, belonging_to: &str) -> Option<String> {
        let mentions = |process: &Path, file: &str| {
            std::fs::read(process.join(file))
                .is_ok_and(|bytes| String::from_utf8_lossy(&bytes).contains(belonging_to))
        };
        std::fs::read_dir("/proc")
            .unwrap()
            .flatten()
            .map(|entry| entry.path())
            .filter(|process| {
                let status = std::fs::read_to_string(process.join("status")).unwrap_or_default();
                let numbers: Vec<&str> = status
                    .lines()
                    .find_map(|line| line.strip_prefix("NSpid:"))
                    .map(|line| line.split_whitespace().collect())
                    .unwrap_or_default();
                numbers.len() > 1 && numbers.last() == Some(&inside)
            })
            .find(|process| mentions(process, "cmdline") || mentions(process, "environ"))
            .and_then(|process| Some(process.file_name()?.to_str()?.to_owned()))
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
            Self::with(pause, &[]).await
        }

        async fn with(pause: PauseLimit, checks_of_item: &[&str]) -> Self {
            Self::configured(pause, checks_of_item, Some(GLOBAL_IDENTITY)).await
        }

        async fn without_identity() -> Self {
            Self::configured(PauseLimit::default(), &[], None).await
        }

        async fn configured(
            pause: PauseLimit,
            checks_of_item: &[&str],
            global_identity: Option<&str>,
        ) -> Self {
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
                plumage_server::UnconfiguredTracker,
                limits,
                checks,
            ));
            let home = tempfile::tempdir().unwrap();
            let at = home.path();
            git(at, &["init", "-q", "--bare", "-b", "main", "remote"]);
            git(at, &["init", "-q", "-b", "main", "author"]);
            let author = at.join("author");
            std::fs::write(author.join("readme"), "hello\n").unwrap();
            std::fs::write(author.join(".gitignore"), "*.ignored\n").unwrap();
            git(&author, &["add", "."]);
            git(&author, &["commit", "-qm", "Start"]);
            git(&author, &["push", "-q", "../remote", "main"]);
            std::fs::create_dir_all(at.join("data/cache/pids")).unwrap();
            std::fs::create_dir(at.join("home")).unwrap();
            match global_identity {
                Some(text) => {
                    std::fs::write(at.join("global.gitconfig"), text).unwrap();
                    std::fs::write(at.join("home/.gitconfig"), text).unwrap();
                }
                None => {
                    std::fs::write(at.join("global.gitconfig"), "").unwrap();
                }
            }
            let world = Self {
                socket: RoostSocket::of(&at.join("data")),
                home,
                url,
                api,
            };
            world.add_item(item().as_str(), checks_of_item, &[]).await;
            world
        }

        async fn add_item(&self, name: &str, checks_of_item: &[&str], tags: &[&str]) {
            let draft = Draft {
                name: name.parse().unwrap(),
                title: Title::parse("Finish the draft").unwrap(),
                verifies: None,
                level: plumage_kernel::ItemLevel::Standard,
                tags: tags.iter().map(|tag| tag.parse::<Tag>().unwrap()).collect(),
                brief: Brief {
                    outcome: Some("The draft is finished.".parse().unwrap()),
                    repo: Some("greeter".parse().unwrap()),
                    checks: checks_of_item
                        .iter()
                        .map(|check| check.parse().unwrap())
                        .collect(),
                    ..Brief::default()
                },
                links: Links::default(),
            };
            self.api.add(&draft).await.unwrap();
        }

        fn global_config(&self) -> PathBuf {
            self.home.path().join("global.gitconfig")
        }

        fn home_config(&self) -> PathBuf {
            self.home.path().join("home/.gitconfig")
        }

        fn assert_global_config(&self, expected: &str) {
            assert_eq!(
                std::fs::read_to_string(self.global_config()).unwrap(),
                expected
            );
            assert_eq!(
                std::fs::read_to_string(self.home_config()).unwrap(),
                expected
            );
        }

        fn command(&self) -> Command {
            let at = self.home.path();
            let mut command = Command::new(helper());
            command
                .arg("roost")
                .arg(&self.url)
                .args([at.join("data"), at.join("data/cache/pids")])
                .env("HOME", at.join("home"))
                .env("XDG_CONFIG_HOME", at.join("home/.config"))
                .env("GIT_CONFIG_GLOBAL", self.global_config())
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .env_remove("GIT_AUTHOR_NAME")
                .env_remove("GIT_AUTHOR_EMAIL")
                .env_remove("GIT_COMMITTER_NAME")
                .env_remove("GIT_COMMITTER_EMAIL")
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
            self.spawn(tawny(), "scripted").await;
        }

        async fn spawn(&self, plume: PlumeName, harness: &str) {
            self.spawn_tagged(plume, harness, &[]).await;
        }

        async fn spawn_tagged(&self, plume: PlumeName, harness: &str, tags: &[&str]) {
            let remote = self.home.path().join("remote");
            std::fs::write(self.home.path().join("data/cache/behaviour"), harness).unwrap();
            let setup = PlumeSetup {
                effort: None,
                plume,
                harness: harness.to_owned(),
                model: None,
                tags: tags.iter().map(|tag| tag.parse::<Tag>().unwrap()).collect(),
                role: Role::Builder,
            };
            let repo = RepoSource {
                name: "greeter".parse().unwrap(),
                remote: RemoteAddress::new(remote.to_str().unwrap()),
                checks: Vec::new(),
            };
            self.socket.spawn(&setup, Some(&repo)).await.unwrap();
        }

        fn pid_of(&self, who: &str) -> Option<String> {
            let pids = self.home.path().join("data/cache/pids");
            let inside = std::fs::read_to_string(pids.join(who)).ok()?;
            outside_pid(inside.trim(), pids.to_str().unwrap())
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

        async fn until_done(&self) {
            until("the item is done", async || {
                let state = self.item().await.card.state;
                matches!(state, CardState::Done { plume, .. } if plume == tawny())
            })
            .await;
            let detail = self.item().await;
            assert_eq!(detail.progress, [], "it was never given back");
            let commit = detail.result.unwrap().final_commit.unwrap();
            let show = |file: &str| {
                let mirror = self.mirror();
                git(&mirror, &["show", &format!("{commit}:{file}")])
            };
            assert_eq!(show("draft"), "precious");
            assert_eq!(show("finished"), "by the second session");
        }

        fn log(&self, file: &str) -> String {
            std::fs::read_to_string(self.home.path().join("data/cache/pids").join(file)).unwrap()
        }

        fn begun(&self) -> Vec<String> {
            let log = self.log("begun");
            log.lines().map(ToOwned::to_owned).collect()
        }

        fn begun_first(&self, most: usize) -> Vec<String> {
            self.begun().into_iter().take(most).collect()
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

    fn builder<'a>(status: &'a RoostStatus, name: &PlumeName) -> &'a PlumeStatus {
        let found = status.plumes.iter().find(|plume| plume.plume == *name);
        found.unwrap()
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
        let left = world.left_running();
        assert!(
            left.iter().all(|pid| !is_running(pid)),
            "{left:?} outlived the roost"
        );

        let roost = world.start().await;
        for pid in &left {
            assert!(!is_running(pid), "{pid} outlived the restart");
        }
        world.until_done().await;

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
        world.until_done().await;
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
            matches!(&builder(&status, &tawny()).doing, Doing::Paused { item: Some(on), .. } if *on == item())
        );
        assert_eq!(world.begun(), ["session/new none"]);
        assert_eq!(world.draft(), "precious\n");

        world.socket.resume().await.unwrap();
        world.until_done().await;
        assert_eq!(world.begun_first(2), ["session/new none"; 2]);
        roost.signal("-TERM");
        assert!(roost.wait().success());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn resuming_continues_the_session_of_a_harness_that_can() {
        let world = World::with_item().await;
        std::fs::write(world.home.path().join("data/cache/pids/can-resume"), "").unwrap();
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

        world.until_done().await;
        assert_eq!(
            world.begun_first(2),
            ["session/new none", "session/resume one"]
        );
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn at_the_limit_the_work_is_on_a_branch_and_the_item_is_free() {
        let most = Duration::from_secs(5);
        let world = World::limiting_pauses_to(PauseLimit { most }).await;
        let _roost = world.start().await;
        world.spawn_plume().await;
        world.until_everything_is_recorded().await;

        world.pause().await;
        until("the plume has given the item back", async || {
            let status = world.socket.status().await.unwrap();
            matches!(
                builder(&status, &tawny()).doing,
                Doing::Paused { item: None, .. }
            )
        })
        .await;

        let item = world.item().await;
        assert_eq!(item.card.state, CardState::Open);
        let progress = item.progress;
        assert_eq!(progress.len(), 1);
        let branch = progress[0].branch.as_ref().unwrap();
        let saved = git(&world.mirror(), &["show", &format!("{branch}:draft")]);
        assert_eq!(saved, "precious");
        assert_eq!(world.begun().len(), 1, "no harness was started for it");
        assert_eq!(world.draft(), "precious\n");
    }

    const ANSWERS: &str = "test ! -e answer.ignored && grep -qx right answer \
                           || { echo 'the answer must be right'; exit 1; }";

    impl World {
        async fn card(&self, raw: &str) -> Option<CardState> {
            let board = self.api.snapshot().await.unwrap();
            let mut cards = board.cards.into_iter();
            cards
                .find(|card| card.name.as_str() == raw)
                .map(|card| card.state)
        }

        async fn until_judged(&self, raw: &str, expected: Verdict) {
            let verdict_on = async || match self.card(raw).await {
                Some(CardState::Done { verdict, .. }) => Some(verdict),
                Some(CardState::Open | CardState::Waiting(_) | CardState::Claimed { .. })
                | None => None,
            };
            until("a verdict is given", async || verdict_on().await.is_some()).await;
            assert_eq!(verdict_on().await.unwrap(), Some(expected), "{raw}");
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn one_plume_takes_work_from_built_to_checked_verified_reworked_and_passed() {
        let world = World::with(PauseLimit::default(), &[ANSWERS, "touch made-by-a-check"]).await;
        std::fs::write(world.home.path().join("data/cache/pids/can-resume"), "").unwrap();
        let roost = world.start().await;
        world.spawn(tawny(), "careful").await;

        until("the item is done", async || {
            matches!(world.card("draft").await, Some(CardState::Done { .. }))
        })
        .await;
        assert_eq!(
            world.begun_first(2),
            ["session/new none", "session/resume one"]
        );
        let prompts = world.log("prompts");
        assert!(prompts.contains("try 1 of 3"), "{prompts}");
        assert!(prompts.contains("| the answer must be right\n| [it exited with 1]"));
        let told = world.log("told");
        assert!(told.contains("The checks of the work submitted last failed"));
        let result = world.item().await.result.unwrap();
        let commit = result.final_commit.unwrap();
        let shown = git(&world.mirror(), &["show", &format!("{commit}:answer")]);
        assert_eq!(shown, "right");
        assert!(result.checked.unwrap().runs.iter().all(|run| run.passed));
        until("the checks folder is gone", async || {
            !world.tree().with_file_name("checks").exists()
        })
        .await;

        world.until_judged("verify-draft", Verdict::Fail).await;
        assert_eq!(
            world.begun()[2],
            "session/new none",
            "it starts from nothing"
        );
        world
            .until_judged("verify-draft-rework-1", Verdict::Pass)
            .await;

        until("every plume is idle", async || {
            let plumes = world.socket.status().await.unwrap().plumes;
            plumes.iter().all(|plume| plume.doing == Doing::Idle)
        })
        .await;
        roost.signal("-TERM");
        assert!(roost.wait().success());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn checks_cut_short_by_a_kill_or_a_pause_leave_nothing_and_run_again() {
        let check = "echo $$ > \"$CHECK_PIDS/check\"; trap '' TERM; \
                     test -e \"$CHECK_PIDS/go\" || while :; do sleep 1; done";
        let world = World::with(PauseLimit::default(), &[check]).await;
        let pids = world.home.path().join("data/cache/pids");
        let running = async || {
            until("the check runs", async || {
                let is_checking = world
                    .socket
                    .status()
                    .await
                    .unwrap()
                    .plumes
                    .iter()
                    .any(|plume| {
                        matches!(
                            &plume.doing,
                            Doing::Checking {
                                number: 1,
                                of: 1,
                                ..
                            }
                        )
                    });
                is_checking && world.pid_of("check").is_some_and(|pid| is_running(&pid))
            })
            .await;
            world.pid_of("check").unwrap()
        };
        let start = async || {
            let mut command = world.command();
            let roost = RoostProcess(command.spawn().unwrap());
            until("the roost answers", async || {
                world.socket.status().await.is_ok()
            })
            .await;
            roost
        };

        let roost = start().await;
        let pids_variable = format!("CHECK_PIDS={}", pids.display());
        let person = ToolchainVariable::parse(&pids_variable).unwrap();
        let toolchain = Toolchain::default().with_variables([person]);
        world.socket.set_toolchain(&toolchain).await.unwrap();
        world.spawn(tawny(), "careful").await;
        let first = running().await;
        roost.signal("-KILL");
        roost.wait();
        assert!(!is_running(&first), "the check outlived the roost");

        let _roost = start().await;
        assert!(!is_running(&first), "the check outlived the restart");
        let second = running().await;
        assert_ne!(first, second);
        world.socket.pause().await.unwrap();
        assert!(!is_running(&second), "the check outlived the pause");
        assert_eq!(world.item().await.result.unwrap().checked, None);

        std::fs::write(pids.join("go"), "").unwrap();
        world.socket.resume().await.unwrap();
        until("the item is done", async || {
            matches!(world.card("draft").await, Some(CardState::Done { .. }))
        })
        .await;
        let builders = world.log("told").matches(", a builder.").count();
        assert_eq!(builders, 1, "no agent was needed again");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_removed_plume_leaves_only_its_saved_work_and_another_one_carries_on() {
        let world = World::with_item().await;
        let roost = world.start().await;
        world.spawn_plume().await;
        world.until_everything_is_recorded().await;
        let left = world.left_running();

        let removed = world.socket.remove(&tawny(), UnsavedWork::Keep).await;
        let Ok(Removed::Gone { notes }) = removed else {
            panic!("{removed:?}");
        };
        for pid in &left {
            assert!(!is_running(pid), "{pid} outlived the plume");
        }
        let data = world.home.path().join("data");
        assert!(!data.join("workspaces/plumes/tawny").exists());
        assert!(!data.join("records/tawny.json").exists());
        let remaining = world.socket.status().await.unwrap().plumes;
        assert!(remaining.iter().all(|plume| plume.plume != tawny()));
        let given_back = world.item().await;
        assert_eq!(given_back.card.state, CardState::Open);
        assert_eq!(given_back.progress.len(), 1);
        let entry = &given_back.progress[0];
        assert!(entry.done.as_str().contains("tawny was removed"));
        let branch = entry.branch.as_ref().unwrap();
        assert!(notes[0].contains(branch.as_str()), "{notes:?}");
        let saved = git(&world.mirror(), &["show", &format!("{branch}:draft")]);
        assert_eq!(saved, "precious");
        let offered = git(
            &world.mirror(),
            &["for-each-ref", "refs/plumage/incoming/tawny"],
        );
        assert_eq!(offered, "");
        for named in [
            "refs/plumage/incoming/tawny",
            "logs/refs/plumage/incoming/tawny",
        ] {
            assert!(!world.mirror().join(named).exists(), "{named} is left");
        }

        world.spawn("snowy".parse().unwrap(), "scripted").await;
        until("another plume finishes the item", async || {
            matches!(
                world.item().await.card.state,
                CardState::Done { plume, .. } if plume.as_str() == "snowy"
            )
        })
        .await;
        let commit = world.item().await.result.unwrap().final_commit.unwrap();
        let show = |file: &str| git(&world.mirror(), &["show", &format!("{commit}:{file}")]);
        assert_eq!(show("draft"), "precious");
        assert_eq!(show("finished"), "by the second session");
        roost.signal("-TERM");
        assert!(roost.wait().success());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_plumes_commit_and_saved_work_during_a_pause_carry_the_configured_identity() {
        let most = Duration::from_secs(5);
        let world = World::limiting_pauses_to(PauseLimit { most }).await;
        let roost = world.start().await;
        let roost_id = GitIdentity::parse("Finch", "finch@example.com").unwrap();
        world
            .socket
            .set_identity(None, Some(&roost_id))
            .await
            .unwrap();
        world.spawn_plume().await;
        world.until_everything_is_recorded().await;
        assert_eq!(
            local_identity(&world.tree()),
            ("Finch".to_owned(), "finch@example.com".to_owned())
        );

        world.pause().await;
        until("the plume has given the item back", async || {
            let status = world.socket.status().await.unwrap();
            matches!(
                builder(&status, &tawny()).doing,
                Doing::Paused { item: None, .. }
            )
        })
        .await;
        let progress = world.item().await.progress;
        assert_eq!(progress.len(), 1);
        let branch = progress[0].branch.as_ref().unwrap();
        let roost_expected = "Finch <finch@example.com> | Finch <finch@example.com>";
        assert_eq!(
            commit_identities(&world.mirror(), branch.as_str()),
            roost_expected
        );

        world.socket.resume().await.unwrap();
        until("tawny finishes the draft", async || {
            matches!(
                world.item().await.card.state,
                CardState::Done { plume, .. } if plume == tawny()
            )
        })
        .await;
        let commit = world.item().await.result.unwrap().final_commit.unwrap();
        assert_eq!(
            git(&world.mirror(), &["show", &format!("{commit}:draft")]),
            "precious"
        );
        assert_eq!(
            git(&world.mirror(), &["show", &format!("{commit}:finished")]),
            "by the second session"
        );
        assert_eq!(
            commit_identities(&world.mirror(), commit.as_str()),
            roost_expected
        );
        until("the workspace carries the new identity", async || {
            let ours = ("Finch".to_owned(), "finch@example.com".to_owned());
            local_identity(&world.tree()) == ours
        })
        .await;

        let snowy: PlumeName = "snowy".parse().unwrap();
        let own_id = GitIdentity::parse("Wren", "wren@example.com").unwrap();
        world.socket.pause().await.unwrap();
        let removed = world.socket.remove(&tawny(), UnsavedWork::Keep).await;
        assert!(matches!(removed, Ok(Removed::Gone { .. })), "{removed:?}");
        world.add_item("note", &[], &["solo"]).await;
        world
            .spawn_tagged(snowy.clone(), "careful", &["solo"])
            .await;
        world
            .socket
            .set_identity(Some(&snowy), Some(&own_id))
            .await
            .unwrap();
        world.socket.resume().await.unwrap();
        until("snowy finishes the tagged item", async || {
            matches!(
                world.card("note").await,
                Some(CardState::Done { plume, .. }) if plume == snowy
            )
        })
        .await;
        let note = world.api.detail(&"note".parse().unwrap()).await.unwrap();
        let note_commit = note.result.unwrap().final_commit.unwrap();
        assert_eq!(
            commit_identities(&world.mirror(), note_commit.as_str()),
            "Wren <wren@example.com> | Wren <wren@example.com>"
        );
        let status = world.socket.status().await.unwrap();
        assert_eq!(status.identity.as_ref(), Some(&roost_id));
        let chosen = builder(&status, &snowy).identity.as_ref().unwrap();
        assert_eq!(
            (&chosen.identity, chosen.source),
            (&own_id, IdentitySource::Plume)
        );
        world.assert_global_config(GLOBAL_IDENTITY);
        roost.signal("-TERM");
        assert!(roost.wait().success());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn without_any_identity_the_roost_holds_work_until_one_is_set() {
        let world = World::without_identity().await;
        let roost = world.start().await;
        assert_eq!(world.socket.status().await.unwrap().identity, None);
        world.spawn(tawny(), "careful").await;
        until("the plume is held for lacking an identity", async || {
            let status = world.socket.status().await.unwrap();
            status
                .plumes
                .iter()
                .any(|plume| matches!(&plume.doing, Doing::Held { why, .. } if why == NO_IDENTITY))
        })
        .await;
        let status = world.socket.status().await.unwrap();
        assert_eq!(builder(&status, &tawny()).identity, None);
        assert_eq!(world.item().await.card.state, CardState::Open);
        assert!(!world.home.path().join("data/cache/pids/begun").exists());
        assert_eq!(std::fs::read_to_string(world.global_config()).unwrap(), "");
        assert!(!world.home_config().exists());

        let machine_config = "[user]\n\tname = Machine Person\n\temail = machine@example.com\n";
        std::fs::write(world.global_config(), machine_config).unwrap();
        until(
            "the plume picks up the machine identity and finishes",
            async || {
                matches!(
                    world.item().await.card.state,
                    CardState::Done { plume, .. } if plume == tawny()
                )
            },
        )
        .await;
        let commit = world.item().await.result.unwrap().final_commit.unwrap();
        assert_eq!(
            commit_identities(&world.mirror(), commit.as_str()),
            "Machine Person <machine@example.com> | Machine Person <machine@example.com>"
        );
        let status = world.socket.status().await.unwrap();
        assert_eq!(
            builder(&status, &tawny())
                .identity
                .as_ref()
                .map(|chosen| (chosen.identity.words(), chosen.source)),
            Some((
                "Machine Person <machine@example.com>".to_owned(),
                IdentitySource::Machine
            ))
        );
        assert_eq!(
            std::fs::read_to_string(world.global_config()).unwrap(),
            machine_config
        );
        assert!(!world.home_config().exists());
        roost.signal("-TERM");
        assert!(roost.wait().success());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn submitted_uncommitted_work_is_named_as_submitted_and_not_left_behind_on_removal() {
        let check = "test ! -e cache.ignored && grep -qx 'from codex' draft";
        let world = World::with(PauseLimit::default(), &[check]).await;
        let roost = world.start().await;
        world.spawn(tawny(), "uncommitted").await;

        until("the item is done", async || {
            matches!(
                world.item().await.card.state,
                CardState::Done { plume, .. } if plume == tawny()
            )
        })
        .await;

        let commit = world.item().await.result.unwrap().final_commit.unwrap();
        let message = git(
            &world.mirror(),
            &["log", "-1", "--format=%B", commit.as_str()],
        );
        assert!(message.starts_with("feat: write the draft"), "{message}");
        assert!(!message.contains("Unfinished work"), "{message}");
        assert_eq!(git(&world.mirror(), &["branch"]), "");

        let removed = world.socket.remove(&tawny(), UnsavedWork::Keep).await;
        let Ok(Removed::Gone { notes }) = removed else {
            panic!("{removed:?}");
        };
        assert!(
            !notes.iter().any(|note| note.contains("work left on")),
            "{notes:?}"
        );
        assert_eq!(git(&world.mirror(), &["branch"]), "");

        world.spawn("snowy".parse().unwrap(), "uncommitted").await;
        world.until_judged("verify-draft", Verdict::Pass).await;
        roost.signal("-TERM");
        assert!(roost.wait().success());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_roost_registers_its_plumes_with_their_role_and_craft() {
        let world = World::with_item().await;
        let roost = world.start().await;
        let remote = world.home.path().join("remote");
        let repo = RepoSource {
            name: "greeter".parse().unwrap(),
            remote: RemoteAddress::new(remote.to_str().unwrap()),
            checks: Vec::new(),
        };
        world
            .socket
            .spawn(
                &PlumeSetup {
                    effort: None,
                    plume: tawny(),
                    harness: "careful".to_owned(),
                    model: Some("sonnet".to_owned()),
                    tags: vec![Tag::parse("auth").unwrap()],
                    role: Role::Builder,
                },
                Some(&repo),
            )
            .await
            .unwrap();
        world
            .socket
            .spawn(
                &PlumeSetup {
                    effort: None,
                    plume: PlumeName::parse("barn").unwrap(),
                    harness: "careful".to_owned(),
                    model: None,
                    tags: vec![Tag::parse("ui").unwrap()],
                    role: Role::Builder,
                },
                Some(&repo),
            )
            .await
            .unwrap();

        let spawned = ["barn", "tawny"];
        until("both plumes are registered on the server", async || {
            let plumes = world.api.plumes().await.unwrap();
            spawned
                .iter()
                .all(|name| plumes.iter().any(|plume| plume.plume.as_str() == *name))
        })
        .await;

        let plumes = world.api.plumes().await.unwrap();
        let seen: Vec<_> = plumes
            .iter()
            .filter(|plume| spawned.contains(&plume.plume.as_str()))
            .map(|plume| (plume.plume.as_str(), plume.role, plume.craft.clone()))
            .collect();
        assert_eq!(
            seen,
            [
                (
                    "barn",
                    PlumeRole::Builder,
                    Some(Craft::parse("careful", None, None).unwrap())
                ),
                (
                    "tawny",
                    PlumeRole::Builder,
                    Some(Craft::parse("careful", Some("sonnet"), None).unwrap())
                ),
            ]
        );
        roost.signal("-TERM");
        assert!(roost.wait().success());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_designer_runs_plumage_against_its_roost_as_itself_for_the_person_who_asked() {
        let world = World::with_item().await;
        let roost = world.start().await;
        let at = world.home.path();
        std::fs::write(at.join("data/cache/behaviour"), "designer").unwrap();
        let repo = RepoSource {
            name: "greeter".parse().unwrap(),
            remote: RemoteAddress::new(at.join("remote").to_str().unwrap()),
            checks: Vec::new(),
        };
        world.socket.add_repo(&repo).await.unwrap();
        let started = world
            .api
            .start_project(&Title::parse("Greeter").unwrap())
            .await
            .unwrap();
        let wren = PlumeName::parse("wren").unwrap();
        let asked = Prose::parse("Have the draft read aloud too.").unwrap();
        world
            .api
            .say_in_project(&started.id, None, &wren, &asked, &[])
            .await
            .unwrap();

        until("the designer answered", async || {
            world
                .home
                .path()
                .join("data/cache/pids/designer-repos")
                .is_file()
        })
        .await;
        let detail = world.item().await;
        let edit = detail.edits.last().unwrap();
        assert_eq!(edit.by.as_str(), "designer-for-wren");
        assert_eq!(
            detail.brief.outcome.unwrap().as_str(),
            "The draft is finished and read aloud."
        );
        let board = world.log("designer-board");
        assert!(
            board.starts_with("true\n") && board.contains("Finish the draft"),
            "{board}"
        );
        let claim = world.log("designer-claim");
        assert!(
            claim.starts_with("false\n") && claim.contains("does not claim"),
            "{claim}"
        );
        let repos = world.log("designer-repos");
        assert!(
            repos.starts_with("true\n") && repos.contains("greeter"),
            "{repos}"
        );
        roost.signal("-TERM");
        assert!(roost.wait().success());
    }
}
