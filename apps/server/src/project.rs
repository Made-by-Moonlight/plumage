use std::sync::Arc;

use plumage_backend_app::{
    AcceptChatProposal, AddWorkWait, AerieStore, AnswerInChat, ArchiveWork, Archived, BrainStore,
    ChangeMergeGates, ChatStore, Clock, ConnectIdeas, DiscardChatProposal, DisconnectIdeas,
    IdeaStore, ItemMergeGates, ItemStore, JoinWork, KeepChatReply, KeepPreview, ListDesigns,
    ListPreviewed, ListProjects, ListSignOffs, OpenWork, OtherWork, PresenceStore, ProjectGates,
    ProjectOpen, ProjectView, ReadAerie, ReadDesign, ReadIdeas, ReadMergeGates, ReadPreview,
    ReadProject, ReadSpec, ReadWorkBrief, ReadWorkWaits, RecordAerieAct, RemoveProject, RemoveWork,
    RemoveWorkWait, Reply, ReportBuiltDifferently, RestoreWork, RewriteSpecLine, SayInProject,
    SetAerieAllowed, SetAerieLimit, SetIdeaLevel, SignOffDesign, SpecStore, StartProject,
    SuspendProject, TakeWork, UnsuspendProject, UsageStore, WorkBrief, WorkWaitStore,
    WriteSpecLine,
};
use plumage_backend_domain::{Assignee, ChatProposed, DefaultChecks, Lease};
use plumage_kernel::{AerieAct, AerieKind, AerieSwitches};
use plumage_kernel::{
    ChatFiling, ChatImage, ChatMessage, ChatProposal, CheckCommand, DecisionId, Design,
    DesignError, DesignPreview, DesignVersion, DraftItem, GateChange, GateRecord, IssueRef,
    ItemName, Line, Outcome, PICTURES_ONLY, PlumeName, Preview, PreviewFailure, Project, ProjectId,
    ProposalId, Prose, RepoName, SentItem, Settling, SignOff, Tag, TextError, Title, Work, WorkId,
    WorkIdeas, WorkRef, WorkState, WorkWait,
};
use plumage_kernel::{Gate, MergeGates};
use plumage_kernel::{Idea, IdeaHost, IdeaLevel, IdeaSource, Told, TrackerName};
use plumage_protocol::project::v1 as pb;
use plumage_protocol::project::v1::project_service_server::ProjectService;
use tonic::{Request, Response, Status};

use crate::status;
use crate::wire::{self, FieldViolation, Reader};

pub struct ProjectHandler<S, C, B> {
    store: Arc<S>,
    clock: Arc<C>,
    brain: Arc<B>,
    lease: Lease,
    default_checks: DefaultChecks,
}

impl<S, C, B> ProjectHandler<S, C, B> {
    pub fn new(
        store: Arc<S>,
        clock: Arc<C>,
        brain: Arc<B>,
        lease: Lease,
        default_checks: DefaultChecks,
    ) -> Self {
        Self {
            store,
            clock,
            brain,
            lease,
            default_checks,
        }
    }
}

fn project(project: &Project) -> pb::Project {
    pb::Project {
        id: project.id.to_string(),
        title: project.title.as_str().to_owned(),
        created_at_ms: project.created_at.get(),
        suspended: project.suspended.as_ref().map(wire::suspension),
    }
}

fn work(work: &Work) -> pb::Work {
    pb::Work {
        id: work.id.to_string(),
        project: work.project.to_string(),
        label: work.label.as_str().to_owned(),
        state: match work.state {
            WorkState::Open => pb::WorkState::Open,
            WorkState::Done => pb::WorkState::Done,
        }
        .into(),
        waiting: wire::text(work.waiting.as_ref()),
        archived: work.archived,
    }
}

fn message(message: &ChatMessage) -> pb::ChatMessage {
    pb::ChatMessage {
        work: message.work.to_string(),
        by: message.by.to_string(),
        at_ms: message.at.get(),
        text: message.text.to_string(),
        images: message.images.iter().map(image).collect(),
        told: message.told.as_ref().map(|told| pb::ToldBuilder {
            decided: told.decided.to_string(),
            told: told.told.to_string(),
        }),
    }
}

fn settling_of(reader: &mut Reader, raw: &pb::Settling) -> Option<Settling> {
    let item = reader.one("settling.item", ItemName::parse(&raw.item));
    let decided = reader.one("settling.decided", Line::parse(&raw.decided));
    let told = reader.one("settling.told", Prose::parse(&raw.told));
    let lines: Vec<Line> = raw
        .lines
        .iter()
        .filter_map(|line| reader.one("settling.lines", Line::parse(line)))
        .collect();
    Some(Settling {
        item: item?,
        decided: decided?,
        told: told?,
        lines,
    })
}

fn image(image: &ChatImage) -> pb::ChatImage {
    pb::ChatImage {
        name: image.name.as_str().to_owned(),
        media_type: image.kind.media_type().to_owned(),
        data: image.bytes.clone(),
    }
}

#[derive(Debug, thiserror::Error)]
enum DesignRefused {
    #[error("design {index} has no usable name: {source}")]
    Name { index: usize, source: TextError },
    #[error("design {name}: {source}")]
    Page { name: String, source: DesignError },
    #[error("{0}")]
    Many(DesignError),
}

fn designs(raw: &[pb::Design]) -> Result<Vec<Design>, DesignRefused> {
    let kept = raw
        .iter()
        .enumerate()
        .map(|(index, page)| {
            let name = Line::parse(&page.name).map_err(|source| DesignRefused::Name {
                index: index + 1,
                source,
            })?;
            Design::parse(&name, &page.html).map_err(|source| DesignRefused::Page {
                name: name.to_string(),
                source,
            })
        })
        .collect::<Result<Vec<_>, _>>()?;
    Design::all(kept).map_err(DesignRefused::Many)
}

fn missing(field: &'static str) -> FieldViolation {
    FieldViolation {
        field,
        problem: "it is required".to_owned(),
    }
}

fn design_preview(preview: &DesignPreview) -> pb::DesignPreview {
    pb::DesignPreview {
        name: preview.name.as_str().to_owned(),
        version: preview.version,
        preview: Some(match &preview.preview {
            Preview::Picture(picture) => pb::design_preview::Preview::Picture(image(picture)),
            Preview::Failed(failure) => {
                pb::design_preview::Preview::Failure(pb::DesignPreviewFailure {
                    reason: failure.reason.as_str().to_owned(),
                    link: failure.link.as_str().to_owned(),
                })
            }
        }),
    }
}

fn read_preview(reader: &mut Reader, sent: Option<&pb::DesignPreview>) -> Option<DesignPreview> {
    let Some(sent) = sent else {
        reader.violations.push(missing("preview"));
        return None;
    };
    let name = reader.one("preview.name", Line::parse(&sent.name));
    let preview = match &sent.preview {
        Some(pb::design_preview::Preview::Picture(picture)) => reader
            .one(
                "preview.picture",
                ChatImage::parse(&picture.name, picture.data.clone()),
            )
            .map(Preview::Picture),
        Some(pb::design_preview::Preview::Failure(failure)) => {
            let reason = reader.one("preview.failure.reason", Prose::parse(&failure.reason));
            let link = reader.one("preview.failure.link", Prose::parse(&failure.link));
            Some(Preview::Failed(PreviewFailure {
                reason: reason?,
                link: link?,
            }))
        }
        None => {
            reader.violations.push(missing("preview.picture"));
            None
        }
    };
    Some(DesignPreview {
        name: name?,
        version: sent.version,
        preview: preview?,
    })
}

fn design_version(version: &DesignVersion) -> pb::DesignVersion {
    pb::DesignVersion {
        name: version.name.as_str().to_owned(),
        version: version.version,
        by: version.by.to_string(),
        at_ms: version.at.get(),
    }
}

fn work_ref(
    reader: &mut Reader,
    field: &'static str,
    feature: Option<&pb::WorkRef>,
) -> Option<WorkRef> {
    let Some(feature) = feature else {
        return reader.one(field, Err("a feature is needed"));
    };
    let project = reader.one(field, ProjectId::parse(&feature.project));
    let work = reader.one(field, WorkId::parse(&feature.work));
    Some(WorkRef {
        project: project?,
        work: work?,
    })
}

fn pb_work_ref(feature: &WorkRef) -> pb::WorkRef {
    pb::WorkRef {
        project: feature.project.to_string(),
        work: feature.work.to_string(),
    }
}

fn named_work(named: &plumage_kernel::NamedWork) -> pb::NamedWorkRef {
    pb::NamedWorkRef {
        work: Some(pb_work_ref(&named.work)),
        label: named.label.clone(),
    }
}

fn spec_link((kind, name): (&'static str, String)) -> pb::SpecLink {
    pb::SpecLink {
        kind: kind.to_owned(),
        name,
    }
}

fn spec_wording(wording: &plumage_kernel::SpecWording) -> pb::SpecWording {
    pb::SpecWording {
        by: wording.by.to_string(),
        at_ms: wording.at.get(),
        text: wording.text.as_str().to_owned(),
        cause: Some(spec_link(wording.cause.parts())),
    }
}

fn spec_line(line: &plumage_kernel::SpecLine) -> pb::SpecLine {
    pb::SpecLine {
        id: line.id.to_string(),
        first: Some(spec_wording(&line.first)),
        rewrites: line.rewrites.iter().map(spec_wording).collect(),
    }
}

fn spec_answer(given: &plumage_kernel::Given) -> pb::SpecAnswer {
    let (by, by_agent, for_person) = match &given.giver {
        plumage_kernel::Giver::Person(person) => (person.to_string(), false, String::new()),
        plumage_kernel::Giver::Agent { plume, for_person } => (
            plume.to_string(),
            true,
            for_person
                .as_ref()
                .map(ToString::to_string)
                .unwrap_or_default(),
        ),
    };
    pb::SpecAnswer {
        question: given.question.to_string(),
        by,
        by_agent,
        for_person,
        at_ms: given.at.get(),
        text: given.text.as_str().to_owned(),
    }
}

fn spec_built(built: &plumage_kernel::BuiltDifferently) -> pb::SpecBuiltDifferently {
    pb::SpecBuiltDifferently {
        line: built.line.to_string(),
        item: built.item.to_string(),
        by: built.by.to_string(),
        at_ms: built.at.get(),
        how: built.how.as_str().to_owned(),
        settled: Some(spec_link(built.settled.parts())),
    }
}

fn spec_cause(
    reader: &mut Reader,
    cause: Option<&pb::SpecLink>,
) -> Option<plumage_kernel::SpecCause> {
    let Some(cause) = cause else {
        return reader.one("cause", Err("a spec line needs its cause"));
    };
    reader.one(
        "cause",
        plumage_kernel::SpecCause::from_parts(&cause.kind, &cause.name),
    )
}

fn spec_settlement(
    reader: &mut Reader,
    settled: Option<&pb::SpecLink>,
) -> Option<plumage_kernel::Settlement> {
    let Some(settled) = settled else {
        return reader.one(
            "settled",
            Err("what was built differently needs its settlement"),
        );
    };
    reader.one(
        "settled",
        plumage_kernel::Settlement::from_parts(&settled.kind, &settled.name),
    )
}

fn design_sign_off(sign_off: &SignOff) -> pb::DesignSignOff {
    pb::DesignSignOff {
        name: sign_off.name.as_str().to_owned(),
        version: sign_off.version,
        by: sign_off.by.to_string(),
        at_ms: sign_off.at.get(),
    }
}

fn aerie_slugs(switches: &AerieSwitches) -> Vec<String> {
    switches
        .off()
        .iter()
        .map(|kind| kind.slug().to_owned())
        .collect()
}

fn aerie_act_message(act: &AerieAct) -> pb::AerieAct {
    pb::AerieAct {
        kind: act.kind.slug().to_owned(),
        at_ms: act.at.get(),
        woken_by: act.woken_by.as_str().to_owned(),
        did: act.did.as_str().to_owned(),
        why: act.why.as_str().to_owned(),
    }
}

fn aerie_kind(reader: &mut Reader, field: &'static str, slug: &str) -> Option<AerieKind> {
    reader.one(
        field,
        AerieKind::from_slug(slug).ok_or("is not a kind of what Aerie does by itself"),
    )
}

fn gate_slugs(gates: &MergeGates) -> Vec<String> {
    gates.gates().iter().map(Gate::text).collect()
}

fn gate_record(record: &GateRecord) -> pb::GateChangeRecord {
    pb::GateChangeRecord {
        by: record.by.to_string(),
        at_ms: record.at.get(),
        what: record.what.as_str().to_owned(),
    }
}

fn gate_change(reader: &mut Reader, request: &pb::ChangeMergeGatesRequest) -> Option<GateChange> {
    let place = match usize::try_from(request.place) {
        Ok(place) if place > 0 => Some(place),
        Ok(_) | Err(_) => None,
    };
    match pb::change_merge_gates_request::Operation::try_from(request.operation) {
        Ok(pb::change_merge_gates_request::Operation::Add) => {
            let gate = reader.one("gate", Gate::parse(&request.gate))?;
            Some(GateChange::Add { gate, place })
        }
        Ok(pb::change_merge_gates_request::Operation::Set) => {
            let gate = reader.one("gate", Gate::parse(&request.gate))?;
            Some(GateChange::Set(gate))
        }
        Ok(pb::change_merge_gates_request::Operation::Remove) => {
            Some(GateChange::Remove(reader.gate("gate", &request.gate)?))
        }
        Ok(pb::change_merge_gates_request::Operation::Move) => {
            let gate = reader.gate("gate", &request.gate)?;
            let place = reader.one("place", place.ok_or("a move needs the place to move to"))?;
            Some(GateChange::Move { gate, place })
        }
        Ok(pb::change_merge_gates_request::Operation::Unspecified) | Err(_) => {
            reader.one::<(), _>("operation", Err("is not add, set, remove or move"));
            None
        }
    }
}

fn gates_response(gates: &ProjectGates) -> (Vec<String>, Vec<pb::GateChangeRecord>) {
    (
        gate_slugs(&gates.gates),
        gates.changes.iter().map(gate_record).collect(),
    )
}

fn say(text: &str, pictures: usize) -> Result<Prose, TextError> {
    match Prose::parse(text) {
        Err(TextError::Blank) if pictures > 0 => Prose::parse(PICTURES_ONLY),
        said => said,
    }
}

fn open_work(open: &OpenWork) -> pb::OpenWork {
    pb::OpenWork {
        work: Some(work(&open.work)),
        questions: open.asked.iter().map(wire::asked).collect(),
        replies: open.replies,
        latest_reply: open.latest_reply.as_ref().map(message),
        designer: wire::text(open.designer.as_ref()),
        awaiting_sign_off: open.awaiting_sign_off.iter().map(design_version).collect(),
    }
}

fn view(view: &ProjectView) -> pb::ReadProjectResponse {
    pb::ReadProjectResponse {
        now_ms: view.now.get(),
        project: Some(project(&view.project)),
        open: view.open.iter().map(open_work).collect(),
        messages: view.messages.iter().map(message).collect(),
        ideas: view.ideas.iter().map(ideas).collect(),
    }
}

fn chat_draft(draft: &DraftItem) -> pb::ChatDraft {
    pb::ChatDraft {
        name: draft.name.to_string(),
        title: draft.title.as_str().to_owned(),
        decision: draft.decision.to_string(),
        tags: wire::texts(&draft.tags),
        outcome: draft.outcome.to_string(),
        why: wire::text(draft.why.as_ref()),
        repo: wire::text(draft.repo.as_ref()),
        checks: wire::texts(&draft.checks),
        paths: wire::texts(&draft.paths),
        out_of_scope: wire::texts(&draft.out_of_scope),
        judge: wire::texts(&draft.judge),
        needs: wire::texts(&draft.needs),
        reads: wire::texts(&draft.reads),
        issues: wire::texts(&draft.issues),
        priority: draft.priority,
    }
}

fn sent_draft(sent: &SentItem) -> pb::SentDraft {
    pb::SentDraft {
        draft: Some(chat_draft(&sent.draft)),
        by: sent.by.to_string(),
        at_ms: sent.at.get(),
    }
}

fn chat_proposal(proposal: &ChatProposal) -> pb::ChatProposal {
    let handled = proposal.handled.as_ref();
    pb::ChatProposal {
        id: proposal.id.to_string(),
        by: proposal.by.to_string(),
        at_ms: proposal.at.get(),
        ruling: proposal.ruling.as_ref().map(wire::ruling),
        drafts: proposal.drafts.iter().map(chat_draft).collect(),
        handled_by: handled.map_or_else(Default::default, |it| it.by.to_string()),
        handled_at_ms: handled.map_or_else(Default::default, |it| it.at.get()),
        accepted: handled.is_some_and(|it| it.accepted),
    }
}

fn ideas(ideas: &WorkIdeas) -> pb::WorkIdeas {
    pb::WorkIdeas {
        work: ideas.work.to_string(),
        decisions: ideas.decisions.iter().map(wire::decision).collect(),
        proposals: ideas.proposals.iter().map(chat_proposal).collect(),
        sent: ideas.sent.iter().map(sent_draft).collect(),
    }
}

fn proposed_draft(
    reader: &mut Reader,
    raw: &pb::ChatDraft,
    work: &WorkId,
    has_ruling: bool,
) -> Option<DraftItem> {
    let name = reader.one("drafts.name", ItemName::parse(&raw.name));
    let title = reader.one("drafts.title", Title::parse(&raw.title));
    let decision = if has_ruling && raw.decision.is_empty() {
        Some(DecisionId::of(work, 1))
    } else {
        reader.one("drafts.decision", DecisionId::parse(&raw.decision))
    };
    let tags = reader.many("drafts.tags", &raw.tags, Tag::parse);
    let outcome = reader.one("drafts.outcome", Outcome::parse(&raw.outcome));
    let why = reader.optional("drafts.why", &raw.why, Prose::parse);
    let repo = reader.optional("drafts.repo", &raw.repo, RepoName::parse);
    let checks = reader.many("drafts.checks", &raw.checks, CheckCommand::parse);
    let paths = reader.many("drafts.paths", &raw.paths, Line::parse);
    let out_of_scope = reader.many("drafts.out_of_scope", &raw.out_of_scope, Line::parse);
    let judge = reader.many("drafts.judge", &raw.judge, Line::parse);
    let needs = reader.many("drafts.needs", &raw.needs, ItemName::parse);
    let reads = reader.many("drafts.reads", &raw.reads, RepoName::parse);
    let issues = reader.many("drafts.issues", &raw.issues, IssueRef::parse);
    Some(DraftItem {
        name: name?,
        title: title?,
        decision: decision?,
        tags,
        outcome: outcome?,
        why,
        repo,
        checks,
        paths,
        out_of_scope,
        judge,
        reads,
        needs,
        issues,
        priority: raw.priority,
    })
}

fn project_open(listed: &ProjectOpen) -> pb::ProjectOpen {
    pb::ProjectOpen {
        project: Some(project(&listed.project)),
        open: listed.open.iter().map(open_work).collect(),
    }
}

fn other_work(other: &OtherWork) -> pb::OtherWork {
    pb::OtherWork {
        id: other.id.to_string(),
        label: other.label.as_str().to_owned(),
    }
}

fn brief(brief: &WorkBrief) -> pb::WorkBrief {
    pb::WorkBrief {
        project: Some(project(&brief.project)),
        work: Some(work(&brief.work)),
        decisions: brief.decisions.iter().map(wire::decision).collect(),
        messages: brief.messages.iter().map(message).collect(),
        items: brief.items.iter().map(crate::brain::feature_item).collect(),
        questions: brief.questions.iter().map(wire::question).collect(),
        others: brief.others.iter().map(other_work).collect(),
    }
}

fn invalid(reader: &Reader) -> Status {
    status::invalid(&reader.violations)
}

#[tonic::async_trait]
impl<S, C, B> ProjectService for ProjectHandler<S, C, B>
where
    S: AerieStore
        + ChatStore
        + IdeaStore
        + ItemStore
        + PresenceStore
        + SpecStore
        + UsageStore
        + WorkWaitStore
        + 'static,
    C: Clock + 'static,
    B: BrainStore + 'static,
{
    async fn list_projects(
        &self,
        request: Request<pb::ListProjectsRequest>,
    ) -> Result<Response<pb::ListProjectsResponse>, Status> {
        let listed = ListProjects {
            store: &*self.store,
            clock: &*self.clock,
        }
        .run(request.get_ref().archived)
        .await
        .map_err(|error| status::list_projects(&error))?;
        Ok(Response::new(pb::ListProjectsResponse {
            now_ms: listed.now.get(),
            projects: listed.projects.iter().map(project_open).collect(),
        }))
    }

    async fn start_project(
        &self,
        request: Request<pb::StartProjectRequest>,
    ) -> Result<Response<pb::StartProjectResponse>, Status> {
        let mut reader = Reader::default();
        let title = reader.one("title", Title::parse(&request.get_ref().title));
        let Some(title) = title else {
            return Err(invalid(&reader));
        };
        let started = StartProject {
            store: &*self.store,
            clock: &*self.clock,
        }
        .run(&title)
        .await
        .map_err(|error| status::start_project(&error))?;
        Ok(Response::new(pb::StartProjectResponse {
            project: Some(project(&started)),
        }))
    }

    async fn read_project(
        &self,
        request: Request<pb::ReadProjectRequest>,
    ) -> Result<Response<pb::ReadProjectResponse>, Status> {
        let request = request.get_ref();
        let mut reader = Reader::default();
        let id = reader.one("project", ProjectId::parse(&request.project));
        let only = request
            .work
            .as_deref()
            .and_then(|raw| reader.one("work", WorkId::parse(raw)));
        let Some(id) = id else {
            return Err(invalid(&reader));
        };
        if !reader.violations.is_empty() {
            return Err(invalid(&reader));
        }
        let read = ReadProject {
            store: &*self.store,
            clock: &*self.clock,
        }
        .run(&id, only.as_ref(), request.archived)
        .await
        .map_err(|error| status::read_project(&error))?;
        Ok(Response::new(view(&read)))
    }

    async fn say_in_project(
        &self,
        request: Request<pb::SayInProjectRequest>,
    ) -> Result<Response<pb::SayInProjectResponse>, Status> {
        let request = request.get_ref();
        let mut reader = Reader::default();
        let id = reader.one("project", ProjectId::parse(&request.project));
        let on = reader.optional("work", &request.work, WorkId::parse);
        let by = reader.one("by", PlumeName::parse(&request.by));
        let images: Vec<ChatImage> = request
            .images
            .iter()
            .filter_map(|picture| {
                reader.one(
                    "images",
                    ChatImage::parse(&picture.name, picture.data.clone()),
                )
            })
            .collect();
        let images = reader.one("images", ChatImage::all(images));
        let said = reader.one("text", say(&request.text, request.images.len()));
        let (Some(id), Some(by), Some(said), Some(images)) = (id, by, said, images) else {
            return Err(invalid(&reader));
        };
        if !reader.violations.is_empty() {
            return Err(invalid(&reader));
        }
        let filed = SayInProject {
            store: &*self.store,
            clock: &*self.clock,
        }
        .run(&id, on.as_ref(), &by, &said, images)
        .await
        .map_err(|error| status::say_in_project(&error))?;
        SignOffDesign {
            store: &*self.store,
            clock: &*self.clock,
        }
        .run_words(&id, &by, said.as_str())
        .await
        .map_err(|error| status::sign_off_design(&error))?;
        Ok(Response::new(pb::SayInProjectResponse {
            message: Some(message(&filed)),
        }))
    }

    async fn archive_work(
        &self,
        request: Request<pb::ArchiveWorkRequest>,
    ) -> Result<Response<pb::ArchiveWorkResponse>, Status> {
        let request = request.get_ref();
        let mut reader = Reader::default();
        let id = reader.one("project", ProjectId::parse(&request.project));
        let work: Vec<WorkId> = request
            .work
            .iter()
            .filter_map(|raw| reader.one("work", WorkId::parse(raw)))
            .collect();
        let Some(id) = id else {
            return Err(invalid(&reader));
        };
        if !reader.violations.is_empty() {
            return Err(invalid(&reader));
        }
        let archived = ArchiveWork {
            store: &*self.store,
        }
        .run(&id, &work, request.anyway)
        .await
        .map_err(|error| status::archive_work(&error))?;
        let waiting = match archived {
            Archived::Done => Vec::new(),
            Archived::Waiting(waiting) => waiting.iter().map(ToString::to_string).collect(),
        };
        Ok(Response::new(pb::ArchiveWorkResponse { waiting }))
    }

    async fn join_work(
        &self,
        request: Request<pb::JoinWorkRequest>,
    ) -> Result<Response<pb::JoinWorkResponse>, Status> {
        let request = request.get_ref();
        let mut reader = Reader::default();
        let project = reader.one("project", ProjectId::parse(&request.project));
        let from = reader.one("from", WorkId::parse(&request.from));
        let into = reader.one("into", WorkId::parse(&request.into));
        let (Some(project), Some(from), Some(into)) = (project, from, into) else {
            return Err(invalid(&reader));
        };
        JoinWork {
            store: &*self.store,
        }
        .run(&project, &from, &into)
        .await
        .map_err(|error| status::join_work(&error))?;
        Ok(Response::new(pb::JoinWorkResponse {}))
    }

    async fn restore_work(
        &self,
        request: Request<pb::RestoreWorkRequest>,
    ) -> Result<Response<pb::RestoreWorkResponse>, Status> {
        let request = request.get_ref();
        let mut reader = Reader::default();
        let id = reader.one("project", ProjectId::parse(&request.project));
        let work: Vec<WorkId> = request
            .work
            .iter()
            .filter_map(|raw| reader.one("work", WorkId::parse(raw)))
            .collect();
        let Some(id) = id else {
            return Err(invalid(&reader));
        };
        if !reader.violations.is_empty() {
            return Err(invalid(&reader));
        }
        RestoreWork {
            store: &*self.store,
        }
        .run(&id, &work)
        .await
        .map_err(|error| status::restore_work(&error))?;
        Ok(Response::new(pb::RestoreWorkResponse {}))
    }

    async fn remove_work(
        &self,
        request: Request<pb::RemoveWorkRequest>,
    ) -> Result<Response<pb::RemoveWorkResponse>, Status> {
        let request = request.get_ref();
        let mut reader = Reader::default();
        let id = reader.one("project", ProjectId::parse(&request.project));
        let on = reader.one("work", WorkId::parse(&request.work));
        let (Some(id), Some(on)) = (id, on) else {
            return Err(invalid(&reader));
        };
        RemoveWork {
            store: &*self.store,
            brain: &*self.brain,
        }
        .run(&id, &on)
        .await
        .map_err(|error| status::remove_project(&error))?;
        Ok(Response::new(pb::RemoveWorkResponse {}))
    }

    async fn remove_project(
        &self,
        request: Request<pb::RemoveProjectRequest>,
    ) -> Result<Response<pb::RemoveProjectResponse>, Status> {
        let request = request.get_ref();
        let mut reader = Reader::default();
        let id = reader.one("project", ProjectId::parse(&request.project));
        let Some(id) = id else {
            return Err(invalid(&reader));
        };
        RemoveProject {
            store: &*self.store,
            brain: &*self.brain,
        }
        .run(&id)
        .await
        .map_err(|error| status::remove_project(&error))?;
        Ok(Response::new(pb::RemoveProjectResponse {}))
    }

    async fn take_chat_reply(
        &self,
        request: Request<pb::TakeChatReplyRequest>,
    ) -> Result<Response<pb::TakeChatReplyResponse>, Status> {
        let request = request.get_ref();
        let mut reader = Reader::default();
        let plume = reader.one("plume", PlumeName::parse(&request.plume));
        let repos = reader.many("repos", &request.repos, RepoName::parse);
        let tags = reader.many("tags", &request.tags, Tag::parse);
        let craft = reader.craft(request.craft.as_ref());
        let Some(plume) = plume.filter(|_| reader.violations.is_empty()) else {
            return Err(invalid(&reader));
        };
        let designer = Assignee {
            plume,
            repos,
            tags,
            explains_questions: false,
            craft,
        };
        let taken = TakeWork {
            store: &*self.store,
            clock: &*self.clock,
            lease: &self.lease,
        }
        .run(&designer)
        .await
        .map_err(|error| status::take_chat_reply(&error))?;
        Ok(Response::new(pb::TakeChatReplyResponse {
            brief: taken.as_ref().map(brief),
        }))
    }

    async fn keep_chat_reply(
        &self,
        request: Request<pb::KeepChatReplyRequest>,
    ) -> Result<Response<pb::KeepChatReplyResponse>, Status> {
        let request = request.get_ref();
        let mut reader = Reader::default();
        let id = reader.one("project", ProjectId::parse(&request.project));
        let on = reader.one("work", WorkId::parse(&request.work));
        let plume = reader.one("plume", PlumeName::parse(&request.plume));
        let (Some(id), Some(on), Some(plume)) = (id, on, plume) else {
            return Err(invalid(&reader));
        };
        KeepChatReply {
            store: &*self.store,
            clock: &*self.clock,
            lease: &self.lease,
        }
        .run(&plume, &id, &on, request.let_go)
        .await
        .map_err(|error| status::keep_chat_reply(&error))?;
        Ok(Response::new(pb::KeepChatReplyResponse {}))
    }

    async fn answer_chat_reply(
        &self,
        request: Request<pb::AnswerChatReplyRequest>,
    ) -> Result<Response<pb::AnswerChatReplyResponse>, Status> {
        let request = request.get_ref();
        let mut reader = Reader::default();
        let id = reader.one("project", ProjectId::parse(&request.project));
        let on = reader.one("work", WorkId::parse(&request.work));
        let plume = reader.one("plume", PlumeName::parse(&request.plume));
        let text = reader.one("text", Prose::parse(&request.text));
        let filing = match &request.file_under {
            Some(pb::answer_chat_reply_request::FileUnder::NewWork(label)) => reader
                .one("new_work", Title::parse(label))
                .map(ChatFiling::New),
            None => None,
        };
        let ruling = request
            .ruling
            .as_ref()
            .and_then(|raw| reader.ruling(Some(raw)));
        let pages = reader.one("designs", designs(&request.designs));
        let settling = request
            .settling
            .as_ref()
            .and_then(|raw| settling_of(&mut reader, raw));
        let (Some(id), Some(on), Some(plume), Some(text), Some(pages)) =
            (id, on, plume, text, pages)
        else {
            return Err(invalid(&reader));
        };
        let has_ruling = request.ruling.is_some();
        let drafts: Vec<DraftItem> = request
            .drafts
            .iter()
            .filter_map(|raw| proposed_draft(&mut reader, raw, &on, has_ruling))
            .collect();
        if !reader.violations.is_empty() {
            return Err(invalid(&reader));
        }
        let proposed = ChatProposed { ruling, drafts };
        let reply = Reply {
            text: &text,
            filing: filing.as_ref(),
            proposed: Some(&proposed),
            designs: pages,
            settling: settling.as_ref(),
        };
        let answered = AnswerInChat {
            store: &*self.store,
            clock: &*self.clock,
        }
        .run_reply(&plume, &id, &on, &reply)
        .await
        .map_err(|error| status::answer_chat_reply(&error))?;
        Ok(Response::new(pb::AnswerChatReplyResponse {
            message: Some(message(&answered.message)),
            designs: answered.designs.iter().map(design_version).collect(),
        }))
    }

    async fn list_designs(
        &self,
        request: Request<pb::ListDesignsRequest>,
    ) -> Result<Response<pb::ListDesignsResponse>, Status> {
        let mut reader = Reader::default();
        let id = reader.one("project", ProjectId::parse(&request.get_ref().project));
        let Some(id) = id else {
            return Err(invalid(&reader));
        };
        let listed = ListDesigns {
            store: &*self.store,
        }
        .run(&id)
        .await
        .map_err(|error| status::list_designs(&error))?;
        Ok(Response::new(pb::ListDesignsResponse {
            designs: listed.iter().map(design_version).collect(),
        }))
    }

    async fn read_design(
        &self,
        request: Request<pb::ReadDesignRequest>,
    ) -> Result<Response<pb::ReadDesignResponse>, Status> {
        let request = request.get_ref();
        let mut reader = Reader::default();
        let id = reader.one("project", ProjectId::parse(&request.project));
        let name = reader.one("name", Line::parse(&request.name));
        let (Some(id), Some(name)) = (id, name) else {
            return Err(invalid(&reader));
        };
        let version = (request.version != 0).then_some(request.version);
        let kept = ReadDesign {
            store: &*self.store,
        }
        .run(&id, &name, version)
        .await
        .map_err(|error| status::read_design(&error))?;
        Ok(Response::new(pb::ReadDesignResponse {
            design: Some(design_version(&kept.version)),
            html: kept.html,
        }))
    }

    async fn keep_design_preview(
        &self,
        request: Request<pb::KeepDesignPreviewRequest>,
    ) -> Result<Response<pb::KeepDesignPreviewResponse>, Status> {
        let request = request.get_ref();
        let mut reader = Reader::default();
        let id = reader.one("project", ProjectId::parse(&request.project));
        let preview = read_preview(&mut reader, request.preview.as_ref());
        let (Some(id), Some(preview)) = (id, preview) else {
            return Err(invalid(&reader));
        };
        KeepPreview {
            store: &*self.store,
        }
        .run(&id, &preview)
        .await
        .map_err(|error| status::keep_preview(&error))?;
        Ok(Response::new(pb::KeepDesignPreviewResponse {}))
    }

    async fn list_previewed_designs(
        &self,
        request: Request<pb::ListPreviewedDesignsRequest>,
    ) -> Result<Response<pb::ListPreviewedDesignsResponse>, Status> {
        let mut reader = Reader::default();
        let id = reader.one("project", ProjectId::parse(&request.get_ref().project));
        let Some(id) = id else {
            return Err(invalid(&reader));
        };
        let listed = ListPreviewed {
            store: &*self.store,
        }
        .run(&id)
        .await
        .map_err(|error| status::list_previewed(&error))?;
        Ok(Response::new(pb::ListPreviewedDesignsResponse {
            designs: listed
                .iter()
                .map(|previewed| pb::DesignVersion {
                    name: previewed.name.as_str().to_owned(),
                    version: previewed.version,
                    by: String::new(),
                    at_ms: 0,
                })
                .collect(),
        }))
    }

    async fn read_design_preview(
        &self,
        request: Request<pb::ReadDesignPreviewRequest>,
    ) -> Result<Response<pb::ReadDesignPreviewResponse>, Status> {
        let request = request.get_ref();
        let mut reader = Reader::default();
        let id = reader.one("project", ProjectId::parse(&request.project));
        let name = reader.one("name", Line::parse(&request.name));
        let (Some(id), Some(name)) = (id, name) else {
            return Err(invalid(&reader));
        };
        let kept = ReadPreview {
            store: &*self.store,
        }
        .run(&id, &name, request.version)
        .await
        .map_err(|error| status::read_preview(&error))?;
        Ok(Response::new(pb::ReadDesignPreviewResponse {
            preview: Some(design_preview(&kept)),
        }))
    }

    async fn sign_off_design(
        &self,
        request: Request<pb::SignOffDesignRequest>,
    ) -> Result<Response<pb::SignOffDesignResponse>, Status> {
        let request = request.get_ref();
        let mut reader = Reader::default();
        let id = reader.one("project", ProjectId::parse(&request.project));
        let name = reader.one("name", Line::parse(&request.name));
        let by = reader.one("by", PlumeName::parse(&request.by));
        let (Some(id), Some(name), Some(by)) = (id, name, by) else {
            return Err(invalid(&reader));
        };
        let version = (request.version != 0).then_some(request.version);
        let signed = SignOffDesign {
            store: &*self.store,
            clock: &*self.clock,
        }
        .run(&id, &name, version, &by)
        .await
        .map_err(|error| status::sign_off_design(&error))?;
        Ok(Response::new(pb::SignOffDesignResponse {
            sign_off: Some(design_sign_off(&signed)),
        }))
    }

    async fn add_work_wait(
        &self,
        request: Request<pb::AddWorkWaitRequest>,
    ) -> Result<Response<pb::AddWorkWaitResponse>, Status> {
        let request = request.get_ref();
        let mut reader = Reader::default();
        let work = work_ref(&mut reader, "work", request.work.as_ref());
        let needs = work_ref(&mut reader, "needs", request.needs.as_ref());
        let (Some(work), Some(needs)) = (work, needs) else {
            return Err(invalid(&reader));
        };
        AddWorkWait {
            store: &*self.store,
        }
        .run(&WorkWait { work, needs })
        .await
        .map_err(|error| status::add_work_wait(&error))?;
        Ok(Response::new(pb::AddWorkWaitResponse {}))
    }

    async fn remove_work_wait(
        &self,
        request: Request<pb::RemoveWorkWaitRequest>,
    ) -> Result<Response<pb::RemoveWorkWaitResponse>, Status> {
        let request = request.get_ref();
        let mut reader = Reader::default();
        let work = work_ref(&mut reader, "work", request.work.as_ref());
        let needs = work_ref(&mut reader, "needs", request.needs.as_ref());
        let (Some(work), Some(needs)) = (work, needs) else {
            return Err(invalid(&reader));
        };
        RemoveWorkWait {
            store: &*self.store,
        }
        .run(&WorkWait { work, needs })
        .await
        .map_err(|error| status::remove_work_wait(&error))?;
        Ok(Response::new(pb::RemoveWorkWaitResponse {}))
    }

    async fn read_work_waits(
        &self,
        request: Request<pb::ReadWorkWaitsRequest>,
    ) -> Result<Response<pb::ReadWorkWaitsResponse>, Status> {
        let request = request.get_ref();
        let mut reader = Reader::default();
        let Some(work) = work_ref(&mut reader, "work", request.work.as_ref()) else {
            return Err(invalid(&reader));
        };
        let waits = ReadWorkWaits {
            store: &*self.store,
        }
        .run(&work)
        .await
        .map_err(|error| status::read_work_waits(&error))?;
        Ok(Response::new(pb::ReadWorkWaitsResponse {
            needs: waits.needs.iter().map(named_work).collect(),
            needed_by: waits.needed_by.iter().map(named_work).collect(),
        }))
    }

    async fn write_spec_line(
        &self,
        request: Request<pb::WriteSpecLineRequest>,
    ) -> Result<Response<pb::WriteSpecLineResponse>, Status> {
        let request = request.get_ref();
        let mut reader = Reader::default();
        let id = reader.one("project", ProjectId::parse(&request.project));
        let work = reader.one("work", WorkId::parse(&request.work));
        let by = reader.one("by", PlumeName::parse(&request.by));
        let text = reader.one("text", Line::parse(&request.text));
        let cause = spec_cause(&mut reader, request.cause.as_ref());
        let (Some(id), Some(work), Some(by), Some(text), Some(cause)) = (id, work, by, text, cause)
        else {
            return Err(invalid(&reader));
        };
        let line = WriteSpecLine {
            store: &*self.store,
            clock: &*self.clock,
        }
        .run(&id, &work, &by, &text, &cause)
        .await
        .map_err(|error| status::write_spec_line(&error))?;
        Ok(Response::new(pb::WriteSpecLineResponse {
            line: Some(spec_line(&line)),
        }))
    }

    async fn rewrite_spec_line(
        &self,
        request: Request<pb::RewriteSpecLineRequest>,
    ) -> Result<Response<pb::RewriteSpecLineResponse>, Status> {
        let request = request.get_ref();
        let mut reader = Reader::default();
        let id = reader.one("project", ProjectId::parse(&request.project));
        let line = reader.one("line", plumage_kernel::SpecLineId::parse(&request.line));
        let by = reader.one("by", PlumeName::parse(&request.by));
        let text = reader.one("text", Line::parse(&request.text));
        let cause = spec_cause(&mut reader, request.cause.as_ref());
        let (Some(id), Some(line), Some(by), Some(text), Some(cause)) = (id, line, by, text, cause)
        else {
            return Err(invalid(&reader));
        };
        let rewritten = RewriteSpecLine {
            store: &*self.store,
            clock: &*self.clock,
        }
        .run(&id, &line, &by, &text, &cause)
        .await
        .map_err(|error| status::rewrite_spec_line(&error))?;
        Ok(Response::new(pb::RewriteSpecLineResponse {
            line: Some(spec_line(&rewritten)),
        }))
    }

    async fn read_spec(
        &self,
        request: Request<pb::ReadSpecRequest>,
    ) -> Result<Response<pb::ReadSpecResponse>, Status> {
        let request = request.get_ref();
        let mut reader = Reader::default();
        let id = reader.one("project", ProjectId::parse(&request.project));
        let work = reader.one("work", WorkId::parse(&request.work));
        let (Some(id), Some(work)) = (id, work) else {
            return Err(invalid(&reader));
        };
        let spec = ReadSpec {
            store: &*self.store,
        }
        .run(&id, &work)
        .await
        .map_err(|error| status::read_spec(&error))?;
        Ok(Response::new(pb::ReadSpecResponse {
            lines: spec.lines.iter().map(spec_line).collect(),
            answers: spec.answers.iter().map(spec_answer).collect(),
            built_differently: spec.built_differently.iter().map(spec_built).collect(),
        }))
    }

    async fn report_built_differently(
        &self,
        request: Request<pb::ReportBuiltDifferentlyRequest>,
    ) -> Result<Response<pb::ReportBuiltDifferentlyResponse>, Status> {
        let request = request.get_ref();
        let mut reader = Reader::default();
        let id = reader.one("project", ProjectId::parse(&request.project));
        let item = reader.one("item", ItemName::parse(&request.item));
        let by = reader.one("by", PlumeName::parse(&request.by));
        let line = reader.one("line", plumage_kernel::SpecLineId::parse(&request.line));
        let how = reader.one("how", Line::parse(&request.how));
        let settled = spec_settlement(&mut reader, request.settled.as_ref());
        let (Some(id), Some(item), Some(by), Some(line), Some(how), Some(settled)) =
            (id, item, by, line, how, settled)
        else {
            return Err(invalid(&reader));
        };
        let kept = ReportBuiltDifferently {
            store: &*self.store,
            clock: &*self.clock,
        }
        .run(&id, &item, &by, &line, &how, &settled)
        .await
        .map_err(|error| status::report_built_differently(&error))?;
        Ok(Response::new(pb::ReportBuiltDifferentlyResponse {
            built_differently: Some(spec_built(&kept)),
        }))
    }

    async fn list_design_sign_offs(
        &self,
        request: Request<pb::ListDesignSignOffsRequest>,
    ) -> Result<Response<pb::ListDesignSignOffsResponse>, Status> {
        let mut reader = Reader::default();
        let id = reader.one("project", ProjectId::parse(&request.get_ref().project));
        let Some(id) = id else {
            return Err(invalid(&reader));
        };
        let listed = ListSignOffs {
            store: &*self.store,
        }
        .run(&id)
        .await
        .map_err(|error| status::list_sign_offs(&error))?;
        Ok(Response::new(pb::ListDesignSignOffsResponse {
            sign_offs: listed.iter().map(design_sign_off).collect(),
        }))
    }

    async fn list_merge_gates(
        &self,
        request: Request<pb::ListMergeGatesRequest>,
    ) -> Result<Response<pb::ListMergeGatesResponse>, Status> {
        let mut reader = Reader::default();
        let id = reader.one("project", ProjectId::parse(&request.get_ref().project));
        let Some(id) = id else {
            return Err(invalid(&reader));
        };
        let read = ReadMergeGates {
            store: &*self.store,
        }
        .run(&id)
        .await
        .map_err(|error| status::read_merge_gates(&error))?;
        let (listed, records) = gates_response(&read);
        Ok(Response::new(pb::ListMergeGatesResponse {
            gates: listed,
            changes: records,
        }))
    }

    async fn change_merge_gates(
        &self,
        request: Request<pb::ChangeMergeGatesRequest>,
    ) -> Result<Response<pb::ChangeMergeGatesResponse>, Status> {
        let request = request.get_ref();
        let mut reader = Reader::default();
        let id = reader.one("project", ProjectId::parse(&request.project));
        let by = reader.one("by", PlumeName::parse(&request.by));
        let change = gate_change(&mut reader, request);
        let (Some(id), Some(by), Some(change)) = (id, by, change) else {
            return Err(invalid(&reader));
        };
        let changed = ChangeMergeGates {
            store: &*self.store,
            clock: &*self.clock,
        }
        .run(&id, change, &by)
        .await
        .map_err(|error| status::change_merge_gates(&error))?;
        let (listed, records) = gates_response(&changed);
        Ok(Response::new(pb::ChangeMergeGatesResponse {
            gates: listed,
            changes: records,
        }))
    }

    async fn read_aerie(
        &self,
        request: Request<pb::ReadAerieRequest>,
    ) -> Result<Response<pb::ReadAerieResponse>, Status> {
        let mut reader = Reader::default();
        let id = reader.one("project", ProjectId::parse(&request.get_ref().project));
        let Some(id) = id else {
            return Err(invalid(&reader));
        };
        let look = ReadAerie {
            store: &*self.store,
        }
        .run(&id)
        .await
        .map_err(|error| status::read_aerie(&error))?;
        Ok(Response::new(pb::ReadAerieResponse {
            acts: look.acts.iter().map(aerie_act_message).collect(),
            turned_off: aerie_slugs(&look.switches),
        }))
    }

    async fn set_aerie_allowed(
        &self,
        request: Request<pb::SetAerieAllowedRequest>,
    ) -> Result<Response<pb::SetAerieAllowedResponse>, Status> {
        let request = request.get_ref();
        let mut reader = Reader::default();
        let id = reader.one("project", ProjectId::parse(&request.project));
        let by = reader.one("by", PlumeName::parse(&request.by));
        let kind = aerie_kind(&mut reader, "kind", &request.kind);
        let (Some(id), Some(by), Some(kind)) = (id, by, kind) else {
            return Err(invalid(&reader));
        };
        let switches = SetAerieAllowed {
            store: &*self.store,
        }
        .run(&id, kind, request.allowed, &by)
        .await
        .map_err(|error| status::set_aerie_allowed(&error))?;
        Ok(Response::new(pb::SetAerieAllowedResponse {
            turned_off: aerie_slugs(&switches),
        }))
    }

    async fn set_aerie_limit(
        &self,
        request: Request<pb::SetAerieLimitRequest>,
    ) -> Result<Response<pb::SetAerieLimitResponse>, Status> {
        let request = request.get_ref();
        let mut reader = Reader::default();
        let id = reader.one("project", ProjectId::parse(&request.project));
        let by = reader.one("by", PlumeName::parse(&request.by));
        let (Some(id), Some(by)) = (id, by) else {
            return Err(invalid(&reader));
        };
        let wakes_a_day = SetAerieLimit {
            store: &*self.store,
        }
        .run(&id, request.wakes_a_day, &by)
        .await
        .map_err(|error| status::set_aerie_limit(&error))?;
        Ok(Response::new(pb::SetAerieLimitResponse { wakes_a_day }))
    }

    async fn record_aerie_act(
        &self,
        request: Request<pb::RecordAerieActRequest>,
    ) -> Result<Response<pb::RecordAerieActResponse>, Status> {
        let request = request.get_ref();
        let mut reader = Reader::default();
        let id = reader.one("project", ProjectId::parse(&request.project));
        let sent = reader.one("act", request.act.as_ref().ok_or("is missing"));
        let act = sent.and_then(|sent| {
            let kind = aerie_kind(&mut reader, "act.kind", &sent.kind);
            let woken_by = reader.one("act.woken_by", Line::parse(&sent.woken_by));
            let did = reader.one("act.did", Line::parse(&sent.did));
            let why = reader.one("act.why", Line::parse(&sent.why));
            Some(AerieAct {
                kind: kind?,
                at: plumage_kernel::UnixMillis::new(sent.at_ms),
                woken_by: woken_by?,
                did: did?,
                why: why?,
            })
        });
        let (Some(id), Some(act)) = (id, act) else {
            return Err(invalid(&reader));
        };
        RecordAerieAct {
            store: &*self.store,
        }
        .run(&id, &act)
        .await
        .map_err(|error| status::record_aerie_act(&error))?;
        Ok(Response::new(pb::RecordAerieActResponse {}))
    }

    async fn suspend_project(
        &self,
        request: Request<pb::SuspendProjectRequest>,
    ) -> Result<Response<pb::SuspendProjectResponse>, Status> {
        let request = request.get_ref();
        let mut reader = Reader::default();
        let id = reader.one("project", ProjectId::parse(&request.project));
        let by = reader.one("by", PlumeName::parse(&request.by));
        let (Some(id), Some(by)) = (id, by) else {
            return Err(invalid(&reader));
        };
        let suspended = SuspendProject {
            store: &*self.store,
            clock: &*self.clock,
        }
        .run(&id, &by, request.ends_sessions)
        .await
        .map_err(|error| status::suspend_project(&error))?;
        Ok(Response::new(pb::SuspendProjectResponse {
            suspension: Some(wire::suspension(&suspended.suspension)),
            began: suspended.began,
        }))
    }

    async fn unsuspend_project(
        &self,
        request: Request<pb::UnsuspendProjectRequest>,
    ) -> Result<Response<pb::UnsuspendProjectResponse>, Status> {
        let request = request.get_ref();
        let mut reader = Reader::default();
        let id = reader.one("project", ProjectId::parse(&request.project));
        let by = reader.one("by", PlumeName::parse(&request.by));
        let (Some(id), Some(by)) = (id, by) else {
            return Err(invalid(&reader));
        };
        let ended = UnsuspendProject {
            store: &*self.store,
            clock: &*self.clock,
        }
        .run(&id, &by)
        .await
        .map_err(|error| status::unsuspend_project(&error))?;
        Ok(Response::new(pb::UnsuspendProjectResponse {
            ended: ended.as_ref().map(wire::suspension),
        }))
    }

    async fn connect_ideas(
        &self,
        request: Request<pb::ConnectIdeasRequest>,
    ) -> Result<Response<pb::ConnectIdeasResponse>, Status> {
        let request = request.get_ref();
        let mut reader = Reader::default();
        let id = reader.one("project", ProjectId::parse(&request.project));
        let by = reader.one("by", PlumeName::parse(&request.by));
        let host = idea_host(request.host());
        let owner = reader.one(
            "owner",
            match host {
                IdeaHost::GitLab => TrackerName::parse_namespace(&request.owner),
                IdeaHost::GitHub | IdeaHost::Linear => TrackerName::parse(&request.owner),
            },
        );
        let repo = reader.one("repo", TrackerName::parse(&request.repo));
        let people: Vec<TrackerName> = request
            .people
            .iter()
            .filter_map(|login| reader.one("people", TrackerName::parse(login)))
            .collect();
        let (Some(id), Some(by), Some(owner), Some(repo)) = (id, by, owner, repo) else {
            return Err(invalid(&reader));
        };
        if !reader.violations.is_empty() {
            return Err(invalid(&reader));
        }
        ConnectIdeas {
            store: &*self.store,
            clock: &*self.clock,
        }
        .run(&by, &id, host, &owner, &repo, &people)
        .await
        .map_err(|error| status::connect_ideas(&error))?;
        Ok(Response::new(pb::ConnectIdeasResponse {}))
    }

    async fn disconnect_ideas(
        &self,
        request: Request<pb::DisconnectIdeasRequest>,
    ) -> Result<Response<pb::DisconnectIdeasResponse>, Status> {
        let request = request.get_ref();
        let mut reader = Reader::default();
        let id = reader.one("project", ProjectId::parse(&request.project));
        let by = reader.one("by", PlumeName::parse(&request.by));
        let (Some(id), Some(by)) = (id, by) else {
            return Err(invalid(&reader));
        };
        DisconnectIdeas {
            store: &*self.store,
        }
        .run(&by, &id)
        .await
        .map_err(|error| status::disconnect_ideas(&error))?;
        Ok(Response::new(pb::DisconnectIdeasResponse {}))
    }

    async fn set_idea_level(
        &self,
        request: Request<pb::SetIdeaLevelRequest>,
    ) -> Result<Response<pb::SetIdeaLevelResponse>, Status> {
        let request = request.get_ref();
        let mut reader = Reader::default();
        let id = reader.one("project", ProjectId::parse(&request.project));
        let by = reader.one("by", PlumeName::parse(&request.by));
        let level = reader.one("level", idea_level(request.level()).ok_or("is not a level"));
        let (Some(id), Some(by), Some(level)) = (id, by, level) else {
            return Err(invalid(&reader));
        };
        SetIdeaLevel {
            store: &*self.store,
            clock: &*self.clock,
        }
        .run(&by, &id, request.number, level)
        .await
        .map_err(|error| status::set_idea_level(&error))?;
        Ok(Response::new(pb::SetIdeaLevelResponse {}))
    }

    async fn read_ideas(
        &self,
        request: Request<pb::ReadIdeasRequest>,
    ) -> Result<Response<pb::ReadIdeasResponse>, Status> {
        let mut reader = Reader::default();
        let id = reader.one("project", ProjectId::parse(&request.get_ref().project));
        let Some(id) = id else {
            return Err(invalid(&reader));
        };
        let (source, ideas) = ReadIdeas {
            store: &*self.store,
        }
        .run(&id)
        .await
        .map_err(|error| status::read_ideas(&error))?;
        Ok(Response::new(pb::ReadIdeasResponse {
            ideas: source
                .iter()
                .flat_map(|source| ideas.iter().map(|idea| wire_idea(source, idea)))
                .collect(),
            source: source.as_ref().map(wire_idea_source),
        }))
    }

    async fn read_item_merge_gates(
        &self,
        request: Request<pb::ReadItemMergeGatesRequest>,
    ) -> Result<Response<pb::ReadItemMergeGatesResponse>, Status> {
        let mut reader = Reader::default();
        let item = reader.one("item", ItemName::parse(&request.get_ref().item));
        let Some(item) = item else {
            return Err(invalid(&reader));
        };
        let gates = ItemMergeGates {
            store: &*self.store,
        }
        .run(&item)
        .await
        .map_err(|error| status::read_merge_gates(&error))?;
        Ok(Response::new(pb::ReadItemMergeGatesResponse {
            gates: gate_slugs(&gates),
        }))
    }

    async fn read_work_brief(
        &self,
        request: Request<pb::ReadWorkBriefRequest>,
    ) -> Result<Response<pb::ReadWorkBriefResponse>, Status> {
        let request = request.get_ref();
        let mut reader = Reader::default();
        let id = reader.one("project", ProjectId::parse(&request.project));
        let on = reader.one("work", WorkId::parse(&request.work));
        let (Some(id), Some(on)) = (id, on) else {
            return Err(invalid(&reader));
        };
        let read = ReadWorkBrief {
            store: &*self.store,
        }
        .run(&id, &on)
        .await
        .map_err(|error| status::read_work_brief(&error))?;
        Ok(Response::new(pb::ReadWorkBriefResponse {
            brief: Some(brief(&read)),
        }))
    }

    async fn accept_chat_proposal(
        &self,
        request: Request<pb::AcceptChatProposalRequest>,
    ) -> Result<Response<pb::AcceptChatProposalResponse>, Status> {
        let request = request.get_ref();
        let mut reader = Reader::default();
        let project = reader.one("project", ProjectId::parse(&request.project));
        let id = reader.one("id", ProposalId::parse(&request.id));
        let by = reader.one("by", PlumeName::parse(&request.by));
        let (Some(project), Some(id), Some(by)) = (project, id, by) else {
            return Err(invalid(&reader));
        };
        let accepted = AcceptChatProposal {
            store: &*self.store,
            clock: &*self.clock,
            default_checks: &self.default_checks,
        }
        .run(&project, &id, &by)
        .await
        .map_err(|error| status::accept_chat_proposal(&error))?;
        Ok(Response::new(pb::AcceptChatProposalResponse {
            decision: accepted.decision.as_ref().map(wire::decision),
            items: wire::texts(&accepted.items),
        }))
    }

    async fn discard_chat_proposal(
        &self,
        request: Request<pb::DiscardChatProposalRequest>,
    ) -> Result<Response<pb::DiscardChatProposalResponse>, Status> {
        let request = request.get_ref();
        let mut reader = Reader::default();
        let project = reader.one("project", ProjectId::parse(&request.project));
        let id = reader.one("id", ProposalId::parse(&request.id));
        let by = reader.one("by", PlumeName::parse(&request.by));
        let (Some(project), Some(id), Some(by)) = (project, id, by) else {
            return Err(invalid(&reader));
        };
        DiscardChatProposal {
            store: &*self.store,
            clock: &*self.clock,
        }
        .run(&project, &id, &by)
        .await
        .map_err(|error| status::discard_chat_proposal(&error))?;
        Ok(Response::new(pb::DiscardChatProposalResponse {}))
    }
}

fn idea_level(level: pb::IdeaLevel) -> Option<IdeaLevel> {
    match level {
        pb::IdeaLevel::Unspecified => None,
        pb::IdeaLevel::Keep => Some(IdeaLevel::Keep),
        pb::IdeaLevel::WorkItOut => Some(IdeaLevel::WorkItOut),
        pb::IdeaLevel::BuildIt => Some(IdeaLevel::BuildIt),
    }
}

fn wire_level(level: IdeaLevel) -> pb::IdeaLevel {
    match level {
        IdeaLevel::Keep => pb::IdeaLevel::Keep,
        IdeaLevel::WorkItOut => pb::IdeaLevel::WorkItOut,
        IdeaLevel::BuildIt => pb::IdeaLevel::BuildIt,
    }
}

fn idea_host(host: pb::IdeaHost) -> IdeaHost {
    match host {
        pb::IdeaHost::Unspecified | pb::IdeaHost::Github => IdeaHost::GitHub,
        pb::IdeaHost::Gitlab => IdeaHost::GitLab,
        pb::IdeaHost::Linear => IdeaHost::Linear,
    }
}

fn wire_host(host: IdeaHost) -> pb::IdeaHost {
    match host {
        IdeaHost::GitHub => pb::IdeaHost::Github,
        IdeaHost::GitLab => pb::IdeaHost::Gitlab,
        IdeaHost::Linear => pb::IdeaHost::Linear,
    }
}

fn wire_idea_source(source: &IdeaSource) -> pb::IdeaSource {
    pb::IdeaSource {
        host: wire_host(source.host).into(),
        owner: source.owner.to_string(),
        repo: source.repo.to_string(),
        people: source.people.iter().map(ToString::to_string).collect(),
        connected_at_ms: source.connected_at.get(),
    }
}

fn wire_idea(source: &IdeaSource, idea: &Idea) -> pb::Idea {
    pb::Idea {
        number: idea.number,
        level: wire_level(idea.level).into(),
        title: idea
            .vouched
            .as_ref()
            .map_or_else(String::new, |text| text.title.clone()),
        held: idea.held,
        work: idea
            .work
            .as_ref()
            .map_or_else(String::new, ToString::to_string),
        told: match idea.told {
            Told::Nothing => pb::IdeaTold::Nothing,
            Told::Started => pb::IdeaTold::Started,
            Told::NeedsPerson => pb::IdeaTold::NeedsPerson,
            Told::Closed => pb::IdeaTold::Closed,
        }
        .into(),
        blocked_by: idea.blocked_by.clone(),
        url: source.issue_url(idea.number),
    }
}
