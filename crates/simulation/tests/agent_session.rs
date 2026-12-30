#[cfg(test)]
mod agent_session {
    use std::path::{Path, PathBuf};
    use std::process::Command;
    use std::sync::Arc;
    use std::time::Duration;

    use plumage_backend_app::{Author, BrainStore, Edit, TrackedIssue, Tracker, TrackerError};
    use plumage_backend_domain::{
        ClaimLimits, DefaultChecks, Entry, EntryDraft, Lease, Merge, PauseLimit,
    };
    use plumage_backend_testing::{
        ConceptEmbedder, FixedClock, InMemoryBrainStore, InMemoryItemStore, InMemoryTracker,
        InMemoryVectorCache,
    };
    use plumage_client_api::GrpcBoardApi;
    use plumage_client_app::{
        AgentCall, AgentSession, Beginning, BoardActions, BoardApi, BrainLearn, Division, Draft,
        FilesKept, Handoff, Inquiry, Job, RemoteAddress, RepoSource, Seat, Standing,
        SubmitWorkError, Whoami,
    };
    use plumage_client_domain::{
        Brief, CardState, IssueReading, ItemDetail, LinkedIssue, Links, UnreadIssue,
    };
    use plumage_client_git::{GitWorkspaces, Identity, Limits};
    use plumage_kernel::{
        CheckCommand, Choice, Choices, CommitId, EntryKind, EntryName, IssueRef, ItemName, Line,
        Outcome, PlumeName, Prose, Question, RepoName, Statement, Step, Tag, Title, UnixMillis,
        Verdict,
    };
    use tempfile::TempDir;
    use tonic::transport::server::TcpIncoming;

    type Session = AgentSession<GrpcBoardApi, GitWorkspaces>;

    fn git(folder: &Path, args: &[&str]) -> String {
        let output = Command::new("git")
            .current_dir(folder)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .args(["-c", "user.name=Test", "-c", "user.email=test@localhost"])
            .args(args)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap().trim().to_owned()
    }

    fn prose(raw: &str) -> Prose {
        Prose::parse(raw).unwrap()
    }

    fn name(raw: &str) -> ItemName {
        ItemName::parse(raw).unwrap()
    }

    struct SharedTracker(Arc<InMemoryTracker>);

    impl Tracker for SharedTracker {
        fn read(
            &self,
            issue: &IssueRef,
        ) -> impl std::future::Future<Output = Result<TrackedIssue, TrackerError>> + Send {
            self.0.read(issue)
        }
    }

    struct World {
        home: TempDir,
        api: GrpcBoardApi,
        tracker: Arc<InMemoryTracker>,
    }

    impl World {
        fn start() -> Self {
            let incoming = TcpIncoming::bind("127.0.0.1:0".parse().unwrap()).unwrap();
            let api =
                GrpcBoardApi::new(&format!("http://{}", incoming.local_addr().unwrap())).unwrap();
            let tracker = Arc::new(InMemoryTracker::new());
            tokio::spawn(plumage_server::serve(
                incoming,
                InMemoryItemStore::new(),
                FixedClock::at(UnixMillis::new(1_000_000)),
                SharedTracker(Arc::clone(&tracker)),
                ClaimLimits {
                    lease: Lease {
                        ttl: Duration::from_secs(60),
                    },
                    pause: PauseLimit::default(),
                },
                DefaultChecks::default(),
            ));
            let home = tempfile::tempdir().unwrap();
            git(
                home.path(),
                &["init", "-q", "--bare", "-b", "main", "remote"],
            );
            git(home.path(), &["init", "-q", "-b", "main", "author"]);
            let author = home.path().join("author");
            std::fs::write(author.join("readme"), "hello\n").unwrap();
            git(&author, &["add", "."]);
            git(&author, &["commit", "-qm", "Start"]);
            git(&author, &["push", "-q", "../remote", "main"]);
            Self { home, api, tracker }
        }

        async fn add(&self, raw: &str, verifies: Option<&str>) {
            self.add_linked(raw, verifies, Links::default()).await;
        }

        async fn checks_pass(&self, raw: &str, who: &str) -> String {
            let who = PlumeName::parse(who).unwrap();
            let actions = BoardActions { api: &self.api };
            let reported = actions.report_checks_by_hand(&name(raw), &who, &[]).await;
            reported.unwrap().verification.unwrap().to_string()
        }

        async fn add_linked(&self, raw: &str, verifies: Option<&str>, links: Links) {
            let draft = Draft {
                name: name(raw),
                title: Title::parse("Greet the reader").unwrap(),
                verifies: verifies.map(name),
                level: plumage_kernel::ItemLevel::Standard,
                tags: Vec::new(),
                brief: Brief {
                    outcome: Some(Outcome::parse("The greeting exists.").unwrap()),
                    repo: Some(RepoName::parse("greeter").unwrap()),
                    ..Brief::default()
                },
                links,
            };
            self.api.add(&draft).await.unwrap();
        }

        async fn item(&self, raw: &str) -> ItemDetail {
            self.api.detail(&name(raw)).await.unwrap()
        }

        async fn session(&self, who: &str) -> (Session, PathBuf) {
            let workspaces = GitWorkspaces::new(
                &self.home.path().join("data"),
                Identity {
                    name: "Test".to_owned(),
                    email: "test@localhost".to_owned(),
                },
                Limits::default(),
            )
            .unwrap();
            let remote = self.home.path().join("remote");
            let source = RepoSource {
                name: RepoName::parse("greeter").unwrap(),
                remote: RemoteAddress::new(remote.to_str().unwrap()),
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
            let session = AgentSession::open(self.api.clone(), workspaces, seat)
                .await
                .unwrap();
            let folder = session.folder().to_owned();
            (session, folder)
        }
    }

    async fn job(session: &mut Session) -> Job {
        match session.whoami().await.unwrap() {
            Whoami::Assigned(assignment) => assignment.job,
            other @ (Whoami::NoWork
            | Whoami::WorkspaceFailed(_)
            | Whoami::RemoteUnreachable(_)
            | Whoami::Done
            | Whoami::Chat(_)) => {
                panic!("expected an item, got {other:?}: {:?}", session.standing())
            }
        }
    }

    #[tokio::test]
    async fn work_is_handed_over_submitted_and_verified_on_real_repositories() {
        let world = World::start();
        world.add("greeting", None).await;

        let (mut tawny, folder) = world.session("tawny").await;
        assert!(folder.join("readme").exists());
        assert!(matches!(
            job(&mut tawny).await,
            Job::Build {
                beginning: Beginning::Fresh,
                ..
            }
        ));
        std::fs::write(folder.join("greeting"), "hel").unwrap();
        let handoff = Handoff {
            done: prose("Half the word."),
            learned: None,
            left: Some(prose("The other half.")),
        };
        assert!(matches!(
            tawny.save_handoff(handoff).await,
            Ok(FilesKept::On(_))
        ));
        tawny.release(prose("Out of time.")).await.unwrap();
        assert_eq!(world.item("greeting").await.card.state, CardState::Open);

        let (mut snowy, folder) = world.session("snowy").await;
        assert!(!folder.join("greeting").exists());
        assert!(matches!(
            job(&mut snowy).await,
            Job::Build {
                beginning: Beginning::Continued(_),
                ..
            }
        ));
        assert_eq!(std::fs::read(folder.join("greeting")).unwrap(), b"hel");
        std::fs::write(folder.join("greeting"), "hello").unwrap();
        git(&folder, &["commit", "-qam", "Greet"]);
        snowy
            .submit(prose("The greeting is there."), None, None)
            .await
            .unwrap();
        assert!(matches!(snowy.standing(), Standing::Submitted { .. }));
        assert!(matches!(snowy.whoami().await, Ok(Whoami::Done)));
        let item = world.item("greeting").await;
        assert!(matches!(item.card.state, CardState::Claimed { .. }));
        assert_eq!(item.progress.len(), 2);
        let result = item.result.unwrap();
        assert_eq!(result.summary, prose("The greeting is there."));
        let commit = result.final_commit.unwrap();
        assert_eq!(commit.as_str(), git(&folder, &["rev-parse", "HEAD"]));
        assert_eq!(
            world.checks_pass("greeting", "snowy").await,
            "verify-greeting"
        );

        let (mut barn, folder) = world.session("barn").await;
        assert!(!folder.join("greeting").exists());
        let Job::Verify {
            commit: reviewed,
            work,
            checked,
            ..
        } = job(&mut barn).await
        else {
            panic!("expected a review");
        };
        assert_eq!(reviewed, commit);
        assert_eq!(checked.map(|checked| checked.runs), Some(Vec::new()));
        assert_eq!(
            work.result.unwrap().summary,
            prose("The greeting is there.")
        );
        assert_eq!(std::fs::read(folder.join("greeting")).unwrap(), b"hello");
        barn.submit(prose("It is there."), Some(Verdict::Pass), None)
            .await
            .unwrap();
        let verdict = world.item("verify-greeting").await.result.unwrap();
        assert_eq!(verdict.final_commit, Some(commit));
    }

    fn inquiry(question: &str, facts: &str) -> Inquiry {
        let choice = |text: &str| Choice {
            text: text.parse().unwrap(),
            leads_to: "that word on the page".parse().unwrap(),
        };
        Inquiry {
            statement: Statement {
                question: question.parse().unwrap(),
                why_it_matters: prose("It is the first word a reader sees."),
                facts: prose(facts),
                choices: Choices::new(vec![choice("Hello"), choice("Hi")]).unwrap(),
            },
            so_far: Some(prose("The file is there.")),
        }
    }

    #[tokio::test]
    async fn a_question_is_explained_then_answered_and_another_plume_finishes_the_work() {
        let world = World::start();
        world.add("greeting", None).await;
        let (mut tawny, folder) = world.session("tawny").await;
        job(&mut tawny).await;
        std::fs::write(folder.join("greeting"), "to be named").unwrap();
        let first = inquiry("Hello or hi?", "The outcome names neither.");
        let asked = tawny.ask(first).await.unwrap();
        assert!(matches!(tawny.standing(), Standing::Asked { .. }));
        assert!(Box::pin(has_no_work(&world, "snowy")).await);

        let actions = BoardActions { api: &world.api };
        let person = "barn".parse().unwrap();
        let missing = "Who reads it?".parse().unwrap();
        let wanted = actions.request_context(&asked, &person, Some(&missing));
        wanted.await.unwrap();
        let questions = actions.questions().await.unwrap();
        assert_eq!((questions.open.len(), questions.unclear.len()), (0, 1));

        let (mut again, _folder) = world.session("tawny").await;
        let Whoami::Assigned(assignment) = again.whoami().await.unwrap() else {
            panic!("expected the item to explain");
        };
        let to_explain = assignment.item.card.to_explain.unwrap();
        assert!(to_explain.ends_with(&person, &Step::MoreWanted(Some(missing))));
        let guess = again.submit(prose("Hello, I guess."), None, None).await;
        assert!(matches!(guess, Err(SubmitWorkError::QuestionOpen { .. })));
        let second = inquiry("Which word greets children?", "Only children read it.");
        assert_eq!(again.ask(second).await.unwrap(), asked);
        assert!(Box::pin(has_no_work(&world, "snowy")).await);

        let waiting = actions.questions().await.unwrap().open;
        let choice = &waiting[0].question.statement().choices.as_slice()[0];
        let answer = choice.text.as_str().parse().unwrap();
        actions.answer(&asked, &person, &answer).await.unwrap();

        let (mut snowy, folder) = world.session("snowy").await;
        let Whoami::Assigned(assignment) = snowy.whoami().await.unwrap() else {
            panic!("expected the item");
        };
        assert_eq!(assignment.item.card.to_explain, None);
        let answered: &[Question] = &assignment.answered;
        assert!(answered[0].ends_with(&person, &Step::Answered(answer.clone())));
        assert_eq!(answered[0].later.len(), 3);
        let saved = std::fs::read(folder.join("greeting")).unwrap();
        assert_eq!(saved, b"to be named");
        std::fs::write(folder.join("greeting"), answer.as_str()).unwrap();
        git(&folder, &["commit", "-qam", "Greet"]);
        snowy
            .submit(prose("It says it."), None, None)
            .await
            .unwrap();
        let verification = world.checks_pass("greeting", "snowy").await;
        let (commit, greeting) = Box::pin(verify(&world, "barn", Verdict::Pass)).await;
        assert_eq!(greeting, "Hello");
        let verified = world.item(&verification).await.result.unwrap();
        assert_eq!(verified.final_commit, Some(commit));
        assert_eq!(world.item("greeting").await.questions, answered);
    }

    async fn build(world: &World, who: &str, text: &str) -> (Job, CommitId) {
        let (mut session, folder) = world.session(who).await;
        let job = job(&mut session).await;
        std::fs::write(folder.join("greeting"), text).unwrap();
        git(&folder, &["add", "."]);
        git(&folder, &["commit", "-qm", "Greet"]);
        session
            .submit(prose("It is there."), None, None)
            .await
            .unwrap();
        let commit = CommitId::parse(&git(&folder, &["rev-parse", "HEAD"])).unwrap();
        (job, commit)
    }

    async fn verify(world: &World, who: &str, verdict: Verdict) -> (CommitId, String) {
        let (mut session, folder) = world.session(who).await;
        let Job::Verify { commit, .. } = job(&mut session).await else {
            panic!("expected a review");
        };
        let greeting = std::fs::read_to_string(folder.join("greeting")).unwrap();
        let reasons = prose("The greeting is too short.");
        session.submit(reasons, Some(verdict), None).await.unwrap();
        assert!(matches!(session.standing(), Standing::Judged { .. }));
        (commit, greeting)
    }

    fn piece(raw: &str, needs: &[&str]) -> Draft {
        Draft {
            name: name(raw),
            title: Title::parse("A piece of the greeting").unwrap(),
            verifies: None,
            tags: Vec::new(),
            brief: Brief {
                outcome: Some(Outcome::parse("The piece exists.").unwrap()),
                repo: Some(RepoName::parse("greeter").unwrap()),
                checks: vec![CheckCommand::parse("true").unwrap()],
                ..Brief::default()
            },
            links: Links {
                needs: needs.iter().map(|need| name(need)).collect(),
                ..Links::default()
            },
            level: plumage_kernel::ItemLevel::Standard,
        }
    }

    async fn assigned(session: &mut Session) -> ItemName {
        match session.whoami().await.unwrap() {
            Whoami::Assigned(assignment) => assignment.item.card.name,
            other @ (Whoami::NoWork
            | Whoami::WorkspaceFailed(_)
            | Whoami::RemoteUnreachable(_)
            | Whoami::Done
            | Whoami::Chat(_)) => panic!("expected an item, got {other:?}"),
        }
    }

    async fn finish_piece(world: &World, builder: &str, verifier: &str, expected: &str) {
        let (mut built, folder) = world.session(builder).await;
        assert_eq!(assigned(&mut built).await, name(expected));
        std::fs::write(folder.join(expected), expected).unwrap();
        git(&folder, &["add", "."]);
        git(&folder, &["commit", "-qm", expected]);
        built
            .submit(prose("It is there."), None, None)
            .await
            .unwrap();
        let verification = world.checks_pass(expected, builder).await;
        let (mut checking, _folder) = world.session(verifier).await;
        assert_eq!(assigned(&mut checking).await, name(&verification));
        let verdict = checking.submit(prose("It is there."), Some(Verdict::Pass), None);
        verdict.await.unwrap();
    }

    #[tokio::test]
    async fn a_split_keeps_the_files_and_the_item_resumes_from_them_once_its_parts_are_done() {
        let world = World::start();
        world.add("greeting", None).await;
        let (mut tawny, folder) = world.session("tawny").await;
        job(&mut tawny).await;
        std::fs::write(folder.join("greeting"), "hel").unwrap();
        let division = Division {
            parts: vec![
                piece("greeting-word", &[]),
                piece("greeting-page", &["greeting-word"]),
            ],
            note: Handoff {
                done: prose("Started the word."),
                learned: None,
                left: Some(prose("Put the pieces together.")),
            },
        };
        let made = tawny.split(division).await.unwrap();
        assert_eq!(made, [name("greeting-word"), name("greeting-page")]);
        assert!(matches!(tawny.standing(), Standing::Split { .. }));
        let split = world.item("greeting").await;
        assert_eq!(split.card.state, CardState::Open);
        assert_eq!(split.progress.len(), 1);
        assert!(split.progress[0].branch.is_some());
        let first_part = world.item("greeting-word").await;
        assert_eq!(first_part.links.parent, Some(name("greeting")));

        Box::pin(finish_piece(&world, "snowy", "barn", "greeting-word")).await;
        Box::pin(finish_piece(&world, "owl", "wren", "greeting-page")).await;

        let (mut resumed, folder) = world.session("kite").await;
        assert!(matches!(
            job(&mut resumed).await,
            Job::Build {
                beginning: Beginning::Continued(_),
                ..
            }
        ));
        assert_eq!(std::fs::read(folder.join("greeting")).unwrap(), b"hel");
    }

    #[tokio::test]
    async fn a_split_item_whose_parts_reached_main_is_delivered_by_evidence_alone() {
        let world = World::start();
        world.add("greeting", None).await;
        let needs = Links {
            needs: vec![name("greeting")],
            ..Links::default()
        };
        world.add_linked("farewell", None, needs).await;
        let (mut tawny, _) = world.session("tawny").await;
        job(&mut tawny).await;
        let division = Division {
            parts: vec![
                piece("greeting-word", &[]),
                piece("greeting-page", &["greeting-word"]),
            ],
            note: Handoff {
                done: prose("Split it."),
                learned: None,
                left: Some(prose("Put the pieces together.")),
            },
        };
        tawny.split(division).await.unwrap();
        Box::pin(finish_piece(&world, "snowy", "barn", "greeting-word")).await;
        Box::pin(finish_piece(&world, "owl", "wren", "greeting-page")).await;

        let author = world.home.path().join("author");
        for part in ["greeting-word", "greeting-page"] {
            std::fs::write(author.join(part), part).unwrap();
        }
        git(&author, &["add", "."]);
        git(&author, &["commit", "-qm", "Merge the parts"]);
        git(&author, &["push", "-q", "../remote", "main"]);
        let tip = git(&world.home.path().join("remote"), &["rev-parse", "main"]);

        let (mut parent, folder) = world.session("kite").await;
        assert!(matches!(job(&mut parent).await, Job::Build { .. }));
        assert!(folder.join("greeting-page").exists());
        let refused = parent
            .submit_or_deliver(prose("Nothing left to do."), None, None, None)
            .await;
        assert!(matches!(refused, Err(SubmitWorkError::NothingChanged)));
        let evidence = prose("Both parts are on main, so the greeting exists.");
        parent
            .submit_or_deliver(prose("Delivered by its parts."), None, None, Some(evidence))
            .await
            .unwrap();
        let result = world.item("greeting").await.result.unwrap();
        assert_eq!(result.final_commit.unwrap().as_str(), tip);
        assert!(
            result
                .summary
                .as_str()
                .contains("Both parts are on main, so the greeting exists.")
        );

        let verification = world.checks_pass("greeting", "kite").await;
        assert_eq!(verification, "verify-greeting");
        let (mut checking, folder) = world.session("heron").await;
        let Job::Verify { commit, work, .. } = job(&mut checking).await else {
            panic!("expected a review");
        };
        assert_eq!(commit.as_str(), tip);
        assert!(folder.join("greeting-word").exists());
        assert!(
            work.result
                .unwrap()
                .summary
                .as_str()
                .contains("Both parts are on main")
        );
        checking
            .submit(prose("It is there."), Some(Verdict::Pass), None)
            .await
            .unwrap();

        assert!(matches!(
            world.item("greeting").await.card.state,
            CardState::Done { .. }
        ));
        let (mut next, _) = world.session("ibis").await;
        assert_eq!(assigned(&mut next).await, name("farewell"));
    }

    async fn has_no_work(world: &World, who: &str) -> bool {
        let (mut session, _) = world.session(who).await;
        matches!(session.whoami().await, Ok(Whoami::NoWork))
    }

    const ISSUE: &str = "https://github.com/acme/widgets/issues/7";

    fn tracked(body: &str) -> TrackedIssue {
        TrackedIssue {
            title: "Greeting".to_owned(),
            body: body.to_owned(),
            state: "open".to_owned(),
        }
    }

    fn found(body: &str) -> Vec<LinkedIssue> {
        vec![LinkedIssue {
            issue: IssueRef::parse(ISSUE).unwrap(),
            reading: IssueReading::Found(plumage_client_domain::IssueText {
                title: "Greeting".to_owned(),
                state: "open".to_owned(),
                body: body.to_owned(),
            }),
        }]
    }

    async fn given_issues(
        world: &World,
        who: &str,
        text: &str,
        verdict: Verdict,
    ) -> Vec<LinkedIssue> {
        let (mut session, folder) = world.session(who).await;
        let Whoami::Assigned(assignment) = session.whoami().await.unwrap() else {
            panic!("expected an item: {:?}", session.standing());
        };
        match assignment.job {
            Job::Build { .. } => {
                std::fs::write(folder.join("greeting"), text).unwrap();
                git(&folder, &["add", "."]);
                git(&folder, &["commit", "-qm", "Greet"]);
                session
                    .submit(prose("It is there."), None, None)
                    .await
                    .unwrap();
            }
            Job::Verify { .. } => {
                session
                    .submit(prose("Judged."), Some(verdict), None)
                    .await
                    .unwrap();
            }
        }
        assignment.issues
    }

    #[tokio::test]
    async fn a_decision_that_links_an_issue_gives_its_text_afresh_to_building_rework_and_checking()
    {
        let world = World::start();
        world
            .tracker
            .set_issue(IssueRef::parse(ISSUE).unwrap(), tracked("First wording."));
        let decided = Links {
            decision: Some(Line::parse(ISSUE).unwrap()),
            ..Links::default()
        };
        world.add_linked("greeting", None, decided).await;

        let built = Box::pin(given_issues(&world, "tawny", "hi", Verdict::Pass)).await;
        assert_eq!(built, found("First wording."));

        world
            .tracker
            .set_issue(IssueRef::parse(ISSUE).unwrap(), tracked("Edited wording."));
        world.checks_pass("greeting", "tawny").await;
        let checked = Box::pin(given_issues(&world, "tawny", "", Verdict::Fail)).await;
        assert_eq!(checked, found("Edited wording."));

        world
            .tracker
            .set_issue(IssueRef::parse(ISSUE).unwrap(), tracked("Reworded again."));
        let reworked = Box::pin(given_issues(&world, "tawny", "hi there", Verdict::Pass)).await;
        assert_eq!(reworked, found("Reworded again."));

        world
            .tracker
            .set_error(IssueRef::parse(ISSUE).unwrap(), TrackerError::NoAccess);
        world.checks_pass("greeting-rework-1", "tawny").await;
        let unread = Box::pin(given_issues(&world, "tawny", "", Verdict::Pass)).await;
        assert_eq!(
            unread,
            vec![LinkedIssue {
                issue: IssueRef::parse(ISSUE).unwrap(),
                reading: IssueReading::Unread(UnreadIssue::NoAccess),
            }]
        );
    }

    #[tokio::test]
    async fn an_issue_the_tracker_does_not_know_is_reported_and_the_work_goes_on() {
        let world = World::start();
        let decided = Links {
            decision: Some(Line::parse(ISSUE).unwrap()),
            ..Links::default()
        };
        world.add_linked("greeting", None, decided).await;

        let built = Box::pin(given_issues(&world, "tawny", "hi", Verdict::Pass)).await;

        assert_eq!(
            built[0].reading,
            IssueReading::Unread(UnreadIssue::NotFound)
        );
    }

    #[tokio::test]
    async fn failed_work_is_reworked_until_it_passes_and_only_then_frees_what_needs_it() {
        let world = World::start();
        world.add("greeting", None).await;
        let needs = Links {
            needs: vec![name("greeting")],
            ..Links::default()
        };
        world.add_linked("farewell", None, needs).await;

        let (_, failed) = Box::pin(build(&world, "tawny", "hi")).await;
        assert!(
            Box::pin(has_no_work(&world, "barn")).await,
            "there is nothing to verify before the checks are in"
        );
        world.checks_pass("greeting", "tawny").await;
        let reviewed = Box::pin(verify(&world, "tawny", Verdict::Fail)).await;
        assert_eq!(reviewed, (failed.clone(), "hi".to_owned()));

        let rework = world.item("greeting-rework-1").await;
        assert_eq!(rework.links.reworks, Some(name("greeting")));
        assert_eq!(
            rework.brief.outcome,
            world.item("greeting").await.brief.outcome
        );
        assert_eq!(
            rework.progress[0].learned,
            Some(prose("The greeting is too short."))
        );
        let (started, reworked) = Box::pin(build(&world, "tawny", "hi there")).await;
        let Job::Build { beginning, .. } = started else {
            panic!("expected a rework");
        };
        assert_eq!(beginning, Beginning::Reworking(failed));
        world.checks_pass("greeting-rework-1", "tawny").await;
        let reviewed = Box::pin(verify(&world, "tawny", Verdict::Pass)).await;
        assert_eq!(reviewed, (reworked, "hi there".to_owned()));

        let (mut tawny, _) = world.session("tawny").await;
        job(&mut tawny).await;
        assert!(matches!(
            world.item("farewell").await.card.state,
            CardState::Claimed { .. }
        ));
    }

    #[tokio::test]
    async fn a_lost_remote_keeps_the_item_and_the_work_goes_on_once_it_is_back() {
        let world = World::start();
        world.add("greeting", None).await;
        let (mut tawny, _) = world.session("tawny").await;
        let (remote, away) = (
            world.home.path().join("remote"),
            world.home.path().join("away"),
        );
        std::fs::rename(&remote, &away).unwrap();

        let answer = tawny.whoami().await.unwrap();

        assert_eq!(answer, Whoami::RemoteUnreachable(name("greeting")));
        assert!(matches!(
            tawny.standing(),
            Standing::RemoteUnreachable { .. }
        ));
        let item = world.item("greeting").await;
        assert!(matches!(item.card.state, CardState::Claimed { .. }));
        assert_eq!(item.progress, []);

        drop(tawny);
        std::fs::rename(&away, &remote).unwrap();
        let (mut tawny, _) = world.session("tawny").await;
        assert!(matches!(job(&mut tawny).await, Job::Build { .. }));
    }

    struct SharedBrain(Arc<InMemoryBrainStore<FixedClock>>);

    impl BrainStore for SharedBrain {
        async fn brain(
            &self,
        ) -> Result<plumage_backend_app::Brain, plumage_backend_app::BrainStoreError> {
            self.0.brain().await
        }

        async fn sync(
            &self,
        ) -> Result<plumage_backend_app::Freshness, plumage_backend_app::BrainStoreError> {
            self.0.sync().await
        }

        async fn write(
            &self,
            edit: &Edit,
        ) -> Result<plumage_backend_app::Written, plumage_backend_app::BrainStoreError> {
            self.0.write(edit).await
        }
    }

    async fn seed_stale_entries(brain: &InMemoryBrainStore<FixedClock>) {
        let merged = Merge {
            repo: RepoName::parse("greeter").unwrap(),
            changed_paths: vec![Line::parse("greeting").unwrap()],
        };
        let seed_author = Author {
            plume: PlumeName::parse("seed").unwrap(),
            item: name("seed"),
            model: Line::parse("test").unwrap(),
        };
        for (raw, kind, text) in [
            (
                "greeting-case",
                EntryKind::Lesson,
                "Greeting file is lowercase.",
            ),
            ("old-shout", EntryKind::Lesson, "Old greeting was shouty."),
            ("greeting-word", EntryKind::Feature, "Greeting says hi."),
        ] {
            let entry = Entry::write(EntryDraft {
                kind,
                text: prose(text),
                repos: vec![RepoName::parse("greeter").unwrap()],
                paths: vec![Line::parse("greeting").unwrap()],
                tags: vec![Tag::parse("greet").unwrap()],
                links: Vec::new(),
                confirmed_by: Some(CommitId::parse(&"a".repeat(40)).unwrap()),
            })
            .unwrap()
            .after_merge(&merged);
            brain
                .write(&Edit {
                    name: EntryName::parse(raw).unwrap(),
                    base: None,
                    entry,
                    author: seed_author.clone(),
                })
                .await
                .unwrap();
        }
    }

    fn test_workspaces(home: &TempDir) -> GitWorkspaces {
        GitWorkspaces::new(
            &home.path().join("data"),
            Identity {
                name: "Test".to_owned(),
                email: "test@localhost".to_owned(),
            },
            Limits::default(),
        )
        .unwrap()
    }

    async fn start_brain_world() -> (GrpcBoardApi, TempDir) {
        let incoming = TcpIncoming::bind("127.0.0.1:0".parse().unwrap()).unwrap();
        let api = GrpcBoardApi::new(&format!("http://{}", incoming.local_addr().unwrap())).unwrap();
        let brain = Arc::new(InMemoryBrainStore::new(FixedClock::at(UnixMillis::new(
            1_000_000,
        ))));
        seed_stale_entries(&brain).await;
        tokio::spawn(plumage_server::serve_with_brain(
            incoming,
            InMemoryItemStore::new(),
            FixedClock::at(UnixMillis::new(1_000_000)),
            plumage_server::UnconfiguredTracker,
            ClaimLimits {
                lease: Lease {
                    ttl: Duration::from_secs(60),
                },
                pause: PauseLimit::default(),
            },
            DefaultChecks::default(),
            plumage_server::BrainServices {
                store: SharedBrain(Arc::clone(&brain)),
                embedder: ConceptEmbedder::new(&[&["greeting", "welcome", "salutation"]]),
                vectors: InMemoryVectorCache::default(),
            },
        ));
        let home = tempfile::tempdir().unwrap();
        git(
            home.path(),
            &["init", "-q", "--bare", "-b", "main", "remote"],
        );
        git(home.path(), &["init", "-q", "-b", "main", "author"]);
        let author_dir = home.path().join("author");
        std::fs::write(author_dir.join("readme"), "hello\n").unwrap();
        git(&author_dir, &["add", "."]);
        git(&author_dir, &["commit", "-qm", "Start"]);
        git(&author_dir, &["push", "-q", "../remote", "main"]);

        let draft = Draft {
            name: name("greeting"),
            title: Title::parse("Write the greeting").unwrap(),
            verifies: None,
            tags: vec![Tag::parse("greet").unwrap()],
            brief: Brief {
                outcome: Some(Outcome::parse("greeting holds hello.").unwrap()),
                repo: Some(RepoName::parse("greeter").unwrap()),
                paths: vec![Line::parse("greeting").unwrap()],
                ..Brief::default()
            },
            links: Links::default(),
            level: plumage_kernel::ItemLevel::Standard,
        };
        api.add(&draft).await.unwrap();
        (api, home)
    }

    fn brain_seat(source: &RepoSource, who: &str) -> Seat {
        Seat {
            plume: PlumeName::parse(who).unwrap(),
            tags: Vec::new(),
            repo: source.clone(),
            repos: vec![source.clone()],
            craft: None,
            model: Some(Line::parse("gemini").unwrap()),
        }
    }

    #[tokio::test]
    async fn plumes_read_and_update_the_brain_over_grpc() {
        let (api, home) = start_brain_world().await;
        let workspaces = test_workspaces(&home);
        let source = RepoSource {
            name: RepoName::parse("greeter").unwrap(),
            remote: RemoteAddress::new(home.path().join("remote").to_str().unwrap()),
            checks: Vec::new(),
        };
        let seat = |who: &str| brain_seat(&source, who);

        let mut builder = AgentSession::open(api.clone(), workspaces.clone(), seat("tawny"))
            .await
            .unwrap();
        let brief = Box::pin(builder.answer(AgentCall::Whoami)).await;
        assert!(!brief.failed, "{}", brief.text);
        assert!(
            brief
                .text
                .contains("greeting-case (lesson) [STALE] [touches this item's paths]")
                && brief.text.contains("old-shout (lesson) [STALE]")
                && brief.text.contains("greeting-word (feature) [STALE]"),
            "{}",
            brief.text
        );
        let recalling = builder.answer(AgentCall::Recall {
            query: prose("salutation"),
            limit: 5,
        });
        let recalled = Box::pin(recalling).await;
        assert!(!recalled.failed && recalled.text.contains("greeting-case"));
        std::fs::write(builder.folder().join("greeting"), "hello\n").unwrap();
        git(builder.folder(), &["add", "."]);
        git(builder.folder(), &["commit", "-qm", "Greet"]);

        for call in [
            AgentCall::ConfirmEntry {
                name: EntryName::parse("greeting-case").unwrap(),
                confirmed_by: None,
            },
            AgentCall::RetireEntry {
                name: EntryName::parse("old-shout").unwrap(),
                confirmed_by: None,
            },
            AgentCall::Learn(BrainLearn {
                name: EntryName::parse("greeting-word").unwrap(),
                kind: EntryKind::Feature,
                text: prose("Greeting says hello."),
                repos: Vec::new(),
                paths: vec![Line::parse("greeting").unwrap()],
                tags: vec![Tag::parse("greet").unwrap()],
                links: Vec::new(),
                confirmed_by: None,
            }),
        ] {
            assert!(!Box::pin(builder.answer(call)).await.failed);
        }
        builder
            .submit(prose("Greeting written and brain updated."), None, None)
            .await
            .unwrap();
        BoardActions { api: &api }
            .report_checks_by_hand(&name("greeting"), &PlumeName::parse("tawny").unwrap(), &[])
            .await
            .unwrap();

        let mut verifier = AgentSession::open(api.clone(), workspaces.clone(), seat("snowy"))
            .await
            .unwrap();
        let vbrief = Box::pin(verifier.answer(AgentCall::Whoami)).await;
        assert!(
            !vbrief.failed
                && vbrief.text.contains("Greeting says hello.")
                && !vbrief.text.contains("[STALE]")
                && !vbrief.text.contains("old-shout"),
            "{}",
            vbrief.text
        );
    }
}
