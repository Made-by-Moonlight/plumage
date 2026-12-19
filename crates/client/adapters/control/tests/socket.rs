#[cfg(test)]
mod socket {
    use std::future::{Future, ready};
    use std::sync::{Arc, Mutex};

    use plumage_client_app::{
        Doing, HarnessMissing, PlumeSetup, PlumeStatus, RemoteAddress, Removed, RepoSource, Role,
        RoostControl, RoostControlError, RoostStatus, Toolchain, UnsavedWork, full_reason,
    };
    use plumage_client_control::{RoostSocket, SOCKET, run_folder, serve};
    use plumage_client_testing::InjectedFault;
    use plumage_kernel::{Fault, ItemName, PlumeName, UnixMillis};
    use tempfile::TempDir;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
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
            Doing::Replying {
                thread: "tokens".parse().unwrap(),
            },
            Doing::AwaitingCheck { item: item() },
            Doing::Checking {
                item: item(),
                check: "just test".parse().unwrap(),
                number: 1,
                of: 2,
            },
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
        .map(|doing| PlumeStatus {
            plume: "tawny".parse().unwrap(),
            harness: "claude".to_owned(),
            repo: "plumage".parse().unwrap(),
            doing,
            notices: vec!["look".to_owned()],
        })
        .collect();
        RoostStatus {
            paused: Some(UnixMillis::new(5)),
            plumes,
            advice: vec!["install one".to_owned()],
            toolchain: toolchain(),
        }
    }

    fn toolchain() -> Toolchain {
        Toolchain::new([
            "/home/kit/.local/share/mise/shims".into(),
            "/opt/bin".into(),
        ])
        .unwrap()
    }

    impl RoostControl for Scripted {
        fn spawn(&self, setup: &PlumeSetup) -> impl Future<Output = Result<(), RoostControlError>> {
            let remote = setup.repo.remote.as_str();
            ready(self.answer(format!("{setup:?} {remote}"), ()))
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

        fn retry(&self, plume: &PlumeName) -> impl Future<Output = Result<(), RoostControlError>> {
            ready(self.answer(format!("retry {plume}"), ()))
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
    async fn every_question_and_answer_survives_the_trip() {
        let (_home, roost, socket) = start();
        let tawny: PlumeName = "tawny".parse().unwrap();
        let setup = PlumeSetup {
            plume: tawny.clone(),
            harness: "claude".to_owned(),
            model: Some("small".to_owned()),
            repo: RepoSource {
                name: "plumage".parse().unwrap(),
                remote: RemoteAddress::new("git@example.com:a/b"),
            },
            tags: vec!["rust".parse().unwrap()],
            role: Role::Builder,
        };
        socket.spawn(&setup).await.unwrap();
        let designer = PlumeSetup {
            role: Role::Designer,
            ..setup.clone()
        };
        socket.spawn(&designer).await.unwrap();
        assert_eq!(socket.status().await.unwrap(), status());
        socket.pause().await.unwrap();
        socket.resume().await.unwrap();
        socket.retry(&tawny).await.unwrap();
        socket.set_toolchain(&toolchain()).await.unwrap();
        socket.set_toolchain(&Toolchain::default()).await.unwrap();
        for unsaved in [UnsavedWork::Keep, UnsavedWork::Delete] {
            let answer = socket.remove(&tawny, unsaved).await.unwrap();
            assert_eq!(answer, removed(unsaved));
        }
        assert_eq!(
            *roost.asked.lock().unwrap(),
            [
                format!("{setup:?} git@example.com:a/b"),
                format!("{designer:?} git@example.com:a/b"),
                "plumes".to_owned(),
                "pause".to_owned(),
                "resume".to_owned(),
                "retry tawny".to_owned(),
                format!("toolchain {:?}", toolchain().folders()),
                "toolchain []".to_owned(),
                "remove tawny Keep".to_owned(),
                "remove tawny Delete".to_owned()
            ]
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
            || RoostControlError::NotRecorded("disk full".to_owned()),
            || RoostControlError::NotEnded("[7]".to_owned()),
            || RoostControlError::NotSaved("no space".to_owned()),
            || RoostControlError::StillRunning("tawny: [7]".to_owned()),
            || RoostControlError::ResumedMeanwhile,
            || RoostControlError::Stopping,
        ] as [fn() -> RoostControlError; 12]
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
        assert_eq!(socket.status().await.unwrap().plumes.len(), 15);
    }
}
