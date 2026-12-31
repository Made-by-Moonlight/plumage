use plumage_backend_app::{
    AerieStore, Change, ChatStore, ChatWriteError, Detail, IdeaStore, IdeasWrite, InsertError,
    ItemStore, ItemStoreError, PresenceStore, Revision, SpecStore, Stored, SuspensionWrite,
    TakeError, UpdateError, UsageStore, WorkAsked, WorkWaitStore,
};
use plumage_backend_domain::{
    DesignUsage, Item, LandedPictures, MarkedStep, ModelPrice, Question, SessionUsage,
};
use plumage_backend_postgres::PgItemStore;
use plumage_backend_sqlite::SqliteItemStore;
use plumage_kernel::{
    AerieAct, AerieKind, AerieSwitches, AerieWake, Awaited, BuiltDifferently, ChatMessage, Design,
    DesignPreview, DesignVersion, GateRecord, Idea, IdeaSource, ItemName, KeptDesign, Line,
    MergeGates, PastSuspension, PlumeName, PlumePresence, Previewed, Project, ProjectId,
    QuestionId, SignOff, SpecLine, SpecLineId, SpecWording, StepKind, Suspension, UnixMillis, Work,
    WorkId, WorkIdeas, WorkWait,
};

pub enum AnyStore {
    Sqlite(SqliteItemStore),
    Postgres(PgItemStore),
}

#[derive(Debug, thiserror::Error)]
pub enum OpenStoreError {
    #[error("{0:?} is neither a sqlite:// nor a postgres:// URL")]
    UnknownScheme(String),
    #[error("could not open SQLite")]
    Sqlite(#[source] plumage_backend_sqlite::OpenError),
    #[error("could not open Postgres")]
    Postgres(#[source] plumage_backend_postgres::OpenError),
}

impl AnyStore {
    pub async fn open(url: &str) -> Result<Self, OpenStoreError> {
        if url.starts_with("sqlite:") {
            SqliteItemStore::open(url)
                .await
                .map(AnyStore::Sqlite)
                .map_err(OpenStoreError::Sqlite)
        } else if url.starts_with("postgres:") || url.starts_with("postgresql:") {
            PgItemStore::open(url)
                .await
                .map(AnyStore::Postgres)
                .map_err(OpenStoreError::Postgres)
        } else {
            Err(OpenStoreError::UnknownScheme(url.to_owned()))
        }
    }
}

impl ItemStore for AnyStore {
    async fn get(&self, name: &ItemName) -> Result<Option<Stored>, ItemStoreError> {
        match self {
            AnyStore::Sqlite(store) => store.get(name).await,
            AnyStore::Postgres(store) => store.get(name).await,
        }
    }

    async fn detail(&self, name: &ItemName) -> Result<Option<Detail>, ItemStoreError> {
        match self {
            AnyStore::Sqlite(store) => store.detail(name).await,
            AnyStore::Postgres(store) => store.detail(name).await,
        }
    }

    async fn list(&self) -> Result<Vec<Stored>, ItemStoreError> {
        match self {
            AnyStore::Sqlite(store) => store.list().await,
            AnyStore::Postgres(store) => store.list().await,
        }
    }

    async fn question(&self, id: &QuestionId) -> Result<Option<Question>, ItemStoreError> {
        match self {
            AnyStore::Sqlite(store) => store.question(id).await,
            AnyStore::Postgres(store) => store.question(id).await,
        }
    }

    async fn questions(&self, most_settled: usize) -> Result<Vec<Question>, ItemStoreError> {
        match self {
            AnyStore::Sqlite(store) => store.questions(most_settled).await,
            AnyStore::Postgres(store) => store.questions(most_settled).await,
        }
    }

    async fn insert(&self, item: &Item) -> Result<(), InsertError> {
        match self {
            AnyStore::Sqlite(store) => store.insert(item).await,
            AnyStore::Postgres(store) => store.insert(item).await,
        }
    }

    async fn update(&self, item: &Item, expected: Revision) -> Result<(), UpdateError> {
        match self {
            AnyStore::Sqlite(store) => store.update(item, expected).await,
            AnyStore::Postgres(store) => store.update(item, expected).await,
        }
    }

    async fn take(
        &self,
        item: &Item,
        plume: &PlumeName,
        now: UnixMillis,
        expected: Revision,
    ) -> Result<(), TakeError> {
        match self {
            AnyStore::Sqlite(store) => store.take(item, plume, now, expected).await,
            AnyStore::Postgres(store) => store.take(item, plume, now, expected).await,
        }
    }

    async fn apply(&self, changes: &[Change]) -> Result<(), UpdateError> {
        match self {
            AnyStore::Sqlite(store) => store.apply(changes).await,
            AnyStore::Postgres(store) => store.apply(changes).await,
        }
    }

    async fn delete(
        &self,
        changes: &[Change],
        items: &[(ItemName, Revision)],
    ) -> Result<(), UpdateError> {
        match self {
            AnyStore::Sqlite(store) => store.delete(changes, items).await,
            AnyStore::Postgres(store) => store.delete(changes, items).await,
        }
    }

    async fn asked_for_work(&self, asked: &[WorkAsked]) -> Result<(), ItemStoreError> {
        match self {
            AnyStore::Sqlite(store) => store.asked_for_work(asked).await,
            AnyStore::Postgres(store) => store.asked_for_work(asked).await,
        }
    }

    async fn work_asked(&self) -> Result<Vec<WorkAsked>, ItemStoreError> {
        match self {
            AnyStore::Sqlite(store) => store.work_asked().await,
            AnyStore::Postgres(store) => store.work_asked().await,
        }
    }
}

impl UsageStore for AnyStore {
    async fn begin_step(
        &self,
        item: &ItemName,
        kind: StepKind,
        at: UnixMillis,
    ) -> Result<(), ItemStoreError> {
        match self {
            AnyStore::Sqlite(store) => store.begin_step(item, kind, at).await,
            AnyStore::Postgres(store) => store.begin_step(item, kind, at).await,
        }
    }

    async fn end_steps(
        &self,
        item: &ItemName,
        kind: StepKind,
        at: UnixMillis,
    ) -> Result<(), ItemStoreError> {
        match self {
            AnyStore::Sqlite(store) => store.end_steps(item, kind, at).await,
            AnyStore::Postgres(store) => store.end_steps(item, kind, at).await,
        }
    }

    async fn marked_steps(&self, item: &ItemName) -> Result<Vec<MarkedStep>, ItemStoreError> {
        match self {
            AnyStore::Sqlite(store) => store.marked_steps(item).await,
            AnyStore::Postgres(store) => store.marked_steps(item).await,
        }
    }

    async fn keep_pictures(
        &self,
        item: &ItemName,
        at: UnixMillis,
        pictures: &[Line],
    ) -> Result<(), ItemStoreError> {
        match self {
            AnyStore::Sqlite(store) => store.keep_pictures(item, at, pictures).await,
            AnyStore::Postgres(store) => store.keep_pictures(item, at, pictures).await,
        }
    }

    async fn landed_pictures(
        &self,
        since: UnixMillis,
    ) -> Result<Vec<LandedPictures>, ItemStoreError> {
        match self {
            AnyStore::Sqlite(store) => store.landed_pictures(since).await,
            AnyStore::Postgres(store) => store.landed_pictures(since).await,
        }
    }

    async fn record_usage(&self, usage: &SessionUsage) -> Result<(), ItemStoreError> {
        match self {
            AnyStore::Sqlite(store) => store.record_usage(usage).await,
            AnyStore::Postgres(store) => store.record_usage(usage).await,
        }
    }

    async fn usages(&self, item: &ItemName) -> Result<Vec<SessionUsage>, ItemStoreError> {
        match self {
            AnyStore::Sqlite(store) => store.usages(item).await,
            AnyStore::Postgres(store) => store.usages(item).await,
        }
    }

    async fn record_design_usage(&self, usage: &DesignUsage) -> Result<(), ItemStoreError> {
        match self {
            AnyStore::Sqlite(store) => store.record_design_usage(usage).await,
            AnyStore::Postgres(store) => store.record_design_usage(usage).await,
        }
    }

    async fn design_usages(&self, work: &WorkId) -> Result<Vec<DesignUsage>, ItemStoreError> {
        match self {
            AnyStore::Sqlite(store) => store.design_usages(work).await,
            AnyStore::Postgres(store) => store.design_usages(work).await,
        }
    }

    async fn usages_since(&self, since: UnixMillis) -> Result<Vec<SessionUsage>, ItemStoreError> {
        match self {
            AnyStore::Sqlite(store) => store.usages_since(since).await,
            AnyStore::Postgres(store) => store.usages_since(since).await,
        }
    }

    async fn design_usages_since(
        &self,
        since: UnixMillis,
    ) -> Result<Vec<DesignUsage>, ItemStoreError> {
        match self {
            AnyStore::Sqlite(store) => store.design_usages_since(since).await,
            AnyStore::Postgres(store) => store.design_usages_since(since).await,
        }
    }

    async fn prices(&self) -> Result<Vec<ModelPrice>, ItemStoreError> {
        match self {
            AnyStore::Sqlite(store) => store.prices().await,
            AnyStore::Postgres(store) => store.prices().await,
        }
    }

    async fn replace_price(&self, price: &ModelPrice) -> Result<(), ItemStoreError> {
        match self {
            AnyStore::Sqlite(store) => store.replace_price(price).await,
            AnyStore::Postgres(store) => store.replace_price(price).await,
        }
    }
}

impl PresenceStore for AnyStore {
    async fn note_plume(&self, presence: &PlumePresence) -> Result<(), ItemStoreError> {
        match self {
            AnyStore::Sqlite(store) => store.note_plume(presence).await,
            AnyStore::Postgres(store) => store.note_plume(presence).await,
        }
    }

    async fn plumes(&self) -> Result<Vec<PlumePresence>, ItemStoreError> {
        match self {
            AnyStore::Sqlite(store) => store.plumes().await,
            AnyStore::Postgres(store) => store.plumes().await,
        }
    }
}

impl IdeaStore for AnyStore {
    async fn idea_sources(&self) -> Result<Vec<(IdeaSource, Option<String>)>, ItemStoreError> {
        match self {
            AnyStore::Sqlite(store) => store.idea_sources().await,
            AnyStore::Postgres(store) => store.idea_sources().await,
        }
    }

    async fn keep_idea_source(&self, source: &IdeaSource) -> Result<bool, ItemStoreError> {
        match self {
            AnyStore::Sqlite(store) => store.keep_idea_source(source).await,
            AnyStore::Postgres(store) => store.keep_idea_source(source).await,
        }
    }

    async fn drop_idea_source(&self, project: &ProjectId) -> Result<bool, ItemStoreError> {
        match self {
            AnyStore::Sqlite(store) => store.drop_idea_source(project).await,
            AnyStore::Postgres(store) => store.drop_idea_source(project).await,
        }
    }

    async fn keep_idea_tag(
        &self,
        project: &ProjectId,
        tag: Option<&str>,
    ) -> Result<(), ItemStoreError> {
        match self {
            AnyStore::Sqlite(store) => store.keep_idea_tag(project, tag).await,
            AnyStore::Postgres(store) => store.keep_idea_tag(project, tag).await,
        }
    }

    async fn ideas(&self, project: &ProjectId) -> Result<Vec<Idea>, ItemStoreError> {
        match self {
            AnyStore::Sqlite(store) => store.ideas(project).await,
            AnyStore::Postgres(store) => store.ideas(project).await,
        }
    }

    async fn swap_idea(&self, previous: Option<&Idea>, next: &Idea) -> Result<(), UpdateError> {
        match self {
            AnyStore::Sqlite(store) => store.swap_idea(previous, next).await,
            AnyStore::Postgres(store) => store.swap_idea(previous, next).await,
        }
    }
}

impl AerieStore for AnyStore {
    async fn aerie_switches(&self, project: &ProjectId) -> Result<AerieSwitches, ItemStoreError> {
        match self {
            AnyStore::Sqlite(store) => store.aerie_switches(project).await,
            AnyStore::Postgres(store) => store.aerie_switches(project).await,
        }
    }

    async fn set_aerie_allowed(
        &self,
        project: &ProjectId,
        kind: AerieKind,
        allowed: bool,
    ) -> Result<(), ItemStoreError> {
        match self {
            AnyStore::Sqlite(store) => store.set_aerie_allowed(project, kind, allowed).await,
            AnyStore::Postgres(store) => store.set_aerie_allowed(project, kind, allowed).await,
        }
    }

    async fn record_aerie_act(
        &self,
        project: &ProjectId,
        act: &AerieAct,
    ) -> Result<bool, ItemStoreError> {
        match self {
            AnyStore::Sqlite(store) => store.record_aerie_act(project, act).await,
            AnyStore::Postgres(store) => store.record_aerie_act(project, act).await,
        }
    }

    async fn aerie_limit(&self, project: &ProjectId) -> Result<u32, ItemStoreError> {
        match self {
            AnyStore::Sqlite(store) => store.aerie_limit(project).await,
            AnyStore::Postgres(store) => store.aerie_limit(project).await,
        }
    }

    async fn set_aerie_limit(
        &self,
        project: &ProjectId,
        wakes_a_day: u32,
    ) -> Result<(), ItemStoreError> {
        match self {
            AnyStore::Sqlite(store) => store.set_aerie_limit(project, wakes_a_day).await,
            AnyStore::Postgres(store) => store.set_aerie_limit(project, wakes_a_day).await,
        }
    }

    async fn aerie_wakes(&self, project: &ProjectId) -> Result<Vec<AerieWake>, ItemStoreError> {
        match self {
            AnyStore::Sqlite(store) => store.aerie_wakes(project).await,
            AnyStore::Postgres(store) => store.aerie_wakes(project).await,
        }
    }

    async fn keep_aerie_wake(
        &self,
        project: &ProjectId,
        wake: &AerieWake,
    ) -> Result<bool, ItemStoreError> {
        match self {
            AnyStore::Sqlite(store) => store.keep_aerie_wake(project, wake).await,
            AnyStore::Postgres(store) => store.keep_aerie_wake(project, wake).await,
        }
    }

    async fn aerie_acts(
        &self,
        project: &ProjectId,
        most: usize,
    ) -> Result<Vec<AerieAct>, ItemStoreError> {
        match self {
            AnyStore::Sqlite(store) => store.aerie_acts(project, most).await,
            AnyStore::Postgres(store) => store.aerie_acts(project, most).await,
        }
    }
}

impl WorkWaitStore for AnyStore {
    async fn work_waits(&self) -> Result<Vec<WorkWait>, ItemStoreError> {
        match self {
            AnyStore::Sqlite(store) => store.work_waits().await,
            AnyStore::Postgres(store) => store.work_waits().await,
        }
    }

    async fn add_work_wait(&self, wait: &WorkWait, held: &[WorkWait]) -> Result<(), UpdateError> {
        match self {
            AnyStore::Sqlite(store) => store.add_work_wait(wait, held).await,
            AnyStore::Postgres(store) => store.add_work_wait(wait, held).await,
        }
    }

    async fn remove_work_wait(&self, wait: &WorkWait) -> Result<bool, ItemStoreError> {
        match self {
            AnyStore::Sqlite(store) => store.remove_work_wait(wait).await,
            AnyStore::Postgres(store) => store.remove_work_wait(wait).await,
        }
    }
}

impl SpecStore for AnyStore {
    async fn spec(
        &self,
        project: &ProjectId,
        work: &WorkId,
    ) -> Result<Vec<SpecLine>, ItemStoreError> {
        match self {
            AnyStore::Sqlite(store) => store.spec(project, work).await,
            AnyStore::Postgres(store) => store.spec(project, work).await,
        }
    }

    async fn add_spec_line(&self, project: &ProjectId, line: &SpecLine) -> Result<(), UpdateError> {
        match self {
            AnyStore::Sqlite(store) => store.add_spec_line(project, line).await,
            AnyStore::Postgres(store) => store.add_spec_line(project, line).await,
        }
    }

    async fn add_spec_rewrite(
        &self,
        project: &ProjectId,
        line: &SpecLineId,
        held: usize,
        wording: &SpecWording,
    ) -> Result<(), UpdateError> {
        match self {
            AnyStore::Sqlite(store) => store.add_spec_rewrite(project, line, held, wording).await,
            AnyStore::Postgres(store) => store.add_spec_rewrite(project, line, held, wording).await,
        }
    }

    async fn built_differently(
        &self,
        project: &ProjectId,
        work: &WorkId,
    ) -> Result<Vec<BuiltDifferently>, ItemStoreError> {
        match self {
            AnyStore::Sqlite(store) => store.built_differently(project, work).await,
            AnyStore::Postgres(store) => store.built_differently(project, work).await,
        }
    }

    async fn add_built_differently(
        &self,
        project: &ProjectId,
        built: &BuiltDifferently,
    ) -> Result<(), UpdateError> {
        match self {
            AnyStore::Sqlite(store) => store.add_built_differently(project, built).await,
            AnyStore::Postgres(store) => store.add_built_differently(project, built).await,
        }
    }
}

impl ChatStore for AnyStore {
    async fn projects(&self) -> Result<Vec<Project>, ItemStoreError> {
        match self {
            AnyStore::Sqlite(store) => store.projects().await,
            AnyStore::Postgres(store) => store.projects().await,
        }
    }

    async fn project_work(&self, project: &ProjectId) -> Result<Vec<Work>, ItemStoreError> {
        match self {
            AnyStore::Sqlite(store) => store.project_work(project).await,
            AnyStore::Postgres(store) => store.project_work(project).await,
        }
    }

    async fn chat_messages(
        &self,
        project: &ProjectId,
        only: Option<&WorkId>,
    ) -> Result<Vec<ChatMessage>, ItemStoreError> {
        match self {
            AnyStore::Sqlite(store) => store.chat_messages(project, only).await,
            AnyStore::Postgres(store) => store.chat_messages(project, only).await,
        }
    }

    async fn work_ideas(&self, project: &ProjectId) -> Result<Vec<WorkIdeas>, ItemStoreError> {
        match self {
            AnyStore::Sqlite(store) => store.work_ideas(project).await,
            AnyStore::Postgres(store) => store.work_ideas(project).await,
        }
    }

    async fn write_ideas(
        &self,
        project: &ProjectId,
        work: &WorkId,
        write: &IdeasWrite,
        items: &[Change],
    ) -> Result<(), ChatWriteError> {
        match self {
            AnyStore::Sqlite(store) => store.write_ideas(project, work, write, items).await,
            AnyStore::Postgres(store) => store.write_ideas(project, work, write, items).await,
        }
    }

    async fn add_project(&self, project: &Project) -> Result<(), ChatWriteError> {
        match self {
            AnyStore::Sqlite(store) => store.add_project(project).await,
            AnyStore::Postgres(store) => store.add_project(project).await,
        }
    }

    async fn add_work(&self, work: &Work) -> Result<(), ChatWriteError> {
        match self {
            AnyStore::Sqlite(store) => store.add_work(work).await,
            AnyStore::Postgres(store) => store.add_work(work).await,
        }
    }

    async fn replace_work(&self, work: &Work) -> Result<(), ChatWriteError> {
        match self {
            AnyStore::Sqlite(store) => store.replace_work(work).await,
            AnyStore::Postgres(store) => store.replace_work(work).await,
        }
    }

    async fn swap_awaited(
        &self,
        project: &ProjectId,
        work: &WorkId,
        expected: Option<&Awaited>,
        next: Option<&Awaited>,
    ) -> Result<(), ChatWriteError> {
        match self {
            AnyStore::Sqlite(store) => store.swap_awaited(project, work, expected, next).await,
            AnyStore::Postgres(store) => store.swap_awaited(project, work, expected, next).await,
        }
    }

    async fn file_message(
        &self,
        project: &ProjectId,
        message: &ChatMessage,
    ) -> Result<(), ChatWriteError> {
        match self {
            AnyStore::Sqlite(store) => store.file_message(project, message).await,
            AnyStore::Postgres(store) => store.file_message(project, message).await,
        }
    }

    async fn set_archived(
        &self,
        project: &ProjectId,
        work: &[WorkId],
        archived: bool,
    ) -> Result<(), ChatWriteError> {
        match self {
            AnyStore::Sqlite(store) => store.set_archived(project, work, archived).await,
            AnyStore::Postgres(store) => store.set_archived(project, work, archived).await,
        }
    }

    async fn file_designed_message(
        &self,
        project: &ProjectId,
        message: &ChatMessage,
        designs: &[Design],
    ) -> Result<Vec<DesignVersion>, ChatWriteError> {
        match self {
            AnyStore::Sqlite(store) => store.file_designed_message(project, message, designs).await,
            AnyStore::Postgres(store) => {
                store.file_designed_message(project, message, designs).await
            }
        }
    }

    async fn designs(&self, project: &ProjectId) -> Result<Vec<DesignVersion>, ItemStoreError> {
        match self {
            AnyStore::Sqlite(store) => store.designs(project).await,
            AnyStore::Postgres(store) => store.designs(project).await,
        }
    }

    async fn design(
        &self,
        project: &ProjectId,
        name: &Line,
        version: Option<u32>,
    ) -> Result<Option<KeptDesign>, ItemStoreError> {
        match self {
            AnyStore::Sqlite(store) => store.design(project, name, version).await,
            AnyStore::Postgres(store) => store.design(project, name, version).await,
        }
    }

    async fn keep_preview(
        &self,
        project: &ProjectId,
        preview: &DesignPreview,
    ) -> Result<(), ChatWriteError> {
        match self {
            AnyStore::Sqlite(store) => store.keep_preview(project, preview).await,
            AnyStore::Postgres(store) => store.keep_preview(project, preview).await,
        }
    }

    async fn previewed(&self, project: &ProjectId) -> Result<Vec<Previewed>, ItemStoreError> {
        match self {
            AnyStore::Sqlite(store) => store.previewed(project).await,
            AnyStore::Postgres(store) => store.previewed(project).await,
        }
    }

    async fn preview(
        &self,
        project: &ProjectId,
        name: &Line,
        version: u32,
    ) -> Result<Option<DesignPreview>, ItemStoreError> {
        match self {
            AnyStore::Sqlite(store) => store.preview(project, name, version).await,
            AnyStore::Postgres(store) => store.preview(project, name, version).await,
        }
    }

    async fn sign_off(
        &self,
        project: &ProjectId,
        sign_off: &SignOff,
    ) -> Result<(), ChatWriteError> {
        match self {
            AnyStore::Sqlite(store) => store.sign_off(project, sign_off).await,
            AnyStore::Postgres(store) => store.sign_off(project, sign_off).await,
        }
    }

    async fn sign_offs(&self, project: &ProjectId) -> Result<Vec<SignOff>, ItemStoreError> {
        match self {
            AnyStore::Sqlite(store) => store.sign_offs(project).await,
            AnyStore::Postgres(store) => store.sign_offs(project).await,
        }
    }

    async fn merge_gates(&self, project: &ProjectId) -> Result<Option<MergeGates>, ItemStoreError> {
        match self {
            AnyStore::Sqlite(store) => store.merge_gates(project).await,
            AnyStore::Postgres(store) => store.merge_gates(project).await,
        }
    }

    async fn change_merge_gates(
        &self,
        project: &ProjectId,
        expected: &MergeGates,
        gates: &MergeGates,
        record: &GateRecord,
    ) -> Result<(), ChatWriteError> {
        match self {
            AnyStore::Sqlite(store) => {
                store
                    .change_merge_gates(project, expected, gates, record)
                    .await
            }
            AnyStore::Postgres(store) => {
                store
                    .change_merge_gates(project, expected, gates, record)
                    .await
            }
        }
    }

    async fn suspensions(
        &self,
        project: &ProjectId,
    ) -> Result<Vec<PastSuspension>, ItemStoreError> {
        match self {
            AnyStore::Sqlite(store) => store.suspensions(project).await,
            AnyStore::Postgres(store) => store.suspensions(project).await,
        }
    }

    async fn write_suspension(
        &self,
        project: &ProjectId,
        expected: Option<&Suspension>,
        write: &SuspensionWrite,
        items: &[Change],
    ) -> Result<(), ChatWriteError> {
        match self {
            AnyStore::Sqlite(store) => {
                store
                    .write_suspension(project, expected, write, items)
                    .await
            }
            AnyStore::Postgres(store) => {
                store
                    .write_suspension(project, expected, write, items)
                    .await
            }
        }
    }

    async fn merge_gate_changes(
        &self,
        project: &ProjectId,
    ) -> Result<Vec<GateRecord>, ItemStoreError> {
        match self {
            AnyStore::Sqlite(store) => store.merge_gate_changes(project).await,
            AnyStore::Postgres(store) => store.merge_gate_changes(project).await,
        }
    }

    async fn refile_work(
        &self,
        project: &ProjectId,
        from: &WorkId,
        into: &Work,
    ) -> Result<(), ChatWriteError> {
        match self {
            AnyStore::Sqlite(store) => store.refile_work(project, from, into).await,
            AnyStore::Postgres(store) => store.refile_work(project, from, into).await,
        }
    }

    async fn join_work(
        &self,
        project: &ProjectId,
        from: &WorkId,
        into: &WorkId,
    ) -> Result<(), ChatWriteError> {
        match self {
            AnyStore::Sqlite(store) => store.join_work(project, from, into).await,
            AnyStore::Postgres(store) => store.join_work(project, from, into).await,
        }
    }

    async fn remove_work(&self, project: &ProjectId, work: &WorkId) -> Result<(), ChatWriteError> {
        match self {
            AnyStore::Sqlite(store) => store.remove_work(project, work).await,
            AnyStore::Postgres(store) => store.remove_work(project, work).await,
        }
    }

    async fn remove_project(&self, project: &ProjectId) -> Result<(), ChatWriteError> {
        match self {
            AnyStore::Sqlite(store) => store.remove_project(project).await,
            AnyStore::Postgres(store) => store.remove_project(project).await,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{AnyStore, OpenStoreError};

    #[tokio::test]
    async fn rejects_unknown_database_urls() {
        assert!(matches!(
            AnyStore::open("mysql://localhost/board").await,
            Err(OpenStoreError::UnknownScheme(_))
        ));
    }
}
