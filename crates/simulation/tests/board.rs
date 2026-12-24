#[cfg(test)]
mod board {
    use std::collections::BTreeSet;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::time::Duration;

    use plumage_backend_app::{
        Brain, BrainStore, BrainStoreError, Change, ChatStore, ChatWriteError, Clock, Detail, Edit,
        Freshness, InsertError, ItemStore, ItemStoreError, PresenceStore, Revision, Stored,
        StoredThread, TakeError, ThreadChange, ThreadStore, TrackedIssue, Tracker, TrackerError,
        UpdateError, UsageStore, WorkAsked, Written,
    };
    use plumage_backend_domain::{
        ClaimLimits, DefaultChecks, DesignUsage, Item, Lease, ModelPrice, PageError, PauseLimit,
        ProgressNote, SessionUsage,
    };
    use plumage_backend_testing::{
        ConceptEmbedder, FixedClock, InMemoryBrainStore, InMemoryItemStore, InMemoryTracker,
        InMemoryVectorCache, InjectedFault,
    };
    use plumage_client_api::GrpcBoardApi;
    use plumage_client_app::{
        AllowItemError, Asking, Assignee, BoardActions, BoardApi, BoardApiError, BrainApi,
        BrainApiError, BrainAuthor, CheckReport, ClaimAction, DeleteItemsError, DesignActions,
        DesignApi, DesignApiError, Draft, EditItemError, ItemChanges, Judgement, NewThread,
        ProposalAcceptance, ProposalActionError, ReplacedDraft, Replies, Reply, RunReport,
        ShowItemError, SplitMade, Splitting, StartThreadError, Submission, WithdrawItemError,
    };
    use plumage_client_domain::{Brief, CardState, CheckRun, Checked, ColumnKind, Links, Pausing};
    use plumage_kernel::{
        ChatMessage, CheckCommand, Choice, Choices, CommitId, Craft, DecisionId, DesignerSeen,
        DraftItem, DraftLabels, EntryDraft, EntryKind, EntryName, Fault, IssueRef, ItemField,
        ItemName, Line, Micros, Outcome, PlumeName, PlumePresence, PlumeRole, Project, ProjectId,
        ProposalId, ProposedThread, Prose, Question, QuestionId, ReleaseReason, Remark, RepoName,
        Ruling, SessionCost, Stage, Statement, Step, Tag, ThreadFiling, ThreadId, ThreadKind,
        Title, TokenUsage, UnixMillis, Verdict, VerifyAgainReason, VerifyWhen, Work, WorkId,
    };
    use plumage_protocol::board::v1 as pb;
    use plumage_protocol::board::v1::board_service_client::BoardServiceClient;
    use plumage_protocol::design::v1::TakeReplyRequest;
    use plumage_protocol::design::v1::design_service_client::DesignServiceClient;
    use plumage_protocol::errors::v1::ErrorReason;
    use tokio::sync::Barrier;
    use tonic::transport::server::TcpIncoming;
    use tonic_types::StatusExt;

    struct Shared<T>(Arc<T>);

    struct SharedStore {
        store: Arc<InMemoryItemStore>,
        race: Arc<Race>,
    }

    struct Race {
        readers: AtomicUsize,
        everyone_has_read: Barrier,
    }

    impl Race {
        fn of_two() -> Self {
            Self {
                readers: AtomicUsize::new(0),
                everyone_has_read: Barrier::new(2),
            }
        }

        fn start(&self) {
            self.readers.store(2, Ordering::SeqCst);
        }

        async fn wait_for_the_other_reader(&self) {
            let racing = self
                .readers
                .try_update(Ordering::SeqCst, Ordering::SeqCst, |left| {
                    left.checked_sub(1)
                });
            if racing.is_ok() {
                self.everyone_has_read.wait().await;
            }
        }
    }

    impl ItemStore for SharedStore {
        async fn get(&self, name: &ItemName) -> Result<Option<Stored>, ItemStoreError> {
            self.store.get(name).await
        }
        async fn detail(&self, name: &ItemName) -> Result<Option<Detail>, ItemStoreError> {
            self.store.detail(name).await
        }
        async fn list(&self) -> Result<Vec<Stored>, ItemStoreError> {
            let listed = self.store.list().await;
            self.race.wait_for_the_other_reader().await;
            listed
        }
        async fn question(&self, id: &QuestionId) -> Result<Option<Question>, ItemStoreError> {
            self.store.question(id).await
        }
        async fn questions(&self, most_answered: usize) -> Result<Vec<Question>, ItemStoreError> {
            self.store.questions(most_answered).await
        }
        async fn insert(&self, item: &Item) -> Result<(), InsertError> {
            self.store.insert(item).await
        }
        async fn update(&self, item: &Item, expected: Revision) -> Result<(), UpdateError> {
            self.store.update(item, expected).await
        }
        async fn take(
            &self,
            item: &Item,
            plume: &PlumeName,
            now: UnixMillis,
            expected: Revision,
        ) -> Result<(), TakeError> {
            self.store.take(item, plume, now, expected).await
        }
        async fn apply(&self, changes: &[Change]) -> Result<(), UpdateError> {
            self.store.apply(changes).await
        }
        async fn delete(&self, items: &[(ItemName, Revision)]) -> Result<(), UpdateError> {
            self.store.delete(items).await
        }
        async fn asked_for_work(&self, asked: &[WorkAsked]) -> Result<(), ItemStoreError> {
            self.store.asked_for_work(asked).await
        }
        async fn work_asked(&self) -> Result<Vec<WorkAsked>, ItemStoreError> {
            self.store.work_asked().await
        }
    }

    impl ThreadStore for SharedStore {
        async fn thread(&self, id: &ThreadId) -> Result<Option<StoredThread>, ItemStoreError> {
            self.store.thread(id).await
        }
        async fn threads(&self) -> Result<Vec<StoredThread>, ItemStoreError> {
            self.store.threads().await
        }
        async fn write_thread(
            &self,
            change: &ThreadChange,
            items: &[Change],
        ) -> Result<(), UpdateError> {
            self.store.write_thread(change, items).await
        }
        async fn seen_designer(&self, seen: &DesignerSeen) -> Result<(), ItemStoreError> {
            self.store.seen_designer(seen).await
        }
        async fn designers(&self) -> Result<Vec<DesignerSeen>, ItemStoreError> {
            self.store.designers().await
        }
    }

    impl ChatStore for SharedStore {
        async fn projects(&self) -> Result<Vec<Project>, ItemStoreError> {
            self.store.projects().await
        }
        async fn project_work(&self, project: &ProjectId) -> Result<Vec<Work>, ItemStoreError> {
            self.store.project_work(project).await
        }
        async fn chat_messages(
            &self,
            project: &ProjectId,
            only: Option<&WorkId>,
        ) -> Result<Vec<ChatMessage>, ItemStoreError> {
            self.store.chat_messages(project, only).await
        }
        async fn work_ideas(
            &self,
            project: &ProjectId,
        ) -> Result<Vec<plumage_kernel::WorkIdeas>, ItemStoreError> {
            self.store.work_ideas(project).await
        }
        async fn write_ideas(
            &self,
            project: &ProjectId,
            work: &WorkId,
            write: &plumage_backend_app::IdeasWrite,
            items: &[Change],
        ) -> Result<(), ChatWriteError> {
            self.store.write_ideas(project, work, write, items).await
        }
        async fn add_project(&self, project: &Project) -> Result<(), ChatWriteError> {
            self.store.add_project(project).await
        }
        async fn add_work(&self, work: &Work) -> Result<(), ChatWriteError> {
            self.store.add_work(work).await
        }
        async fn replace_work(&self, work: &Work) -> Result<(), ChatWriteError> {
            self.store.replace_work(work).await
        }
        async fn swap_awaited(
            &self,
            project: &ProjectId,
            work: &WorkId,
            expected: Option<&plumage_kernel::Awaited>,
            next: Option<&plumage_kernel::Awaited>,
        ) -> Result<(), ChatWriteError> {
            self.store.swap_awaited(project, work, expected, next).await
        }
        async fn file_message(
            &self,
            project: &ProjectId,
            message: &ChatMessage,
        ) -> Result<(), ChatWriteError> {
            self.store.file_message(project, message).await
        }
        async fn refile_work(
            &self,
            project: &ProjectId,
            from: &WorkId,
            into: &Work,
            expected: Option<&plumage_kernel::Awaited>,
        ) -> Result<(), ChatWriteError> {
            self.store.refile_work(project, from, into, expected).await
        }
        async fn set_archived(
            &self,
            project: &ProjectId,
            work: &[WorkId],
            archived: bool,
        ) -> Result<(), ChatWriteError> {
            self.store.set_archived(project, work, archived).await
        }
        async fn remove_work(
            &self,
            project: &ProjectId,
            work: &WorkId,
        ) -> Result<(), ChatWriteError> {
            self.store.remove_work(project, work).await
        }
        async fn remove_project(&self, project: &ProjectId) -> Result<(), ChatWriteError> {
            self.store.remove_project(project).await
        }
    }

    impl PresenceStore for SharedStore {
        async fn note_plume(&self, presence: &PlumePresence) -> Result<(), ItemStoreError> {
            self.store.note_plume(presence).await
        }
        async fn plumes(&self) -> Result<Vec<PlumePresence>, ItemStoreError> {
            self.store.plumes().await
        }
    }

    impl UsageStore for SharedStore {
        async fn record_usage(&self, usage: &SessionUsage) -> Result<(), ItemStoreError> {
            self.store.record_usage(usage).await
        }
        async fn usages(&self, item: &ItemName) -> Result<Vec<SessionUsage>, ItemStoreError> {
            self.store.usages(item).await
        }
        async fn record_design_usage(&self, usage: &DesignUsage) -> Result<(), ItemStoreError> {
            self.store.record_design_usage(usage).await
        }
        async fn design_usages(
            &self,
            thread: &plumage_kernel::ThreadId,
        ) -> Result<Vec<DesignUsage>, ItemStoreError> {
            self.store.design_usages(thread).await
        }
        async fn usages_since(
            &self,
            since: UnixMillis,
        ) -> Result<Vec<SessionUsage>, ItemStoreError> {
            self.store.usages_since(since).await
        }
        async fn design_usages_since(
            &self,
            since: UnixMillis,
        ) -> Result<Vec<DesignUsage>, ItemStoreError> {
            self.store.design_usages_since(since).await
        }
        async fn prices(&self) -> Result<Vec<ModelPrice>, ItemStoreError> {
            self.store.prices().await
        }
        async fn replace_price(&self, price: &ModelPrice) -> Result<(), ItemStoreError> {
            self.store.replace_price(price).await
        }
    }

    impl Tracker for Shared<InMemoryTracker> {
        fn read(
            &self,
            issue: &IssueRef,
        ) -> impl std::future::Future<Output = Result<TrackedIssue, TrackerError>> + Send {
            self.0.read(issue)
        }
    }

    impl Clock for Shared<FixedClock> {
        fn now(&self) -> UnixMillis {
            self.0.now()
        }
    }

    struct FaultableBrain {
        inner: InMemoryBrainStore<Shared<FixedClock>>,
        unavailable: AtomicBool,
    }

    impl BrainStore for Shared<FaultableBrain> {
        async fn brain(&self) -> Result<Brain, BrainStoreError> {
            if self.0.unavailable.load(Ordering::SeqCst) {
                return Err(BrainStoreError::Unavailable(Fault::new(InjectedFault)));
            }
            self.0.inner.brain().await
        }

        async fn sync(&self) -> Result<Freshness, BrainStoreError> {
            if self.0.unavailable.load(Ordering::SeqCst) {
                return Err(BrainStoreError::Unavailable(Fault::new(InjectedFault)));
            }
            self.0.inner.sync().await
        }

        async fn write(&self, edit: &Edit) -> Result<Written, BrainStoreError> {
            if self.0.unavailable.load(Ordering::SeqCst) {
                return Err(BrainStoreError::Unavailable(Fault::new(InjectedFault)));
            }
            self.0.inner.write(edit).await
        }
    }

    struct World {
        store: Arc<InMemoryItemStore>,
        brain: Arc<FaultableBrain>,
        clock: Arc<FixedClock>,
        tracker: Arc<InMemoryTracker>,
        race: Arc<Race>,
        api: GrpcBoardApi,
        url: String,
    }

    fn draft(name: &str, verifies: Option<&str>) -> Draft {
        Draft {
            name: ItemName::parse(name).unwrap(),
            title: Title::parse("Rotate plume tokens daily").unwrap(),
            verifies: verifies.map(|work| ItemName::parse(work).unwrap()),
            level: plumage_kernel::ItemLevel::Standard,
            tags: Vec::new(),
            brief: Brief {
                outcome: Some(Outcome::parse("No token lives longer than a day.").unwrap()),
                ..Brief::default()
            },
            links: Links::default(),
        }
    }

    fn part(name: &str, needs: &[&str]) -> Draft {
        let mut part = draft(name, None);
        part.brief.repo = Some(RepoName::parse("plumage").unwrap());
        part.links.needs = needs.iter().map(|need| item(need)).collect();
        part
    }

    fn item(raw: &str) -> ItemName {
        ItemName::parse(raw).unwrap()
    }

    fn person() -> PlumeName {
        PlumeName::parse("ana").unwrap()
    }

    fn ruling() -> Ruling {
        Ruling {
            decided: "Tokens live a day.".parse().unwrap(),
            why: "A leak lasts no longer, \"so\" a day is enough."
                .parse()
                .unwrap(),
            considered: vec!["A week".parse().unwrap(), "Never".parse().unwrap()],
        }
    }

    fn prose(raw: &str) -> Prose {
        Prose::parse(raw).unwrap()
    }

    fn commit(pair: &str) -> CommitId {
        CommitId::parse(&pair.repeat(20)).unwrap()
    }

    fn run(command: &str, passed: bool) -> CheckRun {
        CheckRun {
            command: command.parse().unwrap(),
            passed,
            output: Some("2 tests ran".parse().unwrap()),
        }
    }

    impl World {
        fn start() -> Self {
            let store = Arc::new(InMemoryItemStore::new());
            let clock = Arc::new(FixedClock::at(UnixMillis::new(1_000_000)));
            let tracker = Arc::new(InMemoryTracker::new());
            let brain = Arc::new(FaultableBrain {
                inner: InMemoryBrainStore::new(Shared(Arc::clone(&clock))),
                unavailable: AtomicBool::new(false),
            });
            let race = Arc::new(Race::of_two());
            let incoming = TcpIncoming::bind("127.0.0.1:0".parse().unwrap()).unwrap();
            let url = format!("http://{}", incoming.local_addr().unwrap());
            let mut default_checks = DefaultChecks::default();
            for check in ["just check", "just test"] {
                default_checks.add("plumage".parse().unwrap(), check.parse().unwrap());
            }
            tokio::spawn(plumage_server::serve_with_brain(
                incoming,
                SharedStore {
                    store: Arc::clone(&store),
                    race: Arc::clone(&race),
                },
                Shared(Arc::clone(&clock)),
                Shared(Arc::clone(&tracker)),
                ClaimLimits {
                    lease: Lease {
                        ttl: Duration::from_secs(60),
                    },
                    pause: PauseLimit::default(),
                },
                default_checks,
                plumage_server::BrainServices {
                    store: Shared(Arc::clone(&brain)),
                    embedder: ConceptEmbedder::new(&[]),
                    vectors: InMemoryVectorCache::default(),
                },
            ));
            let api = GrpcBoardApi::new(&url).unwrap();
            Self {
                store,
                brain,
                clock,
                tracker,
                race,
                api,
                url,
            }
        }

        async fn add(&self, name: &str, verifies: Option<&str>) -> Result<(), BoardApiError> {
            self.api.add(&draft(name, verifies)).await.map(|_| ())
        }

        async fn claim(&self, name: &str, plume: &str) -> Result<(), BoardApiError> {
            self.api
                .claim(
                    &ItemName::parse(name).unwrap(),
                    &PlumeName::parse(plume).unwrap(),
                )
                .await
                .map(|_| ())
        }

        async fn ask(&self, name: &str, plume: &str) -> Result<Question, BoardApiError> {
            self.put("Which one, and where?", None, name, plume).await
        }

        async fn put(
            &self,
            asked: &str,
            explains: Option<&QuestionId>,
            name: &str,
            plume: &str,
        ) -> Result<Question, BoardApiError> {
            self.put_with_facts(asked, "Both fit.", explains, name, plume)
                .await
        }

        async fn put_with_facts(
            &self,
            asked: &str,
            facts: &str,
            explains: Option<&QuestionId>,
            name: &str,
            plume: &str,
        ) -> Result<Question, BoardApiError> {
            let choice = |text: &str| Choice {
                text: text.parse().unwrap(),
                leads_to: "a page, \"as it is\"".parse().unwrap(),
            };
            let asking = Asking {
                statement: Statement {
                    question: asked.parse().unwrap(),
                    why_it_matters: "It names the page.".parse().unwrap(),
                    facts: facts.parse().unwrap(),
                    choices: Choices::new(vec![choice("This, \"here\""), choice("That")]).unwrap(),
                },
                explains: explains.cloned(),
                so_far: None,
                branch: None,
                commit: None,
            };
            let (name, plume) = (name.parse().unwrap(), plume.parse().unwrap());
            self.api.ask(&name, &plume, &asking).await
        }

        async fn want_more(
            &self,
            id: &str,
            by: &str,
            missing: Option<&str>,
        ) -> Result<Question, BoardApiError> {
            let (id, by) = (id.parse().unwrap(), by.parse().unwrap());
            let missing: Option<Remark> = missing.map(|raw| raw.parse().unwrap());
            self.api.request_context(&id, &by, missing.as_ref()).await
        }

        async fn withdraw(&self, id: &str, plume: &str) -> Result<Question, BoardApiError> {
            let (id, plume) = (id.parse().unwrap(), plume.parse().unwrap());
            let reason = "The style guide says it.".parse().unwrap();
            self.api.withdraw_question(&id, &plume, &reason).await
        }

        async fn unclear(&self) {
            self.claim("work", "tawny").await.unwrap();
            self.ask("work", "tawny").await.unwrap();
            self.want_more("work-q1", "barn", None).await.unwrap();
        }

        async fn answer(&self, id: &str, answer: &str) -> Result<(), BoardApiError> {
            let (id, by) = (id.parse().unwrap(), "barn".parse().unwrap());
            let answered = self.api.answer(&id, &by, &answer.parse().unwrap()).await;
            answered.map(|_| ())
        }

        async fn start_thread(&self, title: &str) -> ThreadId {
            let new = NewThread {
                title: Some(Title::parse(title).unwrap()),
                tags: vec!["auth".parse().unwrap()],
                repo: None,
                reads: Vec::new(),
                by: person(),
                first: Some(prose("How long should a token live?")),
                follows: Vec::new(),
            };
            self.api.start_thread(&new).await.unwrap().id
        }

        async fn decide_and_draft(&self, id: &ThreadId, name: &str, needs: &[&str]) -> DecisionId {
            let decision = self.api.record_decision(id, &person(), &ruling()).await;
            let decision = decision.unwrap().id;
            let drafted = DraftItem {
                name: item(name),
                title: Title::parse("Rotate plume tokens daily").unwrap(),
                decision: decision.clone(),
                tags: std::collections::BTreeSet::new(),
                outcome: Outcome::parse("No token lives longer than a day.").unwrap(),
                why: None,
                repo: Some(RepoName::parse("plumage").unwrap()),
                checks: Vec::new(),
                paths: Vec::new(),
                out_of_scope: Vec::new(),
                reads: std::collections::BTreeSet::new(),
                needs: needs.iter().map(|need| item(need)).collect(),
                issues: std::collections::BTreeSet::default(),
                priority: false,
            };
            self.api.draft(id, &drafted).await.unwrap();
            decision
        }

        async fn add_here(&self, name: &str) {
            let mut new = draft(name, None);
            new.brief.repo = Some(RepoName::parse("plumage").unwrap());
            self.api.add(&new).await.unwrap();
        }

        async fn add_linking(&self, name: &str, issues: &[&IssueRef]) {
            let mut new = draft(name, None);
            new.brief.repo = Some(RepoName::parse("plumage").unwrap());
            new.links.issues = issues.iter().map(|issue| (*issue).clone()).collect();
            self.api.add(&new).await.unwrap();
        }

        async fn claim_reading(&self, name: &str, plume: &str) -> Vec<pb::LinkedIssue> {
            let mut raw = BoardServiceClient::connect(self.url.clone()).await.unwrap();
            let claimed = raw
                .claim_item(pb::ClaimItemRequest {
                    name: name.to_owned(),
                    plume: plume.to_owned(),
                })
                .await
                .unwrap();
            claimed.into_inner().linked_issues
        }

        async fn add_here_verifying(&self, name: &str, work: &str) {
            let mut new = draft(name, Some(work));
            new.brief.repo = Some(RepoName::parse("plumage").unwrap());
            self.api.add(&new).await.unwrap();
        }

        async fn card(&self, name: &str) -> plumage_client_domain::Card {
            let cards = self.api.snapshot().await.unwrap().cards;
            cards
                .into_iter()
                .find(|card| card.name.as_str() == name)
                .unwrap()
        }

        async fn assign(&self, plume: &str) -> Option<String> {
            self.assign_with(plume, None).await
        }

        async fn assign_with(&self, plume: &str, craft: Option<Craft>) -> Option<String> {
            let assignee = Assignee {
                craft,
                plume: PlumeName::parse(plume).unwrap(),
                repos: vec![RepoName::parse("plumage").unwrap()],
                tags: vec!["auth".parse().unwrap()],
            };
            let card = self.api.assign_item(&assignee).await.unwrap();
            card.map(|card| card.name.to_string())
        }

        async fn submit(
            &self,
            name: &str,
            plume: &str,
            final_commit: Option<CommitId>,
        ) -> Result<(), BoardApiError> {
            let submission = Submission {
                summary: prose("It is there."),
                final_commit,
            };
            self.api
                .submit(&item(name), &PlumeName::parse(plume).unwrap(), &submission)
                .await
        }

        async fn report(
            &self,
            name: &str,
            plume: &str,
            commit: Option<CommitId>,
            runs: &[CheckRun],
        ) -> Result<CheckReport, BoardApiError> {
            let plume = PlumeName::parse(plume).unwrap();
            self.api
                .report_checks(&item(name), &plume, commit.as_ref(), runs, None)
                .await
        }

        async fn judge(
            &self,
            name: &str,
            plume: &str,
            verdict: Verdict,
        ) -> Result<Option<String>, BoardApiError> {
            let judgement = Judgement {
                verdict,
                reasons: prose("Old tokens still work."),
                commit: None,
            };
            let rework = self
                .api
                .judge(&item(name), &PlumeName::parse(plume).unwrap(), &judgement)
                .await?;
            Ok(rework.map(|rework| rework.to_string()))
        }

        async fn verify_again(&self, work: &str, at: CommitId) -> Result<String, BoardApiError> {
            let by = PlumeName::parse("kite").unwrap();
            let reason = VerifyAgainReason::DiffChanged;
            let verification = self.api.verify_again(&item(work), &at, reason, &by).await?;
            Ok(verification.to_string())
        }

        async fn build(&self, name: &str, plume: &str) -> String {
            self.claim(name, plume).await.unwrap();
            self.submit(name, plume, None).await.unwrap();
            let report = self.report(name, plume, None, &[]).await.unwrap();
            report.verification.unwrap().to_string()
        }

        async fn split(
            &self,
            name: &str,
            plume: &str,
            parts: Vec<Draft>,
        ) -> Result<SplitMade, BoardApiError> {
            let splitting = Splitting {
                parts,
                note: plumage_client_app::ProgressNote {
                    done: prose("Cut it into pieces."),
                    learned: None,
                    left: Some(prose("Put the pieces together.")),
                    branch: None,
                    commit: None,
                },
            };
            let plume = PlumeName::parse(plume).unwrap();
            self.api.split(&item(name), &plume, &splitting).await
        }

        async fn build_in_repo(&self, name: &str, plume: &str) -> String {
            self.build_in_repo_at(name, plume, commit("a1")).await
        }

        async fn build_in_repo_at(&self, name: &str, plume: &str, built_at: CommitId) -> String {
            self.claim(name, plume).await.unwrap();
            self.submit(name, plume, Some(built_at.clone()))
                .await
                .unwrap();
            let runs = [run("just check", true), run("just test", true)];
            let report = self.report(name, plume, Some(built_at), &runs).await;
            report.unwrap().verification.unwrap().to_string()
        }

        async fn finish(&self, name: &str, builder: &str, verifier: &str) {
            let verification = self.build_in_repo_at(name, builder, commit("b2")).await;
            self.claim(&verification, verifier).await.unwrap();
            let judged = self.judge(&verification, verifier, Verdict::Pass);
            assert_eq!(judged.await.unwrap(), None);
        }

        async fn held(&self) -> Vec<String> {
            let cards = self.api.snapshot().await.unwrap().cards;
            cards
                .iter()
                .filter(|card| matches!(card.state, CardState::Claimed { .. }))
                .map(|card| card.name.to_string())
                .collect()
        }

        async fn act(
            &self,
            name: &str,
            plume: &str,
            action: ClaimAction,
        ) -> Result<(), BoardApiError> {
            self.api
                .act(
                    &ItemName::parse(name).unwrap(),
                    &PlumeName::parse(plume).unwrap(),
                    action,
                )
                .await
                .map(|_| ())
        }
    }

    #[tokio::test]
    async fn a_plume_takes_work_from_open_to_done() {
        let world = World::start();
        world.add("token-rotation", None).await.unwrap();
        world
            .add("verify-token-rotation", Some("token-rotation"))
            .await
            .unwrap();
        world.claim("token-rotation", "tawny").await.unwrap();
        world.clock.advance(Duration::from_secs(20));

        let view = BoardActions { api: &world.api }.load().await.unwrap();
        assert_eq!(view.columns[0].kind, ColumnKind::InProgress);
        assert_eq!(view.columns[0].cards[0].name.as_str(), "token-rotation");
        assert_eq!(view.columns[0].cards[0].when(view.now), "renewed 20 s ago");
        assert_eq!(view.columns[1].cards[0].subtitle(), "Checks token-rotation");

        world
            .act("token-rotation", "tawny", ClaimAction::Renew)
            .await
            .unwrap();
        assert_eq!(
            world.build("token-rotation", "tawny").await,
            "verify-token-rotation"
        );
        world.claim("verify-token-rotation", "snowy").await.unwrap();
        let judged = world.judge("verify-token-rotation", "snowy", Verdict::Pass);
        assert_eq!(judged.await.unwrap(), None);

        let view = BoardActions { api: &world.api }.load().await.unwrap();
        assert_eq!(view.columns[2].cards.len(), 2);
        assert!(
            view.columns[2]
                .cards
                .iter()
                .all(|card| matches!(card.state, CardState::Done { .. }))
        );
    }

    #[tokio::test]
    async fn an_item_shows_what_its_sessions_cost_and_what_reported_nothing() {
        let world = World::start();
        world.add("token-rotation", None).await.unwrap();
        world.store.set_price(ModelPrice {
            model: "claude-sonnet-5-5".to_owned(),
            input: Micros(2_000_000),
            output: Micros(10_000_000),
            cache_read: Some(Micros(100_000)),
            cache_write: None,
            set_at: UnixMillis::new(1),
        });
        let run = |session: &str, started: i64, tokens: Option<TokenUsage>| RunReport {
            session: session.to_owned(),
            started_at: UnixMillis::new(started),
            harness: "claude".to_owned(),
            model: Some("claude-sonnet-5-5".to_owned()),
            tokens,
        };
        let used = TokenUsage {
            input: 1_000_000,
            output: 100_000,
            cache_read: 0,
            cache_write: 0,
        };
        let tawny = PlumeName::parse("tawny").unwrap();
        let name = item("token-rotation");
        for report in [run("s1", 1, Some(used)), run("s2", 2, None)] {
            world
                .api
                .report_usage(&name, &tawny, &report)
                .await
                .unwrap();
        }
        world
            .api
            .report_usage(&name, &tawny, &run("s1", 1, Some(used)))
            .await
            .unwrap();

        let shown = world.api.detail(&name).await.unwrap();

        assert_eq!(shown.sessions.len(), 2);
        assert_eq!(shown.cost.priced, Micros(3_000_000));
        assert_eq!(shown.cost.not_reported, 1);
        assert_eq!(shown.sessions[1].cost, SessionCost::NotReported);
        assert_eq!(shown.sessions[1].tokens, None);
    }

    #[tokio::test]
    async fn each_plume_shows_what_it_spent_today_and_what_reported_nothing() {
        let world = World::start();
        world.add("token-rotation", None).await.unwrap();
        world.store.set_price(ModelPrice {
            model: "claude-sonnet-5-5".to_owned(),
            input: Micros(2_000_000),
            output: Micros(10_000_000),
            cache_read: None,
            cache_write: None,
            set_at: UnixMillis::new(1),
        });
        let run = |session: &str, started: i64, tokens: Option<TokenUsage>| RunReport {
            session: session.to_owned(),
            started_at: UnixMillis::new(started),
            harness: "claude".to_owned(),
            model: Some("claude-sonnet-5-5".to_owned()),
            tokens,
        };
        let used = TokenUsage {
            input: 1_000_000,
            output: 0,
            cache_read: 0,
            cache_write: 0,
        };
        let tawny = PlumeName::parse("tawny").unwrap();
        let snowy = PlumeName::parse("snowy").unwrap();
        let name = item("token-rotation");
        let local_midnight = UnixMillis::new(-18_000_000);
        let reports = [
            (&tawny, run("s1", 1, Some(used))),
            (&tawny, run("s2", 2, None)),
            (&snowy, run("s3", -10_000_000, Some(used))),
            (&snowy, run("yesterday", -18_000_001, Some(used))),
        ];
        for (plume, report) in &reports {
            world.api.report_usage(&name, plume, report).await.unwrap();
        }

        let costs = BoardActions { api: &world.api }
            .plume_costs(local_midnight)
            .await
            .unwrap();

        assert_eq!(costs[&tawny].priced, Micros(2_000_000));
        assert_eq!(costs[&tawny].not_reported, 1);
        assert_eq!(costs[&snowy].priced, Micros(2_000_000));
        assert_eq!(costs[&snowy].not_reported, 0);
    }

    #[tokio::test]
    async fn design_of_a_thread_that_sent_two_items_is_shown_apart_from_both() {
        let world = World::start();
        world.store.set_price(ModelPrice {
            model: "claude-sonnet-5-5".to_owned(),
            input: Micros(2_000_000),
            output: Micros(0),
            cache_read: Some(Micros(0)),
            cache_write: None,
            set_at: UnixMillis::new(1),
        });
        let id = world.start_thread("Token lives").await;
        world.decide_and_draft(&id, "clock-port", &[]).await;
        world.decide_and_draft(&id, "token-rotation", &[]).await;
        DesignActions { api: &world.api }
            .send(&id, &person())
            .await
            .unwrap();
        let run = |session: &str, tokens: Option<TokenUsage>| RunReport {
            session: session.to_owned(),
            started_at: UnixMillis::new(1),
            harness: "claude".to_owned(),
            model: Some("claude-sonnet-5-5".to_owned()),
            tokens,
        };
        let used = TokenUsage {
            input: 1_000_000,
            ..TokenUsage::default()
        };
        let kite = PlumeName::parse("kite").unwrap();
        world
            .api
            .report_design_usage(&id, &kite, &run("d1", Some(used)))
            .await
            .unwrap();
        world
            .api
            .report_design_usage(&id, &kite, &run("d2", None))
            .await
            .unwrap();

        let shown = world.api.detail(&item("clock-port")).await.unwrap();

        assert_eq!(shown.cost.priced, Micros(0));
        assert_eq!(shown.cost.not_reported, 0);
        assert_eq!(shown.shared_design.len(), 1);
        let shared = &shown.shared_design[0];
        assert_eq!((&shared.thread, shared.items), (&id, 2));
        assert_eq!(shared.cost.priced, Micros(2_000_000));
        assert_eq!(shared.cost.not_reported, 1);
    }

    #[tokio::test]
    async fn design_usage_of_a_thread_that_does_not_exist_is_refused() {
        let world = World::start();
        let report = RunReport {
            session: "d1".to_owned(),
            started_at: UnixMillis::new(1),
            harness: "claude".to_owned(),
            model: None,
            tokens: None,
        };
        let nowhere = ThreadId::parse("nowhere").unwrap();
        let refused = world
            .api
            .report_design_usage(&nowhere, &person(), &report)
            .await;
        assert!(refused.is_err());
    }

    #[tokio::test]
    async fn usage_of_an_item_that_does_not_exist_is_refused() {
        let world = World::start();
        let report = RunReport {
            session: "s1".to_owned(),
            started_at: UnixMillis::new(1),
            harness: "claude".to_owned(),
            model: None,
            tokens: None,
        };
        let refused = world
            .api
            .report_usage(&item("nothing"), &person(), &report)
            .await;
        assert!(matches!(refused, Err(BoardApiError::NotFound)));
    }

    #[tokio::test]
    async fn the_harness_model_and_effort_behind_work_survive_the_trip_to_every_view() {
        let world = World::start();
        world.add_here("token-rotation").await;
        world
            .add_here_verifying("verify-token-rotation", "token-rotation")
            .await;
        let builder = Craft::parse("claude", Some("opus"), Some("high")).unwrap();
        let assigned = world.assign_with("tawny", Some(builder.clone())).await;
        assert_eq!(assigned.as_deref(), Some("token-rotation"));

        let held = world.card("token-rotation").await;
        assert!(matches!(
            &held.state,
            CardState::Claimed { craft, .. } if craft.as_ref() == Some(&builder)
        ));
        assert_eq!(held.hands(), "in progress with claude opus (high)");

        let built_at = commit("a1");
        world
            .submit("token-rotation", "tawny", Some(built_at.clone()))
            .await
            .unwrap();
        world
            .report(
                "token-rotation",
                "tawny",
                Some(built_at),
                &[run("just check", true), run("just test", true)],
            )
            .await
            .unwrap();
        let built = world.card("token-rotation").await;
        assert!(matches!(
            &built.state,
            CardState::Done { craft, .. } if craft.as_ref() == Some(&builder)
        ));

        let judge = Craft::parse("codex", None, None).unwrap();
        world.assign_with("snowy", Some(judge.clone())).await;
        world
            .judge("verify-token-rotation", "snowy", Verdict::Pass)
            .await
            .unwrap();
        let verified = world.card("verify-token-rotation").await;
        assert_eq!(verified.hands(), "done with codex");

        let listed = BoardActions { api: &world.api }.plumes().await.unwrap();
        let crafts: Vec<_> = listed
            .iter()
            .map(|seen| (seen.plume.to_string(), seen.craft.clone()))
            .collect();
        assert_eq!(
            crafts,
            [
                ("snowy".to_owned(), Some(judge)),
                ("tawny".to_owned(), Some(builder)),
            ]
        );
    }

    #[tokio::test]
    async fn a_plume_that_names_no_craft_leaves_its_work_without_one() {
        let world = World::start();
        world.add_here("plain").await;
        world.assign("tawny").await;
        assert_eq!(world.card("plain").await.hands(), "in progress");
    }

    #[tokio::test]
    async fn a_builder_and_a_designer_are_listed_with_their_tags_and_craft() {
        let world = World::start();
        world.assign("wren").await;
        world.clock.advance(Duration::from_secs(5));
        let mut designs = DesignServiceClient::connect(world.url.clone())
            .await
            .unwrap();
        designs
            .take_reply(TakeReplyRequest {
                plume: "kite".to_owned(),
                repo: "plumage".to_owned(),
                repos: Vec::new(),
                tags: vec!["ui".to_owned()],
                craft: Some(pb::Craft {
                    harness: "codex".to_owned(),
                    model: "gpt-5".to_owned(),
                    effort: String::new(),
                }),
            })
            .await
            .unwrap();
        let bad_designer = designs
            .take_reply(TakeReplyRequest {
                plume: "kite".to_owned(),
                repo: "plumage".to_owned(),
                repos: Vec::new(),
                tags: Vec::new(),
                craft: Some(pb::Craft {
                    harness: "two words".to_owned(),
                    model: String::new(),
                    effort: String::new(),
                }),
            })
            .await
            .unwrap_err();
        assert!(matches!(
            plumage_client_api::status_to_design_error(bad_designer),
            DesignApiError::InvalidFields(fields) if fields == ["craft.harness"]
        ));
        let listed = BoardActions { api: &world.api }.plumes().await.unwrap();

        let repo = BTreeSet::from([RepoName::parse("plumage").unwrap()]);
        assert_eq!(
            listed,
            [
                PlumePresence {
                    craft: Some(Craft::parse("codex", Some("gpt-5"), None).unwrap()),
                    plume: PlumeName::parse("kite").unwrap(),
                    role: PlumeRole::Designer,
                    repos: repo.clone(),
                    tags: BTreeSet::from([Tag::parse("ui").unwrap()]),
                    asked_at: UnixMillis::new(1_005_000),
                },
                PlumePresence {
                    craft: None,
                    plume: PlumeName::parse("wren").unwrap(),
                    role: PlumeRole::Builder,
                    repos: repo,
                    tags: BTreeSet::from([Tag::parse("auth").unwrap()]),
                    asked_at: UnixMillis::new(1_000_000),
                },
            ]
        );
    }

    #[tokio::test]
    async fn an_item_reads_back_in_full() {
        let world = World::start();
        world.add("auth", None).await.unwrap();
        world.add("clock-port", None).await.unwrap();
        let auth = || ItemName::parse("auth").unwrap();
        let commit = CommitId::parse(&"a1".repeat(20)).unwrap();
        let sent = Draft {
            tags: vec!["sessions".parse().unwrap()],
            brief: Brief {
                why: Some("Tokens leak.\nShort lives limit it.".parse().unwrap()),
                repo: Some(RepoName::parse("plumage").unwrap()),
                base_commit: Some(CommitId::parse(&"b2".repeat(20)).unwrap()),
                paths: vec!["crates/auth".parse().unwrap()],
                out_of_scope: vec!["The login page".parse().unwrap()],
                checks: vec!["make, then = check".parse().unwrap()],
                judge: vec!["Old tokens stop working".parse().unwrap()],
                ..draft("token-rotation", None).brief
            },
            links: Links {
                parent: Some(auth()),
                needs: vec![auth(), ItemName::parse("clock-port").unwrap()],
                reworks: Some(auth()),
                decision: Some("docs/repo-design.md".parse().unwrap()),
                decided_in: None,
                issues: [
                    "https://github.com/acme/widgets/issues/42",
                    "https://gitlab.com/acme/tools/widgets/-/issues/7",
                    "https://linear.app/acme/issue/ENG-123",
                ]
                .map(|raw| raw.parse().unwrap())
                .into(),
            },
            ..draft("token-rotation", None)
        };
        world.api.add(&sent).await.unwrap();
        let tawny = PlumeName::parse("tawny").unwrap();
        world.claim("token-rotation", "tawny").await.unwrap();
        let stored = world.store.get(&sent.name).await.unwrap().unwrap();
        let note = ProgressNote {
            done: Prose::parse("Wrote the job.").unwrap(),
            learned: Some(Prose::parse("The clock is injected.").unwrap()),
            left: None,
            branch: Some("plume/token-rotation".parse().unwrap()),
            commit: Some(commit.clone()),
        };
        let (logged, entry) = stored.item.log(&tawny, world.clock.now(), note).unwrap();
        let mut change = Change::to(logged, Some(stored.revision));
        change.progress = Some(entry);
        world.store.apply(&[change]).await.unwrap();
        world
            .submit("token-rotation", "tawny", Some(commit.clone()))
            .await
            .unwrap();
        let runs = [run("make, then = check", false)];
        let report = world
            .report("token-rotation", "tawny", Some(commit.clone()), &runs)
            .await
            .unwrap();
        assert_eq!((report.passed, report.failed_tries), (false, 1));

        let actions = BoardActions { api: &world.api };
        let read = actions.show(&sent.name).await.unwrap();

        assert_eq!(read.brief, sent.brief);
        assert_eq!(read.links, sent.links);
        assert_eq!(read.card.tags, sent.tags);
        assert_eq!(read.progress.len(), 1);
        assert_eq!(read.progress[0].plume, tawny);
        assert_eq!(read.progress[0].done.as_str(), "Wrote the job.");
        assert_eq!(read.progress[0].left, None);
        assert_eq!(read.progress[0].commit, Some(commit.clone()));
        let read_result = read.result.unwrap();
        assert_eq!(read_result.summary.as_str(), "It is there.");
        assert_eq!(read_result.final_commit, Some(commit));
        assert_eq!(
            read_result.checked,
            Some(Checked {
                at: world.clock.now(),
                runs: runs.to_vec(),
            })
        );
        assert!(matches!(
            read.card.state,
            CardState::Claimed {
                failed_tries: 1,
                ..
            }
        ));
    }

    #[tokio::test]
    async fn work_in_a_known_repo_gets_its_default_checks() {
        let world = World::start();
        let mut new = draft("token-rotation", None);
        new.brief.repo = Some(RepoName::parse("plumage").unwrap());
        world.api.add(&new).await.unwrap();

        let read = world.api.detail(&new.name).await.unwrap();

        let checks: Vec<&str> = read.brief.checks.iter().map(CheckCommand::as_str).collect();
        assert_eq!(checks, ["just check", "just test"]);
    }

    #[tokio::test]
    async fn two_plumes_racing_for_one_item_never_both_get_it() {
        let world = World::start();
        world.add_here("token-rotation").await;

        world.race.start();
        let answers = tokio::join!(world.assign("tawny"), world.assign("snowy"));

        let won = || Some("token-rotation".to_owned());
        assert!(answers == (won(), None) || answers == (None, won()));
    }

    #[tokio::test]
    async fn two_plumes_racing_for_two_items_get_one_each() {
        let world = World::start();
        world.add_here("a").await;
        world.add_here("b").await;

        world.race.start();
        let (tawny, snowy) = tokio::join!(world.assign("tawny"), world.assign("snowy"));

        let mut got = [tawny.unwrap(), snowy.unwrap()];
        got.sort();
        assert_eq!(got, ["a", "b"]);
    }

    #[tokio::test]
    async fn two_assignments_at_once_for_one_plume_leave_it_one_item() {
        let world = World::start();
        world.add_here("a").await;
        world.add_here("b").await;

        world.race.start();
        let (first, second) = tokio::join!(world.assign("tawny"), world.assign("tawny"));

        assert_eq!(first, second);
        assert_eq!(world.held().await, [first.unwrap()]);
    }

    #[tokio::test]
    async fn only_giving_up_keeps_an_item_from_the_same_plume() {
        for (reason, again) in [
            (ReleaseReason::GaveUp, None),
            (ReleaseReason::WorkspaceFailed, Some("a".to_owned())),
            (ReleaseReason::Split, Some("a".to_owned())),
            (ReleaseReason::AskedQuestion, Some("a".to_owned())),
            (ReleaseReason::PausedTooLong, Some("a".to_owned())),
            (ReleaseReason::PlumeRemoved, Some("a".to_owned())),
            (ReleaseReason::Overlapping, None),
        ] {
            let world = World::start();
            world.add_here("a").await;
            world.assign("tawny").await.unwrap();

            let release = ClaimAction::Release(reason);
            world.act("a", "tawny", release).await.unwrap();

            assert_eq!(world.assign("tawny").await, again, "{reason:?}");
        }
    }

    #[tokio::test]
    async fn a_paused_claim_is_kept_for_its_plume_until_the_limit() {
        let world = World::start();
        world.add_here("a").await;
        world.assign("tawny").await.unwrap();
        let started = world.clock.now();
        world.act("a", "tawny", ClaimAction::Pause).await.unwrap();
        assert!(matches!(
            world.act("a", "snowy", ClaimAction::Pause).await,
            Err(BoardApiError::ClaimedByOther { .. })
        ));

        world.clock.advance(Duration::from_hours(7));
        world.act("a", "tawny", ClaimAction::Pause).await.unwrap();
        let detail = world.api.detail(&"a".parse().unwrap()).await.unwrap();
        let pausing = Pausing {
            since: started,
            until: started.plus(Duration::from_hours(8)),
        };
        assert!(
            matches!(&detail.card.state, CardState::Claimed { paused: Some(now), .. } if *now == pausing)
        );
        assert_eq!(detail.card.when(detail.now), "paused 7 h ago");
        assert_eq!(world.assign("snowy").await, None);
        assert_eq!(world.assign("tawny").await.as_deref(), Some("a"));

        world.clock.advance(Duration::from_hours(1));
        assert_eq!(world.assign("snowy").await.as_deref(), Some("a"));
    }

    #[tokio::test]
    async fn renewing_ends_a_pause() {
        let world = World::start();
        world.add_here("a").await;
        world.assign("tawny").await.unwrap();
        world.act("a", "tawny", ClaimAction::Pause).await.unwrap();
        world.clock.advance(Duration::from_hours(1));
        world.act("a", "tawny", ClaimAction::Renew).await.unwrap();
        world.clock.advance(Duration::from_mins(1));
        assert_eq!(world.assign("snowy").await.as_deref(), Some("a"));
    }

    #[tokio::test]
    async fn a_release_without_a_reason_is_giving_up_and_an_unknown_one_is_refused() {
        let world = World::start();
        world.add_here("a").await;
        world.assign("tawny").await.unwrap();
        let mut raw = BoardServiceClient::connect(world.url.clone())
            .await
            .unwrap();
        let release = |reason| pb::ReleaseClaimRequest {
            name: "a".to_owned(),
            plume: "tawny".to_owned(),
            reason,
        };

        let refused = raw.release_claim(release(99)).await.unwrap_err();
        assert!(matches!(
            plumage_client_api::status_to_api_error(refused),
            BoardApiError::InvalidFields(fields) if fields == ["reason"]
        ));
        raw.release_claim(release(0)).await.unwrap();
        assert_eq!(world.assign("tawny").await, None);
    }

    fn issue(number: u32) -> IssueRef {
        IssueRef::parse(&format!("https://github.com/acme/widgets/issues/{number}")).unwrap()
    }

    fn tracked(title: &str, body: &str) -> TrackedIssue {
        TrackedIssue {
            title: title.to_owned(),
            body: body.to_owned(),
            state: "open".to_owned(),
        }
    }

    fn found(linked: &pb::LinkedIssue) -> &pb::TrackedIssue {
        match linked.reading.as_ref().unwrap() {
            pb::linked_issue::Reading::Found(found) => found,
            pb::linked_issue::Reading::Unread(note) => panic!("unread: {note:?}"),
        }
    }

    #[tokio::test]
    async fn an_edited_issue_is_seen_on_the_next_claim() {
        let world = World::start();
        let linked = issue(42);
        world
            .tracker
            .set_issue(linked.clone(), tracked("Tokens leak", "They live a week."));
        world.add_linking("a", &[&linked]).await;

        let first = world.claim_reading("a", "tawny").await;
        assert_eq!(first.len(), 1);
        assert_eq!(first[0].issue, linked.to_string());
        assert_eq!(found(&first[0]).title, "Tokens leak");
        assert_eq!(found(&first[0]).body, "They live a week.");

        world.tracker.set_issue(
            linked.clone(),
            tracked("Tokens leak", "They must live a day."),
        );
        let second = world.claim_reading("a", "tawny").await;
        assert_eq!(found(&second[0]).body, "They must live a day.");
    }

    #[tokio::test]
    async fn an_issue_the_tracker_cannot_give_is_a_note_and_does_not_block_the_claim() {
        let world = World::start();
        let (fine, gone, shut, down) = (issue(1), issue(2), issue(3), issue(4));
        world
            .tracker
            .set_issue(fine.clone(), tracked("Fine", "Ok."));
        world
            .tracker
            .set_error(gone.clone(), TrackerError::NotFound);
        world
            .tracker
            .set_error(shut.clone(), TrackerError::NoAccess);
        world
            .tracker
            .set_error(down.clone(), TrackerError::Unavailable);
        world.add_linking("a", &[&fine, &gone, &shut, &down]).await;

        let read = world.claim_reading("a", "tawny").await;

        let reason = |linked: &IssueRef| {
            let one = read
                .iter()
                .find(|one| one.issue == linked.to_string())
                .unwrap();
            match one.reading.as_ref().unwrap() {
                pb::linked_issue::Reading::Unread(note) => note.reason(),
                pb::linked_issue::Reading::Found(_) => pb::IssueUnread::Unspecified,
            }
        };
        assert_eq!(read.len(), 4);
        assert_eq!(reason(&gone), pb::IssueUnread::NotFound);
        assert_eq!(reason(&shut), pb::IssueUnread::NoAccess);
        assert_eq!(reason(&down), pb::IssueUnread::Unavailable);
        assert_eq!(reason(&fine), pb::IssueUnread::Unspecified);
        assert!(matches!(
            world.card("a").await.state,
            CardState::Claimed { plume, .. } if plume == PlumeName::parse("tawny").unwrap()
        ));
    }

    #[tokio::test]
    async fn claiming_a_verification_reads_the_issues_of_the_work_it_verifies() {
        let world = World::start();
        let linked = issue(42);
        world
            .tracker
            .set_issue(linked.clone(), tracked("Tokens leak", "They live a week."));
        world.add_linking("a", &[&linked]).await;
        world.add_here_verifying("a-v1", "a").await;

        let read = world.claim_reading("a-v1", "owl").await;

        assert_eq!(read.len(), 1);
        assert_eq!(found(&read[0]).title, "Tokens leak");
    }

    #[tokio::test]
    async fn assigning_an_item_returns_its_linked_issues() {
        let world = World::start();
        let linked = issue(42);
        world
            .tracker
            .set_issue(linked.clone(), tracked("Tokens leak", "They live a week."));
        world.add_linking("a", &[&linked]).await;
        let mut raw = BoardServiceClient::connect(world.url.clone())
            .await
            .unwrap();

        let assigned = raw
            .assign_item(pb::AssignItemRequest {
                plume: "tawny".to_owned(),
                repo: "plumage".to_owned(),
                ..pb::AssignItemRequest::default()
            })
            .await
            .unwrap()
            .into_inner();

        assert_eq!(assigned.linked_issues.len(), 1);
        assert_eq!(found(&assigned.linked_issues[0]).body, "They live a week.");
    }

    #[tokio::test]
    async fn assigning_an_item_names_every_bad_field() {
        let world = World::start();
        let mut raw = BoardServiceClient::connect(world.url.clone())
            .await
            .unwrap();
        let refused = raw
            .assign_item(pb::AssignItemRequest {
                craft: None,
                plume: String::new(),
                repo: String::new(),
                tags: vec!["Not A Tag".to_owned()],
                explains_questions: false,
                repos: Vec::new(),
            })
            .await
            .unwrap_err();

        assert!(matches!(
            plumage_client_api::status_to_api_error(refused),
            BoardApiError::InvalidFields(fields) if fields == ["plume", "repo", "tags"]
        ));
    }

    #[tokio::test]
    async fn roosts_old_and_new_are_given_items_in_any_repo_they_name() {
        let world = World::start();
        world.add_here("here").await;
        world.add_here("also-here").await;
        let mut raw = BoardServiceClient::connect(world.url.clone())
            .await
            .unwrap();
        let ask = |repo: &str, repos: &[&str], plume: &str| pb::AssignItemRequest {
            craft: None,
            plume: plume.to_owned(),
            repo: repo.to_owned(),
            tags: Vec::new(),
            explains_questions: true,
            repos: repos.iter().map(ToString::to_string).collect(),
        };
        let older = raw.assign_item(ask("plumage", &[], "tawny")).await.unwrap();
        assert!(older.into_inner().item.is_some());
        let newer = ask("design", &["design", "plumage"], "snowy");
        let newer = raw.assign_item(newer).await.unwrap();
        assert!(newer.into_inner().item.is_some());
        let elsewhere = ask("design", &["design"], "barn");
        let elsewhere = raw.assign_item(elsewhere).await.unwrap();
        assert!(elsewhere.into_inner().item.is_none());

        let mut reading = draft("reading", None);
        reading.brief.repo = Some(RepoName::parse("plumage").unwrap());
        reading.brief.reads = vec![RepoName::parse("docs").unwrap()];
        world.api.add(&reading).await.unwrap();
        assert_eq!(world.assign("wren").await, None);
        let detail = world.api.detail(&item("reading")).await.unwrap();
        let wanted: Vec<(&str, bool)> = detail
            .repos
            .iter()
            .map(|one| (one.repo.as_str(), one.asked_at.is_some()))
            .collect();
        assert_eq!(wanted, [("plumage", true), ("docs", false)]);
        assert!(detail.waits_for_repos().unwrap().contains("docs (never)"));
    }

    async fn fail_until_a_person_is_needed(world: &World) -> String {
        let mut work = "work".to_owned();
        for (number, verifier) in [(1, "snowy"), (2, "barn")] {
            let verification = world.build(&work, "tawny").await;
            world.claim(&verification, verifier).await.unwrap();
            let judged = world.judge(&verification, verifier, Verdict::Fail).await;
            work = judged.unwrap().unwrap();
            assert_eq!(work, format!("work-rework-{number}"));
        }
        work
    }

    async fn held_back_by_hand(world: &World) {
        let stored = world.store.get(&item("work")).await.unwrap().unwrap();
        let held = Item {
            needs_person: true,
            ..stored.item
        };
        world.store.update(&held, stored.revision).await.unwrap();
    }

    async fn trigger_while_finishing(
        world: &World,
        reason: FinishingReason,
    ) -> Result<(), BoardApiError> {
        match reason {
            FinishingReason::ItemDone => {
                world.claim("work", "tawny").await.unwrap();
                world.submit("work", "tawny", None).await.unwrap();
                world.report("work", "tawny", None, &[]).await.unwrap();
                world.claim("work", "snowy").await
            }
            FinishingReason::AlreadyAnswered => {
                world.claim("work", "tawny").await.unwrap();
                world.ask("work", "tawny").await.unwrap();
                world.answer("work-q1", "That.").await.unwrap();
                world.answer("work-q1", "This.").await
            }
            FinishingReason::QuestionWithdrawn => {
                world.unclear().await;
                world.claim("work", "tawny").await.unwrap();
                world.withdraw("work-q1", "tawny").await.unwrap();
                world.answer("work-q1", "This.").await
            }
            FinishingReason::ContextAlreadyWanted => {
                world.unclear().await;
                let again = world.want_more("work-q1", "snowy", None).await;
                again.map(|_| ())
            }
            FinishingReason::QuestionOpen => {
                world.unclear().await;
                world.claim("work", "tawny").await.unwrap();
                world.submit("work", "tawny", None).await
            }
            FinishingReason::NeedsPerson => {
                held_back_by_hand(world).await;
                world.claim("work", "tawny").await
            }
            FinishingReason::MissingVerdict => {
                let verification = world.build("work", "tawny").await;
                world.claim(&verification, "snowy").await.unwrap();
                world.submit(&verification, "snowy", None).await
            }
            FinishingReason::VerdictOnWork => {
                world.claim("work", "tawny").await.unwrap();
                world
                    .judge("work", "tawny", Verdict::Pass)
                    .await
                    .map(|_| ())
            }
            FinishingReason::MissingCommit => {
                world.add_here("here").await;
                world.claim("here", "tawny").await.unwrap();
                world.submit("here", "tawny", None).await
            }
            FinishingReason::WorkNotBuilt => {
                world.add("early", Some("work")).await.unwrap();
                world.claim("early", "snowy").await.unwrap();
                world
                    .judge("early", "snowy", Verdict::Pass)
                    .await
                    .map(|_| ())
            }
            FinishingReason::OtherCommit => {
                world.claim("work", "tawny").await.unwrap();
                let old = Some(commit("a1"));
                world.submit("work", "tawny", old.clone()).await.unwrap();
                let new = Some(commit("b2"));
                world.submit("work", "tawny", new).await.unwrap();
                world.report("work", "tawny", old, &[]).await.map(|_| ())
            }
            FinishingReason::ChecksOnVerification => {
                let verification = world.build("work", "tawny").await;
                world.claim(&verification, "snowy").await.unwrap();
                let reported = world.report(&verification, "snowy", None, &[]).await;
                reported.map(|_| ())
            }
            FinishingReason::NotSubmitted => {
                world.claim("work", "tawny").await.unwrap();
                world.report("work", "tawny", None, &[]).await.map(|_| ())
            }
            FinishingReason::ChecksDiffer => {
                world.claim("work", "tawny").await.unwrap();
                world.submit("work", "tawny", None).await.unwrap();
                let runs = [run("just test", true)];
                world.report("work", "tawny", None, &runs).await.map(|_| ())
            }
        }
    }

    enum FinishingReason {
        ItemDone,
        AlreadyAnswered,
        QuestionWithdrawn,
        ContextAlreadyWanted,
        QuestionOpen,
        NeedsPerson,
        MissingVerdict,
        VerdictOnWork,
        MissingCommit,
        WorkNotBuilt,
        OtherCommit,
        ChecksOnVerification,
        NotSubmitted,
        ChecksDiffer,
    }

    enum Tried {
        Board(Result<(), BoardApiError>),
        Design(Result<(), DesignApiError>),
        Raw(String),
        Brain(Result<(), BrainApiError>),
    }

    #[derive(Clone, Copy)]
    enum InBrain {
        Unavailable,
        Unreachable,
        NotFound,
        TooLong,
        NoRepo,
        BrokenPage,
    }

    async fn trigger_in_brain(world: &World, reason: InBrain) -> Result<(), BrainApiError> {
        let entry = EntryName::parse("tokens").unwrap();
        let author = BrainAuthor {
            plume: PlumeName::parse("tawny").unwrap(),
            item: item("work"),
            model: Line::parse("claude").unwrap(),
        };
        let draft = |text: &str, repos: Vec<RepoName>| EntryDraft {
            kind: EntryKind::Lesson,
            text: prose(text),
            repos,
            paths: Vec::new(),
            tags: Vec::new(),
            links: Vec::new(),
            confirmed_by: Some(commit("aa")),
        };
        match reason {
            InBrain::Unavailable => {
                world.brain.unavailable.store(true, Ordering::SeqCst);
                world.api.search_brain("tokens", 5).await.map(|_| ())
            }
            InBrain::Unreachable => {
                world.brain.inner.set_unreachable(true);
                world
                    .api
                    .write_entry(
                        &entry,
                        &draft("Short.", vec![RepoName::parse("plumage").unwrap()]),
                        None,
                        &author,
                    )
                    .await
                    .map(|_| ())
            }
            InBrain::NotFound => world
                .api
                .confirm_entry(&entry, &commit("bb"), &author)
                .await
                .map(|_| ()),
            InBrain::TooLong => world
                .api
                .write_entry(
                    &entry,
                    &draft(&"x".repeat(601), vec![RepoName::parse("plumage").unwrap()]),
                    None,
                    &author,
                )
                .await
                .map(|_| ()),
            InBrain::NoRepo => world
                .api
                .write_entry(&entry, &draft("Short.", Vec::new()), None, &author)
                .await
                .map(|_| ()),
            InBrain::BrokenPage => {
                world
                    .brain
                    .inner
                    .put_broken(entry.clone(), PageError::MissingFrontMatter);
                world
                    .api
                    .retire_entry(&entry, &commit("bb"), &author)
                    .await
                    .map(|_| ())
            }
        }
    }

    async fn verify_too_often(world: &World) -> Result<(), BoardApiError> {
        let mut verification = world.build("work", "tawny").await;
        for again in ["c1", "c2"] {
            world.claim(&verification, "snowy").await?;
            world.judge(&verification, "snowy", Verdict::Pass).await?;
            verification = world.verify_again("work", commit(again)).await?;
        }
        world.claim(&verification, "snowy").await?;
        world.judge(&verification, "snowy", Verdict::Pass).await?;
        world.verify_again("work", commit("c3")).await.map(|_| ())
    }

    async fn rework_unverified_work(world: &World) -> String {
        let mut raw = BoardServiceClient::connect(world.url.clone())
            .await
            .unwrap();
        let request = pb::OpenReworkRequest {
            work: "work".to_owned(),
            commit: "a".repeat(40),
            reason: pb::ReworkReason::CiFailed.into(),
            by: "kite".to_owned(),
        };
        let refused = raw.open_rework(request).await.unwrap_err();
        let details = refused.get_error_details();
        let info = details.error_info().unwrap();
        format!("{:?} {}", refused.code(), info.reason)
    }

    #[derive(Debug, Clone, Copy)]
    enum InThread {
        ThreadNotFound,
        ThreadClosed,
        DecisionNotFound,
        DraftNotFound,
        DraftSent,
        NothingToSend,
        NotFromAThread,
        ProposalNotFound,
        ProposalHandled,
        OnlyProposes,
        ReplyNotAwaited,
        DraftedTwice,
        NoRepo,
        BigPicture,
        ReplacesOtherDecision,
    }

    fn accepting(by: PlumeName) -> ProposalAcceptance {
        ProposalAcceptance {
            by,
            edited: None,
            replace: false,
            labels: Vec::new(),
        }
    }

    fn owl() -> PlumeName {
        PlumeName::parse("owl").unwrap()
    }

    fn proposing(text: &str, drafts: &[&str]) -> Reply {
        let drafted = |name: &str| DraftItem {
            name: item(name),
            title: Title::parse("Rotate plume tokens daily").unwrap(),
            decision: DecisionId::parse("token-lives-d1").unwrap(),
            tags: std::collections::BTreeSet::new(),
            outcome: Outcome::parse("No token lives longer than a day.").unwrap(),
            why: None,
            repo: Some(RepoName::parse("plumage").unwrap()),
            checks: Vec::new(),
            paths: Vec::new(),
            out_of_scope: Vec::new(),
            reads: std::collections::BTreeSet::new(),
            needs: std::collections::BTreeSet::new(),
            issues: std::collections::BTreeSet::default(),
            priority: false,
        };
        Reply {
            text: prose(text),
            ruling: Some(ruling()),
            drafts: drafts.iter().map(|name| drafted(name)).collect(),
            threads: Vec::new(),
            repos: Vec::new(),
            filing: None,
        }
    }

    fn owl_asking(repos: Vec<RepoName>) -> Assignee {
        Assignee {
            plume: owl(),
            repos,
            tags: Vec::new(),
            craft: None,
        }
    }

    async fn designer_replies(
        world: &World,
        id: &ThreadId,
        reply: &Reply,
    ) -> Result<(), DesignApiError> {
        let repo = RepoName::parse("plumage").unwrap();
        let taken = world.api.take_reply(&owl_asking(vec![repo])).await.unwrap();
        assert_eq!(taken.map(|thread| thread.id).as_ref(), Some(id));
        world.api.reply(id, &owl(), reply).await.map(|_| ())
    }

    async fn claim_unnamed(world: &World) -> Result<(), BoardApiError> {
        let mut raw = BoardServiceClient::connect(world.url.clone())
            .await
            .unwrap();
        let status = raw
            .claim_item(pb::ClaimItemRequest {
                name: "work".to_owned(),
                plume: String::new(),
            })
            .await
            .unwrap_err();
        Err(plumage_client_api::status_to_api_error(status))
    }

    async fn draft_in_the_big_picture(world: &World) -> Result<(), DesignApiError> {
        let big = world.api.open_big_picture(&person()).await.unwrap();
        let decision = world
            .api
            .record_decision(&big.id, &person(), &ruling())
            .await;
        let rotate = DraftItem {
            name: item("rotate"),
            title: Title::parse("Rotate plume tokens daily").unwrap(),
            decision: decision.unwrap().id,
            tags: BTreeSet::new(),
            outcome: Outcome::parse("No token lives longer than a day.").unwrap(),
            why: None,
            repo: None,
            checks: Vec::new(),
            paths: Vec::new(),
            out_of_scope: Vec::new(),
            reads: BTreeSet::new(),
            needs: BTreeSet::new(),
            issues: std::collections::BTreeSet::default(),
            priority: false,
        };
        world.api.draft(&big.id, &rotate).await.map(|_| ())
    }

    async fn trigger_on_a_proposal(
        world: &World,
        id: &ThreadId,
        reason: InThread,
    ) -> Result<(), DesignApiError> {
        let ana = person();
        match reason {
            InThread::ProposalHandled => {
                designer_replies(world, id, &proposing("Rotate daily.", &["rotate"]))
                    .await
                    .unwrap();
                let proposal = ProposalId::parse("token-lives-p1").unwrap();
                world.api.discard_proposal(&proposal, &ana).await.unwrap();
                let barn = PlumeName::parse("barn").unwrap();
                world
                    .api
                    .accept_proposal(&proposal, &accepting(barn))
                    .await
                    .map(|_| ())
            }
            InThread::OnlyProposes => {
                designer_replies(world, id, &proposing("Rotate daily.", &[]))
                    .await
                    .unwrap();
                let proposal = ProposalId::parse("token-lives-p1").unwrap();
                world
                    .api
                    .accept_proposal(&proposal, &accepting(owl()))
                    .await
                    .map(|_| ())
            }
            InThread::ReplacesOtherDecision => {
                world.decide_and_draft(id, "rotate", &[]).await;
                designer_replies(world, id, &proposing("Rotate hourly.", &["rotate"]))
                    .await
                    .unwrap();
                let proposal = ProposalId::parse("token-lives-p1").unwrap();
                world
                    .api
                    .accept_proposal(&proposal, &accepting(ana))
                    .await
                    .map(|_| ())
            }
            InThread::ThreadNotFound
            | InThread::ThreadClosed
            | InThread::DecisionNotFound
            | InThread::DraftNotFound
            | InThread::DraftSent
            | InThread::NothingToSend
            | InThread::NotFromAThread
            | InThread::ProposalNotFound
            | InThread::ReplyNotAwaited
            | InThread::DraftedTwice
            | InThread::NoRepo
            | InThread::BigPicture => Ok(()),
        }
    }

    async fn trigger_in_a_thread(world: &World, reason: InThread) -> Result<(), DesignApiError> {
        let ana = person();
        let thread = world.start_thread("Token lives").await;
        let id = &thread;
        match reason {
            InThread::ThreadNotFound => {
                let missing = ThreadId::parse("missing").unwrap();
                world
                    .api
                    .say(&missing, &ana, &prose("Hello."))
                    .await
                    .map(|_| ())
            }
            InThread::ThreadClosed => {
                world.api.close(id, &ana, false).await.unwrap();
                world.api.say(id, &ana, &prose("Hello.")).await.map(|_| ())
            }
            InThread::DecisionNotFound => {
                let missing = DecisionId::parse("token-lives-d9").unwrap();
                world
                    .api
                    .edit_decision(&missing, &ana, &ruling())
                    .await
                    .map(|_| ())
            }
            InThread::DraftNotFound => world.api.discard(id, &item("rotate")).await.map(|_| ()),
            InThread::DraftSent => {
                world.decide_and_draft(id, "rotate", &[]).await;
                world.api.send(id, &ana).await.unwrap();
                world.api.discard(id, &item("rotate")).await.map(|_| ())
            }
            InThread::NothingToSend => world.api.send(id, &ana).await.map(|_| ()),
            InThread::ProposalNotFound => {
                let missing = ProposalId::parse("token-lives-p9").unwrap();
                world.api.discard_proposal(&missing, &ana).await.map(|_| ())
            }
            InThread::ProposalHandled | InThread::OnlyProposes => {
                trigger_on_a_proposal(world, id, reason).await
            }
            InThread::ReplyNotAwaited => {
                let reply = proposing("Unasked.", &[]);
                world.api.reply(id, &owl(), &reply).await.map(|_| ())
            }
            InThread::DraftedTwice => {
                designer_replies(world, id, &proposing("Twice.", &["rotate", "rotate"])).await
            }
            InThread::NoRepo => {
                let mut reply = proposing("Rotate daily.", &["rotate"]);
                reply.drafts[0].repo = None;
                designer_replies(world, id, &reply).await
            }
            InThread::BigPicture => draft_in_the_big_picture(world).await,
            InThread::ReplacesOtherDecision => trigger_on_a_proposal(world, id, reason).await,
            InThread::NotFromAThread => {
                world.claim("work", "tawny").await.unwrap();
                asked_before_threads(world, "work", "tawny").await;
                let question = QuestionId::parse("work-q1").unwrap();
                let answer = "That.".parse().unwrap();
                let ruled = ruling();
                let decided = world.api.decide_question(&question, &ana, &answer, &ruled);
                decided.await.map(|_| ())
            }
        }
    }

    async fn asked_before_threads(world: &World, name: &str, plume: &str) {
        let name = ItemName::parse(name).unwrap();
        let stored = world.store.get(&name).await.unwrap().unwrap();
        let asking = plumage_backend_domain::Asking {
            statement: Statement {
                question: "Which one?".parse().unwrap(),
                why_it_matters: "It names the page.".parse().unwrap(),
                facts: "Both fit.".parse().unwrap(),
                choices: Choices::default(),
            },
            so_far: None,
            branch: None,
            commit: None,
        };
        let plume = PlumeName::parse(plume).unwrap();
        let noted = stored
            .item
            .ask(&plume, world.clock.now(), &asking, 0)
            .unwrap();
        let change = Change {
            progress: Some(noted.entry),
            question: Some(noted.question),
            ..Change::to(noted.item, Some(stored.revision))
        };
        world.store.apply(&[change]).await.unwrap();
    }

    enum Curating {
        Withdrawn,
        NeedsItself,
        Outcome,
        HasHistory,
        Needed,
    }

    async fn curating(world: &World, how: Curating) -> Result<(), BoardApiError> {
        match how {
            Curating::Withdrawn => {
                let reason = "Not now.".parse().unwrap();
                world
                    .api
                    .withdraw(&item("work"), &person(), &reason)
                    .await
                    .unwrap();
                world.claim("work", "tawny").await
            }
            Curating::NeedsItself => {
                let changes = ItemChanges {
                    needs: Some(vec![item("work")]),
                    ..ItemChanges::default()
                };
                world
                    .api
                    .edit(&item("work"), &person(), &changes)
                    .await
                    .map(|_| ())
            }
            Curating::Outcome => {
                world.add("verify-work", Some("work")).await.unwrap();
                let changes = ItemChanges {
                    outcome: Some("It works.".parse().unwrap()),
                    ..ItemChanges::default()
                };
                let (verification, ana) = (item("verify-work"), person());
                let edited = world.api.edit(&verification, &ana, &changes);
                edited.await.map(|_| ())
            }
            Curating::HasHistory => {
                world.claim("work", "tawny").await.unwrap();
                world.api.delete(&[item("work")]).await
            }
            Curating::Needed => {
                let mut after = draft("after", None);
                after.links.needs = vec![item("work")];
                world.api.add(&after).await.unwrap();
                world.api.delete(&[item("work")]).await
            }
        }
    }

    async fn split_into_nothing(world: &World) -> Result<(), BoardApiError> {
        world.claim("work", "tawny").await.unwrap();
        world.split("work", "tawny", Vec::new()).await.map(|_| ())
    }

    fn as_brain_reason(reason: ErrorReason) -> Option<InBrain> {
        match reason {
            ErrorReason::BrainUnavailable => Some(InBrain::Unavailable),
            ErrorReason::BrainUnreachable => Some(InBrain::Unreachable),
            ErrorReason::BrainEntryNotFound => Some(InBrain::NotFound),
            ErrorReason::BrainEntryTooLong => Some(InBrain::TooLong),
            ErrorReason::BrainNoRepo => Some(InBrain::NoRepo),
            ErrorReason::BrainBrokenPage => Some(InBrain::BrokenPage),
            ErrorReason::Unspecified
            | ErrorReason::NotVerified
            | ErrorReason::VerifiedTooOften
            | ErrorReason::InvalidField
            | ErrorReason::ItemNotFound
            | ErrorReason::ItemAlreadyExists
            | ErrorReason::UnknownVerifiedItem
            | ErrorReason::VerifiesAVerification
            | ErrorReason::ClaimedByOther
            | ErrorReason::ItemDone
            | ErrorReason::NotClaimed
            | ErrorReason::LeaseExpired
            | ErrorReason::Contended
            | ErrorReason::BoardUnavailable
            | ErrorReason::MissingOutcome
            | ErrorReason::UnknownLinkedItem
            | ErrorReason::NeedsPerson
            | ErrorReason::MissingVerdict
            | ErrorReason::VerdictOnWork
            | ErrorReason::MissingCommit
            | ErrorReason::WorkNotBuilt
            | ErrorReason::OtherCommit
            | ErrorReason::ChecksOnVerification
            | ErrorReason::NotSubmitted
            | ErrorReason::ChecksDiffer
            | ErrorReason::QuestionNotFound
            | ErrorReason::AlreadyAnswered
            | ErrorReason::QuestionWithdrawn
            | ErrorReason::ContextAlreadyWanted
            | ErrorReason::QuestionOpen
            | ErrorReason::ThreadNotFound
            | ErrorReason::ThreadClosed
            | ErrorReason::DecisionNotFound
            | ErrorReason::DraftNotFound
            | ErrorReason::DraftSent
            | ErrorReason::NothingToSend
            | ErrorReason::NotFromAThread
            | ErrorReason::ProposalNotFound
            | ErrorReason::ProposalHandled
            | ErrorReason::OnlyProposes
            | ErrorReason::ReplyNotAwaited
            | ErrorReason::DraftedTwice
            | ErrorReason::ItemWithdrawn
            | ErrorReason::NeedsItself
            | ErrorReason::OutcomeOnVerification
            | ErrorReason::ItemHasHistory
            | ErrorReason::ItemNeeded
            | ErrorReason::BigPicture
            | ErrorReason::ReplacesOtherDecision
            | ErrorReason::TooLong
            | ErrorReason::NoRepo
            | ErrorReason::ProjectNotFound
            | ErrorReason::WorkNotFound
            | ErrorReason::SplitRefused => None,
        }
    }

    async fn trigger_board_edge(world: &World, reason: ErrorReason) -> Result<(), BoardApiError> {
        match reason {
            ErrorReason::MissingOutcome => {
                let new = Draft {
                    brief: Brief::default(),
                    ..draft("vague", None)
                };
                world.api.add(&new).await.map(|_| ())
            }
            ErrorReason::UnknownLinkedItem => {
                let mut new = draft("orphan", None);
                new.links.parent = Some(ItemName::parse("missing").unwrap());
                world.api.add(&new).await.map(|_| ())
            }
            ErrorReason::VerifiesAVerification => {
                world.add("verify-work", Some("work")).await.unwrap();
                world.add("verify-verify-work", Some("verify-work")).await
            }
            ErrorReason::ClaimedByOther => {
                world.claim("work", "tawny").await.unwrap();
                world.claim("work", "snowy").await
            }
            ErrorReason::LeaseExpired => {
                world.claim("work", "tawny").await.unwrap();
                world.clock.advance(Duration::from_secs(61));
                world.act("work", "tawny", ClaimAction::Renew).await
            }
            ErrorReason::TooLong => {
                world.claim("work", "tawny").await.unwrap();
                too_many_facts(world).await
            }
            ErrorReason::Unspecified
            | ErrorReason::NotVerified
            | ErrorReason::VerifiedTooOften
            | ErrorReason::InvalidField
            | ErrorReason::ItemNotFound
            | ErrorReason::ItemAlreadyExists
            | ErrorReason::UnknownVerifiedItem
            | ErrorReason::ItemDone
            | ErrorReason::NotClaimed
            | ErrorReason::Contended
            | ErrorReason::BoardUnavailable
            | ErrorReason::NeedsPerson
            | ErrorReason::MissingVerdict
            | ErrorReason::VerdictOnWork
            | ErrorReason::MissingCommit
            | ErrorReason::WorkNotBuilt
            | ErrorReason::OtherCommit
            | ErrorReason::ChecksOnVerification
            | ErrorReason::NotSubmitted
            | ErrorReason::ChecksDiffer
            | ErrorReason::QuestionNotFound
            | ErrorReason::AlreadyAnswered
            | ErrorReason::QuestionWithdrawn
            | ErrorReason::ContextAlreadyWanted
            | ErrorReason::QuestionOpen
            | ErrorReason::ThreadNotFound
            | ErrorReason::ThreadClosed
            | ErrorReason::DecisionNotFound
            | ErrorReason::DraftNotFound
            | ErrorReason::DraftSent
            | ErrorReason::NothingToSend
            | ErrorReason::NotFromAThread
            | ErrorReason::ProposalNotFound
            | ErrorReason::ProposalHandled
            | ErrorReason::OnlyProposes
            | ErrorReason::ReplyNotAwaited
            | ErrorReason::DraftedTwice
            | ErrorReason::ItemWithdrawn
            | ErrorReason::NeedsItself
            | ErrorReason::OutcomeOnVerification
            | ErrorReason::ItemHasHistory
            | ErrorReason::ItemNeeded
            | ErrorReason::BigPicture
            | ErrorReason::ReplacesOtherDecision
            | ErrorReason::NoRepo
            | ErrorReason::BrainUnavailable
            | ErrorReason::BrainUnreachable
            | ErrorReason::BrainEntryNotFound
            | ErrorReason::BrainEntryTooLong
            | ErrorReason::BrainNoRepo
            | ErrorReason::BrainBrokenPage
            | ErrorReason::ProjectNotFound
            | ErrorReason::WorkNotFound
            | ErrorReason::SplitRefused => Err(BoardApiError::NotFound),
        }
    }

    async fn trigger(world: &World, reason: ErrorReason) -> Tried {
        if let Some(brain) = as_brain_reason(reason) {
            return Tried::Brain(trigger_in_brain(world, brain).await);
        }
        let later = |reason| trigger_while_finishing(world, reason);
        let in_thread = async |reason| Tried::Design(trigger_in_a_thread(world, reason).await);
        world.add("work", None).await.unwrap_or(());
        Tried::Board(match reason {
            ErrorReason::ThreadNotFound => return in_thread(InThread::ThreadNotFound).await,
            ErrorReason::ThreadClosed => return in_thread(InThread::ThreadClosed).await,
            ErrorReason::DecisionNotFound => return in_thread(InThread::DecisionNotFound).await,
            ErrorReason::DraftNotFound => return in_thread(InThread::DraftNotFound).await,
            ErrorReason::DraftSent => return in_thread(InThread::DraftSent).await,
            ErrorReason::NothingToSend => return in_thread(InThread::NothingToSend).await,
            ErrorReason::NotFromAThread => return in_thread(InThread::NotFromAThread).await,
            ErrorReason::ProposalNotFound => return in_thread(InThread::ProposalNotFound).await,
            ErrorReason::ProposalHandled => return in_thread(InThread::ProposalHandled).await,
            ErrorReason::OnlyProposes => return in_thread(InThread::OnlyProposes).await,
            ErrorReason::ReplyNotAwaited => return in_thread(InThread::ReplyNotAwaited).await,
            ErrorReason::DraftedTwice => return in_thread(InThread::DraftedTwice).await,
            ErrorReason::NoRepo => return in_thread(InThread::NoRepo).await,
            ErrorReason::BigPicture => return in_thread(InThread::BigPicture).await,
            ErrorReason::ReplacesOtherDecision => {
                return in_thread(InThread::ReplacesOtherDecision).await;
            }
            ErrorReason::NotVerified => return Tried::Raw(rework_unverified_work(world).await),
            ErrorReason::VerifiedTooOften => verify_too_often(world).await,
            ErrorReason::SplitRefused => split_into_nothing(world).await,
            ErrorReason::BrainUnavailable
            | ErrorReason::BrainUnreachable
            | ErrorReason::BrainEntryNotFound
            | ErrorReason::BrainEntryTooLong
            | ErrorReason::BrainNoRepo
            | ErrorReason::BrainBrokenPage
            | ErrorReason::ProjectNotFound
            | ErrorReason::WorkNotFound
            | ErrorReason::Unspecified => Err(BoardApiError::NotFound),
            ErrorReason::InvalidField => claim_unnamed(world).await,
            ErrorReason::ItemNotFound => world.claim("missing", "tawny").await,
            ErrorReason::ItemAlreadyExists => world.add("work", None).await,
            ErrorReason::UnknownVerifiedItem => world.add("verify-missing", Some("missing")).await,
            ErrorReason::MissingOutcome
            | ErrorReason::UnknownLinkedItem
            | ErrorReason::VerifiesAVerification
            | ErrorReason::ClaimedByOther
            | ErrorReason::LeaseExpired
            | ErrorReason::TooLong => trigger_board_edge(world, reason).await,
            ErrorReason::ItemDone => later(FinishingReason::ItemDone).await,
            ErrorReason::NotClaimed => {
                let release = ClaimAction::Release(ReleaseReason::GaveUp);
                world.act("work", "tawny", release).await
            }
            ErrorReason::Contended => {
                world.store.lose_next_updates(3);
                world.claim("work", "tawny").await
            }
            ErrorReason::BoardUnavailable => {
                world.store.set_unavailable(true);
                world.claim("work", "tawny").await
            }
            ErrorReason::QuestionNotFound => world.answer("work-q1", "That.").await,
            ErrorReason::AlreadyAnswered => later(FinishingReason::AlreadyAnswered).await,
            ErrorReason::QuestionWithdrawn => later(FinishingReason::QuestionWithdrawn).await,
            ErrorReason::ContextAlreadyWanted => later(FinishingReason::ContextAlreadyWanted).await,
            ErrorReason::QuestionOpen => later(FinishingReason::QuestionOpen).await,
            ErrorReason::NeedsPerson => later(FinishingReason::NeedsPerson).await,
            ErrorReason::MissingVerdict => later(FinishingReason::MissingVerdict).await,
            ErrorReason::VerdictOnWork => later(FinishingReason::VerdictOnWork).await,
            ErrorReason::MissingCommit => later(FinishingReason::MissingCommit).await,
            ErrorReason::WorkNotBuilt => later(FinishingReason::WorkNotBuilt).await,
            ErrorReason::OtherCommit => later(FinishingReason::OtherCommit).await,
            ErrorReason::ChecksOnVerification => later(FinishingReason::ChecksOnVerification).await,
            ErrorReason::NotSubmitted => later(FinishingReason::NotSubmitted).await,
            ErrorReason::ChecksDiffer => later(FinishingReason::ChecksDiffer).await,
            ErrorReason::ItemWithdrawn => curating(world, Curating::Withdrawn).await,
            ErrorReason::NeedsItself => curating(world, Curating::NeedsItself).await,
            ErrorReason::OutcomeOnVerification => curating(world, Curating::Outcome).await,
            ErrorReason::ItemHasHistory => curating(world, Curating::HasHistory).await,
            ErrorReason::ItemNeeded => curating(world, Curating::Needed).await,
        })
    }

    async fn too_many_facts(world: &World) -> Result<(), BoardApiError> {
        let facts = "f".repeat(1_001);
        let put = world.put_with_facts("Which one?", &facts, None, "work", "tawny");
        put.await.map(|_| ())
    }

    fn said(tried: Result<(), BoardApiError>) -> String {
        match tried {
            Err(BoardApiError::InvalidFields(fields)) => format!("InvalidFields({fields:?})"),
            Err(BoardApiError::NotFound) => "NotFound".to_owned(),
            Err(BoardApiError::AlreadyExists) => "AlreadyExists".to_owned(),
            Err(BoardApiError::UnknownVerifiedItem) => "UnknownVerifiedItem".to_owned(),
            Err(BoardApiError::VerifiesAVerification) => "VerifiesAVerification".to_owned(),
            Err(BoardApiError::MissingOutcome) => "MissingOutcome".to_owned(),
            Err(BoardApiError::UnknownLinkedItem(item)) => format!("UnknownLinkedItem({item})"),
            Err(BoardApiError::ClaimedByOther { by }) => format!("ClaimedByOther({by})"),
            Err(BoardApiError::ItemDone) => "ItemDone".to_owned(),
            Err(BoardApiError::NeedsPerson) => "NeedsPerson".to_owned(),
            Err(BoardApiError::AwaitsAnswer { question }) => {
                format!("AwaitsAnswer({question})")
            }
            Err(BoardApiError::QuestionNotFound) => "QuestionNotFound".to_owned(),
            Err(BoardApiError::AlreadyAnswered { by }) => format!("AlreadyAnswered({by})"),
            Err(BoardApiError::QuestionWithdrawn { by }) => format!("QuestionWithdrawn({by})"),
            Err(BoardApiError::ContextAlreadyWanted { by }) => {
                format!("ContextAlreadyWanted({by})")
            }
            Err(BoardApiError::QuestionOpen { question }) => {
                format!("QuestionOpen({question})")
            }
            Err(BoardApiError::MissingVerdict) => "MissingVerdict".to_owned(),
            Err(BoardApiError::VerdictOnWork) => "VerdictOnWork".to_owned(),
            Err(BoardApiError::MissingCommit) => "MissingCommit".to_owned(),
            Err(BoardApiError::WorkNotBuilt) => "WorkNotBuilt".to_owned(),
            Err(BoardApiError::OtherCommit) => "OtherCommit".to_owned(),
            Err(BoardApiError::ChecksOnVerification) => "ChecksOnVerification".to_owned(),
            Err(BoardApiError::NotSubmitted) => "NotSubmitted".to_owned(),
            Err(BoardApiError::ChecksDiffer) => "ChecksDiffer".to_owned(),
            Err(BoardApiError::NotVerified) => "NotVerified".to_owned(),
            Err(BoardApiError::VerifiedTooOften) => "VerifiedTooOften".to_owned(),
            Err(BoardApiError::NotClaimed) => "NotClaimed".to_owned(),
            Err(BoardApiError::LeaseExpired) => "LeaseExpired".to_owned(),
            Err(BoardApiError::Contended) => "Contended".to_owned(),
            Err(BoardApiError::BoardUnavailable) => "BoardUnavailable".to_owned(),
            Err(BoardApiError::Unreachable(fault)) => format!("Unreachable({fault:?})"),
            Err(BoardApiError::BadResponse(fault)) => format!("BadResponse({fault:?})"),
            Err(BoardApiError::Withdrawn { by }) => format!("Withdrawn({by})"),
            Err(BoardApiError::NeedsItself) => "NeedsItself".to_owned(),
            Err(BoardApiError::OutcomeOnVerification) => "OutcomeOnVerification".to_owned(),
            Err(BoardApiError::HasHistory { item }) => format!("HasHistory({item})"),
            Err(BoardApiError::NeededBy { item, by }) => format!("NeededBy({item}, {by:?})"),
            Err(BoardApiError::TooLong { max }) => format!("TooLong({max})"),
            Err(BoardApiError::SplitRefused(why)) => format!("SplitRefused({why})"),
            Ok(()) => "Ok".to_owned(),
        }
    }

    const RESERVED_RUN_LIMIT: usize = 8;

    #[tokio::test]
    async fn every_error_reason_survives_the_trip_from_server_to_client() {
        let mut outcomes = Vec::new();
        let mut unnumbered_in_a_row = 0;
        for value in 1..=i32::MAX {
            let Ok(reason) = ErrorReason::try_from(value) else {
                unnumbered_in_a_row += 1;
                if unnumbered_in_a_row > RESERVED_RUN_LIMIT {
                    break;
                }
                continue;
            };
            unnumbered_in_a_row = 0;
            let world = World::start();
            let tried = match trigger(&world, reason).await {
                Tried::Board(tried) => tried,
                Tried::Design(tried) => {
                    outcomes.push(format!("{} -> {tried:?}", reason.as_str_name()));
                    continue;
                }
                Tried::Raw(said) => {
                    outcomes.push(format!("{} -> {said}", reason.as_str_name()));
                    continue;
                }
                Tried::Brain(tried) => {
                    outcomes.push(format!("{} -> {tried:?}", reason.as_str_name()));
                    continue;
                }
            };
            let outcome = said(tried);
            outcomes.push(format!("{} -> {outcome}", reason.as_str_name()));
        }

        assert_eq!(
            outcomes,
            [
                "ERROR_REASON_INVALID_FIELD -> InvalidFields([\"plume\"])",
                "ERROR_REASON_ITEM_NOT_FOUND -> NotFound",
                "ERROR_REASON_ITEM_ALREADY_EXISTS -> AlreadyExists",
                "ERROR_REASON_UNKNOWN_VERIFIED_ITEM -> UnknownVerifiedItem",
                "ERROR_REASON_VERIFIES_A_VERIFICATION -> VerifiesAVerification",
                "ERROR_REASON_CLAIMED_BY_OTHER -> ClaimedByOther(tawny)",
                "ERROR_REASON_ITEM_DONE -> ItemDone",
                "ERROR_REASON_NOT_CLAIMED -> NotClaimed",
                "ERROR_REASON_LEASE_EXPIRED -> LeaseExpired",
                "ERROR_REASON_CONTENDED -> Contended",
                "ERROR_REASON_BOARD_UNAVAILABLE -> BoardUnavailable",
                "ERROR_REASON_MISSING_OUTCOME -> MissingOutcome",
                "ERROR_REASON_UNKNOWN_LINKED_ITEM -> UnknownLinkedItem(missing)",
                "ERROR_REASON_NEEDS_PERSON -> NeedsPerson",
                "ERROR_REASON_MISSING_VERDICT -> MissingVerdict",
                "ERROR_REASON_VERDICT_ON_WORK -> VerdictOnWork",
                "ERROR_REASON_MISSING_COMMIT -> MissingCommit",
                "ERROR_REASON_WORK_NOT_BUILT -> WorkNotBuilt",
                "ERROR_REASON_OTHER_COMMIT -> OtherCommit",
                "ERROR_REASON_CHECKS_ON_VERIFICATION -> ChecksOnVerification",
                "ERROR_REASON_NOT_SUBMITTED -> NotSubmitted",
                "ERROR_REASON_CHECKS_DIFFER -> ChecksDiffer",
                "ERROR_REASON_QUESTION_NOT_FOUND -> QuestionNotFound",
                "ERROR_REASON_ALREADY_ANSWERED -> AlreadyAnswered(barn)",
                "ERROR_REASON_QUESTION_WITHDRAWN -> QuestionWithdrawn(tawny)",
                "ERROR_REASON_CONTEXT_ALREADY_WANTED -> ContextAlreadyWanted(barn)",
                "ERROR_REASON_QUESTION_OPEN -> QuestionOpen(work-q1)",
                "ERROR_REASON_THREAD_NOT_FOUND -> Err(ThreadNotFound)",
                "ERROR_REASON_THREAD_CLOSED -> Err(ThreadClosed { by: PlumeName(\"ana\") })",
                "ERROR_REASON_DECISION_NOT_FOUND -> Err(DecisionNotFound)",
                "ERROR_REASON_DRAFT_NOT_FOUND -> Err(DraftNotFound(ItemName(\"rotate\")))",
                "ERROR_REASON_DRAFT_SENT -> Err(DraftSent(ItemName(\"rotate\")))",
                "ERROR_REASON_NOTHING_TO_SEND -> Err(NothingToSend)",
                "ERROR_REASON_NOT_FROM_A_THREAD -> Err(NotFromAThread)",
                "ERROR_REASON_PROPOSAL_NOT_FOUND -> Err(ProposalNotFound)",
                "ERROR_REASON_PROPOSAL_HANDLED -> Err(ProposalHandled { by: PlumeName(\"ana\"), accepted: false })",
                "ERROR_REASON_ONLY_PROPOSES -> Err(OnlyProposes { by: PlumeName(\"owl\") })",
                "ERROR_REASON_REPLY_NOT_AWAITED -> Err(ReplyNotAwaited { by: None })",
                "ERROR_REASON_DRAFTED_TWICE -> Err(DraftedTwice(ItemName(\"rotate\")))",
                "ERROR_REASON_ITEM_WITHDRAWN -> Withdrawn(ana)",
                "ERROR_REASON_NEEDS_ITSELF -> NeedsItself",
                "ERROR_REASON_OUTCOME_ON_VERIFICATION -> OutcomeOnVerification",
                "ERROR_REASON_ITEM_HAS_HISTORY -> HasHistory(work)",
                "ERROR_REASON_ITEM_NEEDED -> NeededBy(work, [ItemName(\"after\")])",
                "ERROR_REASON_BIG_PICTURE -> Err(BigPicture)",
                "ERROR_REASON_REPLACES_OTHER_DECISION -> Err(ReplacesOtherDecision([ReplacedDraft { name: ItemName(\"rotate\"), decision: DecisionId { thread: ThreadId(\"token-lives\"), number: 1 } }]))",
                "ERROR_REASON_TOO_LONG -> TooLong(1000)",
                "ERROR_REASON_NO_REPO -> Err(NoRepo(ItemName(\"rotate\")))",
                "ERROR_REASON_NOT_VERIFIED -> FailedPrecondition ERROR_REASON_NOT_VERIFIED",
                "ERROR_REASON_SPLIT_REFUSED -> SplitRefused(a split makes at least one item)",
                "ERROR_REASON_BRAIN_UNAVAILABLE -> Err(BrainUnavailable)",
                "ERROR_REASON_BRAIN_UNREACHABLE -> Err(BrainUnreachable)",
                "ERROR_REASON_BRAIN_ENTRY_NOT_FOUND -> Err(NotFound(EntryName(\"tokens\")))",
                "ERROR_REASON_BRAIN_ENTRY_TOO_LONG -> Err(TooLong { length: 601, max: 600 })",
                "ERROR_REASON_BRAIN_NO_REPO -> Err(NoRepo)",
                "ERROR_REASON_BRAIN_BROKEN_PAGE -> Err(BrokenPage(EntryName(\"tokens\")))",
                "ERROR_REASON_PROJECT_NOT_FOUND -> NotFound",
                "ERROR_REASON_WORK_NOT_FOUND -> NotFound",
                "ERROR_REASON_VERIFIED_TOO_OFTEN -> VerifiedTooOften",
            ]
        );
    }

    #[tokio::test]
    async fn a_split_item_is_resumed_once_every_part_is_finished() {
        let world = World::start();
        world.add_here("big").await;
        world.claim("big", "tawny").await.unwrap();
        let made = world
            .split(
                "big",
                "tawny",
                vec![part("part-one", &[]), part("part-two", &["part-one"])],
            )
            .await
            .unwrap();
        assert_eq!(made.parts.len(), 2);
        assert_eq!(made.parts[0].name.as_str(), "part-one");
        assert_eq!(world.held().await, Vec::<String>::new());
        let detail = world.api.detail(&item("big")).await.unwrap();
        assert_eq!(detail.progress.len(), 1);
        assert_eq!(detail.progress[0].done, prose("Cut it into pieces."));
        let part_one = world.api.detail(&item("part-one")).await.unwrap();
        assert_eq!(part_one.links.parent, Some(item("big")));
        assert_eq!(part_one.brief.checks.len(), 2);

        assert_eq!(world.assign("snowy").await.as_deref(), Some("part-one"));
        assert_eq!(world.assign("barn").await, None);
        world.finish("part-one", "snowy", "barn").await;

        assert_eq!(world.assign("owl").await.as_deref(), Some("part-two"));
        assert_eq!(world.assign("wren").await, None);
        world.finish("part-two", "owl", "wren").await;

        assert_eq!(world.assign("kite").await.as_deref(), Some("big"));
    }

    #[tokio::test]
    async fn a_failed_part_holds_the_split_item_back_until_its_rework_is_finished() {
        let world = World::start();
        world.add_here("big").await;
        world.claim("big", "tawny").await.unwrap();
        world
            .split("big", "tawny", vec![part("part-one", &[])])
            .await
            .unwrap();
        assert_eq!(world.assign("snowy").await.as_deref(), Some("part-one"));
        let verification = world.build_in_repo("part-one", "snowy").await;
        world.claim(&verification, "barn").await.unwrap();
        let rework = world
            .judge(&verification, "barn", Verdict::Fail)
            .await
            .unwrap();
        assert_eq!(rework.as_deref(), Some("part-one-rework-1"));

        assert_eq!(
            world.assign("owl").await.as_deref(),
            Some("part-one-rework-1")
        );
        assert_eq!(world.assign("wren").await, None);
        assert!(matches!(world.card("big").await.state, CardState::Open));

        world.finish("part-one-rework-1", "owl", "wren").await;
        assert_eq!(world.assign("kite").await.as_deref(), Some("big"));
    }

    #[tokio::test]
    async fn a_refused_split_changes_nothing() {
        let world = World::start();
        world.add_here("big").await;
        world.claim("big", "tawny").await.unwrap();
        let vague = Draft {
            brief: Brief {
                repo: Some(RepoName::parse("plumage").unwrap()),
                ..Brief::default()
            },
            ..part("part-two", &[])
        };
        let refused = world
            .split("big", "tawny", vec![part("part-one", &[]), vague])
            .await;
        assert!(matches!(
            refused,
            Err(BoardApiError::SplitRefused(why)) if why.contains("part-two needs an outcome")
        ));
        assert_eq!(world.held().await, ["big"]);
        let cards = world.api.snapshot().await.unwrap().cards;
        assert_eq!(cards.len(), 1);
        let detail = world.api.detail(&item("big")).await.unwrap();
        assert_eq!(detail.progress.len(), 0);
        assert_eq!(detail.links.needs.len(), 0);

        let taken = world
            .split("big", "snowy", vec![part("part-one", &[])])
            .await;
        assert!(matches!(
            taken,
            Err(BoardApiError::ClaimedByOther { by }) if by.as_str() == "tawny"
        ));
    }

    #[tokio::test]
    async fn a_suggested_item_waits_for_a_person_to_allow_it() {
        let world = World::start();
        let suggested = world.api.suggest(&part("idea", &[])).await.unwrap();
        assert!(suggested.needs_person);
        assert_eq!(world.assign("snowy").await, None);
        assert_eq!(
            world.claim("idea", "snowy").await.unwrap_err().to_string(),
            "this item waits for a person to allow it"
        );

        world.api.allow(&item("idea")).await.unwrap();
        assert_eq!(world.assign("snowy").await.as_deref(), Some("idea"));
    }

    #[tokio::test]
    async fn the_big_picture_splits_into_feature_threads_that_follow_its_decisions() {
        let world = World::start();
        let design = DesignActions { api: &world.api };
        let big = design.open_big_picture(&person()).await.unwrap();
        assert_eq!(big.kind, ThreadKind::BigPicture);
        let again = design.open_big_picture(&person()).await.unwrap();
        assert_eq!(again.id, big.id);
        design
            .say(
                &big.id,
                &person(),
                &prose("Plumes, tokens and the atlas: how do they fit?"),
            )
            .await
            .unwrap();
        let repo = RepoName::parse("plumage").unwrap();
        let taken = world
            .api
            .take_reply(&owl_asking(vec![repo.clone()]))
            .await
            .unwrap();
        assert_eq!(taken.map(|thread| thread.id), Some(big.id.clone()));
        let drafting = proposing("Rotate first.", &["rotate"]);
        assert!(matches!(
            world.api.reply(&big.id, &owl(), &drafting).await,
            Err(DesignApiError::BigPicture)
        ));
        let split = Reply {
            threads: vec![ProposedThread {
                title: Title::parse("Token rotation").unwrap(),
                about: prose("Work out how tokens rotate."),
                follows: BTreeSet::new(),
            }],
            ..proposing("Tokens are their own feature.", &[])
        };
        world.api.reply(&big.id, &owl(), &split).await.unwrap();
        let replied = design.load().await.unwrap();
        let proposal = replied.thread(big.id.as_str()).unwrap().thread.proposals[0].clone();
        assert_eq!(proposal.threads.len(), 1);
        let accepted = design
            .accept_proposal(&proposal.id, &accepting(person()))
            .await
            .unwrap();
        assert_eq!(accepted.items, [] as [plumage_kernel::ItemName; 0]);
        let decided = accepted.thread.decisions[0].id.clone();

        let view = design.load().await.unwrap();
        let feature = view
            .threads
            .iter()
            .map(|view| &view.thread)
            .find(|thread| thread.title.as_str() == "Token rotation")
            .unwrap();
        assert_eq!(feature.kind, ThreadKind::Feature);
        assert_eq!(feature.follows, [decided.clone()].into());
        assert!(feature.awaited.is_some());

        let followed = design
            .start(&NewThread {
                title: None,
                tags: Vec::new(),
                repo: None,
                reads: Vec::new(),
                by: person(),
                first: Some(prose("How the atlas shows plumes.")),
                follows: vec![decided],
            })
            .await
            .unwrap();
        assert_eq!(followed.follows.len(), 1);
        let unknown = design
            .start(&NewThread {
                title: None,
                tags: Vec::new(),
                repo: None,
                reads: Vec::new(),
                by: person(),
                first: Some(prose("Something else.")),
                follows: vec![DecisionId::parse("big-picture-d9").unwrap()],
            })
            .await;
        assert!(matches!(unknown, Err(StartThreadError::UnknownDecision(_))));
    }

    #[tokio::test]
    async fn a_thread_started_with_words_is_answered_and_filed_by_its_designer() {
        let world = World::start();
        let design = DesignActions { api: &world.api };
        let started = design
            .start(&NewThread {
                title: None,
                tags: Vec::new(),
                repo: None,
                reads: Vec::new(),
                by: person(),
                first: Some(prose("How long should a plume token live?")),
                follows: Vec::new(),
            })
            .await
            .unwrap();
        assert!(started.untitled && started.design_agent && started.awaited.is_some());
        assert_eq!(
            started.title.as_str(),
            "How long should a plume token live?"
        );

        let repo = RepoName::parse("plumage").unwrap();
        let taken = world
            .api
            .take_reply(&owl_asking(vec![repo.clone()]))
            .await
            .unwrap();
        assert_eq!(taken.map(|thread| thread.id), Some(started.id.clone()));
        let filing = ThreadFiling {
            title: Some(Title::parse("Token lives").unwrap()),
            tags: Some([Tag::parse("auth").unwrap()].into()),
            repo: Some(Some(repo.clone())),
            reads: Some([RepoName::parse("design").unwrap()].into()),
            issues: None,
        };
        let filed = world.api.file_thread(&started.id, &filing).await.unwrap();
        assert!(!filed.untitled);
        assert_eq!(filed.id, started.id);
        assert_eq!(filed.repo, Some(repo));
        let reply = Reply {
            text: prose("A day; it limits a leak."),
            ruling: None,
            drafts: Vec::new(),
            threads: Vec::new(),
            repos: Vec::new(),
            filing: None,
        };
        world.api.reply(&started.id, &owl(), &reply).await.unwrap();

        let renamed = ThreadFiling {
            title: Some(Title::parse("How long tokens live").unwrap()),
            reads: Some(BTreeSet::new()),
            ..ThreadFiling::default()
        };
        let changed = design.file(&started.id, &renamed).await.unwrap();
        assert_eq!(changed.title.as_str(), "How long tokens live");
        assert_eq!(changed.tags, filed.tags);
        assert!(changed.reads.is_empty());
        assert_eq!(changed.messages.len(), 2);
    }

    #[tokio::test]
    async fn accepting_a_proposal_puts_its_work_on_the_board_in_one_step() {
        let world = World::start();
        let id = world.start_thread("Token lives").await;
        let mut reply = proposing("Rotate daily.", &["clock-port", "token-rotation"]);
        reply.drafts[0].repo = Some(RepoName::parse("ninox").unwrap());
        reply.drafts[0].checks = vec![CheckCommand::parse("cargo test").unwrap()];
        designer_replies(&world, &id, &reply).await.unwrap();
        let design = DesignActions { api: &world.api };
        let proposal = ProposalId::parse("token-lives-p1").unwrap();
        let labels = DraftLabels {
            name: item("token-rotation"),
            tags: ["security".parse().unwrap()].into(),
            repo: Some(RepoName::parse("plumage").unwrap()),
            reads: ["design".parse().unwrap()].into(),
        };
        let acceptance = ProposalAcceptance {
            labels: vec![labels],
            ..accepting(person())
        };
        let accepted = design
            .accept_proposal(&proposal, &acceptance)
            .await
            .unwrap();
        assert_eq!(accepted.items, [item("clock-port"), item("token-rotation")]);
        assert_eq!(accepted.thread.drafts, [] as [plumage_kernel::DraftItem; 0]);
        let decision = accepted.thread.decisions[0].id.clone();
        assert_eq!(accepted.thread.decisions[0].first.by, person());
        let board = BoardActions { api: &world.api };
        let read = board.show(&item("token-rotation")).await.unwrap();
        assert_eq!(read.links.decided_in, Some(decision));
        assert_eq!(read.card.tags, ["security".parse().unwrap()]);
        assert_eq!(read.brief.reads, [RepoName::parse("design").unwrap()]);
        assert_eq!(read.brief.repo, Some(RepoName::parse("plumage").unwrap()));
        let clock = board.show(&item("clock-port")).await.unwrap();
        assert_eq!(clock.brief.repo, Some(RepoName::parse("ninox").unwrap()));
        let again = design
            .accept_proposal(&proposal, &acceptance)
            .await
            .unwrap();
        assert_eq!(again.items, [] as [plumage_kernel::ItemName; 0]);
        assert_eq!(world.api.snapshot().await.unwrap().cards.len(), 2);
    }

    #[tokio::test]
    async fn a_designer_in_a_thread_with_no_repo_proposes_adding_one_the_roost_lacks() {
        let world = World::start();
        let id = world.start_thread("Token lives").await;
        let design = DesignActions { api: &world.api };
        let view = design.load().await.unwrap();
        assert_eq!(view.thread(id.as_str()).unwrap().thread.repo, None);
        let mut reply = proposing("Billing holds this; add it?", &["rotate"]);
        let billing = plumage_kernel::ProposedRepo {
            name: RepoName::parse("billing").unwrap(),
            remote: "git@example.com:acme/billing repo.git".parse().unwrap(),
        };
        reply.repos = vec![billing.clone()];
        designer_replies(&world, &id, &reply).await.unwrap();
        let proposal = ProposalId::parse("token-lives-p1").unwrap();
        let view = design.load().await.unwrap();
        let thread = &view.thread(id.as_str()).unwrap().thread;
        assert_eq!(thread.proposal(&proposal).unwrap().repos, [billing]);
        let accepted = design
            .accept_proposal(&proposal, &accepting(person()))
            .await
            .unwrap();
        assert_eq!(accepted.items, [item("rotate")]);
    }

    #[tokio::test]
    async fn a_proposal_for_a_repo_with_no_default_checks_is_accepted_without_them() {
        let world = World::start();
        let id = world.start_thread("Token lives").await;
        let mut reply = proposing("Rotate daily.", &["rotate"]);
        reply.drafts[0].repo = Some(RepoName::parse("ninox").unwrap());
        designer_replies(&world, &id, &reply).await.unwrap();
        let design = DesignActions { api: &world.api };
        let proposal = ProposalId::parse("token-lives-p1").unwrap();
        let accepted = design
            .accept_proposal(&proposal, &accepting(person()))
            .await
            .unwrap();
        assert_eq!(accepted.items, [item("rotate")]);
    }

    #[tokio::test]
    async fn accepting_over_drafts_of_another_decision_asks_first() {
        let world = World::start();
        let id = world.start_thread("Token lives").await;
        let earlier = world.decide_and_draft(&id, "rotate", &[]).await;
        let reply = proposing("Rotate hourly.", &["rotate"]);
        designer_replies(&world, &id, &reply).await.unwrap();
        let design = DesignActions { api: &world.api };
        let proposal = ProposalId::parse("token-lives-p1").unwrap();
        let refused = design
            .accept_proposal(&proposal, &accepting(person()))
            .await;
        let Err(ProposalActionError::Replaces(replaced)) = refused else {
            panic!("{refused:?}");
        };
        assert_eq!(
            replaced,
            [ReplacedDraft {
                name: item("rotate"),
                decision: earlier
            }]
        );
        let replacing = ProposalAcceptance {
            replace: true,
            ..accepting(person())
        };
        let accepted = design.accept_proposal(&proposal, &replacing).await.unwrap();
        assert_eq!(accepted.items, [item("rotate")]);
        assert_eq!(accepted.thread.drafts, [] as [plumage_kernel::DraftItem; 0]);
    }

    #[tokio::test]
    async fn drafts_of_a_thread_reach_the_board_once_with_their_decision() {
        let world = World::start();
        let id = world.start_thread("Token lives").await;
        let decision = world.decide_and_draft(&id, "clock-port", &[]).await;
        world
            .decide_and_draft(&id, "token-rotation", &["clock-port"])
            .await;
        let design = DesignActions { api: &world.api };
        let edited = Ruling {
            decided: "Tokens live one day.".parse().unwrap(),
            ..ruling()
        };
        design.edit(&decision, &person(), &edited).await.unwrap();
        let sent = design.send(&id, &person()).await.unwrap();
        assert_eq!(sent.items, [item("clock-port"), item("token-rotation")]);
        assert_eq!(sent.thread.drafts, []);
        let again = design.send(&id, &person()).await.unwrap();
        assert_eq!((again.items.len(), again.thread.sent.len()), (0, 2));
        assert_eq!(world.api.snapshot().await.unwrap().cards.len(), 2);

        let board = BoardActions { api: &world.api };
        let read = board.show(&item("clock-port")).await.unwrap();
        assert_eq!(read.links.decided_in, Some(decision.clone()));
        assert_eq!(read.brief.repo, Some(RepoName::parse("plumage").unwrap()));
        assert_eq!(read.brief.checks.len(), 2);
        assert_eq!(read.card.tags, ["auth".parse().unwrap()]);
        let told = read.decision.unwrap();
        assert_eq!(told.ruling().decided.as_str(), "Tokens live one day.");
        assert_eq!(told.wordings().count(), 2);
        assert_eq!(told.ruling().considered, ruling().considered);
        let rotation = board.show(&item("token-rotation")).await.unwrap();
        assert_eq!(rotation.links.needs, [item("clock-port")]);

        world.claim("clock-port", "tawny").await.unwrap();
        world.ask("clock-port", "tawny").await.unwrap();
        let view = design.load().await.unwrap();
        assert_eq!(view.waiting_questions(), 1);
        let question = QuestionId::parse("clock-port-q1").unwrap();
        let answer = "The system clock.".parse().unwrap();
        let (ana, ruled) = (person(), ruling());
        let decided = design.decide_question(&question, &ana, &answer, &ruled);
        let decided = decided.await.unwrap();
        assert_eq!(decided.thread, id);
        assert_eq!(decided.decision.answers, Some(question));
        let view = design.load().await.unwrap();
        assert_eq!(view.waiting_questions(), 0);
        assert_eq!(view.threads[0].thread.decisions.len(), 2);
        world.claim("clock-port", "snowy").await.unwrap();
    }

    #[tokio::test]
    async fn a_question_from_no_thread_is_answered_in_its_own_thread_and_the_item_goes_on() {
        let world = World::start();
        world.add("work", None).await.unwrap();
        world.claim("work", "tawny").await.unwrap();
        let asked = world.ask("work", "tawny").await.unwrap();
        let design = DesignActions { api: &world.api };
        let view = design.load().await.unwrap();
        assert_eq!(view.waiting_questions(), 1);
        let thread = view.threads[0].thread.clone();
        assert_eq!(thread.opened_for, Some(item("work")));
        assert_eq!(thread.title.as_str(), "Rotate plume tokens daily");
        assert!(thread.design_agent);
        assert_eq!(view.threads[0].questions[0].question.id, asked.id);

        let said = prose("Take that one, here.");
        design.say(&thread.id, &person(), &said).await.unwrap();
        let repo = RepoName::parse("plumage").unwrap();
        let taken = world.api.take_reply(&owl_asking(vec![repo])).await.unwrap();
        assert_eq!(taken.map(|taken| taken.id), Some(thread.id.clone()));
        let open = world.api.open_questions(&thread.id).await.unwrap();
        assert_eq!(open.len(), 1);
        assert_eq!(open[0].question.id, asked.id);
        let answer = "That, here.".parse().unwrap();
        world.api.answer(&asked.id, &owl(), &answer).await.unwrap();
        let reply = Reply {
            text: prose("Recorded as the answer to tawny's question about work."),
            ruling: None,
            drafts: Vec::new(),
            threads: Vec::new(),
            repos: Vec::new(),
            filing: None,
        };
        world.api.reply(&thread.id, &owl(), &reply).await.unwrap();
        let still_open = world.api.open_questions(&thread.id).await.unwrap();
        assert_eq!(still_open.len(), 0);
        assert_eq!(design.load().await.unwrap().waiting_questions(), 0);
        world.claim("work", "tawny").await.unwrap();
    }

    #[tokio::test]
    async fn a_question_and_its_answer_cross_the_wire_whole() {
        let world = World::start();
        world.add("work", None).await.unwrap();
        world.claim("work", "tawny").await.unwrap();
        let asked = world.ask("work", "tawny").await.unwrap();
        assert_eq!(world.ask("work", "tawny").await.unwrap(), asked);
        for who in ["tawny", "snowy"] {
            assert!(matches!(
                world.claim("work", who).await,
                Err(BoardApiError::AwaitsAnswer { question }) if question == asked.id
            ));
        }
        let allowed = world.api.allow(&ItemName::parse("work").unwrap()).await;
        assert!(matches!(allowed, Err(BoardApiError::AwaitsAnswer { .. })));
        let board = world.api.snapshot().await.unwrap();
        assert_eq!(board.cards[0].question(), Some(&asked));
        assert_eq!(asked.statement().choices.as_slice().len(), 2);

        world.answer("work-q1", "That.\nHere.").await.unwrap();
        let name = ItemName::parse("work").unwrap();
        let item = world.api.detail(&name).await.unwrap();
        let barn = PlumeName::parse("barn").unwrap();
        let that = Step::Answered("That.\nHere.".parse().unwrap());
        assert!(item.questions[0].ends_with(&barn, &that));
        assert_eq!(item.progress.len(), 2);
        let listed = world.api.questions().await.unwrap();
        assert_eq!(listed.asked[0].question, item.questions[0]);
        assert_eq!(listed.asked[0].outcome, item.brief.outcome);
        world.claim("work", "tawny").await.unwrap();
    }

    #[tokio::test]
    async fn a_question_is_explained_in_rounds_and_both_sides_agree_on_every_turn() {
        let world = World::start();
        world.add_here("work").await;
        world.claim("work", "tawny").await.unwrap();
        let first = world.ask("work", "tawny").await.unwrap();
        let wanted = world.want_more("work-q1", "barn", Some("Who reads it?"));
        let unclear = wanted.await.unwrap();
        let again = world.want_more("work-q1", "barn", Some("Who reads it?"));
        assert_eq!(again.await.unwrap(), unclear);
        assert!(matches!(
            world.want_more("work-q1", "snowy", None).await,
            Err(BoardApiError::ContextAlreadyWanted { by }) if by.as_str() == "barn"
        ));
        let board = world.api.snapshot().await.unwrap();
        assert_eq!(board.cards[0].state, CardState::Open);
        assert_eq!(board.cards[0].to_explain.as_deref(), Some(&unclear));

        assert_eq!(world.assign("snowy").await.as_deref(), Some("work"));
        let listed = world.api.questions().await.unwrap();
        assert_eq!(
            listed.asked[0].explainer.as_ref().unwrap().as_str(),
            "snowy"
        );
        let explain = || world.put("Which page?", Some(&first.id), "work", "snowy");
        let explained = explain().await.unwrap();
        assert_eq!(explain().await.unwrap(), explained);
        assert_eq!(
            (explained.later.len(), explained.stage()),
            (2, Stage::AwaitsPerson)
        );

        world.want_more("work-q1", "barn", None).await.unwrap();
        world.claim("work", "tawny").await.unwrap();
        let withdrawn = world.withdraw("work-q1", "tawny").await.unwrap();
        assert_eq!(world.withdraw("work-q1", "tawny").await.unwrap(), withdrawn);
        let item = world.api.detail(&item("work")).await.unwrap();
        assert_eq!(item.questions, [withdrawn]);
        assert_eq!(item.card.holder().unwrap().as_str(), "tawny");
        let commit = "a".repeat(40).parse().unwrap();
        let submitted = world.submit("work", "tawny", Some(commit));
        submitted.await.unwrap();
    }

    #[tokio::test]
    async fn an_answer_given_while_a_plume_explains_leaves_it_the_item() {
        let world = World::start();
        world.add("work", None).await.unwrap();
        world.unclear().await;
        world.claim("work", "tawny").await.unwrap();
        world.answer("work-q1", "That.").await.unwrap();
        let id = "work-q1".parse().unwrap();
        assert!(matches!(
            world.put("Which page?", Some(&id), "work", "tawny").await,
            Err(BoardApiError::AlreadyAnswered { by }) if by.as_str() == "barn"
        ));
        world.submit("work", "tawny", None).await.unwrap();
    }

    #[tokio::test]
    async fn a_client_from_before_questions_sees_an_item_it_cannot_have() {
        let world = World::start();
        world.add("work", None).await.unwrap();
        world.claim("work", "tawny").await.unwrap();
        world.ask("work", "tawny").await.unwrap();
        let mut raw = BoardServiceClient::connect(world.url.clone())
            .await
            .unwrap();
        let request = pb::GetItemRequest {
            name: "work".to_owned(),
        };
        let item = raw
            .get_item(request)
            .await
            .unwrap()
            .into_inner()
            .item
            .unwrap();
        assert!(matches!(item.state, Some(pb::item::State::Open(_))));
        assert!(item.needs_person);
    }

    #[tokio::test]
    async fn an_item_that_failed_too_often_waits_for_a_person() {
        let world = World::start();
        world.add("work", None).await.unwrap();
        let stuck = fail_until_a_person_is_needed(&world).await;
        let actions = BoardActions { api: &world.api };
        let on_the_board = async || {
            let view = actions.load().await.unwrap();
            let card = view
                .waiting
                .cards
                .iter()
                .chain(&view.columns[1].cards)
                .find(|card| card.name.as_str() == stuck)
                .unwrap()
                .clone();
            (card.needs_person, card.when(view.now))
        };
        assert_eq!(
            on_the_board().await,
            (true, "waits for your answer, asked 0 s ago".to_owned())
        );
        let question = format!("{stuck}-q1");
        assert!(matches!(
            actions.allow(&item(&stuck)).await,
            Err(AllowItemError::AwaitsAnswer { question: asked }) if asked.as_str() == question
        ));

        world
            .answer(&question, "Rotate hourly instead.")
            .await
            .unwrap();

        assert!(!on_the_board().await.0);
        world.claim(&stuck, "heron").await.unwrap();
    }

    #[tokio::test]
    async fn an_item_held_back_by_hand_is_taken_once_a_person_allows_it() {
        let world = World::start();
        world.add("work", None).await.unwrap();
        held_back_by_hand(&world).await;
        let actions = BoardActions { api: &world.api };
        let card = actions.allow(&item("work")).await.unwrap();
        assert!(!card.needs_person);
        world.claim("work", "tawny").await.unwrap();
    }

    #[tokio::test]
    async fn a_stopped_server_is_unreachable() {
        let api = GrpcBoardApi::new("http://127.0.0.1:1").unwrap();
        assert!(matches!(
            api.snapshot().await,
            Err(BoardApiError::Unreachable(_))
        ));
    }

    #[tokio::test]
    async fn an_item_moves_to_another_repo_and_a_held_one_only_once_given_back() {
        let world = World::start();
        let actions = BoardActions { api: &world.api };
        world.add_here("open").await;
        world.add_here("held").await;
        let ana = person();
        let ninox = RepoName::parse("ninox").unwrap();
        let moving = ItemChanges {
            repo: Some(ninox.clone()),
            ..ItemChanges::default()
        };
        let moved = actions.edit(&item("open"), &ana, &moving).await.unwrap();
        assert_eq!(moved.edit.unwrap().changes[0].field, ItemField::Repo);
        let read = actions.show(&item("open")).await.unwrap();
        assert_eq!(read.brief.repo, Some(ninox.clone()));

        world.claim("held", "tawny").await.unwrap();
        assert!(matches!(
            actions.edit(&item("held"), &ana, &moving).await,
            Err(EditItemError::HeldBy { by }) if by.as_str() == "tawny"
        ));
        let given_back = ItemChanges {
            give_back: true,
            ..moving
        };
        let moved = actions
            .edit(&item("held"), &ana, &given_back)
            .await
            .unwrap();
        assert_eq!(moved.card.state, CardState::Open);
        let read = actions.show(&item("held")).await.unwrap();
        assert_eq!(read.brief.repo, Some(ninox));
    }

    #[tokio::test]
    async fn a_person_withdraws_edits_and_deletes_items_over_the_wire() {
        let world = World::start();
        let actions = BoardActions { api: &world.api };
        world.add_here("first").await;
        world.add_here("second").await;
        world.add_here("third").await;
        let kit = PlumeName::parse("kit").unwrap();
        let changes = ItemChanges {
            checks: Some(vec![CheckCommand::parse("mise exec -- just test").unwrap()]),
            needs: Some(vec![item("first")]),
            tags: Some(vec!["atlas".parse().unwrap()]),
            ..ItemChanges::default()
        };
        let edited = actions.edit(&item("second"), &kit, &changes).await.unwrap();
        assert_eq!(edited.card.tags.len(), 1);
        let unchanged = actions.edit(&item("second"), &kit, &changes).await.unwrap();
        assert_eq!(unchanged.edit, None);
        assert!(matches!(
            actions
                .edit(
                    &item("second"),
                    &kit,
                    &ItemChanges {
                        needs: Some(vec![item("second")]),
                        ..ItemChanges::default()
                    }
                )
                .await,
            Err(EditItemError::NeedsItself)
        ));

        let reason: Remark = "Its plan changed.".parse().unwrap();
        let withdrawn = actions
            .withdraw(&item("first"), &kit, &reason)
            .await
            .unwrap();
        assert_eq!(withdrawn.withdrawn.unwrap().by, kit);
        assert_eq!(world.assign("tawny").await.as_deref(), Some("third"));
        assert!(matches!(
            world.claim("first", "snowy").await,
            Err(BoardApiError::Withdrawn { by }) if by == kit
        ));
        assert!(matches!(
            actions.withdraw(&item("third"), &kit, &reason).await,
            Err(WithdrawItemError::HeldBy { by }) if by.as_str() == "tawny"
        ));

        let shown = actions.show(&item("second")).await.unwrap();
        assert_eq!(shown.card.waits_on_withdrawn, [item("first")]);
        assert_eq!(shown.brief.checks[0].as_str(), "mise exec -- just test");
        let edit = &shown.edits[0];
        assert_eq!(edit.by, kit);
        let fields: Vec<ItemField> = edit.changes.iter().map(|change| change.field).collect();
        assert_eq!(
            fields,
            [ItemField::Checks, ItemField::Needs, ItemField::Tags]
        );
        assert_eq!(edit.changes[0].was, ["just check", "just test"]);
        let board = actions.load().await.unwrap();
        let open = &board.columns[1].cards;
        let first = open.iter().find(|card| card.name == item("first")).unwrap();
        assert!(first.subtitle().starts_with("Withdrawn"));

        assert!(matches!(
            actions.delete(&[item("first")]).await,
            Err(DeleteItemsError::NeededBy { item: needed, by }) if needed == item("first") && by == [item("second")]
        ));
        assert!(matches!(
            actions.delete(&[item("third")]).await,
            Err(DeleteItemsError::HasHistory { item: held }) if held == item("third")
        ));
        actions
            .delete(&[item("first"), item("second")])
            .await
            .unwrap();
        assert!(matches!(
            actions.show(&item("first")).await,
            Err(ShowItemError::NotFound)
        ));
    }

    async fn build_after_merge(
        world: &World,
        work: &ItemName,
        plume: &str,
        branch: &CommitId,
        landed: &CommitId,
    ) -> ItemName {
        let by = PlumeName::parse(plume).unwrap();
        world.claim(work.as_str(), plume).await.unwrap();
        world
            .submit(work.as_str(), plume, Some(branch.clone()))
            .await
            .unwrap();
        let runs = [run("just check", true), run("just test", true)];
        world
            .api
            .report_checks(work, &by, Some(branch), &runs, Some(landed))
            .await
            .unwrap()
            .verification
            .unwrap()
    }

    async fn judge_commit(
        world: &World,
        verification: &ItemName,
        plume: &str,
        verdict: Verdict,
        on: &CommitId,
    ) -> Result<Option<ItemName>, BoardApiError> {
        let by = PlumeName::parse(plume).unwrap();
        let judgement = Judgement {
            verdict,
            reasons: prose("Checked on main."),
            commit: Some(on.clone()),
        };
        world.api.judge(verification, &by, &judgement).await
    }

    async fn add_after_merge(world: &World, raw: &str, reason: &Line) {
        let draft = Draft {
            name: item(raw),
            title: Title::parse("Package the release").unwrap(),
            verifies: None,
            tags: Vec::new(),
            brief: Brief {
                outcome: Some("The package installs from main.".parse().unwrap()),
                repo: Some("plumage".parse().unwrap()),
                verify: VerifyWhen::AfterMerge {
                    reason: reason.clone(),
                },
                ..Brief::default()
            },
            links: Links::default(),
            level: plumage_kernel::ItemLevel::Standard,
        };
        world.api.add(&draft).await.unwrap();
    }

    async fn done_card(
        actions: &BoardActions<'_, GrpcBoardApi>,
        name: &ItemName,
    ) -> plumage_client_domain::Card {
        let board = actions.load().await.unwrap();
        board.columns[2]
            .cards
            .iter()
            .find(|card| &card.name == name)
            .unwrap()
            .clone()
    }

    #[tokio::test]
    async fn after_merge_work_verifies_on_the_merged_commit_and_shows_verifying_until_passed() {
        let world = World::start();
        let actions = BoardActions { api: &world.api };
        let reason = Line::parse("the install trial runs on main").unwrap();
        add_after_merge(&world, "pack", &reason).await;

        let (branch_commit, main_commit) = (commit("a1"), commit("f1"));
        let verification =
            build_after_merge(&world, &item("pack"), "tawny", &branch_commit, &main_commit).await;
        assert_eq!(
            actions.show(&verification).await.unwrap().brief.base_commit,
            Some(main_commit.clone())
        );
        let shown = actions.show(&item("pack")).await.unwrap();
        assert_eq!(shown.card.merged_and_verifying(), Some(&reason));
        let pack_card = done_card(&actions, &item("pack")).await;
        assert_eq!(
            pack_card.subtitle(),
            "Merged, verifying: the install trial runs on main"
        );

        world.claim(verification.as_str(), "snowy").await.unwrap();
        assert!(matches!(
            judge_commit(
                &world,
                &verification,
                "snowy",
                Verdict::Fail,
                &branch_commit
            )
            .await,
            Err(BoardApiError::OtherCommit)
        ));
        let rework = judge_commit(&world, &verification, "snowy", Verdict::Fail, &main_commit)
            .await
            .unwrap()
            .unwrap();
        let shown_rework = actions.show(&rework).await.unwrap();
        assert_eq!(shown_rework.brief.base_commit, Some(main_commit));
        assert_eq!(
            shown_rework.brief.verify,
            VerifyWhen::AfterMerge {
                reason: reason.clone()
            }
        );
        let still = actions.show(&item("pack")).await.unwrap();
        assert_eq!(still.card.merged_and_verifying(), Some(&reason));

        let (rework_branch, rework_main) = (commit("b1"), commit("e1"));
        let rework_verify =
            build_after_merge(&world, &rework, "barn", &rework_branch, &rework_main).await;
        assert_eq!(
            actions
                .show(&rework_verify)
                .await
                .unwrap()
                .brief
                .base_commit,
            Some(rework_main.clone())
        );
        let verifying = actions.show(&rework).await.unwrap();
        assert_eq!(verifying.card.merged_and_verifying(), Some(&reason));

        world.claim(rework_verify.as_str(), "snowy").await.unwrap();
        assert_eq!(
            judge_commit(&world, &rework_verify, "snowy", Verdict::Pass, &rework_main)
                .await
                .unwrap(),
            None
        );
        let finished = actions.show(&rework).await.unwrap();
        assert_eq!(finished.card.merged_and_verifying(), None);
        let rework_card = done_card(&actions, &rework).await;
        assert_eq!(rework_card.merged_and_verifying(), None);
        assert_eq!(rework_card.subtitle(), "Rework: Package the release");
    }

    #[tokio::test]
    async fn items_have_a_level_defaulting_to_standard_that_a_person_can_edit() {
        let world = World::start();
        let actions = BoardActions { api: &world.api };
        let default_card = actions
            .add(&Draft {
                brief: Brief {
                    repo: Some("plumage".parse().unwrap()),
                    ..draft("default-item", None).brief
                },
                ..draft("default-item", None)
            })
            .await
            .unwrap();
        assert_eq!(default_card.level, plumage_kernel::ItemLevel::Standard);

        for (name, level) in [
            ("light-item", plumage_kernel::ItemLevel::Light),
            ("deep-item", plumage_kernel::ItemLevel::Deep),
        ] {
            let added = actions
                .add(&Draft {
                    level,
                    brief: Brief {
                        repo: Some("plumage".parse().unwrap()),
                        ..draft(name, None).brief
                    },
                    ..draft(name, None)
                })
                .await
                .unwrap();
            assert_eq!(added.level, level);
            let shown = actions.show(&item(name)).await.unwrap();
            assert_eq!(shown.card.level, level);
        }

        let kit = PlumeName::parse("kit").unwrap();
        let edited = actions
            .edit(
                &item("default-item"),
                &kit,
                &ItemChanges {
                    level: Some(plumage_kernel::ItemLevel::Deep),
                    ..ItemChanges::default()
                },
            )
            .await
            .unwrap();
        assert_eq!(edited.card.level, plumage_kernel::ItemLevel::Deep);
        let edit = edited.edit.unwrap();
        assert_eq!(edit.changes.len(), 1);
        assert_eq!(edit.changes[0].field, ItemField::Level);
        assert_eq!(edit.changes[0].was, ["standard"]);

        let same = actions
            .edit(
                &item("default-item"),
                &kit,
                &ItemChanges {
                    level: Some(plumage_kernel::ItemLevel::Deep),
                    ..ItemChanges::default()
                },
            )
            .await
            .unwrap();
        assert_eq!(same.edit, None);

        let downgraded = actions
            .edit(
                &item("default-item"),
                &kit,
                &ItemChanges {
                    level: Some(plumage_kernel::ItemLevel::Light),
                    ..ItemChanges::default()
                },
            )
            .await
            .unwrap();
        assert_eq!(downgraded.card.level, plumage_kernel::ItemLevel::Light);
        assert_eq!(downgraded.edit.unwrap().changes[0].was, ["deep"]);

        let board = actions.load().await.unwrap();
        let found = board.columns[1]
            .cards
            .iter()
            .find(|card| card.name == item("default-item"))
            .unwrap();
        assert_eq!(found.level, plumage_kernel::ItemLevel::Light);
    }

    #[tokio::test]
    async fn a_person_can_mark_an_item_priority_and_take_the_mark_off() {
        let world = World::start();
        let actions = BoardActions { api: &world.api };
        let added = actions
            .add(&Draft {
                brief: Brief {
                    repo: Some("plumage".parse().unwrap()),
                    ..draft("rush-item", None).brief
                },
                ..draft("rush-item", None)
            })
            .await
            .unwrap();
        assert!(!added.priority);

        let kit = PlumeName::parse("kit").unwrap();
        let marked = actions
            .edit(
                &item("rush-item"),
                &kit,
                &ItemChanges {
                    priority: Some(true),
                    ..ItemChanges::default()
                },
            )
            .await
            .unwrap();
        assert!(marked.card.priority);
        let edit = marked.edit.unwrap();
        assert_eq!(edit.changes[0].field, ItemField::Priority);
        assert_eq!(edit.changes[0].was, ["ordinary"]);
        assert!(
            actions
                .show(&item("rush-item"))
                .await
                .unwrap()
                .card
                .priority
        );

        let again = actions
            .edit(
                &item("rush-item"),
                &kit,
                &ItemChanges {
                    priority: Some(true),
                    ..ItemChanges::default()
                },
            )
            .await
            .unwrap();
        assert_eq!(again.edit, None);

        let cleared = actions
            .edit(
                &item("rush-item"),
                &kit,
                &ItemChanges {
                    priority: Some(false),
                    ..ItemChanges::default()
                },
            )
            .await
            .unwrap();
        assert!(!cleared.card.priority);
        assert_eq!(cleared.edit.unwrap().changes[0].was, ["priority"]);
    }
}
