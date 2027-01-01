#[cfg(test)]
mod roost {
    mod checks;
    mod cleaning;
    mod identity;
    mod intake;
    mod limit;
    mod merging;
    mod observed;
    mod overlap;
    mod pause;
    mod pull_request;
    mod pull_watch;
    mod releasing;
    mod removal;
    mod repos;
    mod suspended;
    mod waiting;
    mod watch;

    use std::future::{Future, poll_fn};
    use std::panic::{AssertUnwindSafe, catch_unwind};
    use std::path::PathBuf;
    use std::pin::{Pin, pin};
    use std::task::Poll;
    use std::time::Duration;

    use futures_executor::block_on;
    use plumage_client_app::{
        AdmitError, AgentCall, BoardApi, BoardApiError, ClaimAction, Clock, Doing, Draft, Duty,
        Handoff, HarnessEvent, Keeper, LoadRecordError, PlumeRecord, PlumeSetup, PlumeStatus,
        PrepareError, REMOTE_CUT_OFF, RemoteAddress, Removed, RepoSource, ResumeError, Role, Roost,
        RoostControlError, RoostPorts, SaveError, SaveRecordError, StartSessionError,
        StopSessionError, Submission, ToolCall, ToolKind, ToolStatus, Toolchain, TurnEnd,
        UnsavedWork,
    };
    use plumage_client_domain::{Brief, CardState, ItemDetail, Links};
    use plumage_client_testing::workspace_contract::{DEFAULT_BRANCH, Hands};
    use plumage_client_testing::{
        FakeAgent, FakeCheck, FakeEnding, FakeRecords, FakeRoostPorts, FakeStep, InjectedFault,
        Kill, Killed, login_needed, records_contract,
    };
    use plumage_kernel::{
        Fault, ItemName, PlumeName, Prose, ReleaseReason, RepoName, Title, TokenUsage, Verdict,
    };

    const SECOND: Duration = Duration::from_secs(1);
    const MINUTE: Duration = Duration::from_mins(1);
    const HOUR: Duration = Duration::from_hours(1);

    fn name(raw: &str) -> ItemName {
        ItemName::parse(raw).unwrap()
    }

    fn plume(raw: &str) -> PlumeName {
        PlumeName::parse(raw).unwrap()
    }

    fn prose(raw: &str) -> Prose {
        Prose::parse(raw).unwrap()
    }

    fn repo() -> RepoName {
        RepoName::parse("plumage").unwrap()
    }

    fn unreachable() -> BoardApiError {
        BoardApiError::Unreachable(Fault::new(InjectedFault))
    }

    fn setup(who: &str) -> PlumeSetup {
        PlumeSetup {
            effort: None,
            plume: plume(who),
            harness: "fake".to_owned(),
            model: Some("small".to_owned()),
            tags: Vec::new(),
            role: Role::Builder,
        }
    }

    fn source() -> RepoSource {
        RepoSource {
            name: repo(),
            remote: RemoteAddress::new("fake"),
            checks: Vec::new(),
        }
    }

    const WHOAMI: FakeStep = FakeStep::Call(AgentCall::Whoami);

    fn submit() -> FakeStep {
        FakeStep::Call(AgentCall::Submit {
            summary: prose("Done."),
            verdict: None,
            commit: Some("feat: finish it".parse().unwrap()),
            evidence: None,
            points: Vec::new(),
            results: None,
        })
    }

    fn agent(steps: impl IntoIterator<Item = FakeStep>) -> FakeAgent {
        FakeAgent {
            steps: steps.into_iter().collect(),
            ending: FakeEnding::Ends(TurnEnd::Finished),
        }
    }

    fn endless(steps: impl IntoIterator<Item = FakeStep>) -> FakeAgent {
        FakeAgent {
            ending: FakeEnding::WaitsForCancel,
            ..agent(steps)
        }
    }

    fn builder() -> FakeAgent {
        agent([WHOAMI, FakeStep::Write("feature", "done"), submit()])
    }

    fn tool(status: ToolStatus) -> FakeStep {
        FakeStep::Event(HarnessEvent::ToolUpdated(ToolCall {
            id: "build".to_owned(),
            title: "just test".to_owned(),
            kind: ToolKind::Execute,
            status,
            output: String::new(),
        }))
    }

    fn say(text: &str) -> FakeStep {
        FakeStep::Event(HarnessEvent::Text(text.to_owned()))
    }

    async fn both<A: Future, B: Future>(a: A, b: B) -> (A::Output, B::Output) {
        let (mut a, mut b) = (pin!(a), pin!(b));
        let (mut left, mut right) = (None, None);
        poll_fn(|context| {
            if left.is_none()
                && let Poll::Ready(output) = a.as_mut().poll(context)
            {
                left = Some(output);
            }
            if right.is_none()
                && let Poll::Ready(output) = b.as_mut().poll(context)
            {
                right = Some(output);
            }
            if left.is_some() && right.is_some() {
                Poll::Ready(())
            } else {
                Poll::Pending
            }
        })
        .await;
        (left.unwrap(), right.unwrap())
    }

    async fn keep(keepers: Vec<Keeper<FakeRoostPorts>>) {
        let mut running: Vec<Pin<Box<dyn Future<Output = ()>>>> = keepers
            .into_iter()
            .map(|keeper| Box::pin(keeper.run()) as Pin<Box<dyn Future<Output = ()>>>)
            .collect();
        poll_fn(|context| {
            running.retain_mut(|keeper| keeper.as_mut().poll(context).is_pending());
            if running.is_empty() {
                Poll::Ready(())
            } else {
                Poll::Pending
            }
        })
        .await;
    }

    struct World(FakeRoostPorts);

    impl World {
        fn new() -> Self {
            let world = Self(FakeRoostPorts::default());
            world
                .0
                .workspaces
                .push_from_elsewhere(&repo(), DEFAULT_BRANCH, "readme", "hello")
                .unwrap();
            world.knows("tawny");
            world
        }

        fn with_item(raw: &str) -> Self {
            let world = Self::new();
            world.add(raw);
            world
        }

        fn knows(&self, who: &str) {
            let (roost, _) = block_on(Roost::open(self.0.clone())).unwrap();
            roost.add(&setup(who), Some(&source())).unwrap();
        }

        fn add(&self, raw: &str) {
            self.add_verification(raw, None);
        }

        fn add_checked(&self, raw: &str, checks: &[&str]) {
            self.add_item(raw, None, checks);
        }

        fn add_verification(&self, raw: &str, verifies: Option<&str>) {
            self.add_item(raw, verifies, &[]);
        }

        fn add_item(&self, raw: &str, verifies: Option<&str>, checks: &[&str]) {
            self.add_leveled(raw, verifies, checks, plumage_kernel::ItemLevel::Standard);
        }

        fn add_leveled(
            &self,
            raw: &str,
            verifies: Option<&str>,
            checks: &[&str],
            level: plumage_kernel::ItemLevel,
        ) {
            let draft = Draft {
                name: name(raw),
                title: Title::parse("Rotate plume tokens daily").unwrap(),
                verifies: verifies.map(name),
                level,
                tags: Vec::new(),
                brief: Brief {
                    outcome: Some("It works.".parse().unwrap()),
                    repo: Some(repo()),
                    checks: checks.iter().map(|check| check.parse().unwrap()).collect(),
                    ..Brief::default()
                },
                links: Links::default(),
            };
            block_on(self.0.board.add(&draft)).unwrap();
        }

        fn item(&self, raw: &str) -> ItemDetail {
            block_on(self.0.board.detail(&name(raw))).unwrap()
        }

        fn is_held(&self, raw: &str, who: &str) -> bool {
            matches!(self.item(raw).card.state, CardState::Claimed { plume: by, .. } if by == plume(who))
        }

        fn is_done(&self, raw: &str) -> bool {
            matches!(self.item(raw).card.state, CardState::Done { .. })
        }

        fn has_finished(&self, raw: &str, doing: &Doing) {
            self.0.board.answer_after(Duration::ZERO);
            assert!(self.is_done(raw), "{:?}", self.item(raw).card.state);
            assert_eq!(*doing, Doing::Idle);
            assert_eq!(self.record().duty, Duty::Free);
        }

        fn record(&self) -> PlumeRecord {
            self.0.records.get(&plume("tawny")).unwrap()
        }

        fn sessions(&self) -> usize {
            self.0.harnesses.launches().len()
        }

        fn count(&self, call: &str) -> usize {
            let board = self.0.board.calls();
            let files = self.0.workspaces.calls();
            board
                .iter()
                .chain(&files)
                .filter(|one| **one == call)
                .count()
        }

        fn while_running<T>(&self, person: impl AsyncFnOnce(&Roost<FakeRoostPorts>) -> T) -> T {
            let outcome = self.0.clock.run(async {
                let (roost, keepers) = Roost::open(self.0.clone()).await.unwrap();
                let person = async {
                    let outcome = person(&roost).await;
                    roost.stop();
                    outcome
                };
                both(keep(keepers), person).await.1
            });
            assert_eq!(self.0.harnesses.running(), 0);
            outcome.unwrap()
        }

        async fn wait(&self, duration: Duration) {
            self.0.clock.sleep(duration).await;
        }

        async fn give_to_barn(&self, raw: &str) {
            let (item, barn) = (name(raw), plume("barn"));
            self.0.board.claim(&item, &barn).await.unwrap();
            let pause = ClaimAction::Pause;
            self.0.board.act(&item, &barn, pause).await.unwrap();
        }

        fn chat_notices_after(&self, waits: &[Duration]) -> Vec<Option<&'static str>> {
            let clock = self.0.clock.clone();
            let seen = clock.run(async {
                let (roost, keepers) = Roost::open(self.0.clone()).await.unwrap();
                let person = async {
                    let mut seen = Vec::new();
                    for wait in waits {
                        clock.sleep(*wait).await;
                        seen.push(roost.status().chat_notice());
                    }
                    roost.stop();
                    seen
                };
                both(both(keep(keepers), roost.watcher().run()), person)
                    .await
                    .1
            });
            seen.unwrap()
        }

        fn doing_after(&self, duration: Duration) -> PlumeStatus {
            self.during(duration, |_| {})
        }

        fn during(
            &self,
            duration: Duration,
            midway: impl FnOnce(&Roost<FakeRoostPorts>),
        ) -> PlumeStatus {
            let clock = self.0.clock.clone();
            let status = clock.run(async {
                let (roost, keepers) = Roost::open(self.0.clone()).await.unwrap();
                let person = async {
                    clock.sleep(duration / 2).await;
                    midway(&roost);
                    clock.sleep(duration / 2).await;
                    let status = roost.status().plumes.remove(0);
                    roost.stop();
                    status
                };
                both(keep(keepers), person).await.1
            });
            assert_eq!(self.0.harnesses.running(), 0);
            assert_eq!(self.record().session, None);
            status.unwrap()
        }
    }

    fn doing(roost: &Roost<FakeRoostPorts>) -> Doing {
        roost.status().plumes.remove(0).doing
    }

    fn held_because(status: &PlumeStatus) -> &str {
        let Doing::Held { why, .. } = &status.doing else {
            panic!("expected trouble, got {status:?}");
        };
        why
    }

    fn faulty_because(status: &PlumeStatus) -> &str {
        let Doing::Faulty { why } = &status.doing else {
            panic!("expected a fault, got {status:?}");
        };
        why
    }

    #[test]
    fn the_fake_records_keep_the_contract() {
        assert_eq!(records_contract::run(&FakeRecords::new()), Ok(()));
    }

    #[test]
    fn without_work_no_harness_starts_and_asking_slows_down() {
        let world = World::new();
        let status = world.doing_after(HOUR);
        assert_eq!(status.doing, Doing::Idle);
        assert_eq!(world.sessions(), 0);
        let asked = world.count("assign_item");
        assert!((100..=130).contains(&asked), "asked {asked} times");
        assert_eq!(world.count("open"), 0);
    }

    #[test]
    fn work_is_done_in_one_session_for_each_item() {
        let world = World::with_item("a");
        world.add("b");
        world.0.harnesses.every_agent(builder());

        let status = world.doing_after(HOUR);

        world.has_finished("a", &status.doing);
        world.has_finished("b", &status.doing);
        assert_eq!((world.sessions(), world.0.board.submissions()), (2, 2));
        let launch = &world.0.harnesses.launches()[0];
        assert_eq!(launch.model.as_deref(), Some("sonnet"));
        assert_eq!(
            world.0.harnesses.prompts(),
            ["You are a plume. Call `whoami` and follow what it returns."; 2]
        );
        assert_eq!(
            status.notices,
            Vec::<String>::new(),
            "submitted work is not a leftover"
        );
    }

    #[test]
    fn each_level_starts_on_its_own_model_and_skips_harnesses_that_are_not_installed() {
        use plumage_kernel::ItemLevel;
        let world = World::new();
        world.add_leveled("a", None, &[], ItemLevel::Light);
        world.0.harnesses.every_agent(builder());
        world.doing_after(HOUR);
        let first = world.0.harnesses.launches()[0].clone();
        assert_eq!(first.harness.name, "claude");
        assert_eq!(first.model.as_deref(), Some("haiku"));

        let world = World::new();
        world
            .0
            .harnesses
            .install_only(&["fake", "antigravity", "codex"]);
        world.add_leveled("a", None, &[], ItemLevel::Deep);
        world.add_leveled("b", None, &[], ItemLevel::Standard);
        world.0.harnesses.every_agent(builder());
        world.doing_after(HOUR);
        let names: Vec<_> = world
            .0
            .harnesses
            .launches()
            .iter()
            .map(|launch| launch.harness.name.clone())
            .collect();
        assert_eq!(names.len(), 2);
        assert!(names.contains(&"codex".to_owned()));
        assert!(names.contains(&"antigravity".to_owned()));

        let world = World::new();
        world.0.harnesses.install_only(&["codex"]);
        world.add("a");
        world.0.harnesses.every_agent(builder());
        world.doing_after(HOUR);
        assert_eq!(world.0.harnesses.launches()[0].harness.name, "codex");
    }

    fn built_on_claude(world: &World) {
        let workspaces = &world.0.workspaces;
        let commit = workspaces
            .push_from_elsewhere(&repo(), DEFAULT_BRANCH, "feature", "done")
            .unwrap();
        let barn = plume("barn");
        let submission = Submission {
            summary: prose("Done."),
            final_commit: Some(commit),
        };
        block_on(world.0.board.claim(&name("a"), &barn)).unwrap();
        block_on(world.0.board.submit(&name("a"), &barn, &submission)).unwrap();
        let built = plumage_client_app::RunReport {
            session: "built".to_owned(),
            started_at: plumage_kernel::UnixMillis::new(1),
            ended_at: plumage_kernel::UnixMillis::new(2),
            harness: "claude".to_owned(),
            model: Some("sonnet".to_owned()),
            tokens: None,
        };
        block_on(world.0.board.report_usage(&name("a"), &barn, &built)).unwrap();
        world.0.board.finish(&name("a"));
        world.add_verification("verify-a", Some("a"));
    }

    #[test]
    fn a_verification_runs_on_a_harness_that_did_not_build_the_work_if_one_works() {
        let world = World::with_item("a");
        built_on_claude(&world);
        world.0.harnesses.every_agent(builder());

        world.doing_after(HOUR);

        let launches = world.0.harnesses.launches();
        let names: Vec<_> = launches
            .iter()
            .map(|one| one.harness.name.as_str())
            .collect();
        assert!(names.contains(&"antigravity"), "{names:?}");
        assert!(!names.contains(&"claude"), "{names:?}");
    }

    #[test]
    fn a_verification_always_starts_a_fresh_session() {
        let world = World::with_item("a");
        built_on_claude(&world);
        world.0.harnesses.every_agent(builder());
        let mut record = world.record();
        record.conversation = Some(plumage_client_app::Conversation {
            session: plumage_client_app::SessionId::new("earlier"),
            item: name("verify-a"),
            submitted: false,
        });
        plumage_client_app::PlumeRecords::store(&world.0.records, &record).unwrap();

        world.doing_after(HOUR);

        let launches = world.0.harnesses.launches();
        assert_ne!(launches.len(), 0);
        assert!(launches.iter().all(|one| one.resume.is_none()));
    }

    #[test]
    fn a_verification_of_a_rework_avoids_the_harness_that_built_the_first_attempt() {
        let world = World::with_item("a");
        built_on_claude(&world);
        let draft = Draft {
            name: name("a-rework-1"),
            title: Title::parse("Rotate plume tokens daily").unwrap(),
            verifies: None,
            level: plumage_kernel::ItemLevel::Standard,
            tags: Vec::new(),
            brief: Brief {
                outcome: Some("It works.".parse().unwrap()),
                repo: Some(repo()),
                ..Brief::default()
            },
            links: Links {
                reworks: Some(name("a")),
                ..Links::default()
            },
        };
        block_on(world.0.board.add(&draft)).unwrap();
        let barn = plume("barn");
        let commit = world
            .0
            .workspaces
            .push_from_elsewhere(&repo(), DEFAULT_BRANCH, "again", "done")
            .unwrap();
        block_on(world.0.board.claim(&name("a-rework-1"), &barn)).unwrap();
        let submission = Submission {
            summary: prose("Done."),
            final_commit: Some(commit),
        };
        block_on(
            world
                .0
                .board
                .submit(&name("a-rework-1"), &barn, &submission),
        )
        .unwrap();
        let built = plumage_client_app::RunReport {
            session: "again".to_owned(),
            started_at: plumage_kernel::UnixMillis::new(2),
            ended_at: plumage_kernel::UnixMillis::new(2),
            harness: "codex".to_owned(),
            model: None,
            tokens: None,
        };
        block_on(
            world
                .0
                .board
                .report_usage(&name("a-rework-1"), &barn, &built),
        )
        .unwrap();
        world.0.board.finish(&name("a-rework-1"));
        world.add_verification("verify-a-rework-1", Some("a-rework-1"));
        world.0.harnesses.every_agent(builder());

        world.doing_after(HOUR);

        let launches = world.0.harnesses.launches();
        let names: Vec<_> = launches
            .iter()
            .filter(|one| !one.builds)
            .map(|one| one.harness.name.as_str())
            .collect();
        assert!(names.contains(&"antigravity"), "{names:?}");
        assert!(
            !names.contains(&"claude") && !names.contains(&"codex"),
            "{names:?}"
        );
    }

    fn harnesses_run(world: &World) -> Vec<String> {
        let launches = world.0.harnesses.launches();
        launches.into_iter().map(|one| one.harness.name).collect()
    }

    fn judges() -> FakeAgent {
        let verdict = FakeStep::Call(AgentCall::Submit {
            summary: prose("Seen it."),
            verdict: Some(Verdict::Pass),
            commit: None,
            evidence: None,
            points: Vec::new(),
            results: None,
        });
        agent([WHOAMI, verdict])
    }

    fn is_verified(world: &World) -> bool {
        matches!(
            world.item("verify-a").card.state,
            CardState::Done {
                verdict: Some(Verdict::Pass),
                ..
            }
        )
    }

    #[test]
    fn one_provider_is_enough_to_verify_what_it_built_in_a_fresh_session() {
        let world = World::with_item("a");
        built_on_claude(&world);
        world.0.harnesses.install_only(&["claude"]);
        world.0.harnesses.every_agent(judges());

        let status = world.doing_after(HOUR);

        assert!(is_verified(&world), "{status:?}");
        assert_eq!(harnesses_run(&world), ["claude"]);
        assert_eq!(world.0.harnesses.launches()[0].resume, None);
    }

    #[test]
    fn a_verification_leaves_a_harness_that_is_logged_out_for_one_that_works() {
        let world = World::with_item("a");
        built_on_claude(&world);
        world.0.harnesses.log_out_of(&["antigravity"]);
        world.0.harnesses.every_agent(judges());

        let status = world.doing_after(SECOND * 30);

        assert!(is_verified(&world), "{status:?}");
        assert_eq!(harnesses_run(&world), ["antigravity", "codex"]);
        assert_eq!(status.notices.len(), 1);
        assert!(
            status.notices[0].contains("log in to antigravity"),
            "{status:?}"
        );
    }

    #[test]
    fn with_every_other_provider_logged_out_the_builders_harness_verifies() {
        let world = World::with_item("a");
        built_on_claude(&world);
        world.0.harnesses.log_out_of(&["antigravity", "codex"]);
        world.0.harnesses.every_agent(judges());

        let status = world.doing_after(MINUTE);

        assert!(is_verified(&world), "{status:?}");
        assert_eq!(harnesses_run(&world), ["antigravity", "codex", "claude"]);
    }

    #[test]
    fn a_verification_moves_on_from_a_harness_at_its_usage_limit() {
        let world = World::with_item("a");
        built_on_claude(&world);
        world.0.harnesses.install_only(&["claude", "antigravity"]);
        world.0.harnesses.next_agent(FakeAgent {
            ending: FakeEnding::UsageLimit("Individual quota reached. Resets in 20h.".to_owned()),
            ..agent([WHOAMI])
        });
        world.0.harnesses.every_agent(judges());

        let status = world.doing_after(HOUR);

        assert!(is_verified(&world), "{status:?}");
        assert_eq!(harnesses_run(&world), ["antigravity", "claude"]);
    }

    #[test]
    fn a_harness_that_never_responds_is_left_for_another() {
        let world = World::with_item("a");
        world.0.harnesses.next_agent(endless([]));
        world.0.harnesses.every_agent(builder());

        let status = world.doing_after(MINUTE * 30);

        world.has_finished("a", &status.doing);
        assert_eq!(harnesses_run(&world), ["claude", "antigravity"]);
        assert_eq!(world.record().tally.never_asked, 0);
    }

    #[test]
    fn a_harness_set_aside_is_left_alone_by_later_work_and_used_again_when_it_works() {
        let world = World::with_item("a");
        world.0.harnesses.log_out_of(&["claude"]);
        world.0.harnesses.every_agent(builder());
        let harnesses = world.0.harnesses.clone();
        world.during(MINUTE * 2, |_| {
            world.add("b");
            harnesses.log_out_of(&[]);
        });
        assert_eq!(
            harnesses_run(&world),
            ["claude", "antigravity", "antigravity"]
        );
        assert_eq!(world.record().notices.len(), 1);

        world.add("c");
        let status = world.doing_after(MINUTE);

        assert_eq!(harnesses_run(&world).last().unwrap(), "claude");
        assert_eq!(status.notices, Vec::<String>::new());
    }

    #[test]
    fn with_every_provider_logged_out_the_plume_waits_and_carries_on_after_a_login() {
        let world = World::with_item("a");
        let all = ["claude", "antigravity", "codex"];
        world.0.harnesses.log_out_of(&all);
        world.0.harnesses.every_agent(builder());
        let harnesses = world.0.harnesses.clone();

        let status = world.during(HOUR, |roost| {
            assert!(held_because(&roost.status().plumes[0]).contains("log in to"));
            harnesses.log_out_of(&[]);
        });

        world.has_finished("a", &status.doing);
        assert_eq!(world.count("release"), 0);
        assert_eq!(world.record().tally.broken_off, 0);
    }

    #[test]
    fn a_session_tells_the_board_what_its_harness_reported_for_the_item() {
        let world = World::with_item("a");
        world.0.harnesses.every_agent(builder());
        world.0.harnesses.reports_usage(TokenUsage {
            input: 10,
            output: 20,
            cache_read: 30,
            cache_write: 0,
        });

        world.doing_after(HOUR);

        let reports = world.0.board.usage_reports();
        assert_eq!(reports.len(), 1);
        let (item, who, run) = &reports[0];
        assert_eq!((item, who), (&name("a"), &plume("tawny")));
        assert_eq!(run.harness, world.0.harnesses.launches()[0].harness.name);
        assert_eq!(run.model.as_deref(), Some("sonnet"));
        assert_eq!(run.tokens.map(|used| used.output), Some(20));
    }

    #[test]
    fn a_harness_that_reports_no_tokens_is_reported_as_having_reported_none() {
        let world = World::with_item("a");
        world.0.harnesses.every_agent(builder());

        world.doing_after(HOUR);

        let reports = world.0.board.usage_reports();
        assert_eq!(reports.len(), 1);
        assert_eq!(reports[0].2.tokens, None);
    }

    #[test]
    fn a_verifier_that_gave_its_verdict_is_free_for_other_work() {
        for verdict in [Verdict::Pass, Verdict::Fail] {
            let world = World::with_item("a");
            let workspaces = &world.0.workspaces;
            let commit = workspaces
                .push_from_elsewhere(&repo(), DEFAULT_BRANCH, "feature", "done")
                .unwrap();
            let barn = plume("barn");
            let submission = Submission {
                summary: prose("Done."),
                final_commit: Some(commit),
            };
            block_on(world.0.board.claim(&name("a"), &barn)).unwrap();
            block_on(world.0.board.submit(&name("a"), &barn, &submission)).unwrap();
            world.0.board.finish(&name("a"));
            world.add_verification("verify-a", Some("a"));
            let judge = FakeStep::Call(AgentCall::Submit {
                summary: prose("Seen it."),
                verdict: Some(verdict),
                commit: None,
                evidence: None,
                points: Vec::new(),
                results: None,
            });
            world.0.harnesses.next_agent(agent([WHOAMI, judge]));
            world.0.harnesses.next_agent(agent([
                WHOAMI,
                FakeStep::Write("other", "done"),
                submit(),
            ]));

            let status = world.doing_after(MINUTE);

            assert_eq!(status.doing, Doing::Idle);
            assert_eq!(world.record().duty, Duty::Free);
            assert_eq!(world.count("judge"), 1);
            assert!(
                matches!(world.item("verify-a").card.state, CardState::Done { verdict: Some(given), .. } if given == verdict)
            );

            world.add("b");
            let status = world.doing_after(HOUR);
            world.has_finished("b", &status.doing);
            assert_eq!(world.sessions(), 2);
            let builds: Vec<bool> = world
                .0
                .harnesses
                .launches()
                .iter()
                .map(|launch| launch.builds)
                .collect();
            assert_eq!(builds, [false, true], "only the builder may commit");
        }
    }

    #[test]
    fn an_item_the_agent_releases_is_behind_the_plume() {
        let world = World::with_item("a");
        let release = FakeStep::Call(AgentCall::Release {
            why: prose("Too hard."),
            base_missing: false,
        });
        world.0.harnesses.every_agent(agent([WHOAMI, release]));
        let status = world.doing_after(HOUR);
        assert_eq!(status.doing, Doing::Idle);
        assert_eq!(world.sessions(), 1);
        assert_eq!(world.item("a").card.state, CardState::Open);
    }

    #[test]
    fn a_session_whose_item_is_behind_it_is_stopped_if_it_does_not_end() {
        let world = World::with_item("a");
        world.0.harnesses.every_agent(endless([
            WHOAMI,
            FakeStep::Write("feature", "done"),
            submit(),
        ]));
        let status = world.doing_after(MINUTE);
        world.has_finished("a", &status.doing);
        assert_eq!(world.0.harnesses.running(), 0);
    }

    #[test]
    fn a_claim_is_renewed_for_as_long_as_the_agent_is_active() {
        let world = World::with_item("a");
        let steps = (0..100).flat_map(|_| [FakeStep::Wait(MINUTE), say("thinking")]);
        let steps = [WHOAMI, FakeStep::Write("feature", "done")]
            .into_iter()
            .chain(steps)
            .chain([submit()]);
        world.0.harnesses.every_agent(agent(steps));
        let status = world.during(HOUR * 3, |roost| {
            assert_eq!(
                roost.status().plumes[0].doing,
                Doing::Working { item: name("a") }
            );
        });
        world.has_finished("a", &status.doing);
        assert_eq!(world.sessions(), 1);
    }

    #[test]
    fn a_long_build_is_not_a_hang_but_silence_is() {
        let world = World::with_item("a");
        world.0.harnesses.next_agent(agent([
            WHOAMI,
            tool(ToolStatus::Running),
            FakeStep::Wait(MINUTE * 55),
            tool(ToolStatus::Succeeded),
            FakeStep::Write("draft", "half"),
            FakeStep::Wait(HOUR),
        ]));
        world.0.harnesses.next_agent(builder());

        world.during(HOUR * 3, |roost| {
            assert_eq!(roost.status().plumes[0].doing, Doing::Idle);
        });

        assert_eq!(world.sessions(), 2);
        let folder = &world.0.harnesses.launches()[0].workspace;
        assert_eq!(
            world.0.workspaces.read(folder, "draft").as_deref(),
            Some("half"),
            "the second session carried on in the same files"
        );
        assert_eq!(world.count("prepare"), 1);
    }

    #[test]
    fn a_silent_session_lets_its_claim_lapse() {
        let world = World::with_item("a");
        world.0.harnesses.every_agent(endless([WHOAMI]));
        world
            .0
            .harnesses
            .fail_next_stop(StopSessionError::StillRunning(vec![7]));
        let clock = world.0.clock.clone();
        clock.run(async {
            let (roost, keepers) = Roost::open(world.0.clone()).await.unwrap();
            let person = async {
                clock.sleep(MINUTE * 5 + Duration::from_secs(3)).await;
                assert!(held_because(&roost.status().plumes[0]).contains("[7]"));
                roost.stop();
            };
            both(keep(keepers), person).await;
        });
        world.0.clock.set(world.0.clock.now().plus(MINUTE));
        assert!(world.0.board.is_lapsed(&name("a")));
    }

    #[test]
    fn a_session_cannot_go_on_for_ever() {
        let world = World::with_item("a");
        let steps = (0..1_000).flat_map(|_| [FakeStep::Wait(MINUTE), say("still going")]);
        let agent = agent([WHOAMI].into_iter().chain(steps));
        world.0.harnesses.next_agent(agent);
        world.0.harnesses.next_agent(builder());
        world.doing_after(HOUR * 7);
        assert_eq!((world.sessions(), world.0.board.submissions()), (2, 1));
    }

    #[test]
    fn a_plume_whose_agent_never_asks_gets_one_more_try_and_is_then_faulty() {
        let world = World::with_item("a");
        world
            .0
            .harnesses
            .every_agent(agent([say("I cannot find\nthat tool.")]));

        let status = world.doing_after(HOUR);

        let why = faulty_because(&status);
        assert!(
            why.contains("2 sessions") && why.contains("I cannot find that tool."),
            "{why}"
        );
        assert_eq!(world.sessions(), 2);
        assert!(world.0.board.is_lapsed(&name("a")), "others can have it");

        let status = world.doing_after(HOUR);
        assert_eq!(world.sessions(), 2, "a restart does not clear a fault");
        faulty_because(&status);

        world.0.harnesses.every_agent(builder());
        let status = world.during(HOUR, |roost| roost.retry(&plume("tawny")).unwrap());
        world.has_finished("a", &status.doing);
    }

    #[test]
    fn sessions_that_finish_nothing_are_bounded_per_item_and_per_plume() {
        let world = World::with_item("a");
        for raw in ["b", "c"] {
            world.add(raw);
        }
        world
            .0
            .harnesses
            .every_agent(agent([WHOAMI, FakeStep::Write("draft", "half")]));

        let status = world.doing_after(MINUTE * 50);

        assert_eq!(world.sessions(), 6);
        assert!(held_because(&status).contains("none of its last 2 items"));
        for raw in ["a", "b"] {
            let item = world.item(raw);
            assert_eq!(item.card.state, CardState::Open);
            let note = item.progress.last().unwrap();
            assert!(note.done.as_str().contains("3 sessions in a row"));
        }
        assert!(world.item("a").progress[0].branch.is_some());
        assert_eq!(world.item("c").card.state, CardState::Open);
    }

    fn fails(steps: impl IntoIterator<Item = FakeStep>) -> FakeAgent {
        FakeAgent {
            ending: FakeEnding::Fails("usage limit reached".to_owned()),
            ..agent(steps)
        }
    }

    #[test]
    fn a_harness_that_cannot_work_is_waited_for_and_nobody_is_blamed() {
        let world = World::with_item("a");
        let draft = FakeStep::Write("draft", "half");
        world.0.harnesses.next_agent(fails([WHOAMI, draft]));
        world.0.harnesses.next_agent(FakeAgent {
            ending: FakeEnding::Exits,
            ..agent([WHOAMI])
        });
        world.0.harnesses.every_agent(fails([]));

        let status = world.doing_after(HOUR * 5);

        assert!(
            held_because(&status).contains("usage limit reached"),
            "{status:?}"
        );
        assert!(world.sessions() < 45, "{} sessions", world.sessions());
        assert_eq!(world.count("release"), 0);
        assert_eq!(world.record().tally.unfinished, 0);
        assert_eq!(world.record().tally.broken_off, 2);

        world.0.harnesses.every_agent(builder());
        let status = world.doing_after(HOUR);
        world.has_finished("a", &status.doing);
        assert_eq!(world.item("a").progress, []);
    }

    #[test]
    fn an_item_that_breaks_every_session_does_not_go_on_for_ever() {
        let world = World::with_item("a");
        for raw in ["b", "c"] {
            world.add(raw);
        }
        world.0.harnesses.every_agent(fails([WHOAMI]));

        let status = world.doing_after(HOUR * 24);

        assert_eq!(status.doing, Doing::Idle, "nothing is left for it");
        assert_eq!(world.sessions(), 30, "ten for each item");
        let note = &world.item("a").progress[0];
        assert!(note.done.as_str().contains("10 sessions in a row"));
        assert!(note.done.as_str().contains("usage limit reached"));
        assert_eq!(world.record().tally.given_back, 3);
    }

    #[test]
    fn a_handoff_alone_does_not_count_as_finishing() {
        let world = World::with_item("a");
        let handoff = FakeStep::Call(AgentCall::SaveHandoff(Handoff {
            done: prose("Some."),
            learned: None,
            left: None,
        }));
        world.0.harnesses.every_agent(agent([WHOAMI, handoff]));
        world.doing_after(HOUR);
        assert_eq!(world.sessions(), 3);
    }

    #[test]
    fn a_remote_out_of_reach_costs_no_session_and_the_plume_recovers_by_itself() {
        let world = World::with_item("a");
        world.0.harnesses.every_agent(builder());
        for _ in 0..4 {
            let why = "git@example.com: Permission denied\n(publickey)".to_owned();
            world
                .0
                .workspaces
                .fail_next_open(PrepareError::RemoteUnreachable(why));
        }
        let status = world.doing_after(MINUTE / 2);
        assert!(
            held_because(&status).contains("refuses the login, and nothing is lost: git@example.com: Permission denied (publickey)"),
            "{status:?}"
        );
        assert_eq!((world.sessions(), world.count("release")), (0, 0));

        let status = world.doing_after(HOUR);
        world.has_finished("a", &status.doing);
        assert_eq!((world.sessions(), world.count("release")), (1, 0));
        assert_eq!(world.item("a").progress, []);
    }

    #[test]
    fn a_remote_out_of_reach_shows_in_the_chats_until_it_can_be_reached_again() {
        let world = World::with_item("a");
        world.0.harnesses.every_agent(builder());
        for _ in 0..4 {
            world
                .0
                .workspaces
                .fail_next_open(PrepareError::RemoteUnreachable("locked".to_owned()));
        }
        assert_eq!(
            world.chat_notices_after(&[Duration::from_secs(2), HOUR]),
            vec![Some(REMOTE_CUT_OFF), None]
        );
    }

    #[test]
    fn a_remote_lost_after_the_session_began_keeps_the_item() {
        let world = World::with_item("a");
        world.0.harnesses.every_agent(builder());
        for _ in 0..5 {
            world
                .0
                .workspaces
                .fail_next_prepare(PrepareError::RemoteUnreachable("no route".to_owned()));
        }
        let status = world.doing_after(HOUR);
        world.has_finished("a", &status.doing);
        assert_eq!(world.count("release"), 0);
        assert_eq!(world.record().tally.unfinished, 0);
    }

    #[test]
    fn a_remote_that_failed_is_tried_before_another_item_is_claimed() {
        let world = World::new();
        world.0.harnesses.every_agent(builder());
        world.during(MINUTE * 4, |_| {
            world.add("a");
            for _ in 0..3 {
                world
                    .0
                    .workspaces
                    .fail_next_open(PrepareError::RemoteUnreachable("locked".to_owned()));
            }
        });
        assert_eq!(world.0.board.submissions(), 1);
    }

    #[test]
    fn a_server_out_of_reach_is_waited_for() {
        let world = World::with_item("a");
        world.0.harnesses.every_agent(builder());
        for _ in 0..6 {
            world.0.board.fail_next(unreachable());
        }
        let status = world.doing_after(MINUTE / 2);
        assert!(held_because(&status).contains("server cannot be used"));
        assert_eq!(world.sessions(), 0);
        let status = world.doing_after(HOUR);
        world.has_finished("a", &status.doing);
        assert_eq!(world.record().faulty, None);
    }

    #[test]
    fn an_agent_that_cannot_reach_the_server_is_not_blamed() {
        let world = World::with_item("a");
        for _ in 0..5 {
            world.0.harnesses.next_agent(agent([
                WHOAMI,
                FakeStep::Write("feature", "done"),
                FakeStep::Wait(MINUTE),
                submit(),
            ]));
        }
        let clock = world.0.clock.clone();
        for _ in 0..4 {
            clock.run(async {
                let (roost, keepers) = Roost::open(world.0.clone()).await.unwrap();
                let outage = async {
                    clock.sleep(Duration::from_secs(59)).await;
                    for _ in 0..3 {
                        world.0.board.fail_next(unreachable());
                    }
                    clock.sleep(Duration::from_secs(4)).await;
                    roost.stop();
                };
                both(keep(keepers), outage).await;
            });
            world.0.board.recover();
        }
        assert_eq!(world.record().tally.unfinished, 0);
        assert!(world.is_held("a", "tawny"));
        assert_eq!(world.count("release"), 0);
    }

    #[test]
    fn a_damaged_workspace_waits_for_a_person() {
        let damaged = || "its git folder is gone".to_owned();
        let world = World::with_item("a");
        world.0.harnesses.every_agent(builder());
        world
            .0
            .workspaces
            .fail_next_resume(ResumeError::Damaged(damaged()));
        let status = world.doing_after(HOUR);
        assert!(faulty_because(&status).contains("its git folder is gone"));
        assert_eq!(world.sessions(), 1);
        assert_eq!(world.item("a").progress.len(), 1);

        let world = World::with_item("a");
        world
            .0
            .workspaces
            .fail_next_open(PrepareError::NotSaved(SaveError::Damaged(damaged())));
        let status = world.doing_after(HOUR);
        assert!(faulty_because(&status).contains("its git folder is gone"));
        assert_eq!(world.sessions(), 0);
    }

    #[test]
    fn files_that_are_never_ready_make_the_plume_faulty() {
        let world = World::with_item("a");
        world.0.harnesses.every_agent(builder());
        for _ in 0..5 {
            world.0.workspaces.fail_next_prepare(PrepareError::Busy);
        }
        let status = world.doing_after(HOUR);
        assert!(faulty_because(&status).contains("3 times in a row"));
        assert_eq!(world.sessions(), 3);
        assert_eq!(world.item("a").card.state, CardState::Open);
    }

    #[test]
    fn a_harness_that_does_not_start_is_tried_again_without_blame() {
        let world = World::with_item("a");
        world.0.harnesses.install_only(&["claude"]);
        world.0.harnesses.every_agent(builder());
        world.0.door.refuse_next();
        world
            .0
            .harnesses
            .fail_next_start(StartSessionError::LoginRequired(login_needed()));
        let status = world.doing_after(Duration::from_secs(8));
        assert!(
            held_because(&status).contains("run `log in to fake`"),
            "{status:?}"
        );
        let status = world.doing_after(HOUR);
        world.has_finished("a", &status.doing);
    }

    #[test]
    fn a_usage_limit_pauses_the_plume_without_counting_against_it_and_it_goes_on_after() {
        for steps in [vec![], vec![WHOAMI]] {
            let world = World::with_item("a");
            world.0.harnesses.every_agent(FakeAgent {
                ending: FakeEnding::UsageLimit("resets at 5pm".to_owned()),
                ..agent(steps)
            });
            let status = world.doing_after(HOUR * 6);
            assert!(held_because(&status).contains("usage limit"), "{status:?}");
            assert!(
                held_because(&status).contains("resets at 5pm"),
                "{status:?}"
            );
            assert!(world.sessions() > 3);
            assert_eq!(world.record().tally, plumage_client_app::Tally::default());
            assert_eq!(world.record().faulty, None);
            assert_eq!(world.item("a").progress, []);
            world.0.harnesses.every_agent(builder());
            let status = world.doing_after(HOUR);
            world.has_finished("a", &status.doing);
        }
    }

    #[test]
    fn retry_starts_a_session_although_a_usage_limit_is_stored() {
        let world = World::with_item("a");
        world.0.harnesses.every_agent(FakeAgent {
            ending: FakeEnding::UsageLimit("Individual quota reached. Resets in 20h.".to_owned()),
            ..agent([WHOAMI])
        });
        world.doing_after(HOUR);
        world.0.harnesses.every_agent(builder());
        let status = world.during(HOUR, |roost| roost.retry(&plume("tawny")).unwrap());
        world.has_finished("a", &status.doing);
    }

    #[test]
    fn antigravitys_quota_message_holds_the_plume_until_the_reset_and_it_goes_on_after() {
        let world = World::with_item("a");
        world.0.harnesses.every_agent(FakeAgent {
            ending: FakeEnding::UsageLimit(
                "Individual quota reached. Resets in 2h30m16s.".to_owned(),
            ),
            ..agent([WHOAMI])
        });
        let status = world.during(HOUR * 5, |_| {
            assert_eq!(world.sessions(), 3);
            world.0.harnesses.every_agent(builder());
        });
        assert_eq!(world.sessions(), 4);
        world.has_finished("a", &status.doing);
    }

    #[test]
    fn a_quota_message_as_the_last_words_without_whoami_is_a_limit_not_a_fault() {
        let world = World::with_item("a");
        world.0.harnesses.next_agent(FakeAgent {
            steps: vec![FakeStep::Event(HarnessEvent::Text(
                "Individual quota reached. Resets in 2h30m16s.".to_owned(),
            ))],
            ending: FakeEnding::Ends(TurnEnd::Finished),
        });
        world.0.harnesses.every_agent(builder());
        let status = world.doing_after(HOUR);
        world.has_finished("a", &status.doing);
        let ran: Vec<String> = world
            .0
            .harnesses
            .launches()
            .into_iter()
            .map(|launch| launch.harness.name)
            .collect();
        assert_eq!(ran, ["claude", "antigravity"]);
        assert_eq!(world.record().faulty, None);
        assert_eq!(world.record().tally, plumage_client_app::Tally::default());
    }

    #[test]
    fn a_usage_limit_hands_the_item_to_the_next_link_of_its_chain() {
        let world = World::with_item("a");
        world.0.harnesses.next_agent(FakeAgent {
            ending: FakeEnding::UsageLimit("resets in 5h".to_owned()),
            ..agent([WHOAMI])
        });
        world.0.harnesses.every_agent(builder());
        let status = world.doing_after(HOUR);
        world.has_finished("a", &status.doing);
        let ran: Vec<String> = world
            .0
            .harnesses
            .launches()
            .into_iter()
            .map(|launch| launch.harness.name)
            .collect();
        assert_eq!(ran, ["claude", "antigravity"]);
        assert_eq!(world.record().tally, plumage_client_app::Tally::default());
    }

    #[test]
    fn an_item_waits_and_says_why_when_every_link_of_its_chain_is_at_its_limit() {
        let world = World::with_item("a");
        world.0.harnesses.every_agent(FakeAgent {
            ending: FakeEnding::UsageLimit("resets in 5h".to_owned()),
            ..agent([WHOAMI])
        });
        let status = world.doing_after(HOUR);
        let why = held_because(&status);
        assert!(why.contains("every harness"), "{why}");
        assert_eq!(world.sessions(), 3);
    }

    #[test]
    fn a_login_that_is_missing_or_runs_out_never_counts_against_the_item() {
        for steps in [vec![], vec![WHOAMI]] {
            let world = World::with_item("a");
            world.0.harnesses.every_agent(FakeAgent {
                ending: FakeEnding::LoggedOut,
                ..agent(steps)
            });
            let status = world.doing_after(HOUR * 6);
            assert!(
                held_because(&status).contains("run `log in to fake`"),
                "{status:?}"
            );
            assert!(world.sessions() > 10);
            assert_eq!(world.record().tally, plumage_client_app::Tally::default());
            assert_eq!(world.item("a").progress, []);
            world.0.harnesses.every_agent(builder());
            let status = world.doing_after(HOUR);
            world.has_finished("a", &status.doing);
        }
    }

    #[test]
    fn a_plume_without_its_harness_takes_no_item_until_it_is_installed() {
        let world = World::with_item("a");
        world.0.harnesses.every_agent(builder());
        world.0.harnesses.set_missing(true);
        let status = world.doing_after(HOUR);
        assert!(
            held_because(&status).contains("install it with `install claude`"),
            "{status:?}"
        );
        assert_eq!(world.item("a").card.state, CardState::Open);
        assert_eq!(world.sessions(), 0);
        world.0.harnesses.set_missing(false);
        let status = world.doing_after(MINUTE);
        world.has_finished("a", &status.doing);
    }

    #[test]
    fn a_plume_whose_own_harness_is_not_in_any_chain_takes_no_item_when_no_chain_harness_is_installed()
     {
        let world = World::with_item("a");
        world.0.harnesses.every_agent(builder());
        world.0.harnesses.install_only(&["fake"]);
        let status = world.doing_after(HOUR);
        assert!(held_because(&status).contains("install"), "{status:?}");
        assert_eq!(world.sessions(), 0);
        assert!(!world.is_done("a"), "{:?}", world.item("a").card.state);
    }

    #[test]
    fn a_harness_only_in_a_toolchain_folder_is_found_once_the_folder_is_set() {
        let world = World::with_item("a");
        world.0.harnesses.every_agent(builder());
        let tools = PathBuf::from("/home/kit/.local/bin");
        world.0.harnesses.install_only_in(&tools);
        let (roost, _) = block_on(Roost::open(world.0.clone())).unwrap();
        assert!(matches!(
            roost.add(&setup("snowy"), Some(&source())).map(|_| ()),
            Err(RoostControlError::HarnessMissing(missing)) if missing.harness == "fake"
        ));
        let status = world.doing_after(HOUR);
        assert!(
            held_because(&status).contains("install it with `install claude`"),
            "{status:?}"
        );
        assert_eq!(world.sessions(), 0);

        let toolchain =
            Toolchain::new([PathBuf::from("/home/kit/.cargo/bin"), tools.clone()]).unwrap();
        roost.set_toolchain(&toolchain).unwrap();
        roost.add(&setup("snowy"), Some(&source())).unwrap();
        world.doing_after(HOUR);
        world.0.board.answer_after(Duration::ZERO);
        assert!(world.is_done("a"), "{:?}", world.item("a").card.state);
        let launches = world.0.harnesses.launches();
        assert_ne!(launches, []);
        assert!(
            launches
                .iter()
                .all(|launch| launch.toolchain.folders() == toolchain.folders())
        );

        roost.set_toolchain(&Toolchain::default()).unwrap();
        assert!(matches!(
            roost.add(&setup("barn"), Some(&source())).map(|_| ()),
            Err(RoostControlError::HarnessMissing(_))
        ));
    }

    #[test]
    fn a_claim_lost_to_another_plume_ends_the_session() {
        let world = World::with_item("a");
        world.0.harnesses.every_agent(endless([WHOAMI]));
        let status = world.during(MINUTE * 2, |_| {
            let release = ClaimAction::Release(ReleaseReason::Split);
            block_on(world.0.board.act(&name("a"), &plume("tawny"), release)).unwrap();
            block_on(world.0.board.claim(&name("a"), &plume("barn"))).unwrap();
        });
        assert_eq!(status.doing, Doing::Idle);
        assert!(world.0.harnesses.running() == 0 && world.sessions() == 1);
        assert_eq!(world.record().duty, Duty::Free);
    }

    #[test]
    fn claims_that_never_last_make_the_plume_faulty() {
        let mut world = World::with_item("a");
        world.0.board = plumage_client_testing::FakeBoardApi::leasing(
            &world.0.clock,
            Duration::from_millis(500),
        );
        world.add("a");
        world.0.harnesses.every_agent(agent([
            WHOAMI,
            FakeStep::Write("feature", "done"),
            FakeStep::Wait(Duration::from_millis(700)),
            submit(),
        ]));
        let status = world.doing_after(HOUR);
        assert!(faulty_because(&status).contains("lost its claim in 3 sessions"));
        assert_eq!(world.sessions(), 3);
    }

    #[test]
    fn leftovers_nobody_can_note_are_shown() {
        let world = World::with_item("a");
        world.add("b");
        let late = FakeStep::Write("late", "precious");
        world.0.harnesses.every_agent(agent([
            WHOAMI,
            FakeStep::Write("feature", "done"),
            submit(),
            late,
        ]));
        world.doing_after(MINUTE);
        world.0.board.finish(&name("a"));
        let status = world.doing_after(MINUTE);
        world.has_finished("b", &status.doing);
        assert_eq!(status.notices.len(), 1);
        assert!(
            status.notices[0]
                .starts_with("work left on a is not in its log: saved on plumage-saved/a/"),
            "{status:?}"
        );
    }

    #[test]
    fn a_killed_roost_recovers_from_every_step_without_losing_or_repeating_work() {
        let mut steps = 0;
        for number in 0.. {
            let mut reached = false;
            for kill in [Kill::BeforeWriting(number), Kill::AfterWriting(number)] {
                let world = World::with_item("a");
                let begun = world.0.records.writes();
                let kill = match kill {
                    Kill::BeforeWriting(n) => Kill::BeforeWriting(begun + n),
                    Kill::AfterWriting(n) => Kill::AfterWriting(begun + n),
                };
                world.0.harnesses.outlive_the_roost();
                world.0.harnesses.every_agent(agent([
                    WHOAMI,
                    FakeStep::Write("draft", "precious"),
                    FakeStep::Wait(MINUTE),
                    submit(),
                ]));
                world.0.records.kill_the_roost(Some(kill));
                let killed = catch_unwind(AssertUnwindSafe(|| {
                    let clock = world.0.clock.clone();
                    clock.run(async {
                        let (roost, keepers) = Roost::open(world.0.clone()).await.unwrap();
                        let person = async {
                            clock.sleep(MINUTE * 10).await;
                            roost.stop();
                        };
                        both(keep(keepers), person).await;
                    });
                }));
                world.0.records.kill_the_roost(None);
                let Err(payload) = killed else { continue };
                assert!(payload.is::<Killed>());
                reached = true;
                let touched = world.0.workspaces.calls().len();
                let drafted = world.0.harnesses.launches().first().is_some_and(|launch| {
                    world
                        .0
                        .workspaces
                        .read(&launch.workspace, "draft")
                        .is_some()
                });

                let (roost, keepers) = block_on(Roost::open(world.0.clone())).unwrap();
                assert_eq!(world.0.harnesses.running(), 0, "{kill:?}");
                assert_eq!(world.0.workspaces.calls().len(), touched, "{kill:?}");
                drop((roost, keepers));

                let status = world.doing_after(HOUR);
                assert!(world.is_done("a"), "{kill:?}: {status:?}");
                assert_eq!(world.0.board.submissions(), 1, "{kill:?}");
                assert_eq!(status.notices, Vec::<String>::new());
                let folder = &world.0.harnesses.launches()[0].workspace;
                assert_eq!(
                    world.0.workspaces.read(folder, "draft").as_deref(),
                    Some("precious")
                );
                if drafted {
                    assert_eq!(world.count("prepare"), 1, "{kill:?}");
                }
            }
            if !reached {
                steps = number;
                break;
            }
        }
        let writes = "begin, starting, running, asked, cleared, over, submitted, done";
        assert_eq!(steps, 8, "{writes}");
    }

    #[test]
    fn an_item_whose_claim_lapsed_while_the_roost_was_dead_is_carried_on() {
        let world = World::with_item("a");
        world
            .0
            .harnesses
            .next_agent(endless([WHOAMI, FakeStep::Write("draft", "precious")]));
        world.doing_after(MINUTE);
        world.0.clock.set(world.0.clock.now().plus(HOUR * 9));
        world.0.harnesses.every_agent(agent([
            WHOAMI,
            FakeStep::Write("feature", "done"),
            submit(),
        ]));
        world.doing_after(MINUTE);
        assert_eq!(
            (world.count("prepare"), world.0.board.submissions()),
            (1, 1)
        );
    }

    #[test]
    fn a_session_that_cannot_be_ended_keeps_its_plume_waiting_and_its_workspace_untouched() {
        let world = World::with_item("a");
        world.0.harnesses.outlive_the_roost();
        world.0.harnesses.every_agent(builder());
        world
            .0
            .records
            .kill_the_roost(Some(Kill::AfterWriting(world.0.records.writes() + 2)));
        let clock = world.0.clock.clone();
        let killed = catch_unwind(AssertUnwindSafe(|| {
            clock.run(async {
                let (_roost, keepers) = Roost::open(world.0.clone()).await.unwrap();
                keep(keepers).await;
            })
        }));
        assert!(killed.is_err());
        world.0.records.kill_the_roost(None);
        let touched = world.0.workspaces.calls().len();
        for _ in 0..3 {
            world
                .0
                .harnesses
                .fail_next_stop(StopSessionError::CannotLook(Fault::new(InjectedFault)));
        }
        let status = clock.run(async {
            let (roost, keepers) = Roost::open(world.0.clone()).await.unwrap();
            let person = async {
                clock.sleep(Duration::from_secs(8)).await;
                let status = roost.status().plumes.remove(0);
                assert_eq!(world.0.workspaces.calls().len(), touched);
                clock.sleep(MINUTE).await;
                roost.stop();
                status
            };
            both(keep(keepers), person).await.1
        });
        assert!(held_because(&status.unwrap()).contains("last session could not be ended"));
        assert_eq!(world.0.board.submissions(), 1);
    }

    #[test]
    fn nothing_runs_that_could_not_be_written_down() {
        let world = World::with_item("a");
        world.0.harnesses.every_agent(builder());
        for failures in 1..6 {
            world.0.records.fail_next_writes(failures);
            world.doing_after(Duration::from_secs(1));
        }
        world.doing_after(HOUR);
        assert_eq!(world.0.board.submissions(), 1);
    }

    #[test]
    fn a_damaged_record_stops_the_roost_and_is_left_alone() {
        let world = World::new();
        world.0.records.damage("not JSON");
        let opened = block_on(Roost::open(world.0.clone())).map(|_| ());
        let Err(error @ LoadRecordError::Damaged { .. }) = opened else {
            panic!("{opened:?}");
        };
        assert!(error.to_string().contains("not JSON"));
        assert!(matches!(
            LoadRecordError::Unavailable(Fault::new(InjectedFault)),
            LoadRecordError::Unavailable(_)
        ));
    }

    #[test]
    fn a_person_can_add_and_remove_plumes_while_the_roost_runs() {
        let world = World::with_item("a");
        world.0.harnesses.every_agent(endless([WHOAMI]));
        let clock = world.0.clock.clone();
        clock
            .run(async {
                let (roost, keepers) = Roost::open(world.0.clone()).await.unwrap();
                assert!(matches!(
                    roost.add(&setup("tawny"), Some(&source())).map(|_| ()),
                    Err(RoostControlError::AlreadyHere)
                ));
                let mut other = setup("snowy");
                other.harness = "unheard-of".to_owned();
                assert!(matches!(
                    roost.add(&other, Some(&source())).map(|_| ()),
                    Err(RoostControlError::UnknownHarness { known }) if known == ["fake", "claude", "antigravity", "codex"]
                ));
                world.0.harnesses.set_missing(true);
                assert!(matches!(
                    roost.add(&setup("snowy"), Some(&source())).map(|_| ()),
                    Err(RoostControlError::HarnessMissing(missing)) if missing.harness == "fake"
                ));
                world.0.harnesses.set_missing(false);
                let elsewhere = RepoSource {
                    remote: RemoteAddress::new("elsewhere"),
                    ..source()
                };
                assert!(matches!(
                    roost.add(&setup("snowy"), Some(&elsewhere)).map(|_| ()),
                    Err(RoostControlError::OtherAddress)
                ));
                assert!(matches!(
                    roost.remove(&plume("snowy"), UnsavedWork::Keep).await,
                    Err(RoostControlError::UnknownPlume)
                ));
                world.0.records.fail_next_writes(1);
                assert!(matches!(
                    roost.add(&setup("snowy"), Some(&source())).map(|_| ()),
                    Err(RoostControlError::NotRecorded(_))
                ));
                let snowy = roost.add(&setup("snowy"), Some(&source())).unwrap();
                let person = async {
                    clock.sleep(MINUTE).await;
                    assert_eq!(world.0.harnesses.running(), 1);
                    let names: Vec<_> = roost
                        .status()
                        .plumes
                        .into_iter()
                        .map(|status| status.plume)
                        .collect();
                    assert_eq!(names, [plume("snowy"), plume("tawny")]);
                    for who in ["tawny", "snowy"] {
                        let gone = roost.remove(&plume(who), UnsavedWork::Keep).await;
                        assert_eq!(gone.unwrap(), Removed::Gone { notes: Vec::new() });
                    }
                    assert_eq!(world.0.harnesses.running(), 0);
                    assert_eq!(roost.status().plumes, []);
                };
                both(both(keep(keepers), keep(vec![snowy])), person).await;
            })
            .unwrap();
        assert_eq!(world.0.records.get(&plume("tawny")), None);
        assert_eq!(world.item("a").card.state, CardState::Open);
    }

    #[test]
    fn every_port_failure_has_words_for_a_person() {
        let no_token = AdmitError::NoToken(Fault::new(InjectedFault));
        assert_eq!(no_token.to_string(), "no token could be made");
        let unsaved = SaveRecordError::Unavailable(Fault::new(InjectedFault));
        assert_eq!(unsaved.to_string(), "the record could not be written");
        for (error, words) in [
            (RoostControlError::NotRunning, "no roost is running"),
            (RoostControlError::Stopping, "is stopping"),
            (
                RoostControlError::Unavailable(Fault::new(InjectedFault)),
                "could not be asked",
            ),
        ] {
            assert!(error.to_string().contains(words), "{error}");
        }
        let world = World::new();
        assert_eq!(world.0.definitions().len(), 4);
    }
}
