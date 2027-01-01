#[cfg(test)]
mod board {
    use std::collections::BTreeSet;
    use std::time::Duration;

    use futures_executor::block_on;
    use plumage_backend_app::{
        ActOnClaim, ActOnClaimError, AddItem, AddItemError, AllowItem, AllowItemError,
        AnswerQuestion, AnswerQuestionError, AskQuestion, AskQuestionError, AssignItem,
        AssignItemError, Change, ChatStore, CheckReport, ClaimAction, ClaimItem, ClaimItemError,
        EditItem, EditItemError, GetItem, GetItemError, InsertError, ItemStore, ItemStoreError,
        ListBoard, ListBoardError, ListQuestions, ListQuestionsError, NewItem, OfferAgain,
        OfferAgainError, OpenRework, OpenReworkError, RepoWanted, ReportChecks, ReportChecksError,
        ReportMerge, ReportMergeError, ReportStatus, ReportStatusError, RequestContext,
        RequestContextError, Revision, SaveProgress, SaveProgressError, SplitItem, Submission,
        SubmitItem, SubmitItemError, SuggestItem, TakeError, UpdateError, UsageStore, VerifyAgain,
        VerifyAgainError, WithdrawItem, WithdrawQuestion, WithdrawQuestionError,
    };
    use plumage_backend_domain::{
        Asking, Assignee, Brief, CheckRun, CheckRuns, DefaultChecks, Item, ItemChanges, ItemState,
        Lease, Links, MarkedStep, PauseLimit, ProgressNote, Question, RepoGap, Stage, Statement,
        Task,
    };
    use plumage_backend_testing::{FixedClock, InMemoryItemStore, item_store_contract};
    use plumage_kernel::{
        CheckCommand, Choices, CommitId, DecisionId, Finding, ItemEdit, ItemField, ItemName, Line,
        MergeWait, Outcome, Phase, PlumeName, PointResult, Project, ProjectId, Prose, QuestionId,
        QuestionText, ReleaseReason, Remark, RepoName, Results, ResultsError, ReworkReason,
        SmallDifference, StatusSource, StepKind, Title, UnixMillis, Verdict, VerifyAgainReason,
        VerifyWhen, WorkId,
    };

    const LEASE: Lease = Lease {
        ttl: Duration::from_secs(60),
    };

    fn name(raw: &str) -> ItemName {
        ItemName::parse(raw).unwrap()
    }

    fn plume(raw: &str) -> PlumeName {
        PlumeName::parse(raw).unwrap()
    }

    fn built_at(raw: &str) -> &'static str {
        if raw.contains("-rework-") { "b" } else { "a" }
    }

    fn commit(digit: &str) -> CommitId {
        CommitId::parse(&digit.repeat(40)).unwrap()
    }

    fn new_item(raw: &str, task: Task) -> NewItem {
        NewItem {
            name: name(raw),
            title: Title::parse("Rotate plume tokens daily").unwrap(),
            task,
            level: plumage_kernel::ItemLevel::Standard,
            tags: BTreeSet::new(),
            brief: brief(),
            links: Links::default(),
        }
    }

    fn brief() -> Brief {
        Brief {
            outcome: Some(Outcome::parse("No token lives longer than a day.").unwrap()),
            ..Brief::default()
        }
    }

    fn stored_item() -> Item {
        Item::new(
            name("a"),
            Title::parse("t").unwrap(),
            Task::Work,
            BTreeSet::new(),
            brief(),
            Links::default(),
            UnixMillis::new(0),
        )
        .unwrap()
    }

    struct World {
        store: InMemoryItemStore,
        clock: FixedClock,
        default_checks: DefaultChecks,
    }

    impl World {
        fn new() -> Self {
            Self {
                store: InMemoryItemStore::new(),
                clock: FixedClock::at(UnixMillis::new(0)),
                default_checks: DefaultChecks::default(),
            }
        }

        fn lose_next_update(&self) {
            self.store.lose_next_updates(1);
        }

        fn add(&self, raw: &str, task: Task) -> Result<(), AddItemError> {
            self.add_new(new_item(raw, task)).map(|_| ())
        }

        fn add_new(&self, new: NewItem) -> Result<Item, AddItemError> {
            let add = AddItem {
                store: &self.store,
                clock: &self.clock,
                default_checks: &self.default_checks,
            };
            block_on(add.run(new))
        }

        fn get(&self, raw: &str) -> Result<Item, GetItemError> {
            let get = GetItem {
                store: &self.store,
                clock: &self.clock,
            };
            block_on(get.run(&name(raw))).map(|view| view.detail.item)
        }

        fn claim(&self, raw: &str, who: &str) -> Result<(), ClaimItemError> {
            let claim = ClaimItem {
                store: &self.store,
                clock: &self.clock,
                lease: LEASE,
            };
            block_on(claim.run(&name(raw), &plume(who))).map(|_| ())
        }

        fn suggest(&self, raw: &str, task: Task) -> Result<Item, AddItemError> {
            let suggest = SuggestItem {
                store: &self.store,
                clock: &self.clock,
                default_checks: &self.default_checks,
            };
            block_on(suggest.run(new_item(raw, task)))
        }

        fn add_here(&self, raw: &str, task: Task) {
            let brief = Brief {
                repo: Some(RepoName::parse("plumage").unwrap()),
                ..brief()
            };
            self.add_new(NewItem {
                brief,
                ..new_item(raw, task)
            })
            .unwrap();
        }

        fn add_here_judging(&self, raw: &str) {
            let brief = Brief {
                repo: Some(RepoName::parse("plumage").unwrap()),
                judge: vec![
                    Line::parse("Old tokens stop working").unwrap(),
                    Line::parse("A new token lasts a day").unwrap(),
                    Line::parse("The docs name the new limit").unwrap(),
                ],
                ..brief()
            };
            self.add_new(NewItem {
                brief,
                ..new_item(raw, Task::Work)
            })
            .unwrap();
        }

        fn assign(&self, who: &str) -> Result<Option<String>, AssignItemError> {
            let assign = AssignItem {
                store: &self.store,
                clock: &self.clock,
                lease: LEASE,
            };
            let assignee = Assignee {
                craft: None,
                plume: plume(who),
                repos: [RepoName::parse("plumage").unwrap()].into(),
                tags: BTreeSet::new(),
                explains_questions: true,
            };
            block_on(assign.run(&assignee)).map(|item| item.map(|item| item.name.to_string()))
        }

        fn act(&self, raw: &str, who: &str, action: ClaimAction) -> Result<(), ActOnClaimError> {
            let act = ActOnClaim {
                store: &self.store,
                clock: &self.clock,
                lease: LEASE,
                pause_limit: PauseLimit::default(),
            };
            block_on(act.run(&name(raw), &plume(who), action)).map(|_| ())
        }

        fn report_status(
            &self,
            raw: &str,
            who: &str,
            phase: Phase,
        ) -> Result<(), ReportStatusError> {
            self.say_status(raw, who, StatusSource::Reported, phase)
        }

        fn say_status(
            &self,
            raw: &str,
            who: &str,
            source: StatusSource,
            phase: Phase,
        ) -> Result<(), ReportStatusError> {
            let report = ReportStatus {
                store: &self.store,
                clock: &self.clock,
            };
            let line = Line::parse("Writing the job.").unwrap();
            block_on(report.run(&name(raw), &plume(who), source, phase, &line, None))
        }

        fn save_progress(&self, raw: &str, who: &str) -> Result<(), SaveProgressError> {
            let save = SaveProgress {
                store: &self.store,
                clock: &self.clock,
            };
            let note = ProgressNote {
                done: Prose::parse("Wrote the job.").unwrap(),
                learned: None,
                left: None,
                branch: None,
                commit: None,
            };
            block_on(save.run(&name(raw), &plume(who), &note))
        }

        fn submit(&self, raw: &str, who: &str, summary: &str) -> Result<(), SubmitItemError> {
            self.hand_in(raw, who, summary, Some(built_at(raw)), None)
                .map(|_| ())
        }

        fn judge(
            &self,
            raw: &str,
            who: &str,
            verdict: Verdict,
        ) -> Result<Option<ItemName>, SubmitItemError> {
            self.judge_failing(raw, who, verdict, &[1])
        }

        fn judge_failing(
            &self,
            raw: &str,
            who: &str,
            verdict: Verdict,
            failing: &[usize],
        ) -> Result<Option<ItemName>, SubmitItemError> {
            let judged = match self.get(raw).unwrap().task {
                Task::Verify(work) => self.get(work.as_str()).unwrap().brief.judge.len(),
                Task::Work => 0,
            };
            let results = (judged > 0).then(|| {
                let failing = if verdict == Verdict::Fail {
                    failing
                } else {
                    &[]
                };
                Self::results_of(judged, failing)
            });
            self.judge_with(raw, who, verdict, results)
        }

        fn results_of(judged: usize, failing: &[usize]) -> Results {
            let points = (1..=judged)
                .map(|point| PointResult {
                    point,
                    finding: if failing.contains(&point) {
                        Finding::Failed {
                            wrong: Prose::parse("Old tokens still work.").unwrap(),
                            to_do: Prose::parse("Revoke them.").unwrap(),
                        }
                    } else {
                        Finding::Passed
                    },
                })
                .collect();
            Results::new(points, None).unwrap()
        }

        fn judge_with(
            &self,
            raw: &str,
            who: &str,
            verdict: Verdict,
            results: Option<Results>,
        ) -> Result<Option<ItemName>, SubmitItemError> {
            let submit = SubmitItem {
                store: &self.store,
                clock: &self.clock,
            };
            let submission = Submission {
                summary: Prose::parse("Old tokens still work.").unwrap(),
                final_commit: None,
                verdict: Some(verdict),
                results,
            };
            block_on(submit.run(&name(raw), &plume(who), &submission))
        }

        fn hand_in(
            &self,
            raw: &str,
            who: &str,
            summary: &str,
            digit: Option<&str>,
            verdict: Option<Verdict>,
        ) -> Result<Option<ItemName>, SubmitItemError> {
            let submit = SubmitItem {
                store: &self.store,
                clock: &self.clock,
            };
            let submission = Submission {
                summary: Prose::parse(summary).unwrap(),
                final_commit: digit.map(commit),
                verdict,
                results: None,
            };
            block_on(submit.run(&name(raw), &plume(who), &submission))
        }

        fn report(
            &self,
            raw: &str,
            who: &str,
            digit: &str,
            results: &[(&str, bool)],
        ) -> Result<CheckReport, ReportChecksError> {
            let report = ReportChecks {
                store: &self.store,
                clock: &self.clock,
            };
            let runs = results.iter().map(|(command, passed)| CheckRun {
                command: CheckCommand::parse(command).unwrap(),
                passed: *passed,
                output: None,
            });
            let runs = CheckRuns::new(runs.collect()).unwrap();
            block_on(report.run(&name(raw), &plume(who), Some(&commit(digit)), &runs, None))
        }

        fn build(&self, raw: &str, who: &str) -> ItemName {
            self.claim(raw, who).unwrap();
            self.submit(raw, who, "Done.").unwrap();
            let report = self.report(raw, who, built_at(raw), &[]).unwrap();
            report.verification.unwrap()
        }

        fn fail_again(&self, raw: &str, digit: &str, failing: &[usize]) -> ItemName {
            self.claim(raw, "tawny").unwrap();
            self.hand_in(raw, "tawny", "Done.", Some(digit), None)
                .unwrap();
            let verification = self
                .report(raw, "tawny", digit, &[])
                .unwrap()
                .verification
                .unwrap();
            self.claim(verification.as_str(), "snowy").unwrap();
            let judged = self.judge_failing(verification.as_str(), "snowy", Verdict::Fail, failing);
            judged.unwrap().unwrap()
        }

        fn fail(&self, raw: &str, builder: &str, verifier: &str) -> ItemName {
            self.fail_points(raw, builder, verifier, &[1])
        }

        fn fail_points(
            &self,
            raw: &str,
            builder: &str,
            verifier: &str,
            failing: &[usize],
        ) -> ItemName {
            let verification = self.build(raw, builder);
            self.claim(verification.as_str(), verifier).unwrap();
            let verdict = Verdict::Fail;
            let rework = self.judge_failing(verification.as_str(), verifier, verdict, failing);
            rework.unwrap().unwrap()
        }

        fn ask(&self, raw: &str, who: &str, question: &str) -> Result<Question, AskQuestionError> {
            self.put(raw, who, question, None)
        }

        fn put(
            &self,
            raw: &str,
            who: &str,
            question: &str,
            explains: Option<&str>,
        ) -> Result<Question, AskQuestionError> {
            let ask = AskQuestion {
                store: &self.store,
                clock: &self.clock,
            };
            let asking = Asking {
                statement: Statement {
                    question: QuestionText::parse_stored(question).unwrap(),
                    why_it_matters: Prose::parse("Everything is named after it.").unwrap(),
                    facts: Prose::parse("Both fit the outcome.").unwrap(),
                    choices: Choices::default(),
                },
                so_far: None,
                branch: None,
                commit: Some(commit("c")),
            };
            let explains = explains.map(|id| QuestionId::parse(id).unwrap());
            block_on(ask.run(&name(raw), &plume(who), &asking, explains.as_ref()))
        }

        fn want_more(
            &self,
            id: &str,
            by: &str,
            missing: Option<&str>,
        ) -> Result<Question, RequestContextError> {
            let request = RequestContext {
                store: &self.store,
                clock: &self.clock,
            };
            let id = QuestionId::parse(id).unwrap();
            let missing = missing.map(|raw| raw.parse().unwrap());
            block_on(request.run(&id, &plume(by), missing.as_ref()))
        }

        fn withdraw(&self, id: &str, who: &str) -> Result<Question, WithdrawQuestionError> {
            let withdraw = WithdrawQuestion {
                store: &self.store,
                clock: &self.clock,
            };
            let id = QuestionId::parse(id).unwrap();
            let reason = "NAMES.md has it.".parse().unwrap();
            block_on(withdraw.run(&id, &plume(who), &reason))
        }

        fn answer(&self, id: &str, by: &str, text: &str) -> Result<Question, AnswerQuestionError> {
            let answer = AnswerQuestion {
                store: &self.store,
                clock: &self.clock,
            };
            let id = QuestionId::parse(id).unwrap();
            block_on(answer.run(&id, &plume(by), &text.parse().unwrap()))
        }

        fn questions(&self) -> Result<Vec<(String, Option<String>)>, ListQuestionsError> {
            let list = ListQuestions {
                store: &self.store,
                clock: &self.clock,
            };
            block_on(list.run()).map(|questions| {
                let asked = questions.asked.into_iter().map(|asked| {
                    let outcome = asked.outcome.map(|outcome| outcome.to_string());
                    (asked.question.id.to_string(), outcome)
                });
                asked.collect()
            })
        }

        fn report_merge(&self, raw: &str, wait: Option<MergeWait>) -> Result<(), ReportMergeError> {
            let merge = ReportMerge {
                store: &self.store,
                clock: &self.clock,
            };
            block_on(merge.run(&name(raw), wait))
        }

        fn report_landed(&self, raw: &str, pictures: &[&str]) -> Result<(), ReportMergeError> {
            let merge = ReportMerge {
                store: &self.store,
                clock: &self.clock,
            };
            let lines: Vec<Line> = pictures
                .iter()
                .map(|path| Line::parse(path).unwrap())
                .collect();
            block_on(merge.landed(&name(raw), &lines))
        }

        fn landed_pictures(&self) -> Vec<(String, Vec<String>)> {
            block_on(self.store.landed_pictures(UnixMillis::new(0)))
                .unwrap()
                .into_iter()
                .map(|one| {
                    let paths = one.pictures.iter().map(ToString::to_string).collect();
                    (one.item.to_string(), paths)
                })
                .collect()
        }

        fn allow(&self, raw: &str) -> Result<Item, AllowItemError> {
            let allow = AllowItem {
                store: &self.store,
                clock: &self.clock,
            };
            block_on(allow.run(&name(raw)))
        }

        fn open_rework(
            &self,
            raw: &str,
            digit: &str,
            reason: ReworkReason,
        ) -> Result<ItemName, OpenReworkError> {
            let open = OpenRework {
                store: &self.store,
                clock: &self.clock,
            };
            let why = Prose::parse("The checks failed in job rust.").unwrap();
            block_on(open.run(&name(raw), &commit(digit), reason, &why, &plume("kite")))
        }

        fn verify_again(&self, raw: &str, digit: &str) -> Result<ItemName, VerifyAgainError> {
            let again = VerifyAgain {
                store: &self.store,
                clock: &self.clock,
            };
            let reason = VerifyAgainReason::DiffChanged;
            block_on(again.run(&name(raw), &commit(digit), reason, &plume("kite")))
        }

        fn pass(&self, verification: &ItemName) {
            self.claim(verification.as_str(), "snowy").unwrap();
            let passed = self.judge(verification.as_str(), "snowy", Verdict::Pass);
            assert_eq!(passed.unwrap(), None);
        }

        fn verified(&self, raw: &str) {
            let verification = self.build(raw, "tawny");
            self.claim(verification.as_str(), "snowy").unwrap();
            let passed = self.judge(verification.as_str(), "snowy", Verdict::Pass);
            assert_eq!(passed.unwrap(), None);
        }

        fn detail(&self, raw: &str) -> plumage_backend_app::Detail {
            block_on(self.store.detail(&name(raw))).unwrap().unwrap()
        }

        fn board(&self) -> Result<Vec<(String, ItemState)>, ListBoardError> {
            let list = ListBoard {
                store: &self.store,
                clock: &self.clock,
            };
            block_on(list.run()).map(|board| {
                board
                    .items
                    .into_iter()
                    .map(|item| (item.name.to_string(), item.state))
                    .collect()
            })
        }
    }

    #[test]
    fn the_fake_store_keeps_the_contract() {
        assert_eq!(
            block_on(item_store_contract::run(&InMemoryItemStore::new())),
            Ok(())
        );
    }

    #[test]
    fn an_item_tells_when_a_roost_last_asked_for_work_in_each_repo_it_needs() {
        let world = World::new();
        let repo = |raw: &str| RepoName::parse(raw).unwrap();
        world
            .add_new(NewItem {
                brief: Brief {
                    repo: Some(repo("plumage")),
                    reads: [repo("design"), repo("plumage")].into(),
                    ..brief()
                },
                ..new_item("frame", Task::Work)
            })
            .unwrap();
        let view = |raw: &str| {
            let get = GetItem {
                store: &world.store,
                clock: &world.clock,
            };
            block_on(get.run(&name(raw))).unwrap().repos
        };
        let wanted = |asked: &[(&str, Option<i64>)]| -> Vec<RepoWanted> {
            asked
                .iter()
                .map(|(raw, at)| RepoWanted {
                    repo: repo(raw),
                    asked_at: at.map(UnixMillis::new),
                })
                .collect()
        };
        assert_eq!(
            view("frame"),
            wanted(&[("plumage", None), ("design", None)])
        );

        world.clock.set(UnixMillis::new(7));
        assert_eq!(world.assign("tawny").unwrap(), None);
        assert_eq!(
            view("frame"),
            wanted(&[("plumage", Some(7)), ("design", None)])
        );

        world.store.set_unavailable(true);
        assert!(matches!(
            world.assign("tawny"),
            Err(AssignItemError::Unavailable(_))
        ));
    }

    #[test]
    fn the_fake_store_injects_faults() {
        let store = InMemoryItemStore::new();
        store.set_unavailable(true);
        let item = stored_item();
        assert!(matches!(
            block_on(store.get(&item.name)),
            Err(ItemStoreError::Unavailable(_))
        ));
        assert!(matches!(
            block_on(store.detail(&item.name)),
            Err(ItemStoreError::Unavailable(_))
        ));
        assert!(matches!(
            block_on(store.insert(&item)),
            Err(InsertError::Unavailable(_))
        ));
        assert!(matches!(
            block_on(store.update(&item, Revision::FIRST)),
            Err(UpdateError::Unavailable(_))
        ));
        assert!(matches!(
            block_on(store.apply(&[Change::to(item.clone(), None)])),
            Err(UpdateError::Unavailable(_))
        ));
        assert!(matches!(
            block_on(store.take(&item, &plume("tawny"), UnixMillis::new(0), Revision::FIRST)),
            Err(TakeError::Unavailable(_))
        ));
    }

    #[test]
    fn the_fake_store_refuses_duplicates_and_stale_writes() {
        let store = InMemoryItemStore::new();
        let item = stored_item();
        block_on(store.insert(&item)).unwrap();

        assert!(matches!(
            block_on(store.insert(&item)),
            Err(InsertError::AlreadyExists)
        ));
        block_on(store.update(&item, Revision::FIRST)).unwrap();
        assert!(matches!(
            block_on(store.update(&item, Revision::FIRST)),
            Err(UpdateError::Stale)
        ));

        let (tawny, now) = (plume("tawny"), UnixMillis::new(0));
        let claimed = item.claim(&tawny, now, LEASE).unwrap();
        let take = |revision| block_on(store.take(&claimed, &tawny, now, revision));
        assert!(matches!(take(Revision::FIRST), Err(TakeError::Stale)));
        let current = Revision::FIRST.next();
        take(current).unwrap();
        assert!(matches!(
            take(current.next()),
            Err(TakeError::AlreadyHolding)
        ));
    }

    #[test]
    fn adds_work_and_verification_items() {
        let world = World::new();
        world.add("token-rotation", Task::Work).unwrap();
        world
            .add(
                "verify-token-rotation",
                Task::Verify(name("token-rotation")),
            )
            .unwrap();

        assert_eq!(
            world.board().unwrap(),
            vec![
                ("token-rotation".to_owned(), ItemState::Open),
                ("verify-token-rotation".to_owned(), ItemState::Open),
            ]
        );
    }

    #[test]
    fn work_without_an_outcome_is_refused() {
        let world = World::new();
        let without = |raw, task| NewItem {
            brief: Brief::default(),
            ..new_item(raw, task)
        };
        assert!(matches!(
            world.add_new(without("x", Task::Work)),
            Err(AddItemError::MissingOutcome)
        ));
        assert_eq!(world.board().unwrap(), []);

        world.add("x", Task::Work).unwrap();
        world
            .add_new(without("verify-x", Task::Verify(name("x"))))
            .unwrap();
    }

    #[test]
    fn every_linked_item_must_exist() {
        let world = World::new();
        world.add("x", Task::Work).unwrap();
        let linked = |raw, links| NewItem {
            links,
            ..new_item(raw, Task::Work)
        };
        let missing = || Some(name("missing"));
        for links in [
            Links {
                parent: missing(),
                ..Links::default()
            },
            Links {
                needs: [name("x"), name("missing")].into(),
                ..Links::default()
            },
            Links {
                reworks: missing(),
                ..Links::default()
            },
        ] {
            assert!(matches!(
                world.add_new(linked("y", links)),
                Err(AddItemError::UnknownLinkedItem(item)) if item == name("missing")
            ));
        }
        assert!(matches!(
            world.add_new(linked("y", Links { parent: Some(name("y")), ..Links::default() })),
            Err(AddItemError::UnknownLinkedItem(item)) if item == name("y")
        ));

        let links = Links {
            parent: Some(name("x")),
            needs: [name("x")].into(),
            reworks: Some(name("x")),
            project: None,
            decision: None,
            decided_in: None,
            issues: std::collections::BTreeSet::default(),
            design: Some(plumage_kernel::DesignWait {
                project: plumage_kernel::ProjectId::parse("shop").unwrap(),
                name: plumage_kernel::Line::parse("checkout").unwrap(),
            }),
        };
        let added = world.add_new(linked("y", links.clone())).unwrap();
        assert_eq!(added.links, links);
    }

    fn project(raw: &str) -> ProjectId {
        ProjectId::parse(raw).unwrap()
    }

    fn with_projects() -> World {
        let world = World::new();
        for raw in ["finch", "heron"] {
            let made = Project {
                id: project(raw),
                title: Title::parse(raw).unwrap(),
                created_at: UnixMillis::new(0),
                suspended: None,
            };
            block_on(world.store.add_project(&made)).unwrap();
        }
        world
    }

    fn work_in(raw: &str, repo: &str, of: Option<&str>) -> NewItem {
        NewItem {
            brief: Brief {
                repo: Some(RepoName::parse(repo).unwrap()),
                ..brief()
            },
            links: Links {
                project: of.map(project),
                ..Links::default()
            },
            ..new_item(raw, Task::Work)
        }
    }

    fn project_of(world: &World, raw: &str) -> Option<String> {
        let item = world.get(raw).unwrap();
        item.links.project.map(|project| project.to_string())
    }

    #[test]
    fn added_work_is_in_the_project_named_or_else_the_only_one_that_uses_its_repo() {
        let world = with_projects();
        world
            .add_new(work_in("named", "shell", Some("finch")))
            .unwrap();
        world.add_new(work_in("told", "shell", None)).unwrap();
        world
            .add_new(work_in("other", "shell", Some("heron")))
            .unwrap();
        world.add_new(work_in("untold", "shell", None)).unwrap();
        world.add_new(work_in("elsewhere", "nest", None)).unwrap();

        assert_eq!(project_of(&world, "told").as_deref(), Some("finch"));
        assert_eq!(project_of(&world, "other").as_deref(), Some("heron"));
        assert_eq!(project_of(&world, "untold"), None);
        assert_eq!(project_of(&world, "elsewhere"), None);
    }

    #[test]
    fn work_is_not_added_to_a_project_that_is_not_there_or_not_that_of_what_it_checks() {
        let world = with_projects();
        assert!(matches!(
            world.add_new(work_in("lost", "shell", Some("wren"))),
            Err(AddItemError::UnknownProject(unknown)) if unknown == project("wren")
        ));
        world
            .add_new(work_in("built", "shell", Some("finch")))
            .unwrap();
        let check = NewItem {
            links: Links {
                project: Some(project("heron")),
                ..Links::default()
            },
            ..new_item("check", Task::Verify(name("built")))
        };
        assert!(matches!(
            world.add_new(check),
            Err(AddItemError::BoundElsewhere { item, project: of })
                if item == name("built") && of == project("finch")
        ));
    }

    #[test]
    fn work_that_checks_or_reworks_other_work_is_in_its_project() {
        let world = with_projects();
        world
            .add_new(work_in("built", "shell", Some("finch")))
            .unwrap();
        world
            .add_new(work_in("other", "shell", Some("heron")))
            .unwrap();
        world.add("by-hand", Task::Verify(name("built"))).unwrap();
        let rework = world.fail("built", "tawny", "snowy");
        let check = world.build(rework.as_str(), "tawny");
        world.pass(&check);
        let again = world.verify_again(rework.as_str(), "7").unwrap();
        world.pass(&again);
        let landing = world
            .open_rework(rework.as_str(), "8", ReworkReason::Conflict)
            .unwrap();
        for made in [
            "by-hand",
            rework.as_str(),
            check.as_str(),
            again.as_str(),
            landing.as_str(),
        ] {
            assert_eq!(project_of(&world, made).as_deref(), Some("finch"), "{made}");
        }
    }

    fn move_to(world: &World, raw: &str, of: &str) -> Result<(), EditItemError> {
        let edit = EditItem {
            store: &world.store,
            clock: &world.clock,
        };
        let changes = ItemChanges {
            project: Some(project(of)),
            ..ItemChanges::default()
        };
        block_on(edit.run(&name(raw), &plume("kit"), &changes)).map(drop)
    }

    #[test]
    fn moving_an_item_to_a_project_takes_along_what_is_bound_to_it_in_any_state() {
        let world = with_projects();
        world
            .add_new(work_in("built", "shell", Some("finch")))
            .unwrap();
        world
            .add_new(work_in("other", "shell", Some("finch")))
            .unwrap();
        let rework = world.fail("built", "tawny", "snowy");
        world.claim(rework.as_str(), "tawny").unwrap();
        let held = world.get(rework.as_str()).unwrap().state;

        world.lose_next_update();
        move_to(&world, "built", "heron").unwrap();

        for moved in ["built", "verify-built", rework.as_str()] {
            assert_eq!(
                project_of(&world, moved).as_deref(),
                Some("heron"),
                "{moved}"
            );
            let edits = world.detail(moved).edits;
            assert_eq!(edits.len(), 1, "{moved}");
            assert_eq!(edits[0].changes[0].was, ["finch"], "{moved}");
        }
        assert_eq!(world.get(rework.as_str()).unwrap().state, held);
        assert_eq!(project_of(&world, "other").as_deref(), Some("finch"));

        move_to(&world, rework.as_str(), "finch").unwrap();
        assert_eq!(project_of(&world, "built").as_deref(), Some("finch"));
        assert!(matches!(
            move_to(&world, "built", "wren"),
            Err(EditItemError::UnknownProject(unknown)) if unknown == project("wren")
        ));
    }

    fn hold(world: &World, raw: &str, held: bool) -> Result<Option<ItemEdit>, EditItemError> {
        let edit = EditItem {
            store: &world.store,
            clock: &world.clock,
        };
        let changes = ItemChanges {
            hold_for_approval: Some(held),
            ..ItemChanges::default()
        };
        block_on(edit.run(&name(raw), &plume("kit"), &changes)).map(|(_, edit)| edit)
    }

    #[test]
    fn one_piece_is_held_for_approval_when_added_and_later_even_while_a_plume_holds_it() {
        let world = World::new();
        world
            .add_new(NewItem {
                brief: Brief {
                    hold_for_approval: true,
                    ..brief()
                },
                ..new_item("held-at-first", Task::Work)
            })
            .unwrap();
        assert!(world.get("held-at-first").unwrap().brief.hold_for_approval);
        world.add("later", Task::Work).unwrap();
        assert!(!world.get("later").unwrap().brief.hold_for_approval);

        world.claim("later", "tawny").unwrap();
        let claimed = world.get("later").unwrap().state;
        let edit = hold(&world, "later", true).unwrap().unwrap();

        assert_eq!(edit.changes[0].field, ItemField::HoldForApproval);
        assert_eq!(edit.changes[0].was, ["not held"]);
        let later = world.get("later").unwrap();
        assert!(later.brief.hold_for_approval);
        assert_eq!(later.state, claimed, "the plume keeps its claim");
        assert!(hold(&world, "later", true).unwrap().is_none());
        assert_eq!(
            hold(&world, "later", false).unwrap().unwrap().changes[0].was,
            ["held"]
        );
        assert!(!world.get("later").unwrap().brief.hold_for_approval);
    }

    #[test]
    fn work_that_is_done_can_be_held_for_approval_while_it_waits_to_merge() {
        let world = World::new();
        world.add("built", Task::Work).unwrap();
        world.build("built", "tawny");

        assert!(hold(&world, "built", true).unwrap().is_some());
        assert!(world.get("built").unwrap().brief.hold_for_approval);
        assert!(matches!(
            move_outcome(&world, "built"),
            Err(EditItemError::AlreadyDone)
        ));
    }

    fn move_outcome(world: &World, raw: &str) -> Result<(), EditItemError> {
        let edit = EditItem {
            store: &world.store,
            clock: &world.clock,
        };
        let changes = ItemChanges {
            priority: Some(true),
            ..ItemChanges::default()
        };
        block_on(edit.run(&name(raw), &plume("kit"), &changes)).map(drop)
    }

    #[test]
    fn work_takes_its_repos_default_checks_when_it_names_none() {
        let mut world = World::new();
        let repo = RepoName::parse("plumage").unwrap();
        let check = CheckCommand::parse("just check").unwrap();
        world.default_checks.add(repo.clone(), check.clone());
        let in_repo = |raw, task| NewItem {
            brief: Brief {
                repo: Some(repo.clone()),
                ..brief()
            },
            ..new_item(raw, task)
        };

        world.add_new(in_repo("x", Task::Work)).unwrap();
        world
            .add_new(in_repo("verify-x", Task::Verify(name("x"))))
            .unwrap();

        assert_eq!(world.get("x").unwrap().brief.checks, [check]);
        assert_eq!(world.get("verify-x").unwrap().brief.checks, []);
    }

    #[test]
    fn reads_one_item_as_of_now() {
        let world = World::new();
        assert!(matches!(world.get("x"), Err(GetItemError::NotFound)));

        world.add("x", Task::Work).unwrap();
        world.claim("x", "tawny").unwrap();
        assert!(matches!(
            world.get("x").unwrap().state,
            ItemState::Claimed(_)
        ));
        world.clock.advance(Duration::from_secs(61));
        assert_eq!(world.get("x").unwrap().state, ItemState::Open);

        world.store.set_unavailable(true);
        assert!(matches!(world.get("x"), Err(GetItemError::Unavailable(_))));
    }

    #[test]
    fn refuses_duplicate_items() {
        let world = World::new();
        world.add("token-rotation", Task::Work).unwrap();

        assert!(matches!(
            world.add("token-rotation", Task::Work),
            Err(AddItemError::AlreadyExists)
        ));
    }

    #[test]
    fn a_verification_needs_existing_work() {
        let world = World::new();
        assert!(matches!(
            world.add("verify-x", Task::Verify(name("x"))),
            Err(AddItemError::UnknownVerifiedItem(missing)) if missing == name("x")
        ));

        world.add("x", Task::Work).unwrap();
        world.add("verify-x", Task::Verify(name("x"))).unwrap();
        assert!(matches!(
            world.add("verify-verify-x", Task::Verify(name("verify-x"))),
            Err(AddItemError::VerifiesAVerification)
        ));
    }

    #[test]
    fn adding_reports_an_unavailable_store() {
        let world = World::new();
        world.store.set_unavailable(true);
        assert!(matches!(
            world.add("x", Task::Work),
            Err(AddItemError::Unavailable(_))
        ));
        assert!(matches!(
            world.add("verify-x", Task::Verify(name("x"))),
            Err(AddItemError::Unavailable(_))
        ));
    }

    #[test]
    fn one_plume_holds_an_item_at_a_time() {
        let world = World::new();
        world.add("x", Task::Work).unwrap();
        world.claim("x", "tawny").unwrap();

        assert!(matches!(
            world.claim("x", "snowy"),
            Err(ClaimItemError::ClaimedByOther { by }) if by == plume("tawny")
        ));
    }

    #[test]
    fn a_lapsed_claim_frees_the_item() {
        let world = World::new();
        world.add("x", Task::Work).unwrap();
        world.claim("x", "tawny").unwrap();
        world.clock.advance(Duration::from_secs(61));

        assert_eq!(
            world.board().unwrap(),
            vec![("x".to_owned(), ItemState::Open)]
        );
        world.claim("x", "snowy").unwrap();
        assert!(matches!(
            world.act("x", "tawny", ClaimAction::Renew),
            Err(ActOnClaimError::ClaimedByOther { by }) if by == plume("snowy")
        ));
    }

    #[test]
    fn the_plume_that_built_the_work_can_verify_it() {
        let world = World::new();
        world.add("x", Task::Work).unwrap();
        world.add("verify-x", Task::Verify(name("x"))).unwrap();
        assert_eq!(world.build("x", "tawny"), name("verify-x"));

        world.claim("verify-x", "tawny").unwrap();
        let passed = world.judge("verify-x", "tawny", Verdict::Pass);
        assert_eq!(passed.unwrap(), None);
    }

    #[test]
    fn claiming_reports_missing_and_done_items() {
        let world = World::new();
        assert!(matches!(
            world.claim("x", "tawny"),
            Err(ClaimItemError::NotFound)
        ));

        world.add("x", Task::Work).unwrap();
        world.build("x", "tawny");
        assert!(matches!(
            world.claim("x", "snowy"),
            Err(ClaimItemError::AlreadyDone)
        ));
    }

    #[test]
    fn claiming_retries_lost_races_then_gives_up() {
        let world = World::new();
        world.add("x", Task::Work).unwrap();

        world.store.lose_next_updates(2);
        world.claim("x", "tawny").unwrap();

        world.store.lose_next_updates(3);
        assert!(matches!(
            world.claim("x", "tawny"),
            Err(ClaimItemError::Contended)
        ));
    }

    #[test]
    fn claiming_reports_an_unavailable_store() {
        let world = World::new();
        world.add("x", Task::Work).unwrap();
        world.store.set_unavailable(true);
        assert!(matches!(
            world.claim("x", "tawny"),
            Err(ClaimItemError::Unavailable(_))
        ));
    }

    #[test]
    fn a_plume_that_holds_an_item_is_assigned_the_same_one() {
        let world = World::new();
        world.add_here("a", Task::Work);
        world.add_here("b", Task::Work);

        assert_eq!(world.assign("tawny").unwrap().as_deref(), Some("a"));
        let claimed = world.get("a").unwrap();
        world.clock.advance(Duration::from_secs(30));
        assert_eq!(world.assign("tawny").unwrap().as_deref(), Some("a"));
        assert_eq!(world.get("a").unwrap(), claimed);
        assert_eq!(world.assign("snowy").unwrap().as_deref(), Some("b"));
        assert_eq!(world.assign("barn").unwrap(), None);
    }

    #[test]
    fn a_finished_or_given_up_item_is_not_assigned_to_the_plume_again() {
        let world = World::new();
        world.add_here("a", Task::Work);
        world.add_here("b", Task::Work);
        world.add_here("verify-a", Task::Verify(name("a")));

        world.assign("tawny").unwrap();
        world.build("a", "tawny");
        assert_eq!(world.assign("snowy").unwrap().as_deref(), Some("verify-a"));
        assert_eq!(world.assign("tawny").unwrap().as_deref(), Some("b"));

        let split = ClaimAction::Release(ReleaseReason::Split);
        world.act("b", "tawny", split).unwrap();
        assert_eq!(world.assign("tawny").unwrap().as_deref(), Some("b"));

        let give_up = ClaimAction::Release(ReleaseReason::GaveUp);
        world.act("b", "tawny", give_up).unwrap();
        assert_eq!(world.assign("tawny").unwrap(), None);
        world.claim("b", "tawny").unwrap();
    }

    #[test]
    fn an_item_lost_to_another_plume_is_passed_over_for_the_rest() {
        let world = World::new();
        world.add_here("a", Task::Work);
        world.add_here("b", Task::Work);

        world.store.lose_next_updates(1);
        assert_eq!(world.assign("tawny").unwrap().as_deref(), Some("b"));
        world.store.lose_next_updates(2);
        assert_eq!(world.assign("snowy").unwrap().as_deref(), Some("a"));
    }

    #[test]
    fn assigning_an_item_reports_contention_and_an_unavailable_store() {
        let world = World::new();
        world.add_here("a", Task::Work);
        world.store.lose_next_updates(3);
        assert!(matches!(
            world.assign("tawny"),
            Err(AssignItemError::Contended)
        ));
        world.store.set_unavailable(true);
        assert!(matches!(
            world.assign("tawny"),
            Err(AssignItemError::Unavailable(_))
        ));
    }

    #[test]
    fn renew_release_and_finish() {
        let world = World::new();
        world.add("x", Task::Work).unwrap();
        world.claim("x", "tawny").unwrap();

        world.clock.advance(Duration::from_secs(50));
        world.act("x", "tawny", ClaimAction::Renew).unwrap();
        world.clock.advance(Duration::from_secs(50));
        world
            .act("x", "tawny", ClaimAction::Release(ReleaseReason::GaveUp))
            .unwrap();
        assert_eq!(
            world.board().unwrap(),
            vec![("x".to_owned(), ItemState::Open)]
        );

        world.build("x", "snowy");
        assert!(matches!(
            world.board().unwrap().as_slice(),
            [(_, ItemState::Open), (_, ItemState::Done(done))] if done.by == plume("snowy")
        ));
    }

    #[test]
    fn a_second_plume_giving_up_flags_the_item_until_a_person_allows_it() {
        let world = World::new();
        world.add("x", Task::Work).unwrap();
        let give_up = ClaimAction::Release(ReleaseReason::GaveUp);
        world.claim("x", "tawny").unwrap();
        world.act("x", "tawny", give_up).unwrap();
        assert!(!world.get("x").unwrap().needs_person);
        world.claim("x", "snowy").unwrap();
        world.act("x", "snowy", give_up).unwrap();
        let flagged = world.get("x").unwrap();
        assert!(flagged.needs_person);
        assert_eq!(world.detail("x").progress.len(), 1);
        assert!(matches!(
            world.claim("x", "barn"),
            Err(ClaimItemError::NeedsPerson)
        ));
        let allowed = world.allow("x").unwrap();
        assert!(!allowed.needs_person && allowed.given_up_by.is_empty());
        world.claim("x", "barn").unwrap();
    }

    #[test]
    fn an_item_held_back_by_every_plume_is_offered_again_once_the_other_work_ends() {
        let world = World::new();
        world.add_here("x", Task::Work);
        world.add_here("other", Task::Work);
        let overlapping = ClaimAction::Release(ReleaseReason::Overlapping);
        for who in ["tawny", "snowy", "barn"] {
            world.claim("x", who).unwrap();
            world.act("x", who, overlapping).unwrap();
        }
        let held = world.get("x").unwrap();
        assert!(!held.needs_person && held.given_up_by.is_empty());
        assert_eq!(held.held_back_by.len(), 3);
        world.claim("other", "owl").unwrap();
        for who in ["tawny", "snowy", "barn"] {
            assert_eq!(world.assign(who).unwrap(), None);
        }

        world.clock.advance(Duration::from_secs(1));
        world.submit("other", "owl", "Done.").unwrap();
        let report = world
            .report("other", "owl", built_at("other"), &[])
            .unwrap();
        world
            .claim(report.verification.unwrap().as_str(), "owl")
            .unwrap();
        for who in ["tawny", "snowy", "barn"] {
            assert_eq!(world.assign(who).unwrap().as_deref(), Some("x"));
            world
                .act("x", who, ClaimAction::Release(ReleaseReason::Split))
                .unwrap();
        }
        assert!(!world.get("x").unwrap().needs_person);
    }

    #[test]
    fn a_paused_plume_keeps_its_item_until_the_limit() {
        let world = World::new();
        world.add("x", Task::Work).unwrap();
        world.claim("x", "tawny").unwrap();
        world.act("x", "tawny", ClaimAction::Pause).unwrap();
        world.clock.advance(Duration::from_hours(5));
        world.act("x", "tawny", ClaimAction::Pause).unwrap();
        assert!(matches!(
            world.claim("x", "snowy"),
            Err(ClaimItemError::ClaimedByOther { .. })
        ));
        world.clock.advance(Duration::from_hours(3));
        assert!(matches!(
            world.act("x", "tawny", ClaimAction::Pause),
            Err(ActOnClaimError::LeaseExpired)
        ));
        world.claim("x", "snowy").unwrap();
    }

    #[test]
    fn acting_on_a_claim_reports_every_refusal() {
        let world = World::new();
        assert!(matches!(
            world.act("x", "tawny", ClaimAction::Renew),
            Err(ActOnClaimError::NotFound)
        ));

        world.add("x", Task::Work).unwrap();
        assert!(matches!(
            world.act("x", "tawny", ClaimAction::Pause),
            Err(ActOnClaimError::NotClaimed)
        ));

        world.claim("x", "tawny").unwrap();
        world.clock.advance(Duration::from_secs(60));
        assert!(matches!(
            world.act("x", "tawny", ClaimAction::Renew),
            Err(ActOnClaimError::LeaseExpired)
        ));

        world.build("x", "tawny");
        assert!(matches!(
            world.act("x", "tawny", ClaimAction::Release(ReleaseReason::GaveUp)),
            Err(ActOnClaimError::AlreadyDone)
        ));
    }

    #[test]
    fn acting_on_a_claim_retries_lost_races_then_gives_up() {
        let world = World::new();
        world.add("x", Task::Work).unwrap();
        world.claim("x", "tawny").unwrap();

        world.store.lose_next_updates(3);
        assert!(matches!(
            world.act("x", "tawny", ClaimAction::Renew),
            Err(ActOnClaimError::Contended)
        ));
    }

    #[test]
    fn acting_on_a_claim_reports_an_unavailable_store() {
        let world = World::new();
        world.add("x", Task::Work).unwrap();
        world.claim("x", "tawny").unwrap();
        world.store.set_unavailable(true);

        assert!(matches!(
            world.act("x", "tawny", ClaimAction::Renew),
            Err(ActOnClaimError::Unavailable(_))
        ));
        assert!(matches!(world.board(), Err(ListBoardError::Unavailable(_))));
    }

    #[test]
    fn a_holder_adds_notes_and_submits_without_changing_its_claim() {
        let world = World::new();
        world.add("x", Task::Work).unwrap();
        world.claim("x", "tawny").unwrap();
        let claimed = world.get("x").unwrap();
        world.clock.advance(Duration::from_secs(10));

        world.save_progress("x", "tawny").unwrap();
        world.store.lose_next_updates(2);
        world.save_progress("x", "tawny").unwrap();
        world.submit("x", "tawny", "First try.").unwrap();
        world.store.lose_next_updates(2);
        world.submit("x", "tawny", "Tokens now rotate.").unwrap();

        assert_eq!(world.get("x").unwrap().state, claimed.state);
        let detail = block_on(world.store.detail(&name("x"))).unwrap().unwrap();
        assert_eq!(detail.progress.len(), 2);
        assert_eq!(detail.progress[0].by, plume("tawny"));
        assert_eq!(detail.progress[0].at, UnixMillis::new(10_000));
        let result = detail.result.unwrap();
        assert_eq!(result.summary.as_str(), "Tokens now rotate.");
        assert!(result.final_commit.is_some());
        assert_eq!(result.checked, None);
    }

    #[test]
    fn a_status_is_kept_apart_from_progress_and_changes_nothing_else() {
        let world = World::new();
        world.add("x", Task::Work).unwrap();
        world.claim("x", "tawny").unwrap();
        let claimed = world.get("x").unwrap();
        world.clock.advance(Duration::from_secs(10));

        world.report_status("x", "tawny", Phase::Reading).unwrap();
        world.store.lose_next_updates(2);
        world.report_status("x", "tawny", Phase::Building).unwrap();

        assert_eq!(world.get("x").unwrap().state, claimed.state);
        let detail = block_on(world.store.detail(&name("x"))).unwrap().unwrap();
        assert_eq!(detail.progress.len(), 0);
        let status = detail.status.unwrap();
        assert_eq!(status.phase, Phase::Building);
        assert_eq!(status.by, plume("tawny"));
        assert_eq!(status.at, UnixMillis::new(10_000));
    }

    #[test]
    fn what_the_roost_sees_is_kept_apart_from_what_the_plume_says() {
        let world = World::new();
        world.add("x", Task::Work).unwrap();
        world.claim("x", "tawny").unwrap();

        world.report_status("x", "tawny", Phase::Reading).unwrap();
        world.clock.advance(Duration::from_secs(5));
        world
            .say_status("x", "tawny", StatusSource::Observed, Phase::Checking)
            .unwrap();

        let detail = block_on(world.store.detail(&name("x"))).unwrap().unwrap();
        assert_eq!(detail.status.unwrap().phase, Phase::Reading);
        let observed = detail.observed.unwrap();
        assert_eq!(observed.phase, Phase::Checking);
        assert_eq!(observed.at, UnixMillis::new(5_000));
    }

    #[test]
    fn reporting_status_reports_every_refusal() {
        let world = World::new();
        assert!(matches!(
            world.report_status("x", "tawny", Phase::Reading),
            Err(ReportStatusError::NotFound)
        ));
        world.add("x", Task::Work).unwrap();
        assert!(matches!(
            world.report_status("x", "tawny", Phase::Reading),
            Err(ReportStatusError::NotClaimed)
        ));
        world.claim("x", "tawny").unwrap();
        world.store.lose_next_updates(3);
        assert!(matches!(
            world.report_status("x", "tawny", Phase::Reading),
            Err(ReportStatusError::Contended)
        ));
        world.store.set_unavailable(true);
        assert!(matches!(
            world.report_status("x", "tawny", Phase::Reading),
            Err(ReportStatusError::Unavailable(_))
        ));
        world.store.set_unavailable(false);
        world.clock.advance(Duration::from_secs(60));
        assert!(matches!(
            world.report_status("x", "tawny", Phase::Reading),
            Err(ReportStatusError::LeaseExpired)
        ));
        world.claim("x", "snowy").unwrap();
        assert!(matches!(
            world.report_status("x", "tawny", Phase::Reading),
            Err(ReportStatusError::ClaimedByOther { by }) if by == plume("snowy")
        ));
        world.build("x", "snowy");
        assert!(matches!(
            world.report_status("x", "tawny", Phase::Reading),
            Err(ReportStatusError::AlreadyDone)
        ));
    }

    #[test]
    fn saving_progress_reports_every_refusal() {
        let world = World::new();
        assert!(matches!(
            world.save_progress("x", "tawny"),
            Err(SaveProgressError::NotFound)
        ));
        world.add("x", Task::Work).unwrap();
        assert!(matches!(
            world.save_progress("x", "tawny"),
            Err(SaveProgressError::NotClaimed)
        ));
        world.claim("x", "tawny").unwrap();
        world.store.lose_next_updates(3);
        assert!(matches!(
            world.save_progress("x", "tawny"),
            Err(SaveProgressError::Contended)
        ));
        world.store.set_unavailable(true);
        assert!(matches!(
            world.save_progress("x", "tawny"),
            Err(SaveProgressError::Unavailable(_))
        ));
        world.store.set_unavailable(false);
        world.clock.advance(Duration::from_secs(60));
        assert!(matches!(
            world.save_progress("x", "tawny"),
            Err(SaveProgressError::LeaseExpired)
        ));
        world.claim("x", "snowy").unwrap();
        assert!(matches!(
            world.save_progress("x", "tawny"),
            Err(SaveProgressError::ClaimedByOther { by }) if by == plume("snowy")
        ));
        world.build("x", "snowy");
        assert!(matches!(
            world.save_progress("x", "tawny"),
            Err(SaveProgressError::AlreadyDone)
        ));
    }

    fn merge_wait() -> MergeWait {
        MergeWait {
            why: Line::parse("it changes guarded files: Cargo.toml").unwrap(),
            pull_request: Line::parse("https://example.test/pull/7").unwrap(),
            gate: None,
        }
    }

    #[test]
    fn the_pictures_merged_work_changed_are_kept_once_with_it() {
        let world = World::new();
        world.add("x", Task::Work).unwrap();
        world.build("x", "tawny");
        world.report_landed("x", &["pictures/a.png"]).unwrap();
        world.report_landed("x", &["pictures/b.png"]).unwrap();
        assert_eq!(
            world.landed_pictures(),
            vec![("x".to_owned(), vec!["pictures/a.png".to_owned()])]
        );
        assert_eq!(world.get("x").unwrap().merge_wait, None);
    }

    #[test]
    fn pictures_of_work_not_done_waiting_or_withdrawn_are_not_kept() {
        let world = World::new();
        world.add("open", Task::Work).unwrap();
        world.report_landed("open", &["pictures/a.png"]).unwrap();
        world.add("waits", Task::Work).unwrap();
        world.build("waits", "tawny");
        world.report_merge("waits", Some(merge_wait())).unwrap();
        world.report_merge("waits", None).unwrap();
        world.report_landed("waits", &[]).unwrap();
        assert_eq!(world.landed_pictures(), Vec::new());
        assert!(matches!(
            world.report_landed("nobody", &["pictures/a.png"]),
            Err(ReportMergeError::NotFound)
        ));
    }

    #[test]
    fn done_work_waits_for_a_person_to_merge_it_until_it_is_merged() {
        let world = World::new();
        world.add("x", Task::Work).unwrap();
        world.build("x", "tawny");

        world.report_merge("x", Some(merge_wait())).unwrap();
        world.report_merge("x", Some(merge_wait())).unwrap();
        assert_eq!(
            world.get("x").unwrap().merge_wait,
            Some(Box::new(merge_wait()))
        );

        world.report_merge("x", None).unwrap();
        world.report_merge("x", None).unwrap();
        assert_eq!(world.get("x").unwrap().merge_wait, None);
    }

    #[test]
    fn a_merge_wait_is_refused_for_work_that_is_not_done_and_reports_every_failure() {
        let world = World::new();
        assert!(matches!(
            world.report_merge("x", None),
            Err(ReportMergeError::NotFound)
        ));
        world.add("x", Task::Work).unwrap();
        assert!(matches!(
            world.report_merge("x", Some(merge_wait())),
            Err(ReportMergeError::NotDoneWork)
        ));
        world.build("x", "tawny");
        world.store.lose_next_updates(3);
        assert!(matches!(
            world.report_merge("x", Some(merge_wait())),
            Err(ReportMergeError::Contended)
        ));
        world.store.set_unavailable(true);
        assert!(matches!(
            world.report_merge("x", Some(merge_wait())),
            Err(ReportMergeError::Unavailable(_))
        ));
    }

    #[test]
    fn submitting_reports_every_refusal() {
        let world = World::new();
        assert!(matches!(
            world.submit("x", "tawny", "Done."),
            Err(SubmitItemError::NotFound)
        ));
        world.add("x", Task::Work).unwrap();
        assert!(matches!(
            world.submit("x", "tawny", "Done."),
            Err(SubmitItemError::NotClaimed)
        ));
        world.claim("x", "tawny").unwrap();
        world.store.lose_next_updates(3);
        assert!(matches!(
            world.submit("x", "tawny", "Done."),
            Err(SubmitItemError::Contended)
        ));
        world.store.set_unavailable(true);
        assert!(matches!(
            world.submit("x", "tawny", "Done."),
            Err(SubmitItemError::Unavailable(_))
        ));
        world.store.set_unavailable(false);
        world.clock.advance(Duration::from_secs(60));
        assert!(matches!(
            world.submit("x", "tawny", "Done."),
            Err(SubmitItemError::LeaseExpired)
        ));
        world.claim("x", "snowy").unwrap();
        assert!(matches!(
            world.submit("x", "tawny", "Done."),
            Err(SubmitItemError::ClaimedByOther { by }) if by == plume("snowy")
        ));
        world.build("x", "snowy");
        assert!(matches!(
            world.submit("x", "tawny", "Done."),
            Err(SubmitItemError::AlreadyDone)
        ));
    }

    const CHECKS: [&str; 2] = ["just check", "just test"];
    const PASSED: [(&str, bool); 2] = [("just check", true), ("just test", true)];
    const FAILED: [(&str, bool); 2] = [("just check", true), ("just test", false)];

    fn checked_world() -> World {
        let world = World::new();
        let brief = Brief {
            repo: Some(RepoName::parse("plumage").unwrap()),
            checks: CHECKS.map(|raw| raw.parse().unwrap()).into(),
            ..brief()
        };
        world
            .add_new(NewItem {
                brief,
                ..new_item("x", Task::Work)
            })
            .unwrap();
        world.claim("x", "tawny").unwrap();
        world
    }

    #[test]
    fn passing_checks_close_the_work_and_open_its_verification() {
        let world = checked_world();
        world.submit("x", "tawny", "Done.").unwrap();
        world.store.lose_next_updates(2);
        let report = world.report("x", "tawny", "a", &PASSED).unwrap();
        assert_eq!(
            report,
            CheckReport {
                passed: true,
                failed_tries: 0,
                verification: Some(name("verify-x")),
            }
        );
        assert!(matches!(world.get("x").unwrap().state, ItemState::Done(_)));
        let verification = world.get("verify-x").unwrap();
        assert_eq!(verification.task, Task::Verify(name("x")));
        assert_eq!(verification.brief.base_commit, Some(commit("a")));
        assert!(world.detail("x").result.unwrap().checked.is_some());

        world.clock.advance(Duration::from_secs(90));
        for repeated in [&PASSED, &FAILED] {
            assert_eq!(world.report("x", "tawny", "a", repeated).unwrap(), report);
        }
        assert_eq!(world.board().unwrap().len(), 2);
        assert_eq!(world.assign("snowy").unwrap().as_deref(), Some("verify-x"));
    }

    #[test]
    fn failed_checks_keep_the_item_with_the_plume() {
        let world = checked_world();
        for (tries, digit) in [(1, "a"), (2, "b")] {
            world
                .hand_in("x", "tawny", "Done.", Some(digit), None)
                .unwrap();
            for _ in 0..2 {
                let report = world.report("x", "tawny", digit, &FAILED).unwrap();
                assert_eq!(
                    report,
                    CheckReport {
                        passed: false,
                        failed_tries: tries,
                        verification: None,
                    }
                );
            }
        }
        assert!(matches!(
            world.report("x", "tawny", "a", &PASSED),
            Err(ReportChecksError::OtherCommit)
        ));
        assert_eq!(world.board().unwrap().len(), 1);
        assert_eq!(world.get("x").unwrap().failed_tries(), 2);
        let recorded = world.detail("x").result.unwrap().checked.unwrap();
        assert!(!recorded.runs.all_passed());
    }

    #[test]
    fn reporting_checks_reports_every_refusal() {
        let world = checked_world();
        let report = |raw, who| world.report(raw, who, "a", &PASSED);
        assert!(matches!(
            report("missing", "tawny"),
            Err(ReportChecksError::NotFound)
        ));
        assert!(matches!(
            report("x", "tawny"),
            Err(ReportChecksError::NotSubmitted)
        ));
        assert!(matches!(
            report("x", "snowy"),
            Err(ReportChecksError::ClaimedByOther { by }) if by == plume("tawny")
        ));
        world.submit("x", "tawny", "Done.").unwrap();
        assert!(matches!(
            world.report("x", "tawny", "a", &PASSED[..1]),
            Err(ReportChecksError::ChecksDiffer)
        ));
        world.store.lose_next_updates(3);
        assert!(matches!(
            report("x", "tawny"),
            Err(ReportChecksError::Contended)
        ));
        world.store.set_unavailable(true);
        assert!(matches!(
            report("x", "tawny"),
            Err(ReportChecksError::Unavailable(_))
        ));
        world.store.set_unavailable(false);
        world.clock.advance(Duration::from_secs(60));
        assert!(matches!(
            report("x", "tawny"),
            Err(ReportChecksError::LeaseExpired)
        ));
        world.claim("x", "tawny").unwrap();
        let release = ClaimAction::Release(ReleaseReason::GaveUp);
        world.act("x", "tawny", release).unwrap();
        assert!(matches!(
            report("x", "tawny"),
            Err(ReportChecksError::NotClaimed)
        ));
        world.claim("x", "tawny").unwrap();
        report("x", "tawny").unwrap();
        assert!(matches!(
            report("x", "snowy"),
            Err(ReportChecksError::AlreadyDone)
        ));
        world.claim("verify-x", "snowy").unwrap();
        assert!(matches!(
            report("verify-x", "snowy"),
            Err(ReportChecksError::ChecksOnVerification)
        ));
    }

    #[test]
    fn a_failing_verdict_opens_a_rework_once() {
        let world = World::new();
        world.add("x", Task::Work).unwrap();
        world.build("x", "tawny");
        world.claim("verify-x", "snowy").unwrap();
        world.store.lose_next_updates(2);
        for _ in 0..2 {
            let rework = world.judge("verify-x", "snowy", Verdict::Fail).unwrap();
            assert_eq!(rework, Some(name("x-rework-1")));
        }
        assert!(matches!(
            world.judge("verify-x", "snowy", Verdict::Pass),
            Err(SubmitItemError::AlreadyDone)
        ));
        assert_eq!(world.board().unwrap().len(), 3);

        let rework = world.detail("x-rework-1");
        assert_eq!(rework.item.links.reworks, Some(name("x")));
        assert_eq!(rework.item.brief.base_commit, Some(commit("a")));
        let reasons = rework.progress[0].note.learned.as_ref().unwrap();
        assert_eq!(reasons.as_str(), "Old tokens still work.");
        assert_eq!(world.detail("verify-x").result.unwrap().summary, *reasons);
    }

    #[test]
    fn what_needs_work_whose_rework_was_withdrawn_waits_on_it_for_a_person() {
        let world = World::new();
        world.add_here("x", Task::Work);
        world.build("x", "tawny");
        world.claim("verify-x", "snowy").unwrap();
        let rework = world
            .judge("verify-x", "snowy", Verdict::Fail)
            .unwrap()
            .unwrap();
        world
            .add_new(NewItem {
                links: Links {
                    needs: [name("x")].into(),
                    ..Links::default()
                },
                ..new_item("on-x", Task::Work)
            })
            .unwrap();
        let withdraw = WithdrawItem {
            store: &world.store,
            clock: &world.clock,
        };
        let reason = "Not worth redoing.".parse().unwrap();
        block_on(withdraw.run(&rework, &plume("kit"), &reason)).unwrap();

        let list = ListBoard {
            store: &world.store,
            clock: &world.clock,
        };
        let board = block_on(list.run()).unwrap();
        assert_eq!(
            board.waits_on_withdrawn.get(&name("on-x")),
            Some(&vec![rework.clone()])
        );
        let get = GetItem {
            store: &world.store,
            clock: &world.clock,
        };
        let view = block_on(get.run(&name("on-x"))).unwrap();
        assert_eq!(view.waits_on_withdrawn, [rework]);
    }

    #[test]
    fn an_open_item_that_no_roost_could_serve_is_listed_with_what_is_missing() {
        let world = World::new();
        world.add_new(new_item("nameless", Task::Work)).unwrap();
        world
            .add_new(NewItem {
                brief: Brief {
                    repo: Some(RepoName::parse("plumage").unwrap()),
                    reads: [RepoName::parse("docs").unwrap()].into(),
                    ..brief()
                },
                ..new_item("reading", Task::Work)
            })
            .unwrap();
        world.add_here("served", Task::Work);
        assert_eq!(world.assign("wren").unwrap().as_deref(), Some("served"));

        let list = ListBoard {
            store: &world.store,
            clock: &world.clock,
        };
        let board = block_on(list.run()).unwrap();
        let docs = RepoName::parse("docs").unwrap();
        assert_eq!(
            board.repo_gaps.get(&name("nameless")),
            Some(&RepoGap::NamesNone)
        );
        assert_eq!(
            board.repo_gaps.get(&name("reading")),
            Some(&RepoGap::Unserved(vec![docs.clone()]))
        );
        assert_eq!(board.repo_gaps.len(), 2);
        let get = GetItem {
            store: &world.store,
            clock: &world.clock,
        };
        let view = block_on(get.run(&name("nameless"))).unwrap();
        assert_eq!(view.repo_gap, Some(RepoGap::NamesNone));
        let view = block_on(get.run(&name("reading"))).unwrap();
        assert_eq!(view.repo_gap, Some(RepoGap::Unserved(vec![docs])));
    }

    #[test]
    fn an_open_item_whose_repo_is_held_by_busy_plumes_says_so_and_whether_plumage_is_paused() {
        let world = World::new();
        world.add_here("served", Task::Work);
        world.claim("served", "wren").unwrap();
        world.add_here("waiting", Task::Work);
        let list = ListBoard {
            store: &world.store,
            clock: &world.clock,
        };
        let board = block_on(list.run()).unwrap();
        assert_eq!(
            board.repo_gaps.get(&name("waiting")),
            Some(&RepoGap::Busy { paused: false })
        );
        world.act("served", "wren", ClaimAction::Pause).unwrap();
        let board = block_on(list.run()).unwrap();
        assert_eq!(
            board.repo_gaps.get(&name("waiting")),
            Some(&RepoGap::Busy { paused: true })
        );
        let get = GetItem {
            store: &world.store,
            clock: &world.clock,
        };
        let view = block_on(get.run(&name("waiting"))).unwrap();
        assert_eq!(view.repo_gap, Some(RepoGap::Busy { paused: true }));
    }

    fn assign_with_repos(world: &World, who: &str, repos: &[&str]) -> Option<String> {
        let assign = AssignItem {
            store: &world.store,
            clock: &world.clock,
            lease: LEASE,
        };
        let assignee = Assignee {
            craft: None,
            plume: plume(who),
            repos: repos
                .iter()
                .map(|repo| RepoName::parse(repo).unwrap())
                .collect(),
            tags: BTreeSet::new(),
            explains_questions: true,
        };
        block_on(assign.run(&assignee))
            .unwrap()
            .map(|item| item.name.to_string())
    }

    fn keep_working_for(world: &World, raw: &str, who: &str, minutes: u64) {
        for _ in 0..minutes * 2 {
            world.clock.advance(Duration::from_secs(30));
            world.act(raw, who, ClaimAction::Renew).unwrap();
        }
    }

    #[test]
    fn an_open_item_waits_on_plumes_that_are_busy_in_every_repo_it_needs() {
        let world = World::new();
        world.add_here("served", Task::Work);
        assert_eq!(
            assign_with_repos(&world, "wren", &["plumage", "docs"]).as_deref(),
            Some("served")
        );
        world
            .add_new(NewItem {
                brief: Brief {
                    repo: Some(RepoName::parse("plumage").unwrap()),
                    reads: [RepoName::parse("docs").unwrap()].into(),
                    ..brief()
                },
                ..new_item("reading", Task::Work)
            })
            .unwrap();
        let list = ListBoard {
            store: &world.store,
            clock: &world.clock,
        };
        let get = GetItem {
            store: &world.store,
            clock: &world.clock,
        };
        let gap = || {
            let board = block_on(list.run()).unwrap();
            let view = block_on(get.run(&name("reading"))).unwrap();
            assert_eq!(
                board.repo_gaps.get(&name("reading")),
                view.repo_gap.as_ref()
            );
            view.repo_gap
        };
        assert_eq!(gap(), Some(RepoGap::Busy { paused: false }));
        keep_working_for(&world, "served", "wren", 11);
        assert_eq!(gap(), Some(RepoGap::Busy { paused: false }));
        world.act("served", "wren", ClaimAction::Pause).unwrap();
        assert_eq!(gap(), Some(RepoGap::Busy { paused: true }));
    }

    #[test]
    fn plumage_paused_at_once_says_so_while_the_repo_was_asked_for_lately() {
        let world = World::new();
        world.add_here("served", Task::Work);
        world.add_here("waiting", Task::Work);
        assert_eq!(
            assign_with_repos(&world, "wren", &["plumage"]).as_deref(),
            Some("served")
        );
        world.act("served", "wren", ClaimAction::Pause).unwrap();
        let get = GetItem {
            store: &world.store,
            clock: &world.clock,
        };
        let view = block_on(get.run(&name("waiting"))).unwrap();
        assert_eq!(view.repo_gap, Some(RepoGap::Busy { paused: true }));
    }

    #[test]
    fn work_only_waiting_for_checks_never_says_plumage_is_paused() {
        let world = World::new();
        world.add_here("served", Task::Work);
        world.add_here("waiting", Task::Work);
        assert_eq!(
            assign_with_repos(&world, "wren", &["plumage"]).as_deref(),
            Some("served")
        );
        world
            .act("served", "wren", ClaimAction::AwaitChecks)
            .unwrap();
        let list = ListBoard {
            store: &world.store,
            clock: &world.clock,
        };
        let board = block_on(list.run()).unwrap();
        assert_eq!(board.repo_gaps.get(&name("waiting")), None);
        let get = GetItem {
            store: &world.store,
            clock: &world.clock,
        };
        let view = block_on(get.run(&name("waiting"))).unwrap();
        assert_eq!(view.repo_gap, None);
    }

    #[test]
    fn a_free_plume_that_asked_lately_gives_no_reason_after_its_work_is_given_up() {
        let world = World::new();
        world.add_here("served", Task::Work);
        world.add_here("waiting", Task::Work);
        assert_eq!(
            assign_with_repos(&world, "wren", &["plumage"]).as_deref(),
            Some("served")
        );
        world
            .act(
                "served",
                "wren",
                ClaimAction::Release(ReleaseReason::GaveUp),
            )
            .unwrap();
        let list = ListBoard {
            store: &world.store,
            clock: &world.clock,
        };
        let board = block_on(list.run()).unwrap();
        assert_eq!(board.repo_gaps.get(&name("waiting")), None);
        let get = GetItem {
            store: &world.store,
            clock: &world.clock,
        };
        let view = block_on(get.run(&name("waiting"))).unwrap();
        assert_eq!(view.repo_gap, None);
    }

    #[test]
    fn a_free_plume_that_asked_lately_gives_no_reason_when_its_other_work_waits_for_checks() {
        let world = World::new();
        world.add_here("served", Task::Work);
        world.add_here("waiting", Task::Work);
        assert_eq!(
            assign_with_repos(&world, "wren", &["plumage"]).as_deref(),
            Some("served")
        );
        world
            .act("served", "wren", ClaimAction::AwaitChecks)
            .unwrap();
        let list = ListBoard {
            store: &world.store,
            clock: &world.clock,
        };
        let board = block_on(list.run()).unwrap();
        assert_eq!(board.repo_gaps.get(&name("waiting")), None);
        let get = GetItem {
            store: &world.store,
            clock: &world.clock,
        };
        let view = block_on(get.run(&name("waiting"))).unwrap();
        assert_eq!(view.repo_gap, None);
    }

    #[test]
    fn work_waiting_for_checks_beside_really_paused_work_still_says_plumage_is_paused() {
        let world = World::new();
        world.add_here("served", Task::Work);
        world.add_here("held", Task::Work);
        let checking = assign_with_repos(&world, "wren", &["plumage"]).unwrap();
        let pausing = assign_with_repos(&world, "lark", &["plumage"]).unwrap();
        assert_ne!(checking, pausing);
        world.add_here("waiting", Task::Work);
        world
            .act(&checking, "wren", ClaimAction::AwaitChecks)
            .unwrap();
        let list = ListBoard {
            store: &world.store,
            clock: &world.clock,
        };
        let get = GetItem {
            store: &world.store,
            clock: &world.clock,
        };
        let board = block_on(list.run()).unwrap();
        assert_eq!(
            board.repo_gaps.get(&name("waiting")),
            Some(&RepoGap::Busy { paused: false })
        );
        world.act(&pausing, "lark", ClaimAction::Pause).unwrap();
        let board = block_on(list.run()).unwrap();
        assert_eq!(
            board.repo_gaps.get(&name("waiting")),
            Some(&RepoGap::Busy { paused: true })
        );
        let view = block_on(get.run(&name("waiting"))).unwrap();
        assert_eq!(view.repo_gap, Some(RepoGap::Busy { paused: true }));
    }

    #[test]
    fn an_open_item_names_only_the_repo_no_machine_has_when_others_are_busy() {
        let world = World::new();
        world.add_here("served", Task::Work);
        assert_eq!(
            assign_with_repos(&world, "wren", &["plumage"]).as_deref(),
            Some("served")
        );
        keep_working_for(&world, "served", "wren", 11);
        world
            .add_new(NewItem {
                brief: Brief {
                    repo: Some(RepoName::parse("plumage").unwrap()),
                    reads: [RepoName::parse("docs").unwrap()].into(),
                    ..brief()
                },
                ..new_item("reading", Task::Work)
            })
            .unwrap();
        let get = GetItem {
            store: &world.store,
            clock: &world.clock,
        };
        let view = block_on(get.run(&name("reading"))).unwrap();
        assert_eq!(
            view.repo_gap,
            Some(RepoGap::Unserved(vec![RepoName::parse("docs").unwrap()]))
        );
    }

    fn repo_gap_seen_by(world: &World, raw: &str) -> Option<RepoGap> {
        let list = ListBoard {
            store: &world.store,
            clock: &world.clock,
        };
        let get = GetItem {
            store: &world.store,
            clock: &world.clock,
        };
        let board = block_on(list.run()).unwrap();
        let view = block_on(get.run(&name(raw))).unwrap();
        assert_eq!(board.repo_gaps.get(&name(raw)), view.repo_gap.as_ref());
        view.repo_gap
    }

    #[test]
    fn a_free_plume_beside_a_busy_one_leaves_the_repo_reachable() {
        let world = World::new();
        world.add_here("served", Task::Work);
        assert_eq!(
            assign_with_repos(&world, "wren", &["plumage"]).as_deref(),
            Some("served")
        );
        assert_eq!(assign_with_repos(&world, "lark", &["plumage"]), None);
        world.add_here("waiting", Task::Work);
        assert_eq!(repo_gap_seen_by(&world, "waiting"), None);
    }

    #[test]
    fn a_free_plume_beside_a_paused_one_leaves_the_repo_reachable() {
        let world = World::new();
        world.add_here("served", Task::Work);
        assert_eq!(
            assign_with_repos(&world, "wren", &["plumage"]).as_deref(),
            Some("served")
        );
        world.act("served", "wren", ClaimAction::Pause).unwrap();
        assert_eq!(assign_with_repos(&world, "lark", &["plumage"]), None);
        world.add_here("waiting", Task::Work);
        assert_eq!(repo_gap_seen_by(&world, "waiting"), None);
    }

    #[test]
    fn every_plume_busy_says_so_and_says_paused_only_once_all_are_paused() {
        let world = World::new();
        world.add_here("first", Task::Work);
        world.add_here("second", Task::Work);
        let wren = assign_with_repos(&world, "wren", &["plumage"]).unwrap();
        let lark = assign_with_repos(&world, "lark", &["plumage"]).unwrap();
        assert_ne!(wren, lark);
        world.add_here("waiting", Task::Work);
        assert_eq!(
            repo_gap_seen_by(&world, "waiting"),
            Some(RepoGap::Busy { paused: false })
        );
        world.act(&wren, "wren", ClaimAction::Pause).unwrap();
        assert_eq!(
            repo_gap_seen_by(&world, "waiting"),
            Some(RepoGap::Busy { paused: false })
        );
        world.act(&lark, "lark", ClaimAction::Pause).unwrap();
        assert_eq!(
            repo_gap_seen_by(&world, "waiting"),
            Some(RepoGap::Busy { paused: true })
        );
    }

    #[test]
    fn a_free_plume_silent_for_longer_than_the_window_does_not_count() {
        let world = World::new();
        world.add_here("served", Task::Work);
        assert_eq!(
            assign_with_repos(&world, "wren", &["plumage"]).as_deref(),
            Some("served")
        );
        assert_eq!(assign_with_repos(&world, "lark", &["plumage"]), None);
        keep_working_for(&world, "served", "wren", 11);
        world.add_here("waiting", Task::Work);
        assert_eq!(
            repo_gap_seen_by(&world, "waiting"),
            Some(RepoGap::Busy { paused: false })
        );
    }

    #[test]
    fn a_designer_in_the_repo_is_not_a_free_plume() {
        use plumage_kernel::{PlumePresence, PlumeRole};
        let world = World::new();
        world.add_here("served", Task::Work);
        assert_eq!(
            assign_with_repos(&world, "wren", &["plumage"]).as_deref(),
            Some("served")
        );
        block_on(plumage_backend_app::PresenceStore::note_plume(
            &world.store,
            &PlumePresence {
                plume: plume("aerie"),
                role: PlumeRole::Designer,
                repos: [RepoName::parse("plumage").unwrap()].into(),
                tags: BTreeSet::new(),
                asked_at: UnixMillis::new(0),
                craft: None,
            },
        ))
        .unwrap();
        world.add_here("waiting", Task::Work);
        assert_eq!(
            repo_gap_seen_by(&world, "waiting"),
            Some(RepoGap::Busy { paused: false })
        );
    }

    #[test]
    fn verified_work_gets_one_rework_for_a_commit_and_reason() {
        let world = World::new();
        world.add_here("x", Task::Work);
        world.verified("x");
        world.store.lose_next_updates(2);
        for _ in 0..2 {
            let rework = world.open_rework("x", "c", ReworkReason::Conflict);
            assert_eq!(rework.unwrap(), name("x-rework-1"));
        }
        assert_eq!(world.board().unwrap().len(), 3);

        let rework = world.detail("x-rework-1");
        assert_eq!(rework.item.links.reworks, Some(name("x")));
        assert_eq!(rework.item.brief.base_commit, Some(commit("c")));
        assert_eq!(rework.item.state, ItemState::Open);
        let note = &rework.progress[0].note;
        assert_eq!(note.commit, Some(commit("c")));
        assert_eq!(note.done, Prose::rework_opened(ReworkReason::Conflict));
        assert_eq!(
            note.learned,
            Some(Prose::parse("The checks failed in job rust.").unwrap())
        );

        world.build("x-rework-1", "heron");
        let again = world.open_rework("x", "c", ReworkReason::Conflict);
        assert_eq!(again.unwrap(), name("x-rework-1"));
        assert_eq!(world.board().unwrap().len(), 4);
    }

    #[test]
    fn a_rework_for_another_commit_or_reason_is_a_new_one_after_the_last_is_put_right() {
        let world = World::new();
        world.add_here("x", Task::Work);
        world.verified("x");
        let first = world.open_rework("x", "c", ReworkReason::Conflict).unwrap();
        assert!(matches!(
            world.open_rework("x", "d", ReworkReason::CiFailed),
            Err(OpenReworkError::NotVerified)
        ));
        world.claim(first.as_str(), "heron").unwrap();
        world.submit(first.as_str(), "heron", "Merged.").unwrap();
        world.report(first.as_str(), "heron", "b", &[]).unwrap();
        world.claim("verify-x-rework-1", "snowy").unwrap();
        let passed = world.judge("verify-x-rework-1", "snowy", Verdict::Pass);
        assert_eq!(passed.unwrap(), None);

        let second = world.open_rework("x-rework-1", "e", ReworkReason::CiFailed);
        assert_eq!(second.unwrap(), name("x-rework-2"));
        let note = &world.detail("x-rework-2").progress[0].note;
        assert_eq!(note.done, Prose::rework_opened(ReworkReason::CiFailed));
    }

    #[test]
    fn work_is_reworked_for_landing_only_twice_and_then_a_person_looks_at_it() {
        let world = World::new();
        world.add_here("x", Task::Work);
        world.verified("x");
        let mut last = "x".to_owned();
        for number in 1..=2 {
            let rework = world
                .open_rework(&last, "c", ReworkReason::CiFailed)
                .unwrap();
            assert_eq!(rework, name(&format!("x-rework-{number}")));
            world.claim(rework.as_str(), "heron").unwrap();
            world.submit(rework.as_str(), "heron", "Fixed.").unwrap();
            world.report(rework.as_str(), "heron", "b", &[]).unwrap();
            let verification = format!("verify-x-rework-{number}");
            world.claim(&verification, "snowy").unwrap();
            world.judge(&verification, "snowy", Verdict::Pass).unwrap();
            last = rework.to_string();
        }
        assert!(matches!(
            world.open_rework(&last, "d", ReworkReason::CiFailed),
            Err(OpenReworkError::TooOften)
        ));
    }

    fn fail_with(world: &World, raw: &str, digit: &str, summary: &str) -> ItemName {
        world.claim(raw, "tawny").unwrap();
        world
            .hand_in(raw, "tawny", "Done.", Some(digit), None)
            .unwrap();
        let verification = world
            .report(raw, "tawny", digit, &[])
            .unwrap()
            .verification
            .unwrap();
        world.claim(verification.as_str(), "snowy").unwrap();
        let judged = world.hand_in(
            verification.as_str(),
            "snowy",
            summary,
            None,
            Some(Verdict::Fail),
        );
        judged.unwrap().unwrap()
    }

    fn land_by_rework(world: &World, last: &str) -> ItemName {
        let rework = world
            .open_rework(last, "c", ReworkReason::Conflict)
            .unwrap();
        world.claim(rework.as_str(), "heron").unwrap();
        world.submit(rework.as_str(), "heron", "Fixed.").unwrap();
        world.report(rework.as_str(), "heron", "b", &[]).unwrap();
        let verification = format!("verify-{rework}");
        world.claim(&verification, "snowy").unwrap();
        world.judge(&verification, "snowy", Verdict::Pass).unwrap();
        rework
    }

    #[test]
    fn work_fixed_twice_before_it_passed_is_still_reworked_twice_to_land() {
        let world = World::new();
        world.add_here("x", Task::Work);
        let first = fail_with(&world, "x", "1", "The tokens never rotate.");
        let second = fail_with(&world, first.as_str(), "2", "The audit log is missing.");
        assert!(!world.get(second.as_str()).unwrap().is_waiting_for_news());
        world.verified(second.as_str());

        let first_landing = land_by_rework(&world, second.as_str());
        let second_landing = land_by_rework(&world, first_landing.as_str());
        assert!(matches!(
            world.open_rework(second_landing.as_str(), "d", ReworkReason::Conflict),
            Err(OpenReworkError::TooOften)
        ));
    }

    #[test]
    fn reworks_to_land_do_not_count_as_failed_verdicts() {
        let world = World::new();
        world.add_here("x", Task::Work);
        world.verified("x");
        let landing = world.open_rework("x", "c", ReworkReason::Conflict).unwrap();
        let mut last = landing;
        for (digit, fault) in [
            ("1", "The tokens never rotate."),
            ("2", "The audit log is missing."),
            ("3", "The docs are stale."),
        ] {
            last = fail_with(&world, last.as_str(), digit, fault);
            assert!(!world.get(last.as_str()).unwrap().is_waiting_for_news());
        }
    }

    #[test]
    fn only_verified_work_is_reworked_this_way() {
        let world = World::new();
        assert!(matches!(
            world.open_rework("x", "c", ReworkReason::Conflict),
            Err(OpenReworkError::NotFound)
        ));
        world.add_here("x", Task::Work);
        assert!(matches!(
            world.open_rework("x", "c", ReworkReason::Conflict),
            Err(OpenReworkError::NotVerified)
        ));
        let verification = world.build("x", "tawny");
        for raw in ["x", verification.as_str()] {
            assert!(matches!(
                world.open_rework(raw, "c", ReworkReason::CiFailed),
                Err(OpenReworkError::NotVerified)
            ));
        }
        world.claim(verification.as_str(), "snowy").unwrap();
        world
            .judge(verification.as_str(), "snowy", Verdict::Fail)
            .unwrap();
        assert!(matches!(
            world.open_rework("x", "c", ReworkReason::CiFailed),
            Err(OpenReworkError::NotVerified)
        ));
        assert_eq!(world.board().unwrap().len(), 3);
    }

    #[test]
    fn work_whose_diff_changed_is_verified_again_once_for_a_commit() {
        let world = World::new();
        world.add_here("x", Task::Work);
        world.verified("x");
        world.store.lose_next_updates(2);
        for _ in 0..2 {
            let again = world.verify_again("x", "c");
            assert_eq!(again.unwrap(), name("verify-x-2"));
        }
        assert_eq!(world.board().unwrap().len(), 3);

        let verification = world.detail("verify-x-2");
        assert_eq!(verification.item.task, Task::Verify(name("x")));
        assert_eq!(verification.item.brief.base_commit, Some(commit("c")));
        assert_eq!(verification.item.state, ItemState::Open);
        let note = &verification.progress[0].note;
        assert_eq!(note.commit, Some(commit("c")));
        assert_eq!(
            note.done,
            Prose::verification_opened_again(VerifyAgainReason::DiffChanged, &commit("c"))
        );
        assert!(matches!(
            world.verify_again("x", "d"),
            Err(VerifyAgainError::NotVerified)
        ));

        world.pass(&name("verify-x-2"));
        assert_eq!(world.verify_again("x", "c").unwrap(), name("verify-x-2"));
        assert_eq!(world.board().unwrap().len(), 3);
    }

    #[test]
    fn work_is_verified_again_only_so_often() {
        let world = World::new();
        world.add_here("x", Task::Work);
        world.verified("x");
        for digit in ["c", "d"] {
            let again = world.verify_again("x", digit).unwrap();
            world.pass(&again);
        }
        assert!(matches!(
            world.verify_again("x", "e"),
            Err(VerifyAgainError::TooOften)
        ));
        assert_eq!(world.board().unwrap().len(), 4);
    }

    #[test]
    fn only_verified_work_is_verified_again() {
        let world = World::new();
        assert!(matches!(
            world.verify_again("x", "c"),
            Err(VerifyAgainError::NotFound)
        ));
        world.add_here("x", Task::Work);
        let verification = world.build("x", "tawny");
        assert!(matches!(
            world.verify_again("x", "c"),
            Err(VerifyAgainError::NotVerified)
        ));
        world.claim(verification.as_str(), "snowy").unwrap();
        world
            .judge(verification.as_str(), "snowy", Verdict::Fail)
            .unwrap();
        assert!(matches!(
            world.verify_again("x", "c"),
            Err(VerifyAgainError::NotVerified)
        ));
    }

    #[test]
    fn verifying_again_fails_when_the_board_does() {
        let world = World::new();
        world.add_here("x", Task::Work);
        world.verified("x");
        world.store.lose_next_updates(3);
        assert!(matches!(
            world.verify_again("x", "c"),
            Err(VerifyAgainError::Contended)
        ));
        world.store.set_unavailable(true);
        assert!(matches!(
            world.verify_again("x", "c"),
            Err(VerifyAgainError::Unavailable(_))
        ));
    }

    #[test]
    fn opening_a_rework_fails_when_the_board_does() {
        let world = World::new();
        world.add_here("x", Task::Work);
        world.verified("x");
        world.store.lose_next_updates(3);
        assert!(matches!(
            world.open_rework("x", "c", ReworkReason::Conflict),
            Err(OpenReworkError::Contended)
        ));
        world.store.set_unavailable(true);
        assert!(matches!(
            world.open_rework("x", "c", ReworkReason::Conflict),
            Err(OpenReworkError::Unavailable(_))
        ));
        world.store.set_unavailable(false);
        assert_eq!(world.board().unwrap().len(), 2);
    }

    #[test]
    fn what_needs_the_work_waits_for_a_passing_verdict() {
        let world = World::new();
        world.add_here("x", Task::Work);
        let links = Links {
            needs: [name("x")].into(),
            ..Links::default()
        };
        let brief = world.get("x").unwrap().brief;
        world
            .add_new(NewItem {
                links,
                brief,
                ..new_item("later", Task::Work)
            })
            .unwrap();
        let rework = world.fail("x", "tawny", "snowy");
        assert_eq!(world.assign("heron").unwrap(), Some(rework.to_string()));
        world.submit(rework.as_str(), "heron", "Done.").unwrap();
        world.report(rework.as_str(), "heron", "b", &[]).unwrap();

        assert_eq!(
            world.assign("heron").unwrap().as_deref(),
            Some("verify-x-rework-1")
        );
        assert_eq!(world.assign("tawny").unwrap(), None);
        let passed = world.judge("verify-x-rework-1", "heron", Verdict::Pass);
        assert_eq!(passed.unwrap(), None);
        assert_eq!(world.assign("tawny").unwrap().as_deref(), Some("later"));
    }

    #[test]
    fn a_split_item_its_parts_delivered_is_verified_closed_and_frees_what_needs_it() {
        let world = World::new();
        world.add_here("big", Task::Work);
        world.claim("big", "tawny").unwrap();
        let brief = world.get("big").unwrap().brief;
        let part = NewItem {
            brief: Brief {
                checks: vec![CheckCommand::parse("just check").unwrap()],
                ..brief.clone()
            },
            ..new_item("one", Task::Work)
        };
        let note = ProgressNote {
            done: Prose::parse("Cut the work in pieces.").unwrap(),
            learned: None,
            left: None,
            branch: None,
            commit: None,
        };
        let split = SplitItem {
            store: &world.store,
            clock: &world.clock,
            default_checks: &world.default_checks,
        };
        block_on(split.run(&name("big"), &plume("tawny"), vec![part], &note)).unwrap();
        world
            .add_new(NewItem {
                brief,
                links: Links {
                    needs: [name("big")].into(),
                    ..Links::default()
                },
                ..new_item("later", Task::Work)
            })
            .unwrap();
        world.claim("one", "tawny").unwrap();
        world.submit("one", "tawny", "Done.").unwrap();
        let built = world
            .report("one", "tawny", "a", &[("just check", true)])
            .unwrap();
        world
            .claim(built.verification.unwrap().as_str(), "snowy")
            .unwrap();
        world.judge("verify-one", "snowy", Verdict::Pass).unwrap();
        assert_eq!(world.assign("heron").unwrap().as_deref(), Some("big"));

        world
            .hand_in("big", "heron", "The parts delivered it.", Some("a"), None)
            .unwrap();
        let verification = world.report("big", "heron", "a", &[]).unwrap();
        assert_eq!(verification.verification, Some(name("verify-big")));
        assert_eq!(
            world.assign("tawny").unwrap().as_deref(),
            Some("verify-big")
        );
        assert_eq!(world.assign("snowy").unwrap(), None);

        let passed = world.judge("verify-big", "tawny", Verdict::Pass);
        assert_eq!(passed.unwrap(), None);
        assert!(matches!(
            world.get("verify-big").unwrap().state,
            ItemState::Done(_)
        ));
        assert!(matches!(
            world.get("big").unwrap().state,
            ItemState::Done(_)
        ));
        assert_eq!(world.assign("snowy").unwrap().as_deref(), Some("later"));
    }

    #[test]
    fn a_rework_whose_verification_fails_the_same_point_too_goes_on_told_both_verdicts() {
        let world = World::new();
        world.add_here_judging("x");
        let first = world.fail_again("x", "a", &[1]);
        assert_eq!(first, name("x-rework-1"));
        let second = world.fail_again("x-rework-1", "b", &[1]);
        assert_eq!(second, name("x-rework-2"));

        let next = world.get("x-rework-2").unwrap();
        assert!(!next.is_waiting_for_news());
        assert_eq!(next.state, ItemState::Open);
        assert_eq!(
            world.assign("heron").unwrap().as_deref(),
            Some("x-rework-2")
        );
        let told = world.detail("x-rework-2").progress[0]
            .note
            .learned
            .clone()
            .unwrap();
        let told = told.as_str();
        assert!(
            told.contains("1. Old tokens stop working (failed in 2 verifications)"),
            "{told}"
        );
        assert!(told.contains("verify-x: wrong:"), "{told}");
        assert!(told.contains("verify-x-rework-1: wrong:"), "{told}");
        assert!(told.contains("do it differently"), "{told}");
    }

    #[test]
    fn the_limit_of_reworks_waits_for_an_answer_naming_each_point_and_how_often_it_failed() {
        let world = World::new();
        world.add_here_judging("x");
        world.fail_again("x", "a", &[1, 3]);
        world.fail_again("x-rework-1", "b", &[2, 3]);
        world.fail_again("x-rework-2", "c", &[3]);
        assert!(!world.get("x-rework-3").unwrap().is_waiting_for_news());

        let fourth = world.fail_again("x-rework-3", "d", &[1, 3]);

        assert_eq!(fourth, name("x-rework-4"));
        let waiting = world.get("x-rework-4").unwrap();
        assert!(waiting.is_waiting_for_news());
        let question = waiting.open_question().unwrap().clone();
        let why = question.opening.statement.why_it_matters.as_str();
        assert!(
            why.contains("\"1. Old tokens stop working\" in 2 verifications"),
            "{why}"
        );
        assert!(
            why.contains("\"3. The docs name the new limit\" in 4 verifications"),
            "{why}"
        );
        assert!(!why.contains("A new token lasts a day"), "{why}");
        let facts = question.opening.statement.facts.as_str();
        assert!(facts.contains("verify-x-rework-2 said:"), "{facts}");
        assert!(facts.contains("verify-x-rework-3 said:"), "{facts}");
        assert_eq!(world.assign("heron").unwrap(), None);
        assert!(matches!(
            world.claim("x-rework-4", "heron"),
            Err(ClaimItemError::AwaitsAnswer { .. })
        ));
        assert!(matches!(
            world.allow("x-rework-4"),
            Err(AllowItemError::NothingNew { question: asked }) if asked == question.id
        ));
        let listed: Vec<String> = world
            .questions()
            .unwrap()
            .into_iter()
            .map(|(id, _)| id)
            .collect();
        assert!(listed.contains(&question.id.to_string()));

        world
            .answer(question.id.as_str(), "ethan", "Rotate hourly instead.")
            .unwrap();
        assert!(world.get("x-rework-4").unwrap().is_allowed());
        assert_eq!(
            world.assign("heron").unwrap().as_deref(),
            Some("x-rework-4")
        );
    }

    #[test]
    fn a_rework_whose_verification_fails_another_point_is_reworked_without_asking() {
        let world = World::new();
        world.add_here_judging("x");
        world.fail_points("x", "tawny", "snowy", &[1]);
        world.claim("x-rework-1", "tawny").unwrap();

        let second = world.fail_points("x-rework-1", "tawny", "barn", &[2, 3]);

        assert_eq!(second, name("x-rework-2"));
        let next = world.get("x-rework-2").unwrap();
        assert!(!next.is_waiting_for_news());
        assert_eq!(next.state, ItemState::Open);
    }

    #[test]
    fn points_that_passed_are_named_only_as_passed() {
        let world = World::new();
        world.add_here_judging("x");
        world.fail_points("x", "tawny", "snowy", &[2]);

        let told = world.detail("verify-x").result.unwrap().summary;
        let told = told.as_str();
        assert!(
            told.contains("1. Old tokens stop working: passed"),
            "{told}"
        );
        assert!(
            told.contains("2. A new token lasts a day: FAILED"),
            "{told}"
        );
        assert!(
            told.contains("3. The docs name the new limit: passed"),
            "{told}"
        );
        assert_eq!(told.matches("Wrong:").count(), 1);
        let learned = world.detail("x-rework-1").progress[0]
            .note
            .learned
            .clone()
            .unwrap();
        assert_eq!(learned.as_str(), told);
    }

    #[test]
    fn a_failing_verdict_that_names_nothing_to_fix_stops_the_work() {
        let world = World::new();
        world.add_here_judging("x");
        world.fail_again("x", "a", &[1]);
        let verification = world.build("x-rework-1", "tawny");
        world.claim(verification.as_str(), "snowy").unwrap();

        let nothing = world.judge_failing(verification.as_str(), "snowy", Verdict::Fail, &[]);

        assert!(matches!(
            nothing,
            Err(SubmitItemError::ResultsRefused(
                ResultsError::VerdictAgainst { .. }
            ))
        ));
        assert_eq!(world.detail(verification.as_str()).result, None);
        assert!(world.get("x-rework-2").is_err());
    }

    #[test]
    fn a_verdict_leaving_a_point_out_or_against_its_results_is_refused() {
        let world = World::new();
        world.add_here_judging("x");
        let verification = world.build("x", "tawny");
        world.claim(verification.as_str(), "snowy").unwrap();
        let verdict = |verdict, failing: &[usize], left_out: usize| {
            let results = World::results_of(3, failing);
            let kept: Vec<_> = results
                .points()
                .iter()
                .filter(|result| result.point != left_out)
                .cloned()
                .collect();
            let results = Results::new(kept, None).unwrap();
            world.judge_with(verification.as_str(), "snowy", verdict, Some(results))
        };

        assert!(matches!(
            verdict(Verdict::Pass, &[], 2),
            Err(SubmitItemError::ResultsRefused(ResultsError::PointsMissing { missing }))
                if missing == [2]
        ));
        assert!(matches!(
            verdict(Verdict::Pass, &[1], 0),
            Err(SubmitItemError::ResultsRefused(
                ResultsError::VerdictAgainst { .. }
            ))
        ));
        assert!(matches!(
            world.judge_with(verification.as_str(), "snowy", Verdict::Pass, None),
            Err(SubmitItemError::ResultsRefused(
                ResultsError::PointsMissing { .. }
            ))
        ));
        let unknown = Results::new(
            (1..=4)
                .map(|point| World::results_of(4, &[]).points()[point - 1].clone())
                .collect(),
            None,
        )
        .unwrap();
        assert!(matches!(
            world.judge_with(verification.as_str(), "snowy", Verdict::Pass, Some(unknown)),
            Err(SubmitItemError::ResultsRefused(
                ResultsError::PointUnknown { point: 4 }
            ))
        ));
        assert_eq!(world.detail(verification.as_str()).result, None);
        assert_eq!(verdict(Verdict::Pass, &[], 0).unwrap(), None);
    }

    #[test]
    fn a_failed_verification_from_before_results_still_shows_and_never_has_a_fault_come_back() {
        let world = World::new();
        world.add_here("x", Task::Work);
        world.fail("x", "tawny", "snowy");
        world.claim("x-rework-1", "tawny").unwrap();

        let second = world.fail("x-rework-1", "tawny", "barn");

        let old = world.detail("verify-x").result.unwrap();
        assert_eq!(old.results, None);
        assert_eq!(old.summary.as_str(), "Old tokens still work.");
        let next = world.get(second.as_str()).unwrap();
        assert!(!next.is_waiting_for_news());
        assert_eq!(next.state, ItemState::Open);
    }

    fn fail_until_asked(world: &World, raw: &str) -> ItemName {
        world.fail_again(raw, "a", &[1]);
        world.fail_again(&format!("{raw}-rework-1"), "b", &[1]);
        world.fail_again(&format!("{raw}-rework-2"), "c", &[1]);
        let waiting = world.fail_again(&format!("{raw}-rework-3"), "d", &[1]);
        assert!(world.get(waiting.as_str()).unwrap().is_waiting_for_news());
        waiting
    }

    #[test]
    fn editing_a_waiting_rework_offers_it_again() {
        let world = World::new();
        let decision = DecisionId::of(&WorkId::parse("tokens").unwrap(), 1);
        let decided = |raw: &str| NewItem {
            brief: Brief {
                repo: Some(RepoName::parse("plumage").unwrap()),
                judge: vec![Line::parse("Old tokens stop working").unwrap()],
                ..brief()
            },
            links: Links {
                decided_in: Some(decision.clone()),
                ..Links::default()
            },
            ..new_item(raw, Task::Work)
        };
        world.add_new(decided("x")).unwrap();
        world.add_new(decided("y")).unwrap();
        let x = fail_until_asked(&world, "x");
        let y = fail_until_asked(&world, "y");

        let edit = EditItem {
            store: &world.store,
            clock: &world.clock,
        };
        let changes = ItemChanges {
            outcome: Some(Outcome::parse("No token lives longer than an hour.").unwrap()),
            ..ItemChanges::default()
        };
        block_on(edit.run(&x, &plume("ethan"), &changes)).unwrap();
        let edited = world.detail(x.as_str());
        assert!(edited.item.is_allowed());
        assert_eq!(edited.item.state, ItemState::Open);
        assert!(edited.questions[0].settled_at().is_some());
        assert!(world.get(y.as_str()).unwrap().is_waiting_for_news());
    }

    #[test]
    fn a_rework_handed_in_unchanged_is_not_verified_again() {
        let world = World::new();
        world.add_here("x", Task::Work);
        let rework = world.fail("x", "tawny", "snowy");
        world.claim(rework.as_str(), "heron").unwrap();
        let unchanged = world.hand_in(
            rework.as_str(),
            "heron",
            "It meets the outcome as it is.",
            Some("a"),
            None,
        );
        assert_eq!(unchanged.unwrap(), None);
        let waiting = world.get(rework.as_str()).unwrap();
        assert!(waiting.is_waiting_for_news());
        let question = waiting.open_question().unwrap();
        assert_eq!(question.asked_by(), &plume("heron"));
        assert_eq!(
            question.opening.statement.facts.as_str(),
            "It meets the outcome as it is."
        );
        assert!(matches!(
            world.report(rework.as_str(), "heron", "a", &[]),
            Err(ReportChecksError::NotSubmitted | ReportChecksError::NotClaimed)
        ));
        assert_eq!(world.board().unwrap().len(), 3);
        assert_eq!(world.assign("barn").unwrap(), None);
    }

    #[test]
    fn an_unchanged_rework_a_person_accepts_goes_on_to_verification() {
        let world = World::new();
        world.add_here("x", Task::Work);
        let rework = world.fail("x", "tawny", "snowy");
        world.claim(rework.as_str(), "heron").unwrap();
        world
            .hand_in(
                rework.as_str(),
                "heron",
                "It meets the outcome.",
                Some("a"),
                None,
            )
            .unwrap();
        let question = world
            .get(rework.as_str())
            .unwrap()
            .open_question()
            .unwrap()
            .id
            .clone();
        world
            .answer(question.as_str(), "ethan", "Right as it is")
            .unwrap();

        let accepted = world.get(rework.as_str()).unwrap();
        assert_eq!(accepted.state, ItemState::Open);
        assert!(accepted.is_allowed());
        let detail = world.detail(rework.as_str());
        let result = detail.result.unwrap();
        assert_eq!(result.by, None);
        assert_eq!(result.final_commit, Some(commit("a")));
        assert!(
            detail
                .progress
                .last()
                .unwrap()
                .note
                .learned
                .as_ref()
                .unwrap()
                .as_str()
                .contains("Accepted unchanged")
        );

        assert_eq!(
            world.assign("barn").unwrap().as_deref(),
            Some(rework.as_str())
        );
        let report = world.report(rework.as_str(), "barn", "a", &[]).unwrap();
        assert!(report.passed);
        assert!(report.verification.is_some());
    }

    #[test]
    fn an_unchanged_rework_a_person_answers_otherwise_stays_unsubmitted() {
        let world = World::new();
        world.add_here("x", Task::Work);
        let rework = world.fail("x", "tawny", "snowy");
        world.claim(rework.as_str(), "heron").unwrap();
        world
            .hand_in(
                rework.as_str(),
                "heron",
                "It meets the outcome.",
                Some("a"),
                None,
            )
            .unwrap();
        let question = world
            .get(rework.as_str())
            .unwrap()
            .open_question()
            .unwrap()
            .id
            .clone();
        world
            .answer(question.as_str(), "ethan", "Change the name.")
            .unwrap();
        assert!(world.detail(rework.as_str()).result.is_none());
    }

    #[test]
    fn a_person_offers_an_item_again_to_the_plume_that_gave_it_back() {
        let world = World::new();
        world.add_here("x", Task::Work);
        world.add_here("y", Task::Work);
        for raw in ["x", "y"] {
            world.claim(raw, "tawny").unwrap();
            let give_up = ClaimAction::Release(ReleaseReason::GaveUp);
            world.act(raw, "tawny", give_up).unwrap();
        }
        assert_eq!(world.assign("tawny").unwrap(), None);
        let listed = block_on(
            ListBoard {
                store: &world.store,
                clock: &world.clock,
            }
            .run(),
        )
        .unwrap();
        assert!(
            listed
                .items
                .iter()
                .all(|item| item.given_up_by.contains_key(&plume("tawny")))
        );

        world.store.lose_next_updates(3);
        assert!(matches!(world.allow("x"), Err(AllowItemError::Contended)));
        assert!(world.allow("x").unwrap().is_allowed());
        assert!(world.allow("x").unwrap().is_allowed());
        assert_eq!(world.assign("tawny").unwrap().as_deref(), Some("x"));
        world
            .act("x", "tawny", ClaimAction::Release(ReleaseReason::GaveUp))
            .unwrap();

        let offer = OfferAgain {
            store: &world.store,
        };
        assert_eq!(
            block_on(offer.run(&plume("tawny"))).unwrap(),
            [name("x"), name("y")]
        );
        assert_eq!(block_on(offer.run(&plume("tawny"))).unwrap(), []);
        assert_eq!(world.assign("tawny").unwrap().as_deref(), Some("x"));
        world
            .act("x", "tawny", ClaimAction::Release(ReleaseReason::GaveUp))
            .unwrap();
        world.store.lose_next_updates(3);
        assert!(matches!(
            block_on(offer.run(&plume("tawny"))),
            Err(OfferAgainError::Contended)
        ));

        assert!(matches!(
            world.allow("missing"),
            Err(AllowItemError::NotFound)
        ));
        world.store.set_unavailable(true);
        assert!(matches!(
            world.allow("x"),
            Err(AllowItemError::Unavailable(_))
        ));
        assert!(matches!(
            block_on(offer.run(&plume("tawny"))),
            Err(OfferAgainError::Unavailable(_))
        ));
    }

    #[test]
    fn a_submission_must_suit_the_item() {
        let world = World::new();
        world.add_here("x", Task::Work);
        world.add("verify-x", Task::Verify(name("x"))).unwrap();
        world.claim("x", "tawny").unwrap();
        assert!(matches!(
            world.hand_in("x", "tawny", "Done.", None, None),
            Err(SubmitItemError::MissingCommit)
        ));
        assert!(matches!(
            world.judge("x", "tawny", Verdict::Pass),
            Err(SubmitItemError::VerdictOnWork)
        ));
        world.claim("verify-x", "snowy").unwrap();
        assert!(matches!(
            world.submit("verify-x", "snowy", "PASS"),
            Err(SubmitItemError::MissingVerdict)
        ));
        assert!(matches!(
            world.judge("verify-x", "snowy", Verdict::Pass),
            Err(SubmitItemError::WorkNotBuilt)
        ));
        assert_eq!(world.build("x", "tawny"), name("verify-x"));
        let on_other = world.hand_in("verify-x", "snowy", "Fine.", Some("b"), Some(Verdict::Pass));
        assert!(matches!(on_other, Err(SubmitItemError::OtherCommit)));
        world.judge("verify-x", "snowy", Verdict::Pass).unwrap();
    }

    #[test]
    fn a_question_holds_the_item_back_until_a_person_answers() {
        let world = World::new();
        world.add_here("x", Task::Work);
        assert_eq!(world.assign("tawny").unwrap().as_deref(), Some("x"));
        let asked = world.ask("x", "tawny", "Which name?").unwrap();
        assert_eq!(asked.id.as_str(), "x-q1");

        for who in ["tawny", "snowy"] {
            assert_eq!(world.assign(who).unwrap(), None);
            assert!(matches!(
                world.claim("x", who),
                Err(ClaimItemError::AwaitsAnswer { question }) if question == asked.id
            ));
            assert!(matches!(
                world.act("x", who, ClaimAction::Renew),
                Err(ActOnClaimError::NotClaimed)
            ));
        }
        assert!(matches!(
            world.allow("x"),
            Err(AllowItemError::AwaitsAnswer { question }) if question == asked.id
        ));
        let item = world.get("x").unwrap();
        assert_eq!(item.state, ItemState::Waiting(Box::new(asked)));
        assert!(item.given_up_by.is_empty());

        world.answer("x-q1", "barn", "Use the short one.").unwrap();
        let detail = world.detail("x");
        assert_eq!(detail.item.state, ItemState::Open);
        assert_eq!(detail.progress.len(), 2);
        assert!(detail.questions[0].settled_at().is_some());
        assert_eq!(world.assign("tawny").unwrap().as_deref(), Some("x"));
        let next = world.ask("x", "tawny", "And where?").unwrap();
        assert_eq!(next.id.as_str(), "x-q2");
    }

    #[test]
    fn asking_again_after_a_lost_reply_asks_once() {
        let world = World::new();
        world.add("x", Task::Work).unwrap();
        world.claim("x", "tawny").unwrap();
        let asked = world.ask("x", "tawny", "Which name?").unwrap();
        assert_eq!(world.ask("x", "tawny", "Which name?").unwrap(), asked);
        assert!(matches!(
            world.ask("x", "tawny", "Which colour?"),
            Err(AskQuestionError::NotClaimed)
        ));
        assert!(matches!(
            world.ask("x", "snowy", "Which name?"),
            Err(AskQuestionError::NotClaimed)
        ));
        let detail = world.detail("x");
        assert_eq!((detail.questions.len(), detail.progress.len()), (1, 1));
    }

    #[test]
    fn a_question_needs_a_live_claim() {
        let world = World::new();
        assert!(matches!(
            world.ask("x", "tawny", "Which?"),
            Err(AskQuestionError::NotFound)
        ));
        world.add("x", Task::Work).unwrap();
        world.claim("x", "tawny").unwrap();
        assert!(matches!(
            world.ask("x", "snowy", "Which?"),
            Err(AskQuestionError::ClaimedByOther { by }) if by == plume("tawny")
        ));
        world.store.lose_next_updates(3);
        assert!(matches!(
            world.ask("x", "tawny", "Which?"),
            Err(AskQuestionError::Contended)
        ));
        world.store.lose_next_updates(1);
        world.ask("x", "tawny", "Which?").unwrap();
        world.answer("x-q1", "barn", "That.").unwrap();
        world.claim("x", "tawny").unwrap();
        world.clock.advance(Duration::from_secs(61));
        assert!(matches!(
            world.ask("x", "tawny", "Why?"),
            Err(AskQuestionError::LeaseExpired)
        ));
        world.build("x", "tawny");
        assert!(matches!(
            world.ask("x", "tawny", "Why?"),
            Err(AskQuestionError::AlreadyDone)
        ));
        world.store.set_unavailable(true);
        assert!(matches!(
            world.ask("x", "tawny", "Why?"),
            Err(AskQuestionError::Unavailable(_))
        ));
    }

    #[test]
    fn a_question_takes_one_answer() {
        let world = World::new();
        world.add("x", Task::Work).unwrap();
        assert!(matches!(
            world.answer("x-q1", "barn", "That."),
            Err(AnswerQuestionError::NotFound)
        ));
        world.claim("x", "tawny").unwrap();
        world.ask("x", "tawny", "Which?").unwrap();
        world.store.lose_next_updates(3);
        assert!(matches!(
            world.answer("x-q1", "barn", "That."),
            Err(AnswerQuestionError::Contended)
        ));
        let answered = world.answer("x-q1", "barn", "That.").unwrap();
        assert_eq!(world.answer("x-q1", "barn", "That.").unwrap(), answered);
        assert_eq!(world.detail("x").progress.len(), 2);
        for (who, text) in [("barn", "This."), ("elf", "That.")] {
            assert!(matches!(
                world.answer("x-q1", who, text),
                Err(AnswerQuestionError::AlreadyAnswered { by }) if by == plume("barn")
            ));
        }
        world.store.set_unavailable(true);
        assert!(matches!(
            world.answer("x-q1", "barn", "That."),
            Err(AnswerQuestionError::Unavailable(_))
        ));
    }

    fn unclear(missing: Option<&str>) -> World {
        let world = World::new();
        world.add_here("x", Task::Work);
        world.assign("tawny").unwrap();
        world.ask("x", "tawny", "Which name?").unwrap();
        world.want_more("x-q1", "barn", missing).unwrap();
        world
    }

    #[test]
    fn a_person_gets_more_context_before_they_answer() {
        let world = unclear(Some("Which names are there?"));
        assert_eq!(world.assign("snowy").unwrap().as_deref(), Some("x"));
        assert!(matches!(
            world.submit("x", "snowy", "a"),
            Err(SubmitItemError::QuestionOpen { question }) if question.as_str() == "x-q1"
        ));
        let explained = world.put("x", "snowy", "Long or short?", Some("x-q1"));
        let explained = explained.unwrap();
        assert_eq!(explained.stage(), Stage::AwaitsPerson);
        assert_eq!(world.assign("tawny").unwrap(), None);
        let again = world.put("x", "snowy", "Long or short?", Some("x-q1"));
        assert_eq!(again.unwrap(), explained);

        world.answer("x-q1", "barn", "Short.").unwrap();
        let detail = world.detail("x");
        assert_eq!((detail.questions.len(), detail.progress.len()), (1, 4));
        assert_eq!(detail.questions[0].later.len(), 3);
        assert!(detail.item.given_up_by.is_empty());
        assert_eq!(world.assign("tawny").unwrap().as_deref(), Some("x"));
        world.submit("x", "tawny", "a").unwrap();
    }

    #[test]
    fn a_long_question_is_refused_unless_it_explains_one_a_person_wanted_more_context_for() {
        let world = World::new();
        world.add_here("x", Task::Work);
        world.assign("tawny").unwrap();
        let long = "Which name? ".repeat(40);
        assert!(matches!(
            world.ask("x", "tawny", &long),
            Err(AskQuestionError::TooLong { max: 400 })
        ));
        assert_eq!(world.detail("x").questions.len(), 0);
        world.ask("x", "tawny", "Which name?").unwrap();
        world.want_more("x-q1", "barn", None).unwrap();
        world.assign("snowy").unwrap();
        let explained = world.put("x", "snowy", &long, Some("x-q1"));
        assert_eq!(explained.unwrap().stage(), Stage::AwaitsPerson);
    }

    #[test]
    fn more_context_is_wanted_once_at_a_time() {
        let world = unclear(None);
        let first = world.want_more("x-q1", "barn", None).unwrap();
        assert_eq!(first.later.len(), 1);
        for (by, missing) in [("barn", Some("Why?")), ("elf", None)] {
            assert!(matches!(
                world.want_more("x-q1", by, missing),
                Err(RequestContextError::AlreadyWanted { by }) if by == plume("barn")
            ));
        }
        assert!(matches!(
            world.want_more("x-q2", "barn", None),
            Err(RequestContextError::NotFound)
        ));
        world.assign("tawny").unwrap();
        world.ask("x", "tawny", "Long or short?").unwrap();
        world.store.lose_next_updates(3);
        assert!(matches!(
            world.want_more("x-q1", "barn", None),
            Err(RequestContextError::Contended)
        ));
        world.answer("x-q1", "barn", "Short.").unwrap();
        assert!(matches!(
            world.want_more("x-q1", "barn", None),
            Err(RequestContextError::AlreadyAnswered { by }) if by == plume("barn")
        ));
        world.store.set_unavailable(true);
        assert!(matches!(
            world.want_more("x-q1", "barn", None),
            Err(RequestContextError::Unavailable(_))
        ));
    }

    #[test]
    fn an_answer_may_come_while_a_plume_explains() {
        let world = unclear(None);
        world.assign("tawny").unwrap();
        world.answer("x-q1", "barn", "Short.").unwrap();
        assert!(matches!(
            world.put("x", "tawny", "Long or short?", Some("x-q1")),
            Err(AskQuestionError::AlreadyAnswered { by }) if by == plume("barn")
        ));
        assert!(matches!(
            world.withdraw("x-q1", "tawny"),
            Err(WithdrawQuestionError::AlreadyAnswered { by }) if by == plume("barn")
        ));
        assert_eq!(world.detail("x").questions.len(), 1);
        world.submit("x", "tawny", "a").unwrap();
    }

    #[test]
    fn a_question_that_needs_no_answer_is_withdrawn() {
        let world = unclear(None);
        assert!(matches!(
            world.withdraw("x-q1", "tawny"),
            Err(WithdrawQuestionError::NotClaimed)
        ));
        world.assign("tawny").unwrap();
        assert!(matches!(
            world.withdraw("x-q1", "snowy"),
            Err(WithdrawQuestionError::ClaimedByOther { by }) if by == plume("tawny")
        ));
        assert!(matches!(
            world.withdraw("x-q2", "tawny"),
            Err(WithdrawQuestionError::NotFound)
        ));
        world.store.lose_next_updates(3);
        assert!(matches!(
            world.withdraw("x-q1", "tawny"),
            Err(WithdrawQuestionError::Contended)
        ));
        world.clock.advance(Duration::from_secs(61));
        assert!(matches!(
            world.withdraw("x-q1", "tawny"),
            Err(WithdrawQuestionError::LeaseExpired)
        ));
        world.assign("tawny").unwrap();
        let withdrawn = world.withdraw("x-q1", "tawny").unwrap();
        assert_eq!(world.withdraw("x-q1", "tawny").unwrap(), withdrawn);
        assert!(matches!(
            world.withdraw("x-q1", "snowy"),
            Err(WithdrawQuestionError::Withdrawn { by }) if by == plume("tawny")
        ));
        assert!(matches!(
            world.answer("x-q1", "barn", "Short."),
            Err(AnswerQuestionError::Withdrawn { by }) if by == plume("tawny")
        ));
        assert!(matches!(
            world.want_more("x-q1", "barn", None),
            Err(RequestContextError::Withdrawn { by }) if by == plume("tawny")
        ));
        assert!(matches!(
            world.put("x", "tawny", "Long or short?", Some("x-q1")),
            Err(AskQuestionError::Withdrawn { by }) if by == plume("tawny")
        ));
        assert!(matches!(
            world.put("x", "tawny", "Long or short?", Some("x-q9")),
            Err(AskQuestionError::UnknownQuestion)
        ));
        world.submit("x", "tawny", "a").unwrap();
        world.store.set_unavailable(true);
        assert!(matches!(
            world.withdraw("x-q1", "tawny"),
            Err(WithdrawQuestionError::Unavailable(_))
        ));
    }

    #[test]
    fn lists_open_questions_first_with_what_the_work_is_for() {
        let world = World::new();
        world.add("x", Task::Work).unwrap();
        world.add("y", Task::Work).unwrap();
        world.claim("y", "tawny").unwrap();
        world.ask("y", "tawny", "Which?").unwrap();
        world.answer("y-q1", "barn", "That.").unwrap();
        assert_eq!(world.build("x", "tawny"), name("verify-x"));
        world.claim("verify-x", "snowy").unwrap();
        world.ask("verify-x", "snowy", "Is that meant?").unwrap();

        let outcome = Some("No token lives longer than a day.".to_owned());
        assert_eq!(
            world.questions().unwrap(),
            [
                ("verify-x-q1".to_owned(), outcome.clone()),
                ("y-q1".to_owned(), outcome)
            ]
        );
        world.store.set_unavailable(true);
        assert!(matches!(
            world.questions(),
            Err(ListQuestionsError::Unavailable(_))
        ));
    }

    fn add_after_merge(world: &World, raw: &str, reason: &Line) {
        let defaults = DefaultChecks::default();
        let add = AddItem {
            store: &world.store,
            clock: &world.clock,
            default_checks: &defaults,
        };
        let new = NewItem {
            name: name(raw),
            title: Title::parse("Package the release").unwrap(),
            task: Task::Work,
            tags: BTreeSet::new(),
            brief: Brief {
                outcome: Some(Outcome::parse("The package installs on main.").unwrap()),
                repo: Some(RepoName::parse("plumage").unwrap()),
                verify: VerifyWhen::AfterMerge {
                    reason: reason.clone(),
                },
                ..Brief::default()
            },
            links: Links::default(),
            level: plumage_kernel::ItemLevel::Standard,
        };
        block_on(add.run(new)).unwrap();
    }

    #[test]
    fn after_merge_work_opens_verification_on_the_merged_commit_and_tracks_passing() {
        let world = World::new();
        let reason = Line::parse("the install trial runs on main").unwrap();
        add_after_merge(&world, "pack", &reason);
        let get = |raw: &ItemName| {
            block_on(
                GetItem {
                    store: &world.store,
                    clock: &world.clock,
                }
                .run(raw),
            )
            .unwrap()
        };
        let report_merged = |raw: &ItemName, who: &str, branch: &str, main: &str| {
            let report = ReportChecks {
                store: &world.store,
                clock: &world.clock,
            };
            block_on(report.run(
                raw,
                &plume(who),
                Some(&commit(branch)),
                &CheckRuns::default(),
                Some(&commit(main)),
            ))
            .unwrap()
        };

        world.claim("pack", "tawny").unwrap();
        world.submit("pack", "tawny", "a").unwrap();
        let verification = report_merged(&name("pack"), "tawny", "a", "f")
            .verification
            .unwrap();
        assert_eq!(
            get(&verification).detail.item.brief.base_commit,
            Some(commit("f"))
        );
        assert!(!get(&name("pack")).verified);
        assert_eq!(
            report_merged(&name("pack"), "tawny", "a", "f").verification,
            Some(verification.clone())
        );

        world.claim(verification.as_str(), "snowy").unwrap();
        let rework = world
            .judge(verification.as_str(), "snowy", Verdict::Fail)
            .unwrap()
            .unwrap();
        let rework_view = get(&rework);
        assert_eq!(rework_view.detail.item.brief.base_commit, Some(commit("f")));
        assert_eq!(
            rework_view.detail.item.brief.verify,
            VerifyWhen::AfterMerge { reason }
        );
        let board = block_on(
            ListBoard {
                store: &world.store,
                clock: &world.clock,
            }
            .run(),
        )
        .unwrap();
        assert!(!board.verified.contains(&name("pack")));

        world.claim(rework.as_str(), "barn").unwrap();
        world.submit(rework.as_str(), "barn", "b").unwrap();
        let second_verify = report_merged(&rework, "barn", "b", "e")
            .verification
            .unwrap();
        world.claim(second_verify.as_str(), "snowy").unwrap();
        world
            .judge(second_verify.as_str(), "snowy", Verdict::Pass)
            .unwrap();
        assert!(get(&rework).verified);
        let board = block_on(
            ListBoard {
                store: &world.store,
                clock: &world.clock,
            }
            .run(),
        )
        .unwrap();
        assert!(board.verified.contains(&rework));
    }

    fn small(screen: &str, what: &str) -> SmallDifference {
        SmallDifference {
            screen: Line::parse(screen).unwrap(),
            what: Prose::parse(what).unwrap(),
        }
    }

    fn pass_with_small(world: &World, raw: &str, found: Vec<SmallDifference>) {
        let verification = world.build(raw, "tawny");
        world.claim(verification.as_str(), "snowy").unwrap();
        let results = Results::new(Vec::new(), None).unwrap().with_small(found);
        let passed = world.judge_with(verification.as_str(), "snowy", Verdict::Pass, Some(results));
        assert_eq!(passed.unwrap(), None);
    }

    fn follow_ups(world: &World) -> Vec<Item> {
        block_on(world.store.list())
            .unwrap()
            .into_iter()
            .map(|stored| stored.item)
            .filter(|item| {
                matches!(item.task, Task::Work)
                    && item
                        .tags
                        .iter()
                        .any(|tag| tag.as_str() == "small-differences")
            })
            .collect()
    }

    #[test]
    fn work_with_only_small_differences_passes_and_one_follow_up_holds_them_when_it_merges() {
        let world = World::new();
        world.add("x", Task::Work).unwrap();
        pass_with_small(
            &world,
            "x",
            vec![
                small("Under way", "The gap is 8, not 12."),
                small("Under way", "The title is grey, not black."),
            ],
        );
        assert!(matches!(world.get("x").unwrap().state, ItemState::Done(_)));
        assert_eq!(follow_ups(&world), Vec::new());

        world.report_merge("x", None).unwrap();
        world.report_merge("x", None).unwrap();

        let [follow_up] = follow_ups(&world).try_into().unwrap();
        assert_eq!(follow_up.title.as_str(), "Small differences on Under way");
        assert!(!follow_up.priority);
        assert!(matches!(follow_up.state, ItemState::Open));
        let why = follow_up.brief.why.unwrap();
        assert!(why.as_str().contains("The gap is 8, not 12."));
        assert!(why.as_str().contains("The title is grey, not black."));
    }

    #[test]
    fn small_differences_of_several_screens_make_one_follow_up_for_each() {
        let world = World::new();
        world.add("x", Task::Work).unwrap();
        pass_with_small(
            &world,
            "x",
            vec![small("Under way", "A."), small("Planned", "B.")],
        );

        world.report_merge("x", None).unwrap();

        assert_eq!(follow_ups(&world).len(), 2);
    }

    #[test]
    fn a_second_set_of_small_differences_joins_the_follow_up_that_is_still_open() {
        let world = World::new();
        world.add("x", Task::Work).unwrap();
        world.add("y", Task::Work).unwrap();
        pass_with_small(&world, "x", vec![small("Under way", "First difference.")]);
        world.report_merge("x", None).unwrap();
        pass_with_small(&world, "y", vec![small("Under way", "Second difference.")]);

        world.report_merge("y", None).unwrap();

        let [follow_up] = follow_ups(&world).try_into().unwrap();
        let why = follow_up.brief.why.unwrap();
        assert!(why.as_str().contains("First difference."));
        assert!(why.as_str().contains("Second difference."));
    }

    #[test]
    fn small_differences_found_after_the_work_merged_are_filed_when_the_verdict_passes() {
        let world = World::new();
        world.add("x", Task::Work).unwrap();
        let verification = world.build("x", "tawny");
        world.report_merge("x", None).unwrap();
        assert_eq!(follow_ups(&world), Vec::new());

        world.claim(verification.as_str(), "snowy").unwrap();
        let results = Results::new(Vec::new(), None)
            .unwrap()
            .with_small(vec![small("Planned", "The gap is 8, not 12.")]);
        world
            .judge_with(verification.as_str(), "snowy", Verdict::Pass, Some(results))
            .unwrap();

        assert_eq!(follow_ups(&world).len(), 1);
    }

    #[test]
    fn a_follow_up_whose_work_has_small_differences_makes_no_follow_up_of_its_own() {
        let world = World::new();
        world.add("x", Task::Work).unwrap();
        pass_with_small(&world, "x", vec![small("Under way", "First difference.")]);
        world.report_merge("x", None).unwrap();
        let [follow_up] = follow_ups(&world).try_into().unwrap();

        pass_with_small(
            &world,
            follow_up.name.as_str(),
            vec![small("Under way", "Another difference.")],
        );
        world.report_merge(follow_up.name.as_str(), None).unwrap();

        assert_eq!(follow_ups(&world).len(), 1);
    }

    #[test]
    fn a_real_fault_still_fails_and_its_small_differences_go_to_the_next_builder() {
        let world = World::new();
        world.add_here_judging("x");
        let verification = world.build("x", "tawny");
        world.claim(verification.as_str(), "snowy").unwrap();
        let results = Results::new(
            vec![
                PointResult {
                    point: 1,
                    finding: Finding::Failed {
                        wrong: Prose::parse("Old tokens still work.").unwrap(),
                        to_do: Prose::parse("Revoke them.").unwrap(),
                    },
                },
                PointResult {
                    point: 2,
                    finding: Finding::Passed,
                },
                PointResult {
                    point: 3,
                    finding: Finding::Passed,
                },
            ],
            None,
        )
        .unwrap()
        .with_small(vec![small("Under way", "The gap is 8, not 12.")]);

        let rework = world
            .judge_with(verification.as_str(), "snowy", Verdict::Fail, Some(results))
            .unwrap()
            .unwrap();

        let told = block_on(world.store.detail(&rework)).unwrap().unwrap();
        let learned: Vec<String> = told
            .progress
            .iter()
            .filter_map(|entry| entry.note.learned.as_ref())
            .map(|learned| learned.as_str().to_owned())
            .collect();
        assert!(
            learned
                .iter()
                .any(|learned| learned.contains("The gap is 8, not 12.")),
            "{learned:?}"
        );
        assert_eq!(follow_ups(&world), Vec::new());
        world.report_merge("x", None).unwrap();
        assert_eq!(follow_ups(&world), Vec::new());
    }

    fn marks(world: &World, raw: &str) -> Vec<MarkedStep> {
        block_on(world.store.marked_steps(&name(raw))).unwrap()
    }

    fn mark(kind: StepKind, started: i64, ended: Option<i64>) -> MarkedStep {
        MarkedStep {
            kind,
            started_at: UnixMillis::new(started),
            ended_at: ended.map(UnixMillis::new),
        }
    }

    #[test]
    fn a_question_is_a_wait_for_the_person_until_it_is_answered() {
        let world = World::new();
        world.add_here("x", Task::Work);
        assert_eq!(world.assign("tawny").unwrap().as_deref(), Some("x"));
        world.clock.advance(Duration::from_millis(100));
        let asked = world.ask("x", "tawny", "Which name?").unwrap();
        assert_eq!(
            marks(&world, "x"),
            [
                mark(StepKind::Waiting, 0, Some(0)),
                mark(StepKind::WaitingForPerson, 100, None),
            ]
        );

        world.clock.advance(Duration::from_millis(50));
        world
            .answer(asked.id.as_str(), "owl", "The first.")
            .unwrap();
        assert_eq!(
            marks(&world, "x"),
            [
                mark(StepKind::Waiting, 0, Some(0)),
                mark(StepKind::WaitingForPerson, 100, Some(150)),
                mark(StepKind::Waiting, 150, None),
            ]
        );
    }

    #[test]
    fn a_withdrawn_question_ends_the_wait_for_the_person() {
        let world = World::new();
        world.add_here("x", Task::Work);
        world.assign("tawny").unwrap();
        world.clock.advance(Duration::from_millis(10));
        world.ask("x", "tawny", "Which name?").unwrap();
        world.clock.advance(Duration::from_millis(5));
        world.want_more("x-q1", "barn", None).unwrap();
        world.clock.advance(Duration::from_millis(5));
        world.assign("tawny").unwrap();
        world.clock.advance(Duration::from_millis(10));
        world.withdraw("x-q1", "tawny").unwrap();
        assert_eq!(
            marks(&world, "x"),
            [
                mark(StepKind::Waiting, 0, Some(0)),
                mark(StepKind::WaitingForPerson, 10, Some(15)),
                mark(StepKind::Waiting, 15, Some(20)),
            ]
        );
    }

    #[test]
    fn work_waits_for_a_person_to_merge_it_and_is_merged_when_that_is_reported() {
        let world = World::new();
        world.add("x", Task::Work).unwrap();
        world.build("x", "tawny");
        world.report_merge("x", Some(merge_wait())).unwrap();
        world.clock.advance(Duration::from_millis(70));
        world.report_merge("x", Some(merge_wait())).unwrap();
        world.report_merge("x", None).unwrap();
        world.report_merge("x", None).unwrap();
        assert_eq!(
            marks(&world, "x"),
            [
                mark(StepKind::Waiting, 0, Some(0)),
                mark(StepKind::WaitingForPerson, 0, Some(70)),
                mark(StepKind::Merged, 70, Some(70)),
            ]
        );
    }

    #[test]
    fn a_merge_nobody_waited_for_is_recorded_once() {
        let world = World::new();
        world.add("x", Task::Work).unwrap();
        world.build("x", "tawny");
        world.clock.advance(Duration::from_millis(40));
        world.report_merge("x", None).unwrap();
        world.clock.advance(Duration::from_millis(40));
        world.report_merge("x", None).unwrap();
        assert_eq!(
            marks(&world, "x"),
            [
                mark(StepKind::Waiting, 0, Some(0)),
                mark(StepKind::Merged, 40, Some(40)),
            ]
        );
    }

    #[test]
    fn a_suggested_item_waits_for_a_person_from_the_start_until_it_is_allowed() {
        let world = World::new();
        world.suggest("s", Task::Work).unwrap();
        world.clock.advance(Duration::from_millis(9));
        world.allow("s").unwrap();
        assert_eq!(
            marks(&world, "s"),
            [
                mark(StepKind::WaitingForPerson, 0, Some(9)),
                mark(StepKind::Waiting, 9, None),
            ]
        );
    }

    #[test]
    fn an_item_given_back_waits_to_be_taken_again() {
        let world = World::new();
        world.add_here("y", Task::Work);
        world.claim("y", "tawny").unwrap();
        world.clock.advance(Duration::from_millis(6));
        world
            .act("y", "tawny", ClaimAction::Release(ReleaseReason::GaveUp))
            .unwrap();
        world.clock.advance(Duration::from_millis(4));
        world.claim("y", "snowy").unwrap();
        assert_eq!(
            marks(&world, "y"),
            [
                mark(StepKind::Waiting, 0, Some(0)),
                mark(StepKind::Waiting, 6, Some(10)),
            ]
        );
    }

    #[test]
    fn allowing_an_item_ends_its_wait_for_the_person() {
        let world = World::new();
        world.add_here("y", Task::Work);
        let gave_up = ClaimAction::Release(ReleaseReason::GaveUp);
        world.claim("y", "tawny").unwrap();
        world.act("y", "tawny", gave_up).unwrap();
        world.claim("y", "snowy").unwrap();
        world
            .act("y", "snowy", ClaimAction::Release(ReleaseReason::GaveUp))
            .unwrap();
        world.clock.advance(Duration::from_millis(5));
        world.allow("y").unwrap();
        assert_eq!(
            marks(&world, "y"),
            [
                mark(StepKind::Waiting, 0, Some(0)),
                mark(StepKind::Waiting, 0, Some(0)),
                mark(StepKind::WaitingForPerson, 0, Some(5)),
                mark(StepKind::Waiting, 5, None),
            ]
        );
    }

    fn withdraw_item(world: &World, raw: &str) {
        let withdraw = WithdrawItem {
            store: &world.store,
            clock: &world.clock,
        };
        block_on(withdraw.run(&name(raw), &plume("kite"), &Remark::pull_request_closed())).unwrap();
    }

    fn merged_marks(world: &World, raw: &str) -> usize {
        marks(world, raw)
            .iter()
            .filter(|step| step.kind == StepKind::Merged)
            .count()
    }

    #[test]
    fn work_withdrawn_with_its_pull_request_closed_is_not_merged() {
        let world = World::new();
        world.add("x", Task::Work).unwrap();
        world.build("x", "tawny");
        world.report_merge("x", Some(merge_wait())).unwrap();
        world.clock.advance(Duration::from_millis(10));
        withdraw_item(&world, "x");
        world.report_merge("x", None).unwrap();
        assert_eq!(merged_marks(&world, "x"), 0);
        assert!(
            marks(&world, "x")
                .iter()
                .all(|step| step.ended_at.is_some() || step.kind == StepKind::Waiting)
        );

        world.clock.advance(Duration::from_millis(10));
        world.report_merge("x", Some(merge_wait())).unwrap();
        world.clock.advance(Duration::from_millis(10));
        world.report_merge("x", None).unwrap();
        assert_eq!(merged_marks(&world, "x"), 1);
    }

    #[test]
    fn two_steps_of_one_kind_that_begin_in_the_same_millisecond_are_both_kept() {
        let world = World::new();
        world.add_here("y", Task::Work);
        world.claim("y", "tawny").unwrap();
        world
            .act("y", "tawny", ClaimAction::Release(ReleaseReason::GaveUp))
            .unwrap();
        world.claim("y", "snowy").unwrap();
        world
            .act("y", "snowy", ClaimAction::Release(ReleaseReason::GaveUp))
            .unwrap();
        let waits = marks(&world, "y")
            .iter()
            .filter(|step| step.kind == StepKind::Waiting)
            .count();
        assert_eq!(waits, 2);
    }

    struct Drifting(std::sync::atomic::AtomicI64);

    impl plumage_backend_app::Clock for Drifting {
        fn now(&self) -> UnixMillis {
            UnixMillis::new(self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst))
        }
    }

    #[test]
    fn a_new_item_and_its_first_step_share_one_timestamp_on_a_clock_that_moves() {
        let world = World::new();
        world.add_here("x", Task::Work);
        world.verified("x");
        let drifting = Drifting(std::sync::atomic::AtomicI64::new(500));
        let again = VerifyAgain {
            store: &world.store,
            clock: &drifting,
        };
        let reason = VerifyAgainReason::DiffChanged;
        let opened = block_on(again.run(&name("x"), &commit("c"), reason, &plume("kite"))).unwrap();
        let added = world.get(opened.as_str()).unwrap().added_at;
        assert_eq!(
            marks(&world, opened.as_str()),
            [mark(StepKind::Waiting, added.get(), None)]
        );
        let view = block_on(
            GetItem {
                store: &world.store,
                clock: &drifting,
            }
            .run(&opened),
        )
        .unwrap();
        let waits = view
            .steps
            .iter()
            .filter(|step| step.kind == StepKind::Waiting && step.ended_at.is_none())
            .count();
        assert_eq!(waits, 1);
    }

    #[test]
    fn a_lapsed_claim_starts_the_wait_when_it_lapsed_when_shown_and_when_kept() {
        let world = World::new();
        world.add("x", Task::Work).unwrap();
        world.claim("x", "tawny").unwrap();
        world.clock.advance(Duration::from_secs(100));
        let lapsed = UnixMillis::new(60_000);
        let shown = |world: &World| {
            let view = block_on(
                GetItem {
                    store: &world.store,
                    clock: &world.clock,
                }
                .run(&name("x")),
            )
            .unwrap();
            view.steps
                .iter()
                .filter(|step| step.kind == StepKind::Waiting && step.started_at == lapsed)
                .count()
        };
        assert_eq!(shown(&world), 1);

        world.clock.advance(Duration::from_secs(10));
        world.claim("x", "snowy").unwrap();
        assert_eq!(
            marks(&world, "x"),
            [
                mark(StepKind::Waiting, 0, Some(0)),
                mark(StepKind::Waiting, 60_000, Some(110_000)),
            ]
        );
        assert_eq!(shown(&world), 1);
    }

    #[test]
    fn work_already_on_main_when_it_is_checked_is_recorded_as_merged_once() {
        let world = World::new();
        world.add("x", Task::Work).unwrap();
        world.build("x", "tawny");
        world.report_merge("x", None).unwrap();
        world.report_merge("x", None).unwrap();
        assert_eq!(merged_marks(&world, "x"), 1);
    }

    fn spec_world() -> World {
        let world = World::new();
        let id = plumage_kernel::ProjectId::parse("plumage").unwrap();
        let work = plumage_kernel::WorkId::parse("tokens").unwrap();
        block_on(plumage_backend_app::ChatStore::add_project(
            &world.store,
            &plumage_kernel::Project {
                id: id.clone(),
                title: Title::parse("Plumage").unwrap(),
                created_at: UnixMillis::new(1),
                suspended: None,
            },
        ))
        .unwrap();
        block_on(plumage_backend_app::ChatStore::add_work(
            &world.store,
            &plumage_kernel::Work {
                id: work,
                project: id,
                label: Title::parse("Tokens").unwrap(),
                state: plumage_kernel::WorkState::Open,
                waiting: None,
                archived: false,
                awaited: None,
            },
        ))
        .unwrap();
        world
    }

    fn agreed() -> plumage_kernel::SpecCause {
        plumage_kernel::SpecCause::Agreed(DecisionId::of(&work_id(), 1))
    }

    fn work_id() -> plumage_kernel::WorkId {
        plumage_kernel::WorkId::parse("tokens").unwrap()
    }

    fn spec_project() -> plumage_kernel::ProjectId {
        plumage_kernel::ProjectId::parse("plumage").unwrap()
    }

    fn decide_tokens(world: &World) {
        use plumage_kernel::{ChatProposal, Decision, Handled, ProposalId, Recorded, Ruling};
        let ruling = Ruling {
            decided: Line::parse("Tokens live a day").unwrap(),
            why: Prose::parse("It limits a leak.").unwrap(),
            considered: Vec::new(),
        };
        let at = UnixMillis::new(5);
        let proposal = ProposalId::of(&work_id(), 1);
        block_on(plumage_backend_app::ChatStore::write_ideas(
            &world.store,
            &spec_project(),
            &work_id(),
            &plumage_backend_app::IdeasWrite::Propose(ChatProposal {
                id: proposal.clone(),
                by: plume("aerie"),
                at,
                ruling: Some(ruling.clone()),
                drafts: Vec::new(),
                handled: None,
            }),
            &[],
        ))
        .unwrap();
        block_on(plumage_backend_app::ChatStore::write_ideas(
            &world.store,
            &spec_project(),
            &work_id(),
            &plumage_backend_app::IdeasWrite::Accept {
                proposal,
                decision: Some(Decision {
                    id: DecisionId::of(&work_id(), 1),
                    answers: None,
                    first: Recorded {
                        by: plume("tawny"),
                        at,
                        ruling,
                    },
                    edits: Vec::new(),
                }),
                sent: Vec::new(),
                handled: Handled {
                    by: plume("tawny"),
                    at,
                    accepted: true,
                },
            },
            &[],
        ))
        .unwrap();
    }

    fn write_line(
        world: &World,
        text: &str,
        cause: &plumage_kernel::SpecCause,
    ) -> Result<plumage_kernel::SpecLine, plumage_backend_app::WriteSpecLineError> {
        block_on(
            plumage_backend_app::WriteSpecLine {
                store: &world.store,
                clock: &world.clock,
            }
            .run(
                &spec_project(),
                &work_id(),
                &plume("aerie"),
                &Line::parse(text).unwrap(),
                cause,
            ),
        )
    }

    fn rewrite_line(
        world: &World,
        number: u32,
        text: &str,
        cause: &plumage_kernel::SpecCause,
    ) -> Result<plumage_kernel::SpecLine, plumage_backend_app::RewriteSpecLineError> {
        block_on(
            plumage_backend_app::RewriteSpecLine {
                store: &world.store,
                clock: &world.clock,
            }
            .run(
                &spec_project(),
                &plumage_kernel::SpecLineId::of(&work_id(), number),
                &plume("aerie"),
                &Line::parse(text).unwrap(),
                cause,
            ),
        )
    }

    fn read_spec(
        world: &World,
    ) -> Result<plumage_kernel::Spec, plumage_backend_app::ReadSpecError> {
        block_on(
            plumage_backend_app::ReadSpec {
                store: &world.store,
            }
            .run(&spec_project(), &work_id()),
        )
    }

    #[test]
    fn a_spec_is_separate_lines_each_with_its_cause() {
        use plumage_backend_app::{SpecCauseError, WriteSpecLineError};
        let world = spec_world();
        decide_tokens(&world);
        let first = write_line(&world, "Tokens live a day", &agreed()).unwrap();
        let second = write_line(&world, "Tokens rotate at midnight", &agreed()).unwrap();
        assert_eq!((first.id.number(), second.id.number()), (1, 2));
        let view = read_spec(&world).unwrap();
        assert_eq!(view.lines, vec![first, second]);
        assert_eq!(view.answers.len(), 0);

        let unknown = plumage_kernel::SpecCause::Agreed(DecisionId::of(&work_id(), 9));
        assert!(matches!(
            write_line(&world, "Nope", &unknown),
            Err(WriteSpecLineError::Cause(SpecCauseError::NoSuchDecision(_)))
        ));
        let other = plumage_kernel::WorkId::parse("other").unwrap();
        let elsewhere = block_on(
            plumage_backend_app::WriteSpecLine {
                store: &world.store,
                clock: &world.clock,
            }
            .run(
                &spec_project(),
                &other,
                &plume("aerie"),
                &Line::parse("Nope").unwrap(),
                &agreed(),
            ),
        );
        assert!(matches!(elsewhere, Err(WriteSpecLineError::UnknownWork(_))));
        world.store.set_unavailable(true);
        assert!(matches!(
            write_line(&world, "Nope", &agreed()),
            Err(WriteSpecLineError::Unavailable(_))
        ));
        assert!(matches!(
            rewrite_line(&world, 1, "Nope", &agreed()),
            Err(plumage_backend_app::RewriteSpecLineError::Unavailable(_))
        ));
        assert!(matches!(
            read_spec(&world),
            Err(plumage_backend_app::ReadSpecError::Unavailable(_))
        ));
        world.store.set_unavailable(false);
        let nowhere = block_on(
            plumage_backend_app::ReadSpec {
                store: &world.store,
            }
            .run(
                &spec_project(),
                &plumage_kernel::WorkId::parse("other").unwrap(),
            ),
        );
        assert!(matches!(
            nowhere,
            Err(plumage_backend_app::ReadSpecError::UnknownWork(_))
        ));
    }

    #[test]
    fn an_answer_rewrites_a_line_and_the_old_wording_and_the_giver_stay() {
        use plumage_backend_app::{RewriteSpecLineError, SpecCauseError};
        use plumage_kernel::{Giver, SpecCause};
        let world = spec_world();
        decide_tokens(&world);
        write_line(&world, "Tokens live a day", &agreed()).unwrap();
        world.add_here("x", Task::Work);
        world.claim("x", "tawny").unwrap();
        let asked = world.ask("x", "tawny", "How long?").unwrap();
        let cause = SpecCause::Answered(asked.id.clone());
        assert!(matches!(
            rewrite_line(&world, 1, "Tokens live an hour", &cause),
            Err(RewriteSpecLineError::Cause(SpecCauseError::NoSuchAnswer(_)))
        ));
        world
            .answer(asked.id.as_str(), "kite-for-ethan", "An hour.")
            .unwrap();

        let line = rewrite_line(&world, 1, "Tokens live an hour", &cause).unwrap();
        assert_eq!(line.latest().text.as_str(), "Tokens live an hour");
        assert_eq!(line.first.text.as_str(), "Tokens live a day");
        assert_eq!(line.latest().cause, cause);
        assert!(matches!(
            rewrite_line(&world, 1, "Tokens live an hour", &cause),
            Err(RewriteSpecLineError::Unchanged(_))
        ));
        assert!(matches!(
            rewrite_line(&world, 7, "Anything", &cause),
            Err(RewriteSpecLineError::UnknownLine(_))
        ));

        let view = read_spec(&world).unwrap();
        assert_eq!(view.lines, vec![line]);
        let [given] = view.answers.as_slice() else {
            panic!("one answer behind the rewrite");
        };
        assert_eq!(given.question, asked.id);
        assert_eq!(
            given.giver,
            Giver::Agent {
                plume: plume("kite"),
                for_person: Some(plume("ethan")),
            }
        );
    }

    #[test]
    fn a_failed_check_rewrites_a_line_and_links_the_failing_item() {
        use plumage_backend_app::{RewriteSpecLineError, SpecCauseError};
        use plumage_kernel::SpecCause;
        let world = spec_world();
        decide_tokens(&world);
        write_line(&world, "Tokens live a day", &agreed()).unwrap();
        world.add_here("x", Task::Work);
        let verification = world.build("x", "tawny");
        let cause = SpecCause::FailedCheck(verification.clone());
        assert!(matches!(
            rewrite_line(&world, 1, "Tokens live an hour", &cause),
            Err(RewriteSpecLineError::Cause(SpecCauseError::NoFailedCheck(
                _
            )))
        ));
        world.claim(verification.as_str(), "snowy").unwrap();
        world
            .judge(verification.as_str(), "snowy", Verdict::Fail)
            .unwrap();
        let line = rewrite_line(&world, 1, "Tokens live an hour", &cause).unwrap();
        assert_eq!(line.latest().cause, cause);
        assert_eq!(line.wordings().count(), 2);
    }

    #[test]
    fn rewriting_retries_a_lost_race_and_reports_a_busy_spec() {
        use plumage_backend_app::{RewriteSpecLineError, WriteSpecLineError};
        let world = spec_world();
        decide_tokens(&world);
        world.store.lose_next_updates(2);
        let line = write_line(&world, "Tokens live a day", &agreed()).unwrap();
        world.store.lose_next_updates(2);
        let cause = agreed();
        assert!(rewrite_line(&world, 1, "Tokens live an hour", &cause).is_ok());
        world.store.lose_next_updates(3);
        assert!(matches!(
            rewrite_line(&world, 1, "Tokens live a minute", &cause),
            Err(RewriteSpecLineError::Contended)
        ));
        world.store.lose_next_updates(3);
        assert!(matches!(
            write_line(&world, "More", &cause),
            Err(WriteSpecLineError::Contended)
        ));
        assert_eq!(line.id.number(), 1);
    }

    fn add_work_to(world: &World, project: &str, work: &str) {
        let id = plumage_kernel::ProjectId::parse(project).unwrap();
        if block_on(plumage_backend_app::ChatStore::projects(&world.store))
            .unwrap()
            .iter()
            .all(|known| known.id != id)
        {
            block_on(plumage_backend_app::ChatStore::add_project(
                &world.store,
                &plumage_kernel::Project {
                    id: id.clone(),
                    title: Title::parse(project).unwrap(),
                    created_at: UnixMillis::new(1),
                    suspended: None,
                },
            ))
            .unwrap();
        }
        block_on(plumage_backend_app::ChatStore::add_work(
            &world.store,
            &plumage_kernel::Work {
                id: plumage_kernel::WorkId::parse(work).unwrap(),
                project: id,
                label: Title::parse(work).unwrap(),
                state: plumage_kernel::WorkState::Open,
                waiting: None,
                archived: false,
                awaited: None,
            },
        ))
        .unwrap();
    }

    fn spec_texts(world: &World, project: &str, work: &str) -> Vec<String> {
        let spec = block_on(
            plumage_backend_app::ReadSpec {
                store: &world.store,
            }
            .run(
                &plumage_kernel::ProjectId::parse(project).unwrap(),
                &plumage_kernel::WorkId::parse(work).unwrap(),
            ),
        );
        spec.map_or_else(
            |_unknown| Vec::new(),
            |view| {
                view.lines
                    .iter()
                    .map(|line| line.latest().text.as_str().to_owned())
                    .collect()
            },
        )
    }

    fn put_line(world: &World, project: &str, work: &str, text: &str) {
        let work_id = plumage_kernel::WorkId::parse(work).unwrap();
        block_on(plumage_backend_app::SpecStore::add_spec_line(
            &world.store,
            &plumage_kernel::ProjectId::parse(project).unwrap(),
            &plumage_kernel::SpecLine {
                id: plumage_kernel::SpecLineId::of(
                    &work_id,
                    u32::try_from(spec_texts(world, project, work).len()).unwrap() + 1,
                ),
                first: plumage_kernel::SpecWording {
                    by: plume("aerie"),
                    at: UnixMillis::new(1),
                    text: Line::parse(text).unwrap(),
                    cause: plumage_kernel::SpecCause::Agreed(DecisionId::of(&work_id, 1)),
                },
                rewrites: Vec::new(),
            },
        ))
        .unwrap();
    }

    #[test]
    fn two_projects_with_the_same_work_id_keep_their_own_spec() {
        let world = World::new();
        add_work_to(&world, "ours", "general");
        add_work_to(&world, "theirs", "general");
        put_line(&world, "ours", "general", "Ours");
        put_line(&world, "theirs", "general", "Theirs");
        assert_eq!(spec_texts(&world, "ours", "general"), ["Ours"]);
        assert_eq!(spec_texts(&world, "theirs", "general"), ["Theirs"]);
        let ours = plumage_kernel::ProjectId::parse("ours").unwrap();
        let general = plumage_kernel::WorkId::parse("general").unwrap();
        block_on(plumage_backend_app::ChatStore::remove_work(
            &world.store,
            &ours,
            &general,
        ))
        .unwrap();
        add_work_to(&world, "ours", "general");
        assert_eq!(spec_texts(&world, "ours", "general"), Vec::<String>::new());
        assert_eq!(spec_texts(&world, "theirs", "general"), ["Theirs"]);
        block_on(plumage_backend_app::ChatStore::remove_project(
            &world.store,
            &plumage_kernel::ProjectId::parse("theirs").unwrap(),
        ))
        .unwrap();
        add_work_to(&world, "theirs", "general");
        assert_eq!(
            spec_texts(&world, "theirs", "general"),
            Vec::<String>::new()
        );
    }

    #[test]
    fn joining_and_refiling_work_carry_its_spec_lines_over() {
        let world = World::new();
        add_work_to(&world, "plumage", "tokens");
        add_work_to(&world, "plumage", "sessions");
        let project = plumage_kernel::ProjectId::parse("plumage").unwrap();
        put_line(&world, "plumage", "tokens", "Tokens live a day");
        put_line(&world, "plumage", "sessions", "Sessions end at night");
        put_line(&world, "plumage", "sessions", "Sessions are signed");
        block_on(plumage_backend_app::ChatStore::join_work(
            &world.store,
            &project,
            &plumage_kernel::WorkId::parse("sessions").unwrap(),
            &plumage_kernel::WorkId::parse("tokens").unwrap(),
        ))
        .unwrap();
        assert_eq!(
            spec_texts(&world, "plumage", "tokens"),
            [
                "Tokens live a day",
                "Sessions end at night",
                "Sessions are signed"
            ]
        );
        assert_eq!(
            spec_texts(&world, "plumage", "sessions"),
            Vec::<String>::new()
        );
        block_on(plumage_backend_app::ChatStore::refile_work(
            &world.store,
            &project,
            &plumage_kernel::WorkId::parse("tokens").unwrap(),
            &plumage_kernel::Work {
                id: plumage_kernel::WorkId::parse("renamed").unwrap(),
                project: project.clone(),
                label: Title::parse("Renamed").unwrap(),
                state: plumage_kernel::WorkState::Open,
                waiting: None,
                archived: false,
                awaited: None,
            },
        ))
        .unwrap();
        assert_eq!(spec_texts(&world, "plumage", "renamed").len(), 3);
        assert_eq!(
            spec_texts(&world, "plumage", "tokens"),
            Vec::<String>::new()
        );
    }

    #[test]
    fn a_failed_check_still_causes_a_rewrite_once_the_item_was_given_up() {
        use plumage_kernel::SpecCause;
        let world = spec_world();
        decide_tokens(&world);
        write_line(&world, "Tokens live a day", &agreed()).unwrap();
        let brief = Brief {
            repo: Some(RepoName::parse("plumage").unwrap()),
            checks: CHECKS.map(|raw| raw.parse().unwrap()).into(),
            ..brief()
        };
        world
            .add_new(NewItem {
                brief,
                ..new_item("x", Task::Work)
            })
            .unwrap();
        world.claim("x", "tawny").unwrap();
        world
            .hand_in("x", "tawny", "Done.", Some("a"), None)
            .unwrap();
        world.report("x", "tawny", "a", &FAILED).unwrap();
        world
            .act("x", "tawny", ClaimAction::Release(ReleaseReason::GaveUp))
            .unwrap();
        assert!(matches!(world.get("x").unwrap().state, ItemState::Open));
        let line = rewrite_line(
            &world,
            1,
            "Tokens live an hour",
            &SpecCause::FailedCheck(name("x")),
        )
        .unwrap();
        assert_eq!(line.wordings().count(), 2);
    }

    #[test]
    fn every_answered_question_says_who_gave_the_answer_in_the_list_and_on_the_item() {
        use plumage_kernel::{Giver, PlumePresence, PlumeRole};
        let world = World::new();
        block_on(plumage_backend_app::PresenceStore::note_plume(
            &world.store,
            &PlumePresence {
                plume: plume("aerie"),
                role: PlumeRole::Designer,
                repos: std::collections::BTreeSet::new(),
                tags: std::collections::BTreeSet::new(),
                asked_at: UnixMillis::new(1),
                craft: None,
            },
        ))
        .unwrap();
        let answers = [
            ("a", "ethan", Giver::Person(plume("ethan"))),
            (
                "b",
                "kite-for-ethan",
                Giver::Agent {
                    plume: plume("kite"),
                    for_person: Some(plume("ethan")),
                },
            ),
            (
                "c",
                "aerie",
                Giver::Agent {
                    plume: plume("aerie"),
                    for_person: None,
                },
            ),
        ];
        for (item, by, _) in &answers {
            world.add_here(item, Task::Work);
            world.claim(item, "tawny").unwrap();
            let asked = world.ask(item, "tawny", "How long?").unwrap();
            world.answer(asked.id.as_str(), by, "An hour.").unwrap();
        }
        world.add_here("open", Task::Work);
        world.claim("open", "tawny").unwrap();
        world.ask("open", "tawny", "Which?").unwrap();

        let listed = block_on(
            ListQuestions {
                store: &world.store,
                clock: &world.clock,
            }
            .run(),
        )
        .unwrap();
        for (item, _, giver) in &answers {
            let found = listed
                .asked
                .iter()
                .find(|asked| asked.question.item == name(item))
                .unwrap();
            assert_eq!(found.given.as_ref().map(|given| &given.giver), Some(giver));
            let view = block_on(
                GetItem {
                    store: &world.store,
                    clock: &world.clock,
                }
                .run(&name(item)),
            )
            .unwrap();
            let [given] = view.answers.as_slice() else {
                panic!("one answer on the item");
            };
            assert_eq!(&given.giver, giver);
            assert_eq!(given.question, found.question.id);
        }
        let open = listed
            .asked
            .iter()
            .find(|asked| asked.question.item == name("open"))
            .unwrap();
        assert!(open.given.is_none());
    }

    #[test]
    fn the_designer_answering_as_itself_is_shown_as_an_agent() {
        use plumage_kernel::{Giver, PlumePresence, PlumeRole, SpecCause};
        let world = spec_world();
        decide_tokens(&world);
        write_line(&world, "Tokens live a day", &agreed()).unwrap();
        block_on(plumage_backend_app::PresenceStore::note_plume(
            &world.store,
            &PlumePresence {
                plume: plume("aerie"),
                role: PlumeRole::Designer,
                repos: std::collections::BTreeSet::new(),
                tags: std::collections::BTreeSet::new(),
                asked_at: UnixMillis::new(1),
                craft: None,
            },
        ))
        .unwrap();
        world.add_here("x", Task::Work);
        world.claim("x", "tawny").unwrap();
        let asked = world.ask("x", "tawny", "How long?").unwrap();
        world
            .answer(asked.id.as_str(), "aerie", "An hour.")
            .unwrap();
        rewrite_line(
            &world,
            1,
            "Tokens live an hour",
            &SpecCause::Answered(asked.id.clone()),
        )
        .unwrap();
        let view = read_spec(&world).unwrap();
        assert_eq!(
            view.answers.first().map(|given| given.giver.clone()),
            Some(Giver::Agent {
                plume: plume("aerie"),
                for_person: None,
            })
        );
    }

    fn say_built_differently(
        world: &World,
        item: &str,
        line: u32,
        settled: &plumage_kernel::Settlement,
    ) -> Result<plumage_kernel::BuiltDifferently, plumage_backend_app::ReportBuiltDifferentlyError>
    {
        block_on(
            plumage_backend_app::ReportBuiltDifferently {
                store: &world.store,
                clock: &world.clock,
            }
            .run(
                &spec_project(),
                &name(item),
                &plume("tawny"),
                &plumage_kernel::SpecLineId::of(&work_id(), line),
                &Line::parse("Tokens live an hour").unwrap(),
                settled,
            ),
        )
    }

    #[test]
    fn building_other_than_a_line_says_is_kept_with_what_agreed_or_the_question_asked() {
        use plumage_backend_app::ReportBuiltDifferentlyError;
        use plumage_kernel::Settlement;
        let world = spec_world();
        decide_tokens(&world);
        write_line(&world, "Tokens live a day", &agreed()).unwrap();
        world.add_here("x", Task::Work);
        world.claim("x", "tawny").unwrap();
        let asked = world.ask("x", "tawny", "How long?").unwrap();

        let unknown_decision = Settlement::Agreed(DecisionId::of(&work_id(), 9));
        assert!(matches!(
            say_built_differently(&world, "x", 1, &unknown_decision),
            Err(ReportBuiltDifferentlyError::NoSuchDecision(_))
        ));
        let nobodys = Settlement::Asked(plumage_kernel::QuestionId::of(&name("x"), 7));
        assert!(matches!(
            say_built_differently(&world, "x", 1, &nobodys),
            Err(ReportBuiltDifferentlyError::NoSuchQuestion { .. })
        ));
        let settled = Settlement::Asked(asked.id.clone());
        assert!(matches!(
            say_built_differently(&world, "x", 4, &settled),
            Err(ReportBuiltDifferentlyError::UnknownLine(_))
        ));
        assert!(matches!(
            say_built_differently(&world, "missing", 1, &settled),
            Err(ReportBuiltDifferentlyError::UnknownItem)
        ));

        let kept = say_built_differently(&world, "x", 1, &settled).unwrap();
        assert_eq!(kept.settled, settled);
        let again = say_built_differently(
            &world,
            "x",
            1,
            &Settlement::Agreed(DecisionId::of(&work_id(), 1)),
        )
        .unwrap();
        assert_eq!(again, kept);
        assert_eq!(read_spec(&world).unwrap().built_differently, vec![kept]);

        world.add_here("y", Task::Work);
        let agreed_to = Settlement::Agreed(DecisionId::of(&work_id(), 1));
        assert_eq!(
            say_built_differently(&world, "y", 1, &agreed_to)
                .unwrap()
                .settled,
            agreed_to
        );
    }

    #[test]
    fn a_withdrawn_question_cannot_settle_what_was_built_differently() {
        use plumage_backend_app::ReportBuiltDifferentlyError;
        use plumage_kernel::Settlement;
        let world = spec_world();
        decide_tokens(&world);
        write_line(&world, "Tokens live a day", &agreed()).unwrap();
        world.add_here("x", Task::Work);
        world.claim("x", "tawny").unwrap();
        let asked = world.ask("x", "tawny", "How long?").unwrap();
        world.want_more(asked.id.as_str(), "barn", None).unwrap();
        world.assign("tawny").unwrap();
        world.withdraw(asked.id.as_str(), "tawny").unwrap();
        let withdrawn = Settlement::Asked(asked.id.clone());
        assert!(matches!(
            say_built_differently(&world, "x", 1, &withdrawn),
            Err(ReportBuiltDifferentlyError::QuestionWithdrawn { .. })
        ));
        assert_eq!(read_spec(&world).unwrap().built_differently.len(), 0);
    }

    #[test]
    fn the_answer_to_a_question_a_note_links_says_who_gave_it_though_the_line_was_not_rewritten() {
        use plumage_kernel::{Giver, Settlement};
        let world = spec_world();
        decide_tokens(&world);
        write_line(&world, "Tokens live a day", &agreed()).unwrap();
        world.add_here("x", Task::Work);
        world.claim("x", "tawny").unwrap();
        let asked = world.ask("x", "tawny", "How long?").unwrap();
        let settled = Settlement::Asked(asked.id.clone());
        say_built_differently(&world, "x", 1, &settled).unwrap();
        assert_eq!(read_spec(&world).unwrap().answers.len(), 0);
        world
            .answer(asked.id.as_str(), "kite-for-ethan", "An hour.")
            .unwrap();
        let view = read_spec(&world).unwrap();
        assert_eq!(view.lines.len(), 1);
        assert_eq!(view.lines[0].rewrites.len(), 0);
        let [given] = view.answers.as_slice() else {
            panic!("one answer behind the note");
        };
        assert_eq!(given.question, asked.id);
        assert_eq!(
            given.giver,
            Giver::Agent {
                plume: plume("kite"),
                for_person: Some(plume("ethan")),
            }
        );
    }

    #[test]
    fn saying_it_was_built_differently_reports_a_missing_work_and_a_failing_board() {
        use plumage_backend_app::ReportBuiltDifferentlyError;
        let world = spec_world();
        decide_tokens(&world);
        write_line(&world, "Tokens live a day", &agreed()).unwrap();
        world.add_here("x", Task::Work);
        let settled = plumage_kernel::Settlement::Agreed(DecisionId::of(&work_id(), 1));
        let elsewhere = block_on(
            plumage_backend_app::ReportBuiltDifferently {
                store: &world.store,
                clock: &world.clock,
            }
            .run(
                &spec_project(),
                &name("x"),
                &plume("tawny"),
                &plumage_kernel::SpecLineId::of(
                    &plumage_kernel::WorkId::parse("other").unwrap(),
                    1,
                ),
                &Line::parse("Anything").unwrap(),
                &settled,
            ),
        );
        assert!(matches!(
            elsewhere,
            Err(ReportBuiltDifferentlyError::UnknownWork(_))
        ));
        world.store.lose_next_updates(3);
        assert!(matches!(
            say_built_differently(&world, "x", 1, &settled),
            Err(ReportBuiltDifferentlyError::Contended)
        ));
        world.store.set_unavailable(true);
        assert!(matches!(
            say_built_differently(&world, "x", 1, &settled),
            Err(ReportBuiltDifferentlyError::Unavailable(_))
        ));
    }
}
