use plumage_client_app::{
    Accepted, Archival, Assignee, IdeaSourceView, IdeaView, OpenWork, OtherWork, ProjectAerie,
    ProjectApi, ProjectApiError, ProjectGates, ProjectIdeas, ProjectList, ProjectOpen, ProjectView,
    Proposing, Suspended, WorkBrief,
};
use plumage_kernel::{
    AerieAct, AerieKind, AerieSwitches, AnswerText, BuiltDifferently, ChatFiling, ChatImage,
    ChatMessage, ChatProposal, CheckCommand, DesignPreview, DesignVersion, DraftItem, Fault,
    FeatureItem, GateChange, GateRecord, Given, Giver, Handled, IdeaHost, IdeaLevel, ItemName,
    KeptDesign, Line, MergeGates, NamedWork, Outcome, PlumeName, Preview, PreviewFailure,
    Previewed, Project, ProjectId, ProposalId, Prose, RepoName, SentItem, Settlement, Settling,
    SignOff, Spec, SpecCause, SpecLine, SpecLineId, SpecWording, Suspension, Title, Told,
    ToldBuilder, TrackerName, UnixMillis, Work, WorkId, WorkIdeas, WorkRef, WorkState, WorkWait,
    WorkWaits,
};
use plumage_protocol::brain::v1::FeatureItem as BrainFeatureItem;
use plumage_protocol::project::v1 as pb;

use crate::GrpcBoardApi;
use crate::brain::parse_feature_item_state;
use crate::status::into_project_error;
use crate::wire::{
    self, WireError, all_sent, decision_id, each, given, issues, name, plume, prose, question_id,
    sent, tag, text,
};

fn unreadable(error: WireError) -> ProjectApiError {
    ProjectApiError::BadResponse(Fault::new(error))
}

fn aerie_acts(sent: &[pb::AerieAct]) -> Result<Vec<AerieAct>, WireError> {
    sent.iter()
        .map(|act| {
            Ok(AerieAct {
                kind: wire::aerie_kind("act.kind", &act.kind)?,
                at: UnixMillis::new(act.at_ms),
                woken_by: text("act.woken_by", Line::parse)(&act.woken_by)?,
                did: text("act.did", Line::parse)(&act.did)?,
                why: text("act.why", Line::parse)(&act.why)?,
            })
        })
        .collect()
}

fn aerie_switches(sent: &[String]) -> Result<AerieSwitches, WireError> {
    sent.iter()
        .map(|slug| wire::aerie_kind("turned_off", slug))
        .collect::<Result<Vec<_>, _>>()
        .map(AerieSwitches::turned_off)
}

fn gate_records(sent: &[pb::GateChangeRecord]) -> Result<Vec<GateRecord>, WireError> {
    sent.iter()
        .map(|record| {
            Ok(GateRecord {
                by: plume("gate_change.by", &record.by)?,
                at: UnixMillis::new(record.at_ms),
                what: text("gate_change.what", Line::parse)(&record.what)?,
            })
        })
        .collect()
}

fn gates_of(sent: &[String]) -> Result<MergeGates, WireError> {
    let gates = sent
        .iter()
        .map(|text| wire::gate_with_setting("gates", text))
        .collect::<Result<Vec<_>, _>>()?;
    MergeGates::parse(gates).map_err(|source| WireError::BadGates { source })
}

fn project_gates(
    gates: &[String],
    changes: &[pb::GateChangeRecord],
) -> Result<ProjectGates, ProjectApiError> {
    Ok(ProjectGates {
        gates: gates_of(gates).map_err(unreadable)?,
        changes: gate_records(changes).map_err(unreadable)?,
    })
}

fn gate_change_request(
    project: &ProjectId,
    change: &GateChange,
    by: &PlumeName,
) -> pb::ChangeMergeGatesRequest {
    use pb::change_merge_gates_request::Operation;
    let (operation, gate, place) = match change {
        GateChange::Add { gate, place } => (Operation::Add, gate.text(), *place),
        GateChange::Set(gate) => (Operation::Set, gate.text(), None),
        GateChange::Remove(gate) => (Operation::Remove, gate.slug().to_owned(), None),
        GateChange::Move { gate, place } => (Operation::Move, gate.slug().to_owned(), Some(*place)),
    };
    pb::ChangeMergeGatesRequest {
        project: project.to_string(),
        by: by.to_string(),
        operation: operation.into(),
        gate,
        place: place.map_or(0, |place| u32::try_from(place).unwrap_or(u32::MAX)),
    }
}

fn tracker_name(field: &'static str, raw: &str) -> Result<TrackerName, WireError> {
    TrackerName::parse(raw).map_err(|source| WireError::BadTrackerName { field, source })
}

fn wire_idea_level(level: IdeaLevel) -> pb::IdeaLevel {
    match level {
        IdeaLevel::Keep => pb::IdeaLevel::Keep,
        IdeaLevel::WorkItOut => pb::IdeaLevel::WorkItOut,
        IdeaLevel::BuildIt => pb::IdeaLevel::BuildIt,
    }
}

fn idea_level(raw: i32) -> Result<IdeaLevel, WireError> {
    match pb::IdeaLevel::try_from(raw) {
        Ok(pb::IdeaLevel::Keep) => Ok(IdeaLevel::Keep),
        Ok(pb::IdeaLevel::WorkItOut) => Ok(IdeaLevel::WorkItOut),
        Ok(pb::IdeaLevel::BuildIt) => Ok(IdeaLevel::BuildIt),
        Ok(pb::IdeaLevel::Unspecified) | Err(_) => Err(WireError::UnknownIdeaLevel(raw)),
    }
}

fn idea_told(raw: i32) -> Result<Told, WireError> {
    match pb::IdeaTold::try_from(raw) {
        Ok(pb::IdeaTold::Nothing) => Ok(Told::Nothing),
        Ok(pb::IdeaTold::Started) => Ok(Told::Started),
        Ok(pb::IdeaTold::NeedsPerson) => Ok(Told::NeedsPerson),
        Ok(pb::IdeaTold::Closed) => Ok(Told::Closed),
        Ok(pb::IdeaTold::Unspecified) | Err(_) => Err(WireError::UnknownIdeaTold(raw)),
    }
}

fn wire_idea_host(host: IdeaHost) -> pb::IdeaHost {
    match host {
        IdeaHost::GitHub => pb::IdeaHost::Github,
        IdeaHost::GitLab => pb::IdeaHost::Gitlab,
        IdeaHost::Linear => pb::IdeaHost::Linear,
    }
}

fn idea_host(host: pb::IdeaHost) -> IdeaHost {
    match host {
        pb::IdeaHost::Unspecified | pb::IdeaHost::Github => IdeaHost::GitHub,
        pb::IdeaHost::Gitlab => IdeaHost::GitLab,
        pb::IdeaHost::Linear => IdeaHost::Linear,
    }
}

fn idea_source(sent: &pb::IdeaSource) -> Result<IdeaSourceView, WireError> {
    Ok(IdeaSourceView {
        host: idea_host(sent.host()),
        owner: TrackerName::parse_namespace(&sent.owner).map_err(|source| {
            WireError::BadTrackerName {
                field: "source.owner",
                source,
            }
        })?,
        repo: tracker_name("source.repo", &sent.repo)?,
        people: sent
            .people
            .iter()
            .map(|login| tracker_name("source.people", login))
            .collect::<Result<_, _>>()?,
        connected_at: UnixMillis::new(sent.connected_at_ms),
    })
}

fn idea_view(sent: &pb::Idea) -> Result<IdeaView, WireError> {
    Ok(IdeaView {
        number: sent.number,
        level: idea_level(sent.level)?,
        title: sent.title.clone(),
        held: sent.held,
        work: (!sent.work.is_empty())
            .then(|| wire::work_id("idea.work", &sent.work))
            .transpose()?,
        told: idea_told(sent.told)?,
        blocked_by: sent.blocked_by.clone(),
        url: sent.url.clone(),
    })
}

fn design_version(sent: &pb::DesignVersion) -> Result<DesignVersion, WireError> {
    Ok(DesignVersion {
        name: text("design.name", Line::parse)(&sent.name)?,
        version: sent.version,
        by: plume("design.by", &sent.by)?,
        at: UnixMillis::new(sent.at_ms),
    })
}

fn wire_preview(preview: &DesignPreview) -> pb::DesignPreview {
    pb::DesignPreview {
        name: preview.name.as_str().to_owned(),
        version: preview.version,
        preview: Some(match &preview.preview {
            Preview::Picture(picture) => pb::design_preview::Preview::Picture(wire_image(picture)),
            Preview::Failed(failure) => {
                pb::design_preview::Preview::Failure(pb::DesignPreviewFailure {
                    reason: failure.reason.as_str().to_owned(),
                    link: failure.link.as_str().to_owned(),
                })
            }
        }),
    }
}

fn kept_preview(sent: &pb::DesignPreview) -> Result<DesignPreview, WireError> {
    let preview = match sent.preview.as_ref().ok_or(WireError::MissingPreview)? {
        pb::design_preview::Preview::Picture(picture) => Preview::Picture(
            ChatImage::parse(&picture.name, picture.data.clone()).map_err(WireError::Image)?,
        ),
        pb::design_preview::Preview::Failure(failure) => Preview::Failed(PreviewFailure {
            reason: prose("preview.reason", &failure.reason)?,
            link: prose("preview.link", &failure.link)?,
        }),
    };
    Ok(DesignPreview {
        name: text("preview.name", Line::parse)(&sent.name)?,
        version: sent.version,
        preview,
    })
}

fn signed_off(sent: &pb::DesignSignOff) -> Result<SignOff, WireError> {
    Ok(SignOff {
        name: text("sign_off.name", Line::parse)(&sent.name)?,
        version: sent.version,
        by: wire::plume("sign_off.by", &sent.by)?,
        at: UnixMillis::new(sent.at_ms),
    })
}

fn spec_cause(field: &'static str, sent: Option<&pb::SpecLink>) -> Result<SpecCause, WireError> {
    let link = sent.ok_or(WireError::MissingSpecPart)?;
    SpecCause::from_parts(&link.kind, &link.name)
        .map_err(|source| WireError::BadSpecLink { field, source })
}

fn settlement(sent: Option<&pb::SpecLink>) -> Result<Settlement, WireError> {
    let link = sent.ok_or(WireError::MissingSpecPart)?;
    Settlement::from_parts(&link.kind, &link.name).map_err(|source| WireError::BadSpecLink {
        field: "settled",
        source,
    })
}

fn spec_wording(sent: Option<&pb::SpecWording>) -> Result<SpecWording, WireError> {
    let sent = sent.ok_or(WireError::MissingSpecPart)?;
    Ok(SpecWording {
        by: plume("spec.by", &sent.by)?,
        at: UnixMillis::new(sent.at_ms),
        text: text("spec.text", Line::parse)(&sent.text)?,
        cause: spec_cause("spec.cause", sent.cause.as_ref())?,
    })
}

fn spec_line(sent: &pb::SpecLine) -> Result<SpecLine, WireError> {
    Ok(SpecLine {
        id: SpecLineId::parse(&sent.id).map_err(|source| WireError::BadName {
            field: "spec.id",
            source,
        })?,
        first: spec_wording(sent.first.as_ref())?,
        rewrites: sent
            .rewrites
            .iter()
            .map(|wording| spec_wording(Some(wording)))
            .collect::<Result<_, _>>()?,
    })
}

fn spec_answer(sent: &pb::SpecAnswer) -> Result<Given, WireError> {
    let by = plume("answer.by", &sent.by)?;
    let giver = if sent.by_agent {
        Giver::Agent {
            plume: by,
            for_person: if sent.for_person.is_empty() {
                None
            } else {
                Some(plume("answer.for_person", &sent.for_person)?)
            },
        }
    } else {
        Giver::Person(by)
    };
    Ok(Given {
        question: question_id("answer.question", &sent.question)?,
        giver,
        at: UnixMillis::new(sent.at_ms),
        text: text("answer.text", AnswerText::parse)(&sent.text)?,
    })
}

fn built_differently(sent: &pb::SpecBuiltDifferently) -> Result<BuiltDifferently, WireError> {
    Ok(BuiltDifferently {
        line: SpecLineId::parse(&sent.line).map_err(|source| WireError::BadName {
            field: "built.line",
            source,
        })?,
        item: name("built.item", &sent.item)?,
        by: plume("built.by", &sent.by)?,
        at: UnixMillis::new(sent.at_ms),
        how: text("built.how", Line::parse)(&sent.how)?,
        settled: settlement(sent.settled.as_ref())?,
    })
}

fn wire_link((kind, name): (&'static str, String)) -> pb::SpecLink {
    pb::SpecLink {
        kind: kind.to_owned(),
        name,
    }
}

fn wire_work_ref(feature: &WorkRef) -> pb::WorkRef {
    pb::WorkRef {
        project: feature.project.to_string(),
        work: feature.work.to_string(),
    }
}

fn work_ref(field: &'static str, sent: Option<&pb::WorkRef>) -> Result<WorkRef, WireError> {
    let sent = sent.ok_or(WireError::MissingWorkRef(field))?;
    Ok(WorkRef {
        project: project_id(field, &sent.project)?,
        work: work_id(field, &sent.work)?,
    })
}

fn named_work(sent: &pb::NamedWorkRef) -> Result<NamedWork, WireError> {
    Ok(NamedWork {
        work: work_ref("work_waits.work", sent.work.as_ref())?,
        label: sent.label.clone(),
    })
}

fn project_id(field: &'static str, raw: &str) -> Result<ProjectId, WireError> {
    ProjectId::parse(raw).map_err(|source| WireError::BadName { field, source })
}

fn work_id(field: &'static str, raw: &str) -> Result<WorkId, WireError> {
    WorkId::parse(raw).map_err(|source| WireError::BadName { field, source })
}

fn project(sent: &pb::Project) -> Result<Project, WireError> {
    Ok(Project {
        id: project_id("project.id", &sent.id)?,
        title: Title::parse(&sent.title).map_err(WireError::BadTitle)?,
        created_at: UnixMillis::new(sent.created_at_ms),
        suspended: sent.suspended.as_ref().map(wire::suspension).transpose()?,
    })
}

fn work(sent: &pb::Work) -> Result<Work, WireError> {
    let state = match pb::WorkState::try_from(sent.state) {
        Ok(pb::WorkState::Open | pb::WorkState::Unspecified) => WorkState::Open,
        Ok(pb::WorkState::Done) => WorkState::Done,
        Err(_) => return Err(WireError::UnknownWorkState(sent.state)),
    };
    Ok(Work {
        id: work_id("work.id", &sent.id)?,
        project: project_id("work.project", &sent.project)?,
        label: Title::parse(&sent.label).map_err(WireError::BadTitle)?,
        state,
        waiting: given(&sent.waiting, |raw| question_id("work.waiting", raw))?,
        archived: sent.archived,
        awaited: None,
    })
}

fn other_work(sent: &pb::OtherWork) -> Result<OtherWork, WireError> {
    Ok(OtherWork {
        id: work_id("others.id", &sent.id)?,
        label: Title::parse(&sent.label).map_err(WireError::BadTitle)?,
    })
}

fn feature_item(sent: &BrainFeatureItem) -> Result<FeatureItem, WireError> {
    Ok(FeatureItem {
        name: wire::name("items.name", &sent.name)?,
        title: Title::parse(&sent.title).map_err(WireError::BadTitle)?,
        state: parse_feature_item_state(sent.state)?,
    })
}

fn brief(sent: &pb::WorkBrief) -> Result<WorkBrief, WireError> {
    Ok(WorkBrief {
        project: project(sent.project.as_ref().ok_or(WireError::MissingProject)?)?,
        work: work(sent.work.as_ref().ok_or(WireError::MissingWork)?)?,
        decisions: sent
            .decisions
            .iter()
            .map(wire::decision)
            .collect::<Result<_, _>>()?,
        messages: sent
            .messages
            .iter()
            .map(message)
            .collect::<Result<_, _>>()?,
        items: sent
            .items
            .iter()
            .map(feature_item)
            .collect::<Result<_, _>>()?,
        questions: sent
            .questions
            .iter()
            .map(|question| wire::required_question(Some(question)))
            .collect::<Result<_, _>>()?,
        others: sent
            .others
            .iter()
            .map(other_work)
            .collect::<Result<_, _>>()?,
    })
}

fn wire_image(image: &ChatImage) -> pb::ChatImage {
    pb::ChatImage {
        name: image.name.as_str().to_owned(),
        media_type: image.kind.media_type().to_owned(),
        data: image.bytes.clone(),
    }
}

fn message(sent: &pb::ChatMessage) -> Result<ChatMessage, WireError> {
    Ok(ChatMessage {
        work: work_id("message.work", &sent.work)?,
        by: plume("message.by", &sent.by)?,
        at: UnixMillis::new(sent.at_ms),
        text: prose("message.text", &sent.text)?,
        images: sent
            .images
            .iter()
            .map(|picture| ChatImage::parse(&picture.name, picture.data.clone()))
            .collect::<Result<_, _>>()
            .map_err(WireError::Image)?,
        told: sent
            .told
            .as_ref()
            .map(|told| {
                Ok::<_, WireError>(ToldBuilder {
                    decided: wire::line("message.told.decided", &told.decided)?,
                    told: prose("message.told.told", &told.told)?,
                })
            })
            .transpose()?,
    })
}

fn open_work(sent: &pb::OpenWork) -> Result<OpenWork, WireError> {
    Ok(OpenWork {
        work: work(sent.work.as_ref().ok_or(WireError::MissingWork)?)?,
        asked: sent
            .questions
            .iter()
            .map(wire::asked)
            .collect::<Result<_, _>>()?,
        replies: sent.replies,
        latest_reply: sent.latest_reply.as_ref().map(message).transpose()?,
        designer: given(&sent.designer, |raw| plume("designer", raw))?,
        awaiting_sign_off: sent
            .awaiting_sign_off
            .iter()
            .map(design_version)
            .collect::<Result<_, _>>()?,
    })
}

fn chat_draft(raw: &pb::ChatDraft) -> Result<DraftItem, WireError> {
    Ok(DraftItem {
        name: name("draft.name", &raw.name)?,
        title: Title::parse(&raw.title).map_err(WireError::BadTitle)?,
        decision: decision_id("draft.decision", &raw.decision)?,
        tags: each(&raw.tags, |tag_raw| tag("draft.tags", tag_raw))?
            .into_iter()
            .collect(),
        outcome: text("draft.outcome", Outcome::parse)(&raw.outcome)?,
        why: given(&raw.why, text("draft.why", Prose::parse))?,
        repo: given(&raw.repo, text("draft.repo", RepoName::parse))?,
        checks: each(&raw.checks, text("draft.checks", CheckCommand::parse))?,
        paths: each(&raw.paths, text("draft.paths", Line::parse))?,
        out_of_scope: each(&raw.out_of_scope, text("draft.out_of_scope", Line::parse))?,
        judge: each(&raw.judge, text("draft.judge", Line::parse))?,
        reads: each(&raw.reads, text("draft.reads", RepoName::parse))?
            .into_iter()
            .collect(),
        needs: each(&raw.needs, |need| name("draft.needs", need))?
            .into_iter()
            .collect(),
        issues: issues("draft.issues", &raw.issues)?,
        priority: raw.priority,
    })
}

fn chat_draft_request(draft: &DraftItem, carries_ruling: bool) -> pb::ChatDraft {
    pb::ChatDraft {
        name: draft.name.to_string(),
        title: draft.title.as_str().to_owned(),
        decision: if carries_ruling {
            String::new()
        } else {
            draft.decision.to_string()
        },
        tags: draft.tags.iter().map(ToString::to_string).collect(),
        outcome: draft.outcome.to_string(),
        why: sent(draft.why.as_ref()),
        repo: sent(draft.repo.as_ref()),
        checks: all_sent(&draft.checks),
        paths: all_sent(&draft.paths),
        out_of_scope: all_sent(&draft.out_of_scope),
        judge: all_sent(&draft.judge),
        needs: draft.needs.iter().map(ToString::to_string).collect(),
        reads: draft.reads.iter().map(ToString::to_string).collect(),
        issues: draft.issues.iter().map(ToString::to_string).collect(),
        priority: draft.priority,
    }
}

fn chat_proposal(raw: &pb::ChatProposal) -> Result<ChatProposal, WireError> {
    let handled = if raw.handled_by.is_empty() {
        None
    } else {
        Some(Handled {
            by: plume("proposal.handled_by", &raw.handled_by)?,
            at: UnixMillis::new(raw.handled_at_ms),
            accepted: raw.accepted,
        })
    };
    Ok(ChatProposal {
        id: ProposalId::parse(&raw.id).map_err(|source| WireError::BadName {
            field: "proposal.id",
            source,
        })?,
        by: plume("proposal.by", &raw.by)?,
        at: UnixMillis::new(raw.at_ms),
        ruling: raw
            .ruling
            .as_ref()
            .map(|ruling| wire::ruling(Some(ruling)))
            .transpose()?,
        drafts: raw
            .drafts
            .iter()
            .map(chat_draft)
            .collect::<Result<_, _>>()?,
        handled,
    })
}

fn ideas(raw: &pb::WorkIdeas) -> Result<WorkIdeas, WireError> {
    Ok(WorkIdeas {
        work: work_id("ideas.work", &raw.work)?,
        decisions: raw
            .decisions
            .iter()
            .map(wire::decision)
            .collect::<Result<_, _>>()?,
        proposals: raw
            .proposals
            .iter()
            .map(chat_proposal)
            .collect::<Result<_, _>>()?,
        sent: raw
            .sent
            .iter()
            .map(|item| {
                Ok(SentItem {
                    draft: chat_draft(item.draft.as_ref().ok_or(WireError::MissingDraft)?)?,
                    by: plume("sent.by", &item.by)?,
                    at: UnixMillis::new(item.at_ms),
                })
            })
            .collect::<Result<_, WireError>>()?,
    })
}

fn view(sent: &pb::ReadProjectResponse) -> Result<ProjectView, WireError> {
    Ok(ProjectView {
        now: UnixMillis::new(sent.now_ms),
        project: project(sent.project.as_ref().ok_or(WireError::MissingProject)?)?,
        open: sent.open.iter().map(open_work).collect::<Result<_, _>>()?,
        messages: sent
            .messages
            .iter()
            .map(message)
            .collect::<Result<_, _>>()?,
        ideas: sent.ideas.iter().map(ideas).collect::<Result<_, _>>()?,
    })
}

fn project_open(sent: &pb::ProjectOpen) -> Result<ProjectOpen, WireError> {
    Ok(ProjectOpen {
        project: project(sent.project.as_ref().ok_or(WireError::MissingProject)?)?,
        open: sent.open.iter().map(open_work).collect::<Result<_, _>>()?,
    })
}

fn list(sent: &pb::ListProjectsResponse) -> Result<ProjectList, WireError> {
    Ok(ProjectList {
        now: UnixMillis::new(sent.now_ms),
        projects: sent
            .projects
            .iter()
            .map(project_open)
            .collect::<Result<_, _>>()?,
    })
}

impl ProjectApi for GrpcBoardApi {
    async fn read_project(
        &self,
        project: &ProjectId,
        only: Option<&WorkId>,
        archived: bool,
    ) -> Result<ProjectView, ProjectApiError> {
        let response = self
            .project
            .clone()
            .read_project(pb::ReadProjectRequest {
                project: project.to_string(),
                work: only.map(ToString::to_string),
                archived,
            })
            .await
            .map_err(into_project_error)?
            .into_inner();
        view(&response).map_err(unreadable)
    }

    async fn say_in_project(
        &self,
        project: &ProjectId,
        work: Option<&WorkId>,
        by: &PlumeName,
        said: &Prose,
        images: &[ChatImage],
    ) -> Result<ChatMessage, ProjectApiError> {
        self.say(project, work, by, said, images).await
    }

    async fn list_projects(&self, archived: bool) -> Result<ProjectList, ProjectApiError> {
        let response = self
            .project
            .clone()
            .list_projects(pb::ListProjectsRequest { archived })
            .await
            .map_err(into_project_error)?
            .into_inner();
        list(&response).map_err(unreadable)
    }

    async fn start_project(&self, title: &Title) -> Result<Project, ProjectApiError> {
        let response = self
            .project
            .clone()
            .start_project(pb::StartProjectRequest {
                title: title.as_str().to_owned(),
            })
            .await
            .map_err(into_project_error)?
            .into_inner();
        response
            .project
            .as_ref()
            .ok_or(WireError::MissingProject)
            .and_then(project)
            .map_err(unreadable)
    }

    async fn archive_work(
        &self,
        project: &ProjectId,
        work: &[WorkId],
        anyway: bool,
    ) -> Result<Archival, ProjectApiError> {
        let response = self
            .project
            .clone()
            .archive_work(pb::ArchiveWorkRequest {
                project: project.to_string(),
                work: work.iter().map(ToString::to_string).collect(),
                anyway,
            })
            .await
            .map_err(into_project_error)?
            .into_inner();
        if response.waiting.is_empty() {
            return Ok(Archival::Done);
        }
        response
            .waiting
            .iter()
            .map(|raw| work_id("waiting", raw))
            .collect::<Result<_, _>>()
            .map(Archival::Waiting)
            .map_err(unreadable)
    }

    async fn join_work(
        &self,
        project: &ProjectId,
        from: &WorkId,
        into: &WorkId,
    ) -> Result<(), ProjectApiError> {
        self.project
            .clone()
            .join_work(pb::JoinWorkRequest {
                project: project.to_string(),
                from: from.to_string(),
                into: into.to_string(),
            })
            .await
            .map_err(into_project_error)?;
        Ok(())
    }

    async fn add_work_wait(&self, wait: &WorkWait) -> Result<(), ProjectApiError> {
        self.project
            .clone()
            .add_work_wait(pb::AddWorkWaitRequest {
                work: Some(wire_work_ref(&wait.work)),
                needs: Some(wire_work_ref(&wait.needs)),
            })
            .await
            .map_err(into_project_error)?;
        Ok(())
    }

    async fn remove_work_wait(&self, wait: &WorkWait) -> Result<(), ProjectApiError> {
        self.project
            .clone()
            .remove_work_wait(pb::RemoveWorkWaitRequest {
                work: Some(wire_work_ref(&wait.work)),
                needs: Some(wire_work_ref(&wait.needs)),
            })
            .await
            .map_err(into_project_error)?;
        Ok(())
    }

    async fn read_work_waits(&self, feature: &WorkRef) -> Result<WorkWaits, ProjectApiError> {
        let response = self
            .project
            .clone()
            .read_work_waits(pb::ReadWorkWaitsRequest {
                work: Some(wire_work_ref(feature)),
            })
            .await
            .map_err(into_project_error)?
            .into_inner();
        let named = |sent: &[pb::NamedWorkRef]| -> Result<Vec<NamedWork>, WireError> {
            sent.iter().map(named_work).collect()
        };
        Ok(WorkWaits {
            needs: named(&response.needs).map_err(unreadable)?,
            needed_by: named(&response.needed_by).map_err(unreadable)?,
        })
    }

    async fn connect_ideas(
        &self,
        by: &PlumeName,
        project: &ProjectId,
        host: IdeaHost,
        owner: &TrackerName,
        repo: &TrackerName,
        people: &[TrackerName],
    ) -> Result<(), ProjectApiError> {
        self.project
            .clone()
            .connect_ideas(pb::ConnectIdeasRequest {
                project: project.to_string(),
                by: by.to_string(),
                owner: owner.to_string(),
                repo: repo.to_string(),
                people: people.iter().map(ToString::to_string).collect(),
                host: wire_idea_host(host).into(),
            })
            .await
            .map_err(into_project_error)?;
        Ok(())
    }

    async fn disconnect_ideas(
        &self,
        by: &PlumeName,
        project: &ProjectId,
    ) -> Result<(), ProjectApiError> {
        self.project
            .clone()
            .disconnect_ideas(pb::DisconnectIdeasRequest {
                project: project.to_string(),
                by: by.to_string(),
            })
            .await
            .map_err(into_project_error)?;
        Ok(())
    }

    async fn set_idea_level(
        &self,
        by: &PlumeName,
        project: &ProjectId,
        number: u64,
        level: IdeaLevel,
    ) -> Result<(), ProjectApiError> {
        self.project
            .clone()
            .set_idea_level(pb::SetIdeaLevelRequest {
                project: project.to_string(),
                by: by.to_string(),
                number,
                level: wire_idea_level(level).into(),
            })
            .await
            .map_err(into_project_error)?;
        Ok(())
    }

    async fn read_ideas(&self, project: &ProjectId) -> Result<ProjectIdeas, ProjectApiError> {
        let response = self
            .project
            .clone()
            .read_ideas(pb::ReadIdeasRequest {
                project: project.to_string(),
            })
            .await
            .map_err(into_project_error)?
            .into_inner();
        Ok(ProjectIdeas {
            source: response
                .source
                .as_ref()
                .map(idea_source)
                .transpose()
                .map_err(unreadable)?,
            ideas: response
                .ideas
                .iter()
                .map(idea_view)
                .collect::<Result<_, _>>()
                .map_err(unreadable)?,
        })
    }

    async fn restore_work(
        &self,
        project: &ProjectId,
        work: &[WorkId],
    ) -> Result<(), ProjectApiError> {
        self.project
            .clone()
            .restore_work(pb::RestoreWorkRequest {
                project: project.to_string(),
                work: work.iter().map(ToString::to_string).collect(),
            })
            .await
            .map_err(into_project_error)?;
        Ok(())
    }

    async fn remove_work(&self, project: &ProjectId, work: &WorkId) -> Result<(), ProjectApiError> {
        self.project
            .clone()
            .remove_work(pb::RemoveWorkRequest {
                project: project.to_string(),
                work: work.to_string(),
            })
            .await
            .map_err(into_project_error)?;
        Ok(())
    }

    async fn remove_project(&self, project: &ProjectId) -> Result<(), ProjectApiError> {
        self.project
            .clone()
            .remove_project(pb::RemoveProjectRequest {
                project: project.to_string(),
            })
            .await
            .map_err(into_project_error)?;
        Ok(())
    }

    async fn take_chat_reply(
        &self,
        designer: &Assignee,
    ) -> Result<Option<WorkBrief>, ProjectApiError> {
        let response = self
            .project
            .clone()
            .take_chat_reply(pb::TakeChatReplyRequest {
                plume: designer.plume.to_string(),
                repos: designer.repos.iter().map(ToString::to_string).collect(),
                tags: designer.tags.iter().map(ToString::to_string).collect(),
                craft: designer.craft.as_ref().map(crate::wire::craft_to_wire),
            })
            .await
            .map_err(into_project_error)?
            .into_inner();
        response
            .brief
            .as_ref()
            .map(brief)
            .transpose()
            .map_err(unreadable)
    }

    async fn keep_chat_reply(
        &self,
        project: &ProjectId,
        work: &WorkId,
        plume: &PlumeName,
        let_go: bool,
    ) -> Result<(), ProjectApiError> {
        self.project
            .clone()
            .keep_chat_reply(pb::KeepChatReplyRequest {
                project: project.to_string(),
                work: work.to_string(),
                plume: plume.to_string(),
                let_go,
            })
            .await
            .map_err(into_project_error)?;
        Ok(())
    }

    async fn answer_chat_reply(
        &self,
        project: &ProjectId,
        work: &WorkId,
        plume: &PlumeName,
        text: &Prose,
        filing: Option<&ChatFiling>,
        proposing: &Proposing,
        settling: Option<&Settling>,
    ) -> Result<ChatMessage, ProjectApiError> {
        let carries_ruling = proposing.ruling.is_some();
        let file_under = filing.map(|filing| match filing {
            ChatFiling::New(label) => {
                pb::answer_chat_reply_request::FileUnder::NewWork(label.as_str().to_owned())
            }
        });
        let response = self
            .project
            .clone()
            .answer_chat_reply(pb::AnswerChatReplyRequest {
                project: project.to_string(),
                work: work.to_string(),
                plume: plume.to_string(),
                text: text.to_string(),
                file_under,
                ruling: proposing.ruling.as_ref().map(wire::ruling_request),
                drafts: proposing
                    .drafts
                    .iter()
                    .map(|draft| chat_draft_request(draft, carries_ruling))
                    .collect(),
                designs: Vec::new(),
                settling: settling.map(|settling| pb::Settling {
                    item: settling.item.to_string(),
                    decided: settling.decided.to_string(),
                    told: settling.told.to_string(),
                    lines: settling.lines.iter().map(ToString::to_string).collect(),
                }),
            })
            .await
            .map_err(into_project_error)?
            .into_inner();
        response
            .message
            .as_ref()
            .ok_or(WireError::MissingMessage)
            .and_then(message)
            .map_err(unreadable)
    }

    async fn accept_chat_proposal(
        &self,
        project: &ProjectId,
        id: &ProposalId,
        by: &PlumeName,
    ) -> Result<Accepted, ProjectApiError> {
        let response = self
            .project
            .clone()
            .accept_chat_proposal(pb::AcceptChatProposalRequest {
                project: project.to_string(),
                id: id.to_string(),
                by: by.to_string(),
            })
            .await
            .map_err(into_project_error)?
            .into_inner();
        let decision = response
            .decision
            .as_ref()
            .map(wire::decision)
            .transpose()
            .map_err(unreadable)?;
        let items = each(&response.items, |item| name("items", item)).map_err(unreadable)?;
        Ok(Accepted { decision, items })
    }

    async fn discard_chat_proposal(
        &self,
        project: &ProjectId,
        id: &ProposalId,
        by: &PlumeName,
    ) -> Result<(), ProjectApiError> {
        self.project
            .clone()
            .discard_chat_proposal(pb::DiscardChatProposalRequest {
                project: project.to_string(),
                id: id.to_string(),
                by: by.to_string(),
            })
            .await
            .map_err(into_project_error)?;
        Ok(())
    }

    async fn read_work_brief(
        &self,
        project: &ProjectId,
        work: &WorkId,
    ) -> Result<WorkBrief, ProjectApiError> {
        let response = self
            .project
            .clone()
            .read_work_brief(pb::ReadWorkBriefRequest {
                project: project.to_string(),
                work: work.to_string(),
            })
            .await
            .map_err(into_project_error)?
            .into_inner();
        response
            .brief
            .as_ref()
            .ok_or(WireError::MissingBrief)
            .and_then(brief)
            .map_err(unreadable)
    }

    async fn list_designs(
        &self,
        project: &ProjectId,
    ) -> Result<Vec<DesignVersion>, ProjectApiError> {
        let response = self
            .project
            .clone()
            .list_designs(pb::ListDesignsRequest {
                project: project.to_string(),
            })
            .await
            .map_err(into_project_error)?
            .into_inner();
        response
            .designs
            .iter()
            .map(design_version)
            .collect::<Result<_, _>>()
            .map_err(unreadable)
    }

    async fn read_design(
        &self,
        project: &ProjectId,
        name: &Line,
        version: u32,
    ) -> Result<KeptDesign, ProjectApiError> {
        let response = self
            .project
            .clone()
            .read_design(pb::ReadDesignRequest {
                project: project.to_string(),
                name: name.as_str().to_owned(),
                version,
            })
            .await
            .map_err(into_project_error)?
            .into_inner();
        let kept = response
            .design
            .as_ref()
            .ok_or(WireError::MissingDesign)
            .and_then(design_version)
            .map_err(unreadable)?;
        Ok(KeptDesign {
            version: kept,
            html: response.html,
        })
    }

    async fn list_previewed(&self, project: &ProjectId) -> Result<Vec<Previewed>, ProjectApiError> {
        let response = self
            .project
            .clone()
            .list_previewed_designs(pb::ListPreviewedDesignsRequest {
                project: project.to_string(),
            })
            .await
            .map_err(into_project_error)?
            .into_inner();
        response
            .designs
            .iter()
            .map(|sent| {
                Ok(Previewed {
                    name: text("design.name", Line::parse)(&sent.name)?,
                    version: sent.version,
                })
            })
            .collect::<Result<_, WireError>>()
            .map_err(unreadable)
    }

    async fn read_design_preview(
        &self,
        project: &ProjectId,
        name: &Line,
        version: u32,
    ) -> Result<DesignPreview, ProjectApiError> {
        let response = self
            .project
            .clone()
            .read_design_preview(pb::ReadDesignPreviewRequest {
                project: project.to_string(),
                name: name.as_str().to_owned(),
                version,
            })
            .await
            .map_err(into_project_error)?
            .into_inner();
        response
            .preview
            .as_ref()
            .ok_or(WireError::MissingPreview)
            .and_then(kept_preview)
            .map_err(unreadable)
    }

    async fn sign_off_design(
        &self,
        project: &ProjectId,
        name: &Line,
        version: Option<u32>,
        by: &PlumeName,
    ) -> Result<SignOff, ProjectApiError> {
        let response = self
            .project
            .clone()
            .sign_off_design(pb::SignOffDesignRequest {
                project: project.to_string(),
                name: name.as_str().to_owned(),
                version: version.unwrap_or_default(),
                by: by.to_string(),
            })
            .await
            .map_err(into_project_error)?
            .into_inner();
        response
            .sign_off
            .as_ref()
            .ok_or(WireError::MissingSignOff)
            .and_then(signed_off)
            .map_err(unreadable)
    }

    async fn write_spec_line(
        &self,
        project: &ProjectId,
        work: &WorkId,
        by: &PlumeName,
        text: &Line,
        cause: &SpecCause,
    ) -> Result<SpecLine, ProjectApiError> {
        let response = self
            .project
            .clone()
            .write_spec_line(pb::WriteSpecLineRequest {
                project: project.to_string(),
                work: work.to_string(),
                by: by.to_string(),
                text: text.as_str().to_owned(),
                cause: Some(wire_link(cause.parts())),
            })
            .await
            .map_err(into_project_error)?
            .into_inner();
        response
            .line
            .as_ref()
            .ok_or(WireError::MissingSpecLine)
            .and_then(spec_line)
            .map_err(unreadable)
    }

    async fn rewrite_spec_line(
        &self,
        project: &ProjectId,
        line: &SpecLineId,
        by: &PlumeName,
        text: &Line,
        cause: &SpecCause,
    ) -> Result<SpecLine, ProjectApiError> {
        let response = self
            .project
            .clone()
            .rewrite_spec_line(pb::RewriteSpecLineRequest {
                project: project.to_string(),
                line: line.to_string(),
                by: by.to_string(),
                text: text.as_str().to_owned(),
                cause: Some(wire_link(cause.parts())),
            })
            .await
            .map_err(into_project_error)?
            .into_inner();
        response
            .line
            .as_ref()
            .ok_or(WireError::MissingSpecLine)
            .and_then(spec_line)
            .map_err(unreadable)
    }

    async fn read_spec(&self, project: &ProjectId, work: &WorkId) -> Result<Spec, ProjectApiError> {
        let response = self
            .project
            .clone()
            .read_spec(pb::ReadSpecRequest {
                project: project.to_string(),
                work: work.to_string(),
            })
            .await
            .map_err(into_project_error)?
            .into_inner();
        let read = || -> Result<Spec, WireError> {
            Ok(Spec {
                lines: response
                    .lines
                    .iter()
                    .map(spec_line)
                    .collect::<Result<_, _>>()?,
                answers: response
                    .answers
                    .iter()
                    .map(spec_answer)
                    .collect::<Result<_, _>>()?,
                built_differently: response
                    .built_differently
                    .iter()
                    .map(built_differently)
                    .collect::<Result<_, _>>()?,
            })
        };
        read().map_err(unreadable)
    }

    async fn report_built_differently(
        &self,
        project: &ProjectId,
        item: &ItemName,
        by: &PlumeName,
        line: &SpecLineId,
        how: &Line,
        settled: &Settlement,
    ) -> Result<BuiltDifferently, ProjectApiError> {
        let response = self
            .project
            .clone()
            .report_built_differently(pb::ReportBuiltDifferentlyRequest {
                project: project.to_string(),
                item: item.to_string(),
                by: by.to_string(),
                line: line.to_string(),
                how: how.as_str().to_owned(),
                settled: Some(wire_link(settled.parts())),
            })
            .await
            .map_err(into_project_error)?
            .into_inner();
        response
            .built_differently
            .as_ref()
            .ok_or(WireError::MissingBuiltDifferently)
            .and_then(built_differently)
            .map_err(unreadable)
    }

    async fn list_sign_offs(&self, project: &ProjectId) -> Result<Vec<SignOff>, ProjectApiError> {
        let response = self
            .project
            .clone()
            .list_design_sign_offs(pb::ListDesignSignOffsRequest {
                project: project.to_string(),
            })
            .await
            .map_err(into_project_error)?
            .into_inner();
        response
            .sign_offs
            .iter()
            .map(signed_off)
            .collect::<Result<_, _>>()
            .map_err(unreadable)
    }

    async fn merge_gates(&self, project: &ProjectId) -> Result<ProjectGates, ProjectApiError> {
        let response = self
            .project
            .clone()
            .list_merge_gates(pb::ListMergeGatesRequest {
                project: project.to_string(),
            })
            .await
            .map_err(into_project_error)?
            .into_inner();
        project_gates(&response.gates, &response.changes)
    }

    async fn change_merge_gates(
        &self,
        project: &ProjectId,
        change: GateChange,
        by: &PlumeName,
    ) -> Result<ProjectGates, ProjectApiError> {
        let response = self
            .project
            .clone()
            .change_merge_gates(gate_change_request(project, &change, by))
            .await
            .map_err(into_project_error)?
            .into_inner();
        project_gates(&response.gates, &response.changes)
    }

    async fn suspend_project(
        &self,
        project: &ProjectId,
        by: &PlumeName,
        ends_sessions: bool,
    ) -> Result<Suspended, ProjectApiError> {
        let response = self
            .project
            .clone()
            .suspend_project(pb::SuspendProjectRequest {
                project: project.to_string(),
                by: by.to_string(),
                ends_sessions,
            })
            .await
            .map_err(into_project_error)?
            .into_inner();
        let sent = response
            .suspension
            .ok_or_else(|| unreadable(WireError::MissingSuspension))?;
        Ok(Suspended {
            suspension: wire::suspension(&sent).map_err(unreadable)?,
            began: response.began,
        })
    }

    async fn unsuspend_project(
        &self,
        project: &ProjectId,
        by: &PlumeName,
    ) -> Result<Option<Suspension>, ProjectApiError> {
        let response = self
            .project
            .clone()
            .unsuspend_project(pb::UnsuspendProjectRequest {
                project: project.to_string(),
                by: by.to_string(),
            })
            .await
            .map_err(into_project_error)?
            .into_inner();
        response
            .ended
            .as_ref()
            .map(wire::suspension)
            .transpose()
            .map_err(unreadable)
    }

    async fn read_aerie(&self, project: &ProjectId) -> Result<ProjectAerie, ProjectApiError> {
        let response = self
            .project
            .clone()
            .read_aerie(pb::ReadAerieRequest {
                project: project.to_string(),
            })
            .await
            .map_err(into_project_error)?
            .into_inner();
        Ok(ProjectAerie {
            switches: aerie_switches(&response.turned_off).map_err(unreadable)?,
            acts: aerie_acts(&response.acts).map_err(unreadable)?,
        })
    }

    async fn set_aerie_allowed(
        &self,
        project: &ProjectId,
        kind: AerieKind,
        allowed: bool,
        by: &PlumeName,
    ) -> Result<AerieSwitches, ProjectApiError> {
        let response = self
            .project
            .clone()
            .set_aerie_allowed(pb::SetAerieAllowedRequest {
                project: project.to_string(),
                by: by.to_string(),
                kind: kind.slug().to_owned(),
                allowed,
            })
            .await
            .map_err(into_project_error)?
            .into_inner();
        aerie_switches(&response.turned_off).map_err(unreadable)
    }

    async fn set_aerie_limit(
        &self,
        project: &ProjectId,
        wakes_a_day: u32,
        by: &PlumeName,
    ) -> Result<u32, ProjectApiError> {
        let response = self
            .project
            .clone()
            .set_aerie_limit(pb::SetAerieLimitRequest {
                project: project.to_string(),
                by: by.to_string(),
                wakes_a_day,
            })
            .await
            .map_err(into_project_error)?
            .into_inner();
        Ok(response.wakes_a_day)
    }

    async fn record_aerie_act(
        &self,
        project: &ProjectId,
        act: &AerieAct,
    ) -> Result<(), ProjectApiError> {
        self.project
            .clone()
            .record_aerie_act(pb::RecordAerieActRequest {
                project: project.to_string(),
                act: Some(pb::AerieAct {
                    kind: act.kind.slug().to_owned(),
                    at_ms: act.at.get(),
                    woken_by: act.woken_by.as_str().to_owned(),
                    did: act.did.as_str().to_owned(),
                    why: act.why.as_str().to_owned(),
                }),
            })
            .await
            .map(|_done| ())
            .map_err(into_project_error)
    }

    async fn item_merge_gates(&self, item: &ItemName) -> Result<MergeGates, ProjectApiError> {
        let response = self
            .project
            .clone()
            .read_item_merge_gates(pb::ReadItemMergeGatesRequest {
                item: item.to_string(),
            })
            .await
            .map_err(into_project_error)?
            .into_inner();
        gates_of(&response.gates).map_err(unreadable)
    }

    async fn keep_design_preview(
        &self,
        project: &ProjectId,
        preview: &DesignPreview,
    ) -> Result<(), ProjectApiError> {
        self.project
            .clone()
            .keep_design_preview(pb::KeepDesignPreviewRequest {
                project: project.to_string(),
                preview: Some(wire_preview(preview)),
            })
            .await
            .map_err(into_project_error)?;
        Ok(())
    }
}

impl GrpcBoardApi {
    async fn say(
        &self,
        project: &ProjectId,
        work: Option<&WorkId>,
        by: &PlumeName,
        said: &Prose,
        images: &[ChatImage],
    ) -> Result<ChatMessage, ProjectApiError> {
        let response = self
            .project
            .clone()
            .say_in_project(pb::SayInProjectRequest {
                project: project.to_string(),
                work: work.map_or_else(Default::default, ToString::to_string),
                by: by.to_string(),
                text: said.to_string(),
                images: images.iter().map(wire_image).collect(),
            })
            .await
            .map_err(into_project_error)?
            .into_inner();
        response
            .message
            .as_ref()
            .ok_or(WireError::MissingMessage)
            .and_then(message)
            .map_err(unreadable)
    }
}
