#[cfg(test)]
mod board {
    use std::collections::BTreeSet;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::time::Duration;

    use plumage_backend_app::{
        Brain, BrainStore, BrainStoreError, Change, ChatStore, ChatWriteError, Clock, Detail, Edit,
        Freshness, InsertError, ItemStore, ItemStoreError, PresenceStore, Revision, Stored,
        SuspensionWrite, TakeError, TrackedIssue, Tracker, TrackerError, UpdateError, UsageStore,
        WorkAsked, Written,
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
        BrainApiError, BrainAuthor, CheckReport, ClaimAction, DeleteItemsError, Draft,
        EditItemError, ItemChanges, Judgement, ProjectApi, ProjectApiError, Proposing, RunReport,
        ShowItemError, SplitMade, Splitting, Submission, WithdrawItemError,
    };
    use plumage_client_domain::{
        Brief, CardState, CheckRun, Checked, ColumnKind, Links, Pausing, RepoGap,
    };
    use plumage_kernel::{
        ChatMessage, CheckCommand, Choice, Choices, CommitId, Craft, DecisionId, DraftItem,
        EntryDraft, EntryKind, EntryName, Fault, Finding, IssueRef, ItemField, ItemName, Line,
        Micros, Outcome, PastSuspension, PlumeName, PlumePresence, PlumeRole, PointResult, Project,
        ProjectId, ProposalId, Prose, Question, QuestionId, ReleaseReason, Remark, RepoName,
        Results, Ruling, SessionCost, Stage, Statement, Step, Suspension, Tag, Title, TokenUsage,
        UnixMillis, Verdict, VerifyAgainReason, VerifyWhen, Work, WorkId,
    };
    use plumage_protocol::board::v1 as pb;
    use plumage_protocol::board::v1::board_service_client::BoardServiceClient;
    use plumage_protocol::errors::v1::ErrorReason;
    use plumage_protocol::project::v1::TakeChatReplyRequest;
    use plumage_protocol::project::v1::project_service_client::ProjectServiceClient;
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
        async fn delete(
            &self,
            changes: &[Change],
            items: &[(ItemName, Revision)],
        ) -> Result<(), UpdateError> {
            self.store.delete(changes, items).await
        }
        async fn asked_for_work(&self, asked: &[WorkAsked]) -> Result<(), ItemStoreError> {
            self.store.asked_for_work(asked).await
        }
        async fn work_asked(&self) -> Result<Vec<WorkAsked>, ItemStoreError> {
            self.store.work_asked().await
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
        async fn file_designed_message(
            &self,
            project: &ProjectId,
            message: &ChatMessage,
            designs: &[plumage_kernel::Design],
        ) -> Result<Vec<plumage_kernel::DesignVersion>, ChatWriteError> {
            self.store
                .file_designed_message(project, message, designs)
                .await
        }
        async fn designs(
            &self,
            project: &ProjectId,
        ) -> Result<Vec<plumage_kernel::DesignVersion>, ItemStoreError> {
            self.store.designs(project).await
        }
        async fn design(
            &self,
            project: &ProjectId,
            name: &plumage_kernel::Line,
            version: Option<u32>,
        ) -> Result<Option<plumage_kernel::KeptDesign>, ItemStoreError> {
            self.store.design(project, name, version).await
        }
        async fn keep_preview(
            &self,
            project: &ProjectId,
            preview: &plumage_kernel::DesignPreview,
        ) -> Result<(), ChatWriteError> {
            self.store.keep_preview(project, preview).await
        }
        async fn sign_off(
            &self,
            project: &ProjectId,
            sign_off: &plumage_kernel::SignOff,
        ) -> Result<(), ChatWriteError> {
            self.store.sign_off(project, sign_off).await
        }
        async fn sign_offs(
            &self,
            project: &ProjectId,
        ) -> Result<Vec<plumage_kernel::SignOff>, ItemStoreError> {
            self.store.sign_offs(project).await
        }
        async fn merge_gates(
            &self,
            project: &ProjectId,
        ) -> Result<Option<plumage_kernel::MergeGates>, ItemStoreError> {
            self.store.merge_gates(project).await
        }
        async fn change_merge_gates(
            &self,
            project: &ProjectId,
            expected: &plumage_kernel::MergeGates,
            gates: &plumage_kernel::MergeGates,
            record: &plumage_kernel::GateRecord,
        ) -> Result<(), ChatWriteError> {
            self.store
                .change_merge_gates(project, expected, gates, record)
                .await
        }
        async fn suspensions(
            &self,
            project: &ProjectId,
        ) -> Result<Vec<PastSuspension>, ItemStoreError> {
            self.store.suspensions(project).await
        }
        async fn write_suspension(
            &self,
            project: &ProjectId,
            expected: Option<&Suspension>,
            write: &SuspensionWrite,
            items: &[Change],
        ) -> Result<(), ChatWriteError> {
            self.store
                .write_suspension(project, expected, write, items)
                .await
        }
        async fn merge_gate_changes(
            &self,
            project: &ProjectId,
        ) -> Result<Vec<plumage_kernel::GateRecord>, ItemStoreError> {
            self.store.merge_gate_changes(project).await
        }
        async fn previewed(
            &self,
            project: &ProjectId,
        ) -> Result<Vec<plumage_kernel::Previewed>, ItemStoreError> {
            self.store.previewed(project).await
        }
        async fn preview(
            &self,
            project: &ProjectId,
            name: &plumage_kernel::Line,
            version: u32,
        ) -> Result<Option<plumage_kernel::DesignPreview>, ItemStoreError> {
            self.store.preview(project, name, version).await
        }
        async fn refile_work(
            &self,
            project: &ProjectId,
            from: &WorkId,
            into: &Work,
        ) -> Result<(), ChatWriteError> {
            self.store.refile_work(project, from, into).await
        }
        async fn join_work(
            &self,
            project: &ProjectId,
            from: &WorkId,
            into: &WorkId,
        ) -> Result<(), ChatWriteError> {
            self.store.join_work(project, from, into).await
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

    impl plumage_backend_app::IdeaStore for SharedStore {
        async fn idea_sources(
            &self,
        ) -> Result<Vec<(plumage_kernel::IdeaSource, Option<String>)>, ItemStoreError> {
            self.store.idea_sources().await
        }
        async fn keep_idea_source(
            &self,
            source: &plumage_kernel::IdeaSource,
        ) -> Result<bool, ItemStoreError> {
            self.store.keep_idea_source(source).await
        }
        async fn drop_idea_source(
            &self,
            project: &plumage_kernel::ProjectId,
        ) -> Result<bool, ItemStoreError> {
            self.store.drop_idea_source(project).await
        }
        async fn keep_idea_tag(
            &self,
            project: &plumage_kernel::ProjectId,
            tag: Option<&str>,
        ) -> Result<(), ItemStoreError> {
            self.store.keep_idea_tag(project, tag).await
        }
        async fn ideas(
            &self,
            project: &plumage_kernel::ProjectId,
        ) -> Result<Vec<plumage_kernel::Idea>, ItemStoreError> {
            self.store.ideas(project).await
        }
        async fn swap_idea(
            &self,
            previous: Option<&plumage_kernel::Idea>,
            next: &plumage_kernel::Idea,
        ) -> Result<(), UpdateError> {
            self.store.swap_idea(previous, next).await
        }
    }

    impl plumage_backend_app::AerieStore for SharedStore {
        async fn aerie_switches(
            &self,
            project: &ProjectId,
        ) -> Result<plumage_kernel::AerieSwitches, ItemStoreError> {
            self.store.aerie_switches(project).await
        }
        async fn set_aerie_allowed(
            &self,
            project: &ProjectId,
            kind: plumage_kernel::AerieKind,
            allowed: bool,
        ) -> Result<(), ItemStoreError> {
            self.store.set_aerie_allowed(project, kind, allowed).await
        }
        async fn record_aerie_act(
            &self,
            project: &ProjectId,
            act: &plumage_kernel::AerieAct,
        ) -> Result<bool, ItemStoreError> {
            self.store.record_aerie_act(project, act).await
        }
        async fn aerie_limit(&self, project: &ProjectId) -> Result<u32, ItemStoreError> {
            self.store.aerie_limit(project).await
        }
        async fn set_aerie_limit(
            &self,
            project: &ProjectId,
            wakes_a_day: u32,
        ) -> Result<(), ItemStoreError> {
            self.store.set_aerie_limit(project, wakes_a_day).await
        }
        async fn aerie_wakes(
            &self,
            project: &ProjectId,
        ) -> Result<Vec<plumage_kernel::AerieWake>, ItemStoreError> {
            self.store.aerie_wakes(project).await
        }
        async fn keep_aerie_wake(
            &self,
            project: &ProjectId,
            wake: &plumage_kernel::AerieWake,
        ) -> Result<bool, ItemStoreError> {
            self.store.keep_aerie_wake(project, wake).await
        }
        async fn aerie_acts(
            &self,
            project: &ProjectId,
            most: usize,
        ) -> Result<Vec<plumage_kernel::AerieAct>, ItemStoreError> {
            self.store.aerie_acts(project, most).await
        }
    }

    impl plumage_backend_app::WorkWaitStore for SharedStore {
        async fn work_waits(&self) -> Result<Vec<plumage_kernel::WorkWait>, ItemStoreError> {
            self.store.work_waits().await
        }
        async fn add_work_wait(
            &self,
            wait: &plumage_kernel::WorkWait,
            held: &[plumage_kernel::WorkWait],
        ) -> Result<(), UpdateError> {
            self.store.add_work_wait(wait, held).await
        }
        async fn remove_work_wait(
            &self,
            wait: &plumage_kernel::WorkWait,
        ) -> Result<bool, ItemStoreError> {
            self.store.remove_work_wait(wait).await
        }
    }

    impl plumage_backend_app::SpecStore for SharedStore {
        async fn spec(
            &self,
            project: &plumage_kernel::ProjectId,
            work: &plumage_kernel::WorkId,
        ) -> Result<Vec<plumage_kernel::SpecLine>, ItemStoreError> {
            self.store.spec(project, work).await
        }
        async fn add_spec_line(
            &self,
            project: &plumage_kernel::ProjectId,
            line: &plumage_kernel::SpecLine,
        ) -> Result<(), UpdateError> {
            self.store.add_spec_line(project, line).await
        }
        async fn add_spec_rewrite(
            &self,
            project: &plumage_kernel::ProjectId,
            line: &plumage_kernel::SpecLineId,
            held: usize,
            wording: &plumage_kernel::SpecWording,
        ) -> Result<(), UpdateError> {
            self.store
                .add_spec_rewrite(project, line, held, wording)
                .await
        }
        async fn built_differently(
            &self,
            project: &plumage_kernel::ProjectId,
            work: &plumage_kernel::WorkId,
        ) -> Result<Vec<plumage_kernel::BuiltDifferently>, ItemStoreError> {
            self.store.built_differently(project, work).await
        }
        async fn add_built_differently(
            &self,
            project: &plumage_kernel::ProjectId,
            built: &plumage_kernel::BuiltDifferently,
        ) -> Result<(), UpdateError> {
            self.store.add_built_differently(project, built).await
        }
    }

    impl UsageStore for SharedStore {
        async fn begin_step(
            &self,
            item: &ItemName,
            kind: plumage_kernel::StepKind,
            at: UnixMillis,
        ) -> Result<(), ItemStoreError> {
            self.store.begin_step(item, kind, at).await
        }
        async fn end_steps(
            &self,
            item: &ItemName,
            kind: plumage_kernel::StepKind,
            at: UnixMillis,
        ) -> Result<(), ItemStoreError> {
            self.store.end_steps(item, kind, at).await
        }
        async fn marked_steps(
            &self,
            item: &ItemName,
        ) -> Result<Vec<plumage_backend_domain::MarkedStep>, ItemStoreError> {
            self.store.marked_steps(item).await
        }
        async fn keep_pictures(
            &self,
            item: &ItemName,
            at: UnixMillis,
            pictures: &[plumage_kernel::Line],
        ) -> Result<(), ItemStoreError> {
            self.store.keep_pictures(item, at, pictures).await
        }
        async fn landed_pictures(
            &self,
            since: UnixMillis,
        ) -> Result<Vec<plumage_backend_domain::LandedPictures>, ItemStoreError> {
            self.store.landed_pictures(since).await
        }
        async fn record_usage(&self, usage: &SessionUsage) -> Result<(), ItemStoreError> {
            self.store.record_usage(usage).await
        }
        async fn usages(&self, item: &ItemName) -> Result<Vec<SessionUsage>, ItemStoreError> {
            self.store.usages(item).await
        }
        async fn record_design_usage(&self, usage: &DesignUsage) -> Result<(), ItemStoreError> {
            self.store.record_design_usage(usage).await
        }
        async fn design_usages(&self, work: &WorkId) -> Result<Vec<DesignUsage>, ItemStoreError> {
            self.store.design_usages(work).await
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

    fn point_passed(point: usize) -> PointResult {
        PointResult {
            point,
            finding: Finding::Passed,
        }
    }

    fn point_failed(point: usize) -> PointResult {
        PointResult {
            point,
            finding: Finding::Failed {
                wrong: prose("Old tokens still work."),
                to_do: prose("Revoke them."),
            },
        }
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

        async fn add_judging(&self, name: &str) {
            let mut judging = draft(name, None);
            judging.brief.judge = vec![
                Line::parse("Old tokens stop working").unwrap(),
                Line::parse("A new token lasts a day").unwrap(),
            ];
            self.api.add(&judging).await.unwrap();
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

        async fn open_chat(&self) {
            self.store
                .add_project(&Project {
                    id: chat_project(),
                    title: Title::parse("Plumage").unwrap(),
                    created_at: UnixMillis::new(1),
                    suspended: None,
                })
                .await
                .unwrap();
            self.store
                .add_work(&Work {
                    id: chat_work(),
                    project: chat_project(),
                    label: Title::parse("Token lives").unwrap(),
                    state: plumage_kernel::WorkState::Open,
                    waiting: None,
                    archived: false,
                    awaited: None,
                })
                .await
                .unwrap();
            let asked = prose("How long should a token live?");
            self.api
                .say_in_project(&chat_project(), Some(&chat_work()), &person(), &asked, &[])
                .await
                .unwrap();
            let repo = RepoName::parse("plumage").unwrap();
            let taken = self
                .api
                .take_chat_reply(&owl_asking(vec![repo]))
                .await
                .unwrap();
            assert_eq!(taken.map(|brief| brief.work.id), Some(chat_work()));
        }

        async fn start_project(&self, id: &str) {
            let project = Project {
                id: id.parse().unwrap(),
                title: Title::parse(id).unwrap(),
                created_at: UnixMillis::new(0),
                suspended: None,
            };
            self.store.add_project(&project).await.unwrap();
        }

        async fn owl_answers(&self, proposed: &Proposing) -> Result<(), ProjectApiError> {
            let (project, work, text) = (chat_project(), chat_work(), prose("Rotate daily."));
            self.api
                .answer_chat_reply(&project, &work, &owl(), &text, None, proposed)
                .await
                .map(|_| ())
        }

        async fn propose_and_accept(&self, names: &[&str]) -> Vec<ItemName> {
            self.open_chat().await;
            self.owl_answers(&proposing(names)).await.unwrap();
            let (project, proposal) = (chat_project(), first_proposal());
            self.api
                .accept_chat_proposal(&project, &proposal, &person())
                .await
                .unwrap()
                .items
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
            card.map(|card| card.card.name.to_string())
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
            self.judge_by(name, plume, verdict, None).await
        }

        async fn judge_by(
            &self,
            name: &str,
            plume: &str,
            verdict: Verdict,
            results: Option<Results>,
        ) -> Result<Option<String>, BoardApiError> {
            let judgement = Judgement {
                verdict,
                reasons: prose("Old tokens still work."),
                commit: None,
                results,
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
        assert_eq!(view.columns[0].cards[0].when(view.now), "started 20 s ago");
        let check = &view.columns[1].cards[0];
        assert_eq!(check.verifies.as_ref().unwrap().as_str(), "token-rotation");
        assert_eq!(check.subtitle(), "Names no repo, so no plume can take it");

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
            ended_at: UnixMillis::new(9_000),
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
            ended_at: UnixMillis::new(9_000),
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
    async fn design_of_work_that_sent_two_items_is_shown_apart_from_both() {
        let world = World::start();
        world.store.set_price(ModelPrice {
            model: "claude-sonnet-5-5".to_owned(),
            input: Micros(2_000_000),
            output: Micros(0),
            cache_read: Some(Micros(0)),
            cache_write: None,
            set_at: UnixMillis::new(1),
        });
        let sent = world
            .propose_and_accept(&["clock-port", "token-rotation"])
            .await;
        assert_eq!(sent, [item("clock-port"), item("token-rotation")]);
        let run = |session: &str, tokens: Option<TokenUsage>| RunReport {
            session: session.to_owned(),
            started_at: UnixMillis::new(1),
            ended_at: UnixMillis::new(9_000),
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
            .report_design_usage(&chat_work(), &kite, &run("d1", Some(used)))
            .await
            .unwrap();
        world
            .api
            .report_design_usage(&chat_work(), &kite, &run("d2", None))
            .await
            .unwrap();

        let shown = world.api.detail(&item("clock-port")).await.unwrap();

        assert_eq!(shown.cost.priced, Micros(0));
        assert_eq!(shown.cost.not_reported, 0);
        assert_eq!(shown.shared_design.len(), 1);
        let shared = &shown.shared_design[0];
        assert_eq!((&shared.work, shared.items), (&chat_work(), 2));
        assert_eq!(shared.cost.priced, Micros(2_000_000));
        assert_eq!(shared.cost.not_reported, 1);
    }

    #[tokio::test]
    async fn design_usage_of_work_that_does_not_exist_is_refused() {
        let world = World::start();
        let report = RunReport {
            session: "d1".to_owned(),
            started_at: UnixMillis::new(1),
            ended_at: UnixMillis::new(9_000),
            harness: "claude".to_owned(),
            model: None,
            tokens: None,
        };
        let nowhere = WorkId::parse("nowhere").unwrap();
        let refused = world
            .api
            .report_design_usage(&nowhere, &person(), &report)
            .await;
        assert!(matches!(refused, Err(BoardApiError::NotFound)));
    }

    #[tokio::test]
    async fn usage_of_an_item_that_does_not_exist_is_refused() {
        let world = World::start();
        let report = RunReport {
            session: "s1".to_owned(),
            started_at: UnixMillis::new(1),
            ended_at: UnixMillis::new(9_000),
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
    async fn only_a_builder_is_listed_with_its_tags_and_craft() {
        let world = World::start();
        world.assign("wren").await;
        world.clock.advance(Duration::from_secs(5));
        let mut chat = ProjectServiceClient::connect(world.url.clone())
            .await
            .unwrap();
        chat.take_chat_reply(TakeChatReplyRequest {
            plume: "kite".to_owned(),
            repos: vec!["plumage".to_owned()],
            tags: vec!["ui".to_owned()],
            craft: Some(pb::Craft {
                harness: "codex".to_owned(),
                model: "gpt-5".to_owned(),
                effort: String::new(),
            }),
        })
        .await
        .unwrap();
        let bad_designer = chat
            .take_chat_reply(TakeChatReplyRequest {
                plume: "kite".to_owned(),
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
            plumage_client_api::status_to_project_error(bad_designer),
            ProjectApiError::InvalidFields(fields) if fields == ["craft.harness"]
        ));
        let listed = BoardActions { api: &world.api }.plumes().await.unwrap();

        let repo = BTreeSet::from([RepoName::parse("plumage").unwrap()]);
        assert_eq!(
            listed,
            [PlumePresence {
                craft: None,
                plume: PlumeName::parse("wren").unwrap(),
                role: PlumeRole::Builder,
                repos: repo,
                tags: BTreeSet::from([Tag::parse("auth").unwrap()]),
                asked_at: UnixMillis::new(1_000_000),
            },]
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
                project: None,
                issues: [
                    "https://github.com/acme/widgets/issues/42",
                    "https://gitlab.com/acme/tools/widgets/-/issues/7",
                    "https://linear.app/acme/issue/ENG-123",
                ]
                .map(|raw| raw.parse().unwrap())
                .into(),
                design: None,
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
            (ReleaseReason::BaseMissing, None),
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
    async fn an_item_given_back_for_a_missing_base_by_two_plumes_still_waits_for_no_person() {
        let world = World::start();
        world.add_here("a").await;
        for plume in ["tawny", "snowy"] {
            world.assign(plume).await.unwrap();
            let release = ClaimAction::Release(ReleaseReason::BaseMissing);
            world.act("a", plume, release).await.unwrap();
        }

        let detail = world.api.detail(&"a".parse().unwrap()).await.unwrap();
        assert!(!detail.card.needs_person);
        assert_eq!(detail.card.given_up.len(), 0);
        assert_eq!(world.assign("wren").await, Some("a".to_owned()));
    }

    #[tokio::test]
    async fn an_item_held_back_for_overlap_says_which_work_it_waits_for() {
        let world = World::start();
        world.add_here("a").await;
        world.add_here("b").await;
        let first = world.assign("tawny").await.unwrap();
        let second = world.assign("snowy").await.unwrap();
        let release = ClaimAction::Release(ReleaseReason::Overlapping);
        world.act(&first, "tawny", release).await.unwrap();

        let held = BoardActions { api: &world.api }
            .load()
            .await
            .unwrap()
            .columns
            .iter()
            .flat_map(|column| &column.cards)
            .find(|card| card.name.as_str() == first)
            .unwrap()
            .held_back
            .clone();
        assert_eq!(held.len(), 1);
        assert_eq!(held[0].plume.as_str(), "tawny");
        assert_eq!(held[0].behind, [second.parse::<ItemName>().unwrap()]);
        assert!(held[0].until > world.clock.now());

        let detail = world.api.detail(&first.parse().unwrap()).await.unwrap();
        assert_eq!(detail.card.held_back, held);
        assert_eq!(detail.held_back().len(), 1);

        world.clock.advance(Duration::from_mins(6));
        let detail = world.api.detail(&first.parse().unwrap()).await.unwrap();
        assert_eq!(detail.card.held_back, Vec::new());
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
            for_checks: false,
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
    async fn a_plume_takes_other_work_while_what_it_handed_in_waits_for_its_checks() {
        let world = World::start();
        world.add_here("a").await;
        world.add_here("b").await;
        world.assign("tawny").await.unwrap();
        world
            .act("a", "tawny", ClaimAction::AwaitChecks)
            .await
            .unwrap();
        world.clock.advance(Duration::from_mins(20));
        let detail = world.api.detail(&"a".parse().unwrap()).await.unwrap();
        assert_eq!(
            detail.card.when(detail.now),
            "handed in 20 min ago, waiting for its checks"
        );
        assert_eq!(world.assign("tawny").await.as_deref(), Some("b"));
        assert_eq!(world.assign("snowy").await, None);

        world.start_project("wren").await;
        let actions = BoardActions { api: &world.api };
        let (a, ana) = ("a".parse().unwrap(), "ana".parse().unwrap());
        let moved = actions.edit(&a, &ana, &in_project("wren")).await.unwrap();
        assert_eq!(
            moved.card.when(detail.now),
            "handed in 20 min ago, waiting for its checks"
        );
        assert_eq!(world.assign("snowy").await, None);

        let release = ClaimAction::Release(ReleaseReason::Overlapping);
        world.act("b", "tawny", release).await.unwrap();
        world.act("a", "tawny", ClaimAction::Renew).await.unwrap();
        assert_eq!(world.assign("tawny").await.as_deref(), Some("a"));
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

    #[tokio::test]
    async fn the_board_and_show_say_why_an_open_item_has_no_repo_a_plume_can_work_in() {
        let world = World::start();
        world.api.add(&draft("nameless", None)).await.unwrap();
        let mut reading = draft("reading", None);
        reading.brief.repo = Some(RepoName::parse("plumage").unwrap());
        reading.brief.reads = vec![RepoName::parse("docs").unwrap()];
        world.api.add(&reading).await.unwrap();
        world.add_here("served").await;
        assert_eq!(world.assign("wren").await.as_deref(), Some("served"));

        let nameless = world.card("nameless").await;
        assert_eq!(nameless.repo_gap, Some(RepoGap::NamesNone));
        assert_eq!(
            nameless.subtitle(),
            "Names no repo, so no plume can take it"
        );
        let reading = world.card("reading").await;
        assert_eq!(
            reading.repo_gap,
            Some(RepoGap::Unserved(vec![RepoName::parse("docs").unwrap()]))
        );
        assert_eq!(
            reading.subtitle(),
            "No machine has the repo docs, so no plume can take it; add it with `plumage repo add NAME REMOTE`"
        );
        assert_eq!(world.card("served").await.repo_gap, None);

        let shown = world.api.detail(&item("nameless")).await.unwrap();
        assert!(
            shown
                .waits_for_repos()
                .unwrap()
                .starts_with("it names no repo")
        );
    }

    async fn fail_until_a_person_is_needed(world: &World) -> String {
        let mut work = "work".to_owned();
        for (number, verifier) in [(1, "snowy"), (2, "barn"), (3, "snowy"), (4, "barn")] {
            let verification = world.build(&work, "tawny").await;
            world.claim(&verification, verifier).await.unwrap();
            let results = Results::new(vec![point_failed(1), point_passed(2)], None).unwrap();
            let judged = world
                .judge_by(&verification, verifier, Verdict::Fail, Some(results))
                .await;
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
            FinishingReason::ResultsRefused => {
                let verification = world.build("work", "tawny").await;
                world.claim(&verification, "snowy").await.unwrap();
                let results = Results::new(vec![point_passed(1)], None).unwrap();
                world
                    .judge_by(&verification, "snowy", Verdict::Pass, Some(results))
                    .await
                    .map(|_| ())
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
        ResultsRefused,
        ChecksOnVerification,
        NotSubmitted,
        ChecksDiffer,
    }

    enum Tried {
        Board(Result<(), BoardApiError>),
        Chat(Result<(), ProjectApiError>),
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
            why: "The checks failed.".to_owned(),
            by: "kite".to_owned(),
        };
        let refused = raw.open_rework(request).await.unwrap_err();
        let details = refused.get_error_details();
        let info = details.error_info().unwrap();
        format!("{:?} {}", refused.code(), info.reason)
    }

    #[derive(Debug, Clone, Copy)]
    enum InChat {
        DecisionNotFound,
        ProposalNotFound,
        ProposalHandled,
        ReplyNotAwaited,
        DraftedTwice,
        NoRepo,
        NotAPerson,
        WorkWaitLoop,
        AerieTurnedOff,
        NotSettled,
    }

    fn chat_project() -> ProjectId {
        ProjectId::parse("plumage").unwrap()
    }

    impl World {
        async fn draw_login(&self, html: &str) {
            let drawer = PlumeName::parse("wren-for-sam").unwrap();
            self.store
                .file_designed_message(
                    &design_project(),
                    &ChatMessage {
                        work: chat_work(),
                        by: drawer,
                        at: self.clock.now(),
                        text: Prose::parse("Here.").unwrap(),
                        images: Vec::new(),
                        told: None,
                    },
                    &[
                        plumage_kernel::Design::parse(&Line::parse("login").unwrap(), html)
                            .unwrap(),
                    ],
                )
                .await
                .unwrap();
        }

        async fn sign_off_login(&self, version: u32) {
            self.store
                .sign_off(
                    &design_project(),
                    &plumage_kernel::SignOff {
                        name: Line::parse("login").unwrap(),
                        version,
                        by: PlumeName::parse("sam").unwrap(),
                        at: self.clock.now(),
                    },
                )
                .await
                .unwrap();
        }
    }

    fn design_project() -> ProjectId {
        ProjectId::parse("shop").unwrap()
    }

    fn login_wait() -> plumage_kernel::DesignWait {
        plumage_kernel::DesignWait {
            project: design_project(),
            name: Line::parse("login").unwrap(),
        }
    }

    #[tokio::test]
    async fn a_design_drawn_again_keeps_its_signed_off_version_and_is_reported_apart() {
        let world = World::start();
        world
            .store
            .add_project(&Project {
                id: design_project(),
                title: Title::parse("Shop").unwrap(),
                created_at: UnixMillis::new(1),
                suspended: None,
            })
            .await
            .unwrap();
        world
            .store
            .add_work(&Work {
                id: chat_work(),
                project: design_project(),
                label: Title::parse("Login").unwrap(),
                state: plumage_kernel::WorkState::Open,
                waiting: None,
                archived: false,
                awaited: None,
            })
            .await
            .unwrap();
        let wait = login_wait();
        assert_eq!(world.api.signed_design(&wait).await.unwrap(), None);
        assert_eq!(world.api.unsigned_design(&wait).await.unwrap(), None);

        world.draw_login("<p>one</p>").await;
        assert_eq!(world.api.signed_design(&wait).await.unwrap(), None);
        assert_eq!(
            world
                .api
                .unsigned_design(&wait)
                .await
                .unwrap()
                .map(|v| v.version),
            Some(1)
        );

        world.clock.advance(Duration::from_secs(5));
        world.sign_off_login(1).await;
        assert_eq!(world.api.unsigned_design(&wait).await.unwrap(), None);

        world.clock.advance(Duration::from_secs(5));
        world.draw_login("<p>two</p>").await;
        let kept = world.api.signed_design(&wait).await.unwrap().unwrap();
        assert_eq!(
            (kept.version.version, kept.html.as_str()),
            (1, "<p>one</p>")
        );
        assert_eq!(
            world
                .api
                .unsigned_design(&wait)
                .await
                .unwrap()
                .map(|v| v.version),
            Some(2)
        );

        world.clock.advance(Duration::from_secs(5));
        world.sign_off_login(2).await;
        let kept = world.api.signed_design(&wait).await.unwrap().unwrap();
        assert_eq!(
            (kept.version.version, kept.html.as_str()),
            (2, "<p>two</p>")
        );
        assert_eq!(world.api.unsigned_design(&wait).await.unwrap(), None);
    }

    fn chat_work() -> WorkId {
        WorkId::parse("token-lives").unwrap()
    }

    fn first_proposal() -> ProposalId {
        ProposalId::of(&chat_work(), 1)
    }

    fn owl() -> PlumeName {
        PlumeName::parse("owl").unwrap()
    }

    fn proposing(drafts: &[&str]) -> Proposing {
        let drafted = |name: &str| DraftItem {
            name: item(name),
            title: Title::parse("Rotate plume tokens daily").unwrap(),
            decision: DecisionId::of(&chat_work(), 1),
            tags: std::collections::BTreeSet::new(),
            outcome: Outcome::parse("No token lives longer than a day.").unwrap(),
            why: None,
            repo: Some(RepoName::parse("plumage").unwrap()),
            checks: Vec::new(),
            paths: Vec::new(),
            out_of_scope: Vec::new(),
            judge: vec!["Images show in the chat".parse().unwrap()],
            reads: std::collections::BTreeSet::new(),
            needs: std::collections::BTreeSet::new(),
            issues: std::collections::BTreeSet::default(),
            priority: false,
        };
        Proposing {
            ruling: Some(ruling()),
            drafts: drafts.iter().map(|name| drafted(name)).collect(),
            settling: None,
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

    async fn settle_nothing(world: &World) -> Result<(), ProjectApiError> {
        let settling = plumage_kernel::Settling {
            item: ItemName::parse("nothing-here").unwrap(),
            decided: plumage_kernel::Line::parse("Daily").unwrap(),
            told: prose("Tokens rotate daily."),
            lines: Vec::new(),
        };
        let carried = Proposing {
            settling: Some(settling),
            ..Proposing::default()
        };
        let (project, work, text) = (chat_project(), chat_work(), prose("Rotate daily."));
        world
            .api
            .answer_chat_reply(&project, &work, &owl(), &text, None, &carried)
            .await
            .map(|_| ())
    }

    async fn trigger_in_chat(world: &World, reason: InChat) -> Result<(), ProjectApiError> {
        world.open_chat().await;
        let project = chat_project();
        match reason {
            InChat::DecisionNotFound => {
                let mut proposed = proposing(&["rotate"]);
                proposed.ruling = None;
                world.owl_answers(&proposed).await
            }
            InChat::ProposalNotFound => {
                let missing = ProposalId::of(&chat_work(), 9);
                let ana = person();
                world
                    .api
                    .discard_chat_proposal(&project, &missing, &ana)
                    .await
            }
            InChat::ProposalHandled => {
                world.owl_answers(&proposing(&["rotate"])).await.unwrap();
                let proposal = first_proposal();
                let ana = person();
                world
                    .api
                    .discard_chat_proposal(&project, &proposal, &ana)
                    .await
                    .unwrap();
                let barn = PlumeName::parse("barn").unwrap();
                let accepted = world.api.accept_chat_proposal(&project, &proposal, &barn);
                accepted.await.map(|_| ())
            }
            InChat::ReplyNotAwaited => {
                let barn = PlumeName::parse("barn").unwrap();
                let (work, text) = (chat_work(), prose("Unasked."));
                world
                    .api
                    .answer_chat_reply(&project, &work, &barn, &text, None, &Proposing::default())
                    .await
                    .map(|_| ())
            }
            InChat::NotAPerson => {
                let designer = PlumeName::parse("owl-for-sam").unwrap();
                let name = plumage_kernel::Line::parse("login").unwrap();
                world
                    .api
                    .sign_off_design(&project, &name, None, &designer)
                    .await
                    .map(|_| ())
            }
            InChat::WorkWaitLoop => {
                let refresh = WorkId::parse("refresh-tokens").unwrap();
                world
                    .store
                    .add_work(&Work {
                        id: refresh.clone(),
                        project: project.clone(),
                        label: Title::parse("Refresh tokens").unwrap(),
                        state: plumage_kernel::WorkState::Open,
                        waiting: None,
                        archived: false,
                        awaited: None,
                    })
                    .await
                    .unwrap();
                let wait = |work: &WorkId, needs: &WorkId| plumage_kernel::WorkWait {
                    work: plumage_kernel::WorkRef::new(&project, work),
                    needs: plumage_kernel::WorkRef::new(&project, needs),
                };
                world
                    .api
                    .add_work_wait(&wait(&chat_work(), &refresh))
                    .await
                    .unwrap();
                world.api.add_work_wait(&wait(&refresh, &chat_work())).await
            }
            InChat::AerieTurnedOff => {
                let kind = plumage_kernel::AerieKind::PutFixesOnBoard;
                world
                    .api
                    .set_aerie_allowed(&project, kind, false, &PlumeName::parse("sam").unwrap())
                    .await
                    .unwrap();
                let act = plumage_kernel::AerieAct {
                    kind,
                    at: world.clock.now(),
                    woken_by: plumage_kernel::Line::parse("a repeated fault").unwrap(),
                    did: plumage_kernel::Line::parse("put a fix on the board").unwrap(),
                    why: plumage_kernel::Line::parse("the same check failed twice").unwrap(),
                };
                world.api.record_aerie_act(&project, &act).await
            }
            InChat::NotSettled => settle_nothing(world).await,
            InChat::DraftedTwice => world.owl_answers(&proposing(&["rotate", "rotate"])).await,
            InChat::NoRepo => {
                let mut proposed = proposing(&["rotate"]);
                proposed.drafts[0].repo = None;
                world.owl_answers(&proposed).await
            }
        }
    }

    enum Curating {
        Withdrawn,
        Suspended,
        NeedsItself,
        NoSuchProject,
        BoundElsewhere,
        Outcome,
        HasHistory,
        Needed,
    }

    fn in_project(id: &str) -> ItemChanges {
        ItemChanges {
            project: Some(id.parse().unwrap()),
            ..ItemChanges::default()
        }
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
            Curating::Suspended => {
                world.start_project("finch").await;
                let changes = in_project("finch");
                let edited = world.api.edit(&item("work"), &person(), &changes).await;
                edited.unwrap();
                let finch = "finch".parse().unwrap();
                world
                    .api
                    .suspend_project(&finch, &person(), false)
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
            Curating::NoSuchProject => {
                let changes = in_project("missing");
                let edited = world.api.edit(&item("work"), &person(), &changes).await;
                edited.map(|_| ())
            }
            Curating::BoundElsewhere => {
                world.start_project("finch").await;
                world.start_project("wren").await;
                let changes = in_project("finch");
                let edited = world.api.edit(&item("work"), &person(), &changes).await;
                edited.unwrap();
                let mut part = draft("part", None);
                part.links.parent = Some(item("work"));
                part.links.project = Some("wren".parse().unwrap());
                world.api.add(&part).await.map(|_| ())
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
            | ErrorReason::NotSettled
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
            | ErrorReason::ResultsRefused
            | ErrorReason::ChecksOnVerification
            | ErrorReason::NotSubmitted
            | ErrorReason::ChecksDiffer
            | ErrorReason::QuestionNotFound
            | ErrorReason::AlreadyAnswered
            | ErrorReason::QuestionWithdrawn
            | ErrorReason::ContextAlreadyWanted
            | ErrorReason::QuestionOpen
            | ErrorReason::DecisionNotFound
            | ErrorReason::ProposalNotFound
            | ErrorReason::ProposalHandled
            | ErrorReason::ReplyNotAwaited
            | ErrorReason::DraftedTwice
            | ErrorReason::ItemWithdrawn
            | ErrorReason::ProjectSuspended
            | ErrorReason::NeedsItself
            | ErrorReason::OutcomeOnVerification
            | ErrorReason::ItemHasHistory
            | ErrorReason::ItemNeeded
            | ErrorReason::TooLong
            | ErrorReason::NoRepo
            | ErrorReason::NotAPerson
            | ErrorReason::AerieTurnedOff
            | ErrorReason::ProjectNotFound
            | ErrorReason::BoundElsewhere
            | ErrorReason::WorkNotFound
            | ErrorReason::WorkWaitLoop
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
            | ErrorReason::NotSettled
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
            | ErrorReason::ResultsRefused
            | ErrorReason::ChecksOnVerification
            | ErrorReason::NotSubmitted
            | ErrorReason::ChecksDiffer
            | ErrorReason::QuestionNotFound
            | ErrorReason::AlreadyAnswered
            | ErrorReason::QuestionWithdrawn
            | ErrorReason::ContextAlreadyWanted
            | ErrorReason::QuestionOpen
            | ErrorReason::DecisionNotFound
            | ErrorReason::ProposalNotFound
            | ErrorReason::ProposalHandled
            | ErrorReason::ReplyNotAwaited
            | ErrorReason::DraftedTwice
            | ErrorReason::ItemWithdrawn
            | ErrorReason::ProjectSuspended
            | ErrorReason::NeedsItself
            | ErrorReason::OutcomeOnVerification
            | ErrorReason::ItemHasHistory
            | ErrorReason::ItemNeeded
            | ErrorReason::NoRepo
            | ErrorReason::BrainUnavailable
            | ErrorReason::BrainUnreachable
            | ErrorReason::BrainEntryNotFound
            | ErrorReason::BrainEntryTooLong
            | ErrorReason::BrainNoRepo
            | ErrorReason::BrainBrokenPage
            | ErrorReason::NotAPerson
            | ErrorReason::AerieTurnedOff
            | ErrorReason::ProjectNotFound
            | ErrorReason::BoundElsewhere
            | ErrorReason::WorkNotFound
            | ErrorReason::WorkWaitLoop
            | ErrorReason::SplitRefused => Err(BoardApiError::NotFound),
        }
    }

    async fn trigger(world: &World, reason: ErrorReason) -> Tried {
        if let Some(brain) = as_brain_reason(reason) {
            return Tried::Brain(trigger_in_brain(world, brain).await);
        }
        let later = |reason| trigger_while_finishing(world, reason);
        let in_chat = async |reason| Tried::Chat(trigger_in_chat(world, reason).await);
        world.add("work", None).await.unwrap_or(());
        Tried::Board(match reason {
            ErrorReason::DecisionNotFound => return in_chat(InChat::DecisionNotFound).await,
            ErrorReason::ProposalNotFound => return in_chat(InChat::ProposalNotFound).await,
            ErrorReason::ProposalHandled => return in_chat(InChat::ProposalHandled).await,
            ErrorReason::ReplyNotAwaited => return in_chat(InChat::ReplyNotAwaited).await,
            ErrorReason::DraftedTwice => return in_chat(InChat::DraftedTwice).await,
            ErrorReason::NoRepo => return in_chat(InChat::NoRepo).await,
            ErrorReason::NotAPerson => return in_chat(InChat::NotAPerson).await,
            ErrorReason::WorkWaitLoop => return in_chat(InChat::WorkWaitLoop).await,
            ErrorReason::AerieTurnedOff => return in_chat(InChat::AerieTurnedOff).await,
            ErrorReason::NotSettled => return in_chat(InChat::NotSettled).await,
            ErrorReason::NotVerified => return Tried::Raw(rework_unverified_work(world).await),
            ErrorReason::VerifiedTooOften => verify_too_often(world).await,
            ErrorReason::SplitRefused => split_into_nothing(world).await,
            ErrorReason::BrainUnavailable
            | ErrorReason::BrainUnreachable
            | ErrorReason::BrainEntryNotFound
            | ErrorReason::BrainEntryTooLong
            | ErrorReason::BrainNoRepo
            | ErrorReason::BrainBrokenPage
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
            ErrorReason::ResultsRefused => later(FinishingReason::ResultsRefused).await,
            ErrorReason::ChecksOnVerification => later(FinishingReason::ChecksOnVerification).await,
            ErrorReason::NotSubmitted => later(FinishingReason::NotSubmitted).await,
            ErrorReason::ChecksDiffer => later(FinishingReason::ChecksDiffer).await,
            ErrorReason::ItemWithdrawn => curating(world, Curating::Withdrawn).await,
            ErrorReason::ProjectSuspended => curating(world, Curating::Suspended).await,
            ErrorReason::NeedsItself => curating(world, Curating::NeedsItself).await,
            ErrorReason::ProjectNotFound => curating(world, Curating::NoSuchProject).await,
            ErrorReason::BoundElsewhere => curating(world, Curating::BoundElsewhere).await,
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
            Err(BoardApiError::ResultsRefused(_)) => "ResultsRefused".to_owned(),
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
            Err(BoardApiError::Suspended { by }) => format!("Suspended({by})"),
            Err(BoardApiError::NeedsItself) => "NeedsItself".to_owned(),
            Err(BoardApiError::UnknownProject) => "UnknownProject".to_owned(),
            Err(BoardApiError::BoundElsewhere { item, project }) => {
                format!("BoundElsewhere({item}, {project})")
            }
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
    async fn a_person_suspends_a_project_over_the_wire_and_the_others_go_on() {
        let world = World::start();
        let actions = BoardActions { api: &world.api };
        for (raw, id) in [("song", "finch"), ("tune", "finch"), ("choir", "wren")] {
            if raw != "tune" {
                world.start_project(id).await;
            }
            let mut new = draft(raw, None);
            new.brief.repo = Some("plumage".parse().unwrap());
            new.links.project = Some(id.parse().unwrap());
            if raw == "choir" {
                new.links.needs = vec![item("tune")];
            }
            actions.add(&new).await.unwrap();
        }
        let finch: ProjectId = "finch".parse().unwrap();
        assert_eq!(world.assign("tawny").await.as_deref(), Some("song"));
        let refused = world
            .api
            .suspend_project(&finch, &"tawny".parse().unwrap(), false)
            .await;
        assert!(
            matches!(refused, Err(ProjectApiError::NotAPerson { .. })),
            "{refused:?}"
        );

        let made = world.api.suspend_project(&finch, &person(), false).await;
        let made = made.unwrap();
        assert!(made.began);
        assert_eq!(made.suspension.by, person());
        assert_eq!(made.suspension.at, world.clock.now());
        let listed = world.api.list_projects(false).await.unwrap().projects;
        let told: Vec<_> = listed
            .into_iter()
            .map(|one| one.project.suspended)
            .collect();
        assert_eq!(told, [Some(made.suspension.clone()), None]);

        let tune = world.api.detail(&item("tune")).await.unwrap().card;
        assert_eq!(tune.suspended.as_deref(), Some(&made.suspension));
        let choir = world.api.detail(&item("choir")).await.unwrap().card;
        assert_eq!(choir.waits_on_suspended, [(item("tune"), finch.clone())]);
        let open = actions.load().await.unwrap().columns[1].cards.clone();
        assert!(
            open.iter()
                .any(|card| card.waits_on_suspended == choir.waits_on_suspended)
        );
        assert_eq!(world.assign("snowy").await, None);

        let renew = |by: &'static str| world.act("song", by, ClaimAction::Renew);
        renew("tawny").await.unwrap();
        world
            .api
            .suspend_project(&finch, &person(), true)
            .await
            .unwrap();
        let held = world
            .api
            .act(&item("song"), &"tawny".parse().unwrap(), ClaimAction::Renew)
            .await;
        assert!(held.unwrap().suspended_at_once().is_some());
        let release = ClaimAction::Release(ReleaseReason::ProjectSuspended);
        world.act("song", "tawny", release).await.unwrap();
        assert_eq!(world.assign("tawny").await, None);

        let ended = world
            .api
            .unsuspend_project(&finch, &person())
            .await
            .unwrap();
        assert!(ended.is_some_and(|ended| ended.ends_sessions));
        let again = world
            .api
            .unsuspend_project(&finch, &person())
            .await
            .unwrap();
        assert_eq!(again, None);
        assert_eq!(world.assign("tawny").await.as_deref(), Some("song"));
        assert_eq!(world.assign("snowy").await.as_deref(), Some("tune"));
    }

    #[tokio::test]
    async fn a_person_sees_and_changes_the_project_an_item_belongs_to() {
        let world = World::start();
        let actions = BoardActions { api: &world.api };
        for id in ["finch", "wren"] {
            world.start_project(id).await;
        }
        let new = |name: &str, project: Option<&str>| {
            let mut new = draft(name, None);
            new.brief.repo = Some("nest".parse().unwrap());
            new.links.project = project.map(|id| id.parse().unwrap());
            new
        };
        let project =
            |card: &plumage_client_app::Card| card.project.as_ref().map(ToString::to_string);

        let loose = actions.add(&new("loose", None)).await.unwrap();
        assert_eq!(project(&loose), None);
        let named = actions.add(&new("named", Some("finch"))).await.unwrap();
        assert_eq!(project(&named).as_deref(), Some("finch"));
        let told = actions.add(&new("told", None)).await.unwrap();
        assert_eq!(project(&told).as_deref(), Some("finch"));

        let moved = actions
            .edit(&item("named"), &person(), &in_project("wren"))
            .await
            .unwrap();
        assert_eq!(project(&moved.card).as_deref(), Some("wren"));
        let edit = moved.edit.unwrap();
        assert_eq!(edit.changes[0].field, ItemField::Project);
        assert_eq!(edit.changes[0].was, ["finch"]);

        let shown = actions.show(&item("named")).await.unwrap();
        assert_eq!(shown.links.project, shown.card.project);
        assert_eq!(project(&shown.card).as_deref(), Some("wren"));
        let undecided = actions.add(&new("undecided", None)).await.unwrap();
        assert_eq!(project(&undecided), None);
        let board = actions.load().await.unwrap();
        assert_eq!(
            project(board.card(&item("named")).unwrap()).as_deref(),
            Some("wren")
        );
    }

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
                Tried::Chat(tried) => {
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
                "ERROR_REASON_DECISION_NOT_FOUND -> Err(ProposalRefused(\"the proposal cannot be kept: this work has no decision token-lives-d1\"))",
                "ERROR_REASON_PROPOSAL_NOT_FOUND -> Err(ProposalNotFound)",
                "ERROR_REASON_PROPOSAL_HANDLED -> Err(ProposalHandled { by: PlumeName(\"ana\"), accepted: false })",
                "ERROR_REASON_REPLY_NOT_AWAITED -> Err(NotHeld { by: Some(PlumeName(\"owl\")) })",
                "ERROR_REASON_DRAFTED_TWICE -> Err(ProposalRefused(\"the proposal cannot be kept: rotate is drafted twice in this proposal\"))",
                "ERROR_REASON_ITEM_WITHDRAWN -> Withdrawn(ana)",
                "ERROR_REASON_NEEDS_ITSELF -> NeedsItself",
                "ERROR_REASON_OUTCOME_ON_VERIFICATION -> OutcomeOnVerification",
                "ERROR_REASON_ITEM_HAS_HISTORY -> HasHistory(work)",
                "ERROR_REASON_ITEM_NEEDED -> NeededBy(work, [ItemName(\"after\")])",
                "ERROR_REASON_TOO_LONG -> TooLong(1000)",
                "ERROR_REASON_NO_REPO -> Err(ProposalRefused(\"the proposal cannot be kept: rotate names no repo; name the one repo it changes\"))",
                "ERROR_REASON_NOT_VERIFIED -> FailedPrecondition ERROR_REASON_NOT_VERIFIED",
                "ERROR_REASON_SPLIT_REFUSED -> SplitRefused(a split makes at least one item)",
                "ERROR_REASON_BRAIN_UNAVAILABLE -> Err(BrainUnavailable)",
                "ERROR_REASON_BRAIN_UNREACHABLE -> Err(BrainUnreachable)",
                "ERROR_REASON_BRAIN_ENTRY_NOT_FOUND -> Err(NotFound(EntryName(\"tokens\")))",
                "ERROR_REASON_BRAIN_ENTRY_TOO_LONG -> Err(TooLong { length: 601, max: 600 })",
                "ERROR_REASON_BRAIN_NO_REPO -> Err(NoRepo)",
                "ERROR_REASON_BRAIN_BROKEN_PAGE -> Err(BrokenPage(EntryName(\"tokens\")))",
                "ERROR_REASON_PROJECT_NOT_FOUND -> UnknownProject",
                "ERROR_REASON_WORK_NOT_FOUND -> NotFound",
                "ERROR_REASON_VERIFIED_TOO_OFTEN -> VerifiedTooOften",
                "ERROR_REASON_NOT_A_PERSON -> Err(NotAPerson { by: PlumeName(\"owl-for-sam\") })",
                "ERROR_REASON_WORK_WAIT_LOOP -> Err(WorkWaitLoop(\"these links make Refresh tokens (plumage) wait on itself: Refresh tokens (plumage) -> Token lives (plumage) -> Refresh tokens (plumage)\"))",
                "ERROR_REASON_BOUND_ELSEWHERE -> BoundElsewhere(work, finch)",
                "ERROR_REASON_PROJECT_SUSPENDED -> Suspended(ana)",
                "ERROR_REASON_RESULTS_REFUSED -> ResultsRefused",
                "ERROR_REASON_AERIE_TURNED_OFF -> Err(AerieTurnedOff { kind: PutFixesOnBoard })",
                "ERROR_REASON_NOT_SETTLED -> Err(NotSettled(\"what waited on a person was not settled: there is no item nothing-here\"))",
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
    async fn who_answered_crosses_the_wire_in_the_list_and_on_the_item() {
        use plumage_kernel::Giver;
        let world = World::start();
        let name = ItemName::parse("work").unwrap();
        world.add("work", None).await.unwrap();
        world.claim("work", "tawny").await.unwrap();
        let asked = world.ask("work", "tawny").await.unwrap();
        let before = world.api.detail(&name).await.unwrap();
        assert_eq!(before.answerer(&asked.id), None);

        let by: PlumeName = "kite-for-ethan".parse().unwrap();
        let said = "That.".parse().unwrap();
        world.api.answer(&asked.id, &by, &said).await.unwrap();
        let giver = Giver::Agent {
            plume: "kite".parse().unwrap(),
            for_person: Some("ethan".parse().unwrap()),
        };
        let item = world.api.detail(&name).await.unwrap();
        assert_eq!(item.answerer(&asked.id), Some(&giver));
        let listed = world.api.questions().await.unwrap();
        assert_eq!(listed.asked[0].answered_by.as_ref(), Some(&giver));

        world.add("other", None).await.unwrap();
        world.claim("other", "tawny").await.unwrap();
        let other = world.ask("other", "tawny").await.unwrap();
        let person: PlumeName = "ethan".parse().unwrap();
        world.api.answer(&other.id, &person, &said).await.unwrap();
        let listed = world.api.questions().await.unwrap();
        let found = listed
            .asked
            .iter()
            .find(|asked| asked.question.id == other.id);
        let found = found.and_then(|asked| asked.answered_by.as_ref());
        assert_eq!(found, Some(&Giver::Person(person)));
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
    async fn the_server_refuses_a_verdict_that_leaves_a_point_out_and_says_which() {
        let world = World::start();
        world.add_judging("work").await;
        let verification = world.build("work", "tawny").await;
        world.claim(&verification, "snowy").await.unwrap();

        let results = Results::new(vec![point_passed(1)], None).unwrap();
        let left_out = world
            .judge_by(&verification, "snowy", Verdict::Pass, Some(results))
            .await;
        let results = Results::new(vec![point_passed(1), point_passed(2)], None).unwrap();
        let against = world
            .judge_by(&verification, "snowy", Verdict::Fail, Some(results))
            .await;

        assert!(matches!(
            left_out,
            Err(BoardApiError::ResultsRefused(message)) if message.contains("no result for point 2")
        ));
        assert!(matches!(
            against,
            Err(BoardApiError::ResultsRefused(message)) if message.contains("make the verdict pass")
        ));
        let results = Results::new(vec![point_passed(1), point_passed(2)], None).unwrap();
        let judged = world
            .judge_by(&verification, "snowy", Verdict::Pass, Some(results))
            .await;
        assert_eq!(judged.unwrap(), None);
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
    async fn an_item_whose_reworks_failed_three_times_waits_for_a_person() {
        let world = World::start();
        world.add_judging("work").await;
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
    async fn one_piece_is_held_for_approval_when_added_and_later_over_the_wire() {
        use plumage_client_app::ProjectApi as _;
        use plumage_kernel::{Approval, Gate, GateChange, GateKind};

        let world = World::start();
        world.start_project("finch").await;
        let finch: plumage_kernel::ProjectId = "finch".parse().unwrap();
        let careful = Draft {
            brief: Brief {
                hold_for_approval: true,
                ..draft("held", None).brief
            },
            ..draft("held", None)
        };
        world.api.add(&careful).await.unwrap();
        world.add("plain", None).await.unwrap();
        for name in ["held", "plain"] {
            let changes = in_project("finch");
            world
                .api
                .edit(&item(name), &person(), &changes)
                .await
                .unwrap();
        }
        world
            .api
            .change_merge_gates(
                &finch,
                GateChange::Remove(GateKind::YourApproval),
                &person(),
            )
            .await
            .unwrap();

        assert!(
            world
                .api
                .detail(&item("held"))
                .await
                .unwrap()
                .brief
                .hold_for_approval
        );
        let of = |name: &str| {
            let api = &world.api;
            let name = item(name);
            async move { api.item_merge_gates(&name).await.unwrap() }
        };
        assert_eq!(
            of("held").await.gates().last(),
            Some(&Gate::YourApproval(Approval::Everything))
        );
        assert!(!of("plain").await.has(GateKind::YourApproval));

        let hold = |on| ItemChanges {
            hold_for_approval: Some(on),
            ..ItemChanges::default()
        };
        let edited = world
            .api
            .edit(&item("plain"), &person(), &hold(true))
            .await
            .unwrap();
        assert_eq!(
            edited.edit.unwrap().changes[0].field,
            ItemField::HoldForApproval
        );
        assert!(of("plain").await.has(GateKind::YourApproval));
        world
            .api
            .edit(&item("held"), &person(), &hold(false))
            .await
            .unwrap();
        assert!(!of("held").await.has(GateKind::YourApproval));
        assert!(
            !world
                .api
                .detail(&item("held"))
                .await
                .unwrap()
                .brief
                .hold_for_approval
        );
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
        assert!(
            board.columns[1]
                .cards
                .iter()
                .all(|card| card.name != item("first"))
        );
        let first = board
            .withdrawn
            .cards
            .iter()
            .find(|card| card.name == item("first"))
            .unwrap();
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

    #[tokio::test]
    async fn a_withdrawn_item_once_claimed_is_removed_from_the_board_with_its_history_kept() {
        let world = World::start();
        let actions = BoardActions { api: &world.api };
        world.add_here("taken").await;
        world.claim("taken", "tawny").await.unwrap();
        world.clock.advance(Duration::from_hours(24));
        let kit = PlumeName::parse("kit").unwrap();
        let reason: Remark = "Its plan changed.".parse().unwrap();
        actions
            .withdraw(&item("taken"), &kit, &reason)
            .await
            .unwrap();
        let before = actions.load().await.unwrap();
        assert!(before.withdrawn.cards[0].can_delete());
        actions.delete(&[item("taken")]).await.unwrap();
        let after = actions.load().await.unwrap();
        assert_eq!(after.card_count(), 0);
        let kept = actions.show(&item("taken")).await.unwrap();
        assert!(kept.card.claimed_before);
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
            results: None,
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
