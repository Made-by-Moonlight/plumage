#[cfg(test)]
mod socket {
    use std::future::{Future, ready};
    use std::num::{NonZeroU32, NonZeroU64};
    use std::path::Path;
    use std::sync::{Arc, Mutex};

    use plumage_client_app::{
        ChosenIdentity, DiskUse, Doing, Enforcement, GitIdentity, HarnessMissing, IdentitySource,
        PlumeSetup, PlumeStatus, RemoteAddress, Removed, RepoSource, ResourceLimit, Role,
        RoostControl, RoostControlError, RoostStatus, ToolCall, ToolKind, ToolStatus, Toolchain,
        Transcript, UnsavedWork, WaitingWork, full_reason,
    };
    use plumage_client_control::{RoostSocket, SOCKET, run_folder, serve};
    use plumage_client_testing::InjectedFault;
    use plumage_kernel::{CheckCommand, Fault, ItemName, PlumeName, RepoName, UnixMillis};
    use tempfile::TempDir;
    use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
    use tokio::net::{UnixListener, UnixStream};

    #[derive(Default)]
    struct Scripted {
        asked: Mutex<Vec<String>>,
        refusal: Mutex<Option<RoostControlError>>,
    }

    impl Scripted {
        fn answer<T>(&self, asked: String, answer: T) -> Result<T, RoostControlError> {
            self.asked.lock().unwrap().push(asked);
            match self.refusal.lock().unwrap().take() {
                Some(refusal) => Err(refusal),
                None => Ok(answer),
            }
        }
    }

    fn resources(cores: u32, memory_mib: u64) -> ResourceLimit {
        ResourceLimit {
            cores: NonZeroU32::new(cores).unwrap(),
            memory_mib: NonZeroU64::new(memory_mib).unwrap(),
        }
    }

    fn status() -> RoostStatus {
        let item = || ItemName::parse("a").unwrap();
        let plumes = [
            Doing::Paused {
                item: Some(item()),
                untold: None,
            },
            Doing::Paused {
                item: None,
                untold: Some("away".to_owned()),
            },
            Doing::ClearingUp,
            Doing::LookingForWork,
            Doing::Idle,
            Doing::Starting { item: item() },
            Doing::Working { item: item() },
            Doing::Answering {
                work: "tokens".parse().unwrap(),
            },
            Doing::AwaitingCheck { item: item() },
            Doing::Merging { work: item() },
            Doing::Checking {
                item: item(),
                check: "just test".parse().unwrap(),
                number: 1,
                of: 2,
            },
            Doing::WaitingForUpdate,
            Doing::Held {
                why: "two\nlines".to_owned(),
                until: UnixMillis::new(7),
            },
            Doing::Faulty {
                why: "x".to_owned(),
            },
            Doing::Removing { waiting: None },
            Doing::Removing {
                waiting: Some("away".to_owned()),
            },
            Doing::Stopped,
        ]
        .into_iter()
        .enumerate()
        .map(|(number, doing)| PlumeStatus {
            waiting: vec![WaitingWork {
                work: item(),
                words: "merging a: waiting for its checks".to_owned(),
            }],
            plume: "tawny".parse().unwrap(),
            harness: "claude".to_owned(),
            repo: (number % 2 == 0).then(|| "plumage".parse().unwrap()),
            doing,
            identity: (number % 3 == 0).then(|| ChosenIdentity {
                identity: GitIdentity::parse("Kit", "kit@example.com").unwrap(),
                source: [
                    IdentitySource::Plume,
                    IdentitySource::Roost,
                    IdentitySource::Machine,
                ][number / 3 % 3],
            }),
            notices: vec!["look".to_owned()],
        })
        .collect::<Vec<PlumeStatus>>();
        RoostStatus {
            designer: plumes.last().cloned(),
            paused: Some(UnixMillis::new(5)),
            plumes,
            advice: vec!["install one".to_owned()],
            toolchain: toolchain(),
            work_limit: NonZeroU32::new(2),
            resource_limit: Some(resources(4, 8192)),
            enforcement: Some(Enforcement::NotEnforced("no cgroups".to_owned())),
            disk: Some(DiskUse {
                used: 3_000,
                in_progress: 1_000,
                limit: 20_000,
                cleaned_at: Some(UnixMillis::new(7)),
            }),
            identity: Some(GitIdentity::parse("Roost", "roost@example.com").unwrap()),
            repos: vec![
                RepoSource {
                    checks: vec!["just check".parse().unwrap(), "just test".parse().unwrap()],
                    ..plumage()
                },
                repo("design", "/srv/design.git"),
            ],
        }
    }

    fn repo(name: &str, remote: &str) -> RepoSource {
        RepoSource {
            name: name.parse().unwrap(),
            remote: RemoteAddress::new(remote),
            checks: Vec::new(),
        }
    }

    fn plumage() -> RepoSource {
        repo("plumage", "git@example.com:a/b")
    }

    fn toolchain() -> Toolchain {
        Toolchain::new([
            "/home/kit/.local/share/mise/shims".into(),
            "/opt/bin".into(),
        ])
        .unwrap()
    }

    impl RoostControl for Scripted {
        fn spawn(
            &self,
            setup: &PlumeSetup,
            bringing: Option<&RepoSource>,
        ) -> impl Future<Output = Result<(), RoostControlError>> {
            let remote = bringing.map(|repo| repo.remote.as_str());
            ready(self.answer(format!("{setup:?} {bringing:?} {remote:?}"), ()))
        }

        fn add_repo(
            &self,
            repo: &RepoSource,
        ) -> impl Future<Output = Result<(), RoostControlError>> {
            let said = format!("add {} {}", repo.name, repo.remote.as_str());
            ready(self.answer(said, ()))
        }

        fn check_repo(
            &self,
            repo: &RepoSource,
            near: Option<&Path>,
        ) -> impl Future<Output = Result<Vec<String>, RoostControlError>> {
            let said = format!("check {} {near:?}", repo.name);
            ready(self.answer(said, vec!["the remote cannot be read".to_owned()]))
        }

        fn remove_repo(
            &self,
            name: &RepoName,
        ) -> impl Future<Output = Result<(), RoostControlError>> {
            ready(self.answer(format!("remove repo {name}"), ()))
        }

        fn set_repo_checks(
            &self,
            name: &RepoName,
            checks: &[CheckCommand],
        ) -> impl Future<Output = Result<(), RoostControlError>> {
            let checks: Vec<&str> = checks.iter().map(CheckCommand::as_str).collect();
            ready(self.answer(format!("checks {name} {checks:?}"), ()))
        }

        fn status(&self) -> impl Future<Output = Result<RoostStatus, RoostControlError>> {
            ready(self.answer("plumes".to_owned(), status()))
        }

        fn pause(&self) -> impl Future<Output = Result<(), RoostControlError>> {
            ready(self.answer("pause".to_owned(), ()))
        }

        fn resume(&self) -> impl Future<Output = Result<(), RoostControlError>> {
            ready(self.answer("resume".to_owned(), ()))
        }

        fn set_intake_closed(
            &self,
            closed: bool,
        ) -> impl Future<Output = Result<(), RoostControlError>> {
            ready(self.answer(format!("intake closed {closed}"), ()))
        }

        fn set_design_closed(
            &self,
            closed: bool,
        ) -> impl Future<Output = Result<(), RoostControlError>> {
            ready(self.answer(format!("design closed {closed}"), ()))
        }

        fn watch(
            &self,
            plume: &PlumeName,
        ) -> impl Future<Output = Result<Transcript, RoostControlError>> {
            ready(self.answer(format!("watch {plume}"), heard()))
        }

        fn read_session(
            &self,
            plume: &PlumeName,
            began: UnixMillis,
        ) -> impl Future<Output = Result<Transcript, RoostControlError>> {
            ready(self.answer(format!("read session {plume} {}", began.get()), heard()))
        }

        fn pause_plume(
            &self,
            plume: &PlumeName,
        ) -> impl Future<Output = Result<(), RoostControlError>> {
            ready(self.answer(format!("pause plume {plume}"), ()))
        }

        fn resume_plume(
            &self,
            plume: &PlumeName,
        ) -> impl Future<Output = Result<(), RoostControlError>> {
            ready(self.answer(format!("resume plume {plume}"), ()))
        }

        fn retry(&self, plume: &PlumeName) -> impl Future<Output = Result<(), RoostControlError>> {
            ready(self.answer(format!("retry {plume}"), ()))
        }

        fn set_identity(
            &self,
            plume: Option<&PlumeName>,
            identity: Option<&GitIdentity>,
        ) -> impl Future<Output = Result<(), RoostControlError>> {
            let said = format!("identity {plume:?} {identity:?}");
            ready(self.answer(said, ()))
        }

        fn set_work_limit(
            &self,
            limit: Option<NonZeroU32>,
        ) -> impl Future<Output = Result<(), RoostControlError>> {
            ready(self.answer(format!("work_limit {limit:?}"), ()))
        }

        fn set_resource_limit(
            &self,
            limit: Option<ResourceLimit>,
        ) -> impl Future<Output = Result<Enforcement, RoostControlError>> {
            let held = match limit {
                Some(_) => Enforcement::Soft("not under systemd".to_owned()),
                None => Enforcement::Unlimited,
            };
            let said = limit.map_or_else(|| "none".to_owned(), |limit| limit.to_string());
            ready(self.answer(format!("resource_limit {said}"), held))
        }

        fn set_toolchain(
            &self,
            toolchain: &Toolchain,
        ) -> impl Future<Output = Result<(), RoostControlError>> {
            ready(self.answer(format!("toolchain {:?}", toolchain.folders()), ()))
        }

        fn remove(
            &self,
            plume: &PlumeName,
            unsaved: UnsavedWork,
        ) -> impl Future<Output = Result<Removed, RoostControlError>> {
            ready(self.answer(format!("remove {plume} {unsaved:?}"), removed(unsaved)))
        }
    }

    fn heard() -> Transcript {
        let mut transcript = Transcript::default();
        transcript.hear(
            &plumage_client_app::HarnessEvent::Text("on it".to_owned()),
            UnixMillis::new(1_000),
        );
        transcript.hear(
            &plumage_client_app::HarnessEvent::Thought("hm".to_owned()),
            UnixMillis::new(2_000),
        );
        for (number, kind) in [ToolKind::Read, ToolKind::Execute, ToolKind::Other]
            .into_iter()
            .enumerate()
        {
            let call = ToolCall {
                id: number.to_string(),
                title: "just test".to_owned(),
                kind,
                status: [ToolStatus::Pending, ToolStatus::Running, ToolStatus::Failed][number],
                output: "ok\nnot ok".to_owned(),
            };
            transcript.hear(
                &plumage_client_app::HarnessEvent::ToolStarted(call),
                UnixMillis::new(3_000),
            );
        }
        transcript
    }

    fn removed(unsaved: UnsavedWork) -> Removed {
        let notes = vec!["saved on x".to_owned()];
        match unsaved {
            UnsavedWork::Keep => Removed::GoesOn {
                waiting: Some("away".to_owned()),
                notes,
            },
            UnsavedWork::Delete => Removed::Gone { notes },
        }
    }

    fn start() -> (TempDir, Arc<Scripted>, RoostSocket) {
        let home = TempDir::new().unwrap();
        std::fs::create_dir(run_folder(home.path())).unwrap();
        let listener = UnixListener::bind(run_folder(home.path()).join(SOCKET)).unwrap();
        let roost = Arc::new(Scripted::default());
        tokio::spawn(serve(listener, Arc::clone(&roost)));
        let socket = RoostSocket::of(home.path());
        (home, roost, socket)
    }

    #[tokio::test]
    async fn what_is_missing_in_a_repo_comes_back_a_line_each() {
        let (_home, roost, socket) = start();
        let lines = socket
            .check_repo(
                &repo("design", "/srv/design.git"),
                Some(Path::new("/work/design")),
            )
            .await
            .unwrap();
        assert_eq!(lines, ["the remote cannot be read"]);
        assert_eq!(
            *roost.asked.lock().unwrap(),
            ["check design Some(\"/work/design\")"]
        );
    }

    #[tokio::test]
    async fn every_question_and_answer_survives_the_trip() {
        let (_home, roost, socket) = start();
        let tawny: PlumeName = "tawny".parse().unwrap();
        let setup = PlumeSetup {
            effort: None,
            plume: tawny.clone(),
            harness: "claude".to_owned(),
            model: Some("small".to_owned()),
            tags: vec!["rust".parse().unwrap()],
            role: Role::Builder,
        };
        socket.spawn(&setup, Some(&plumage())).await.unwrap();
        socket.spawn(&setup, None).await.unwrap();
        socket
            .add_repo(&repo("design", "/srv/design.git"))
            .await
            .unwrap();
        socket
            .remove_repo(&"design".parse().unwrap())
            .await
            .unwrap();
        let checks = ["just check".parse().unwrap(), "just test".parse().unwrap()];
        let plumage_repo = "plumage".parse().unwrap();
        socket
            .set_repo_checks(&plumage_repo, &checks)
            .await
            .unwrap();
        socket.set_repo_checks(&plumage_repo, &[]).await.unwrap();
        assert_eq!(socket.status().await.unwrap(), status());
        socket.pause().await.unwrap();
        socket.resume().await.unwrap();
        socket.pause_plume(&"tawny".parse().unwrap()).await.unwrap();
        socket
            .resume_plume(&"tawny".parse().unwrap())
            .await
            .unwrap();
        socket.set_intake_closed(true).await.unwrap();
        socket.set_intake_closed(false).await.unwrap();
        socket.set_design_closed(true).await.unwrap();
        socket.set_design_closed(false).await.unwrap();
        socket.retry(&tawny).await.unwrap();
        assert_eq!(socket.watch(&tawny).await.unwrap(), heard());
        socket.set_work_limit(NonZeroU32::new(3)).await.unwrap();
        socket.set_work_limit(None).await.unwrap();
        let held = socket
            .set_resource_limit(Some(resources(2, 4096)))
            .await
            .unwrap();
        assert_eq!(held, Enforcement::Soft("not under systemd".to_owned()));
        let held = socket.set_resource_limit(None).await.unwrap();
        assert_eq!(held, Enforcement::Unlimited);
        socket.set_toolchain(&toolchain()).await.unwrap();
        socket.set_toolchain(&Toolchain::default()).await.unwrap();
        let kit = GitIdentity::parse("Kit", "kit@example.com").unwrap();
        socket.set_identity(None, Some(&kit)).await.unwrap();
        socket.set_identity(Some(&tawny), Some(&kit)).await.unwrap();
        socket.set_identity(Some(&tawny), None).await.unwrap();
        for unsaved in [UnsavedWork::Keep, UnsavedWork::Delete] {
            let answer = socket.remove(&tawny, unsaved).await.unwrap();
            assert_eq!(answer, removed(unsaved));
        }
        assert_eq!(
            *roost.asked.lock().unwrap(),
            [
                format!(
                    "{setup:?} {:?} Some(\"git@example.com:a/b\")",
                    Some(plumage())
                ),
                format!("{setup:?} None None"),
                "add design /srv/design.git".to_owned(),
                "remove repo design".to_owned(),
                "checks plumage [\"just check\", \"just test\"]".to_owned(),
                "checks plumage []".to_owned(),
                "plumes".to_owned(),
                "pause".to_owned(),
                "resume".to_owned(),
                "pause plume tawny".to_owned(),
                "resume plume tawny".to_owned(),
                "intake closed true".to_owned(),
                "intake closed false".to_owned(),
                "design closed true".to_owned(),
                "design closed false".to_owned(),
                "retry tawny".to_owned(),
                "watch tawny".to_owned(),
                "work_limit Some(3)".to_owned(),
                "work_limit None".to_owned(),
                "resource_limit 2 cores and 4 GiB of memory".to_owned(),
                "resource_limit none".to_owned(),
                format!("toolchain {:?}", toolchain().folders()),
                "toolchain []".to_owned(),
                format!("identity None Some({kit:?})"),
                format!("identity Some({tawny:?}) Some({kit:?})"),
                format!("identity Some({tawny:?}) None"),
                "remove tawny Keep".to_owned(),
                "remove tawny Delete".to_owned()
            ]
        );
    }

    #[tokio::test]
    async fn a_session_that_ended_is_read_by_when_it_began() {
        let (_home, roost, socket) = start();
        let tawny: PlumeName = "tawny".parse().unwrap();

        let read = socket
            .read_session(&tawny, UnixMillis::new(7))
            .await
            .unwrap();

        assert_eq!(read, heard());
        assert_eq!(
            *roost.asked.lock().unwrap(),
            vec!["read session tawny 7".to_owned()]
        );
    }

    #[tokio::test]
    async fn every_refusal_survives_the_trip() {
        let (_home, roost, socket) = start();
        for refusal in [
            || RoostControlError::AlreadyHere,
            || RoostControlError::BeingRemoved,
            || RoostControlError::UnknownPlume,
            || RoostControlError::UnknownHarness {
                known: vec!["a".to_owned(), "b".to_owned()],
            },
            || {
                RoostControlError::HarnessMissing(HarnessMissing {
                    harness: "a".to_owned(),
                    install: "install a".to_owned(),
                })
            },
            || RoostControlError::OtherAddress,
            || RoostControlError::UnknownRepo,
            || RoostControlError::RepoInUse {
                holding: vec![("tawny".parse().unwrap(), "a".parse().unwrap())],
            },
            || RoostControlError::NotRecorded("disk full".to_owned()),
            || RoostControlError::NotEnded("[7]".to_owned()),
            || RoostControlError::NotSaved("no space".to_owned()),
            || RoostControlError::StillRunning("tawny: [7]".to_owned()),
            || RoostControlError::RoostPaused,
            || RoostControlError::ResumedMeanwhile,
            || RoostControlError::Stopping,
        ] as [fn() -> RoostControlError; 15]
        {
            *roost.refusal.lock().unwrap() = Some(refusal());
            let error = socket.retry(&"tawny".parse().unwrap()).await.unwrap_err();
            assert_eq!(error.to_string(), refusal().to_string());
        }
        let fault = RoostControlError::Unavailable(Fault::new(InjectedFault));
        *roost.refusal.lock().unwrap() = Some(fault);
        let error = socket.status().await.unwrap_err();
        assert!(full_reason(&error).contains("fault injected"), "{error:?}");
    }

    #[tokio::test]
    async fn no_roost_is_told_from_a_broken_one() {
        let home = TempDir::new().unwrap();
        let socket = RoostSocket::of(home.path());
        assert!(matches!(
            socket.status().await,
            Err(RoostControlError::NotRunning)
        ));
        std::fs::create_dir(run_folder(home.path())).unwrap();
        let path = run_folder(home.path()).join(SOCKET);
        drop(UnixListener::bind(&path).unwrap());
        assert!(matches!(
            socket.status().await,
            Err(RoostControlError::NotRunning)
        ));
        std::fs::remove_file(&path).unwrap();
        let deaf = UnixListener::bind(&path).unwrap();
        tokio::spawn(async move {
            while let Ok((stream, _)) = deaf.accept().await {
                drop(stream);
            }
        });
        assert!(matches!(
            socket.status().await,
            Err(RoostControlError::Unavailable(_))
        ));
    }

    #[tokio::test]
    async fn an_older_roost_and_an_older_command_line_are_understood() {
        let (home, roost, socket) = start();
        let path = run_folder(home.path()).join(SOCKET);
        let ask = |line: &'static str| {
            let path = path.clone();
            async move {
                let mut stream = UnixStream::connect(&path).await.unwrap();
                stream.write_all(line.as_bytes()).await.unwrap();
                let mut answer = String::new();
                stream.read_to_string(&mut answer).await.unwrap();
                answer
            }
        };
        let older_spawn = concat!(
            "{\"ask\":\"spawn\",\"plume\":\"tawny\",\"harness\":\"claude\",",
            "\"model\":null,\"repo\":\"plumage\",\"remote\":\"git@example.com:a/b\",",
            "\"tags\":[]}\n"
        );
        assert!(ask(older_spawn).await.contains("done"));
        let asked = roost.asked.lock().unwrap().clone();
        assert!(asked[0].contains("git@example.com:a/b"), "{asked:?}");
        let half = "{\"ask\":\"spawn\",\"plume\":\"tawny\",\"harness\":\"claude\",\"model\":null,\"repo\":\"plumage\",\"tags\":[]}\n";
        assert!(ask(half).await.contains("come together"));
        drop(socket);
        let older_status = concat!(
            "{\"answer\":\"plumes\",\"paused\":null,\"plumes\":[{\"name\":\"tawny\",",
            "\"harness\":\"claude\",\"repo\":\"plumage\",\"doing\":\"idle\",",
            "\"notices\":[]}]}"
        );
        let older_roost = home.path().join("older");
        std::fs::create_dir_all(run_folder(&older_roost)).unwrap();
        let listener = UnixListener::bind(run_folder(&older_roost).join(SOCKET)).unwrap();
        tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut asked = String::new();
            let mut reader = BufReader::new(&mut stream);
            reader.read_line(&mut asked).await.unwrap();
            assert!(asked.contains("plumes"), "{asked}");
            stream.write_all(older_status.as_bytes()).await.unwrap();
            stream.write_all(b"\n").await.unwrap();
        });
        let status = RoostSocket::of(&older_roost).status().await.unwrap();
        assert_eq!(status.repos, []);
        assert_eq!(status.plumes[0].repo, Some("plumage".parse().unwrap()));
    }

    #[tokio::test]
    async fn nonsense_is_refused_and_the_next_caller_is_served() {
        let (home, _roost, socket) = start();
        let path = run_folder(home.path()).join(SOCKET);
        for nonsense in ["hello\n", "{\"ask\":\"retry\",\"plume\":\"T w\"}\n"] {
            let mut stream = UnixStream::connect(&path).await.unwrap();
            stream.write_all(nonsense.as_bytes()).await.unwrap();
            let mut answer = String::new();
            stream.read_to_string(&mut answer).await.unwrap();
            assert!(answer.contains("makes no sense"), "{answer}");
        }
        drop(UnixStream::connect(&path).await.unwrap());
        assert_eq!(socket.status().await.unwrap().plumes.len(), 17);
    }
}
