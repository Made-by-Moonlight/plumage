use plumage_client_app::{
    Archival, OpenWork, ProjectApi, ProjectApiError, ProjectList, ProjectOpen, ProjectView,
    ShownDesign, chat_notice, show_designs,
};
use plumage_kernel::{
    AerieKind, ChatImage, ChatMessage, ChatProposal, DraftItem, Gate, GateChange, GateKind,
    ImageError, Line, PICTURES_ONLY, Preview, ProjectId, ProposalId, Prose, QuestionId, SentItem,
    TextError, Title, WorkId,
};

use super::{BoardClient, StatementDto, ago, clock, day_label, person, runtime, statement_dto};

pub enum ProjectProblem {
    RuntimeUnavailable,
    BadInput,
    NotAnImage,
    EmptyImage,
    ImageTooLarge,
    TooManyImages,
    UnknownProject,
    UnknownWork,
    BrainRefused,
    ServerUnreachable,
    BoardUnavailable,
    ServerMisbehaved,
    ProposalGone,
    ProposalHandled,
    ProposalRefused,
    NotAPerson,
}

fn chat_images(sent: Vec<ImageDto>) -> Result<Vec<ChatImage>, ProjectFailure> {
    let images = sent
        .into_iter()
        .map(|image| ChatImage::parse(&image.name, image.bytes))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| image_failure(&error))?;
    ChatImage::all(images).map_err(|error| image_failure(&error))
}

pub struct ProjectFailure {
    pub problem: ProjectProblem,
}

fn failed(problem: ProjectProblem) -> ProjectFailure {
    ProjectFailure { problem }
}

fn image_failure(error: &ImageError) -> ProjectFailure {
    failed(match error {
        ImageError::NotAnImage => ProjectProblem::NotAnImage,
        ImageError::Empty => ProjectProblem::EmptyImage,
        ImageError::TooLarge { .. } => ProjectProblem::ImageTooLarge,
        ImageError::TooMany { .. } => ProjectProblem::TooManyImages,
    })
}

fn api_failure(error: &ProjectApiError) -> ProjectFailure {
    failed(match error {
        ProjectApiError::UnknownProject => ProjectProblem::UnknownProject,
        ProjectApiError::UnknownWork => ProjectProblem::UnknownWork,
        ProjectApiError::InvalidFields(_) => ProjectProblem::BadInput,
        ProjectApiError::BrainRefused => ProjectProblem::BrainRefused,
        ProjectApiError::BoardUnavailable => ProjectProblem::BoardUnavailable,
        ProjectApiError::ProposalNotFound => ProjectProblem::ProposalGone,
        ProjectApiError::ProposalHandled { .. } => ProjectProblem::ProposalHandled,
        ProjectApiError::ProposalRefused(_) => ProjectProblem::ProposalRefused,
        ProjectApiError::NotAPerson { .. } => ProjectProblem::NotAPerson,
        ProjectApiError::Unreachable(_) => ProjectProblem::ServerUnreachable,
        ProjectApiError::Contended
        | ProjectApiError::AerieTurnedOff { .. }
        | ProjectApiError::WorkWaitLoop(_)
        | ProjectApiError::NotHeld { .. }
        | ProjectApiError::Unimplemented
        | ProjectApiError::BadResponse(_) => ProjectProblem::ServerMisbehaved,
    })
}

pub struct WorkDto {
    pub id: String,
    pub label: String,
    pub archived: bool,
    pub waiting: Vec<WaitingDto>,
    pub replies: u32,
    pub latest_reply: Option<LatestReplyDto>,
    pub designer: Option<String>,
    pub awaiting_sign_off: Vec<AwaitingDesignDto>,
}

pub struct AwaitingDesignDto {
    pub name: String,
    pub version: u32,
    pub by: String,
    pub clock: String,
    pub at_millis: i64,
}

pub struct LatestReplyDto {
    pub by: String,
    pub is_me: bool,
    pub clock: String,
    pub text: String,
}

pub struct WaitingDto {
    pub question_id: String,
    pub item_title: String,
    pub by: String,
    pub clock: String,
    pub at_millis: i64,
    pub statement: StatementDto,
}

pub struct ImageDto {
    pub name: String,
    pub bytes: Vec<u8>,
}

pub struct DesignPictureDto {
    pub name: String,
    pub version: u32,
    pub picture: Option<ImageDto>,
    pub missing_reason: Option<String>,
    pub link: String,
    pub signed_off_by: Option<String>,
    pub signed_off_clock: Option<String>,
}

pub struct ChatDesignDto {
    pub shown: DesignPictureDto,
    pub earlier: Vec<DesignPictureDto>,
}

pub struct ChatMessageDto {
    pub work: String,
    pub by: String,
    pub is_me: bool,
    pub ago: String,
    pub clock: String,
    pub at_millis: i64,
    pub day: String,
    pub text: String,
    pub images: Vec<ImageDto>,
    pub designs: Vec<ChatDesignDto>,
    pub proposals: Vec<ChatProposalDto>,
    pub sent: Vec<ChatSentDto>,
}

pub struct ChatDraftDto {
    pub name: String,
    pub title: String,
    pub outcome: String,
    pub judge: Vec<String>,
}

pub struct ChatProposalDto {
    pub id: String,
    pub decided: Option<String>,
    pub why: Option<String>,
    pub considered: Vec<String>,
    pub drafts: Vec<ChatDraftDto>,
}

pub struct ChatSentDto {
    pub name: String,
    pub title: String,
    pub work: String,
}

pub struct ProjectDto {
    pub id: String,
    pub title: String,
    pub open: Vec<WorkDto>,
    pub messages: Vec<ChatMessageDto>,
    pub notice: Option<String>,
}

pub struct ProjectSummaryDto {
    pub id: String,
    pub title: String,
    pub open: Vec<WorkDto>,
}

fn work_dto(open: &OpenWork) -> WorkDto {
    WorkDto {
        id: open.work.id.to_string(),
        label: open.work.label.as_str().to_owned(),
        archived: open.work.archived,
        waiting: open
            .asked
            .iter()
            .map(|asked| WaitingDto {
                question_id: asked.question.id.to_string(),
                item_title: asked.title.as_str().to_owned(),
                by: asked.question.opening.by.to_string(),
                clock: clock(asked.question.opening.at),
                at_millis: asked.question.opening.at.get(),
                statement: statement_dto(asked.question.statement()),
            })
            .collect(),
        replies: open.replies,
        latest_reply: open.latest_reply.as_ref().map(|reply| LatestReplyDto {
            by: reply.by.to_string(),
            is_me: reply.by == person(),
            clock: clock(reply.at),
            text: reply.text.to_string(),
        }),
        designer: open.designer.as_ref().map(ToString::to_string),
        awaiting_sign_off: open
            .awaiting_sign_off
            .iter()
            .map(|version| AwaitingDesignDto {
                name: version.name.as_str().to_owned(),
                version: version.version,
                by: version.by.to_string(),
                clock: clock(version.at),
                at_millis: version.at.get(),
            })
            .collect(),
    }
}

fn draft_dto(draft: &DraftItem) -> ChatDraftDto {
    ChatDraftDto {
        name: draft.name.to_string(),
        title: draft.title.as_str().to_owned(),
        outcome: draft.outcome.to_string(),
        judge: draft.judge.iter().map(ToString::to_string).collect(),
    }
}

fn proposal_dto(proposal: &ChatProposal) -> ChatProposalDto {
    ChatProposalDto {
        id: proposal.id.to_string(),
        decided: proposal
            .ruling
            .as_ref()
            .map(|ruling| ruling.decided.to_string()),
        why: proposal
            .ruling
            .as_ref()
            .map(|ruling| ruling.why.to_string()),
        considered: proposal
            .ruling
            .iter()
            .flat_map(|ruling| ruling.considered.iter().map(ToString::to_string))
            .collect(),
        drafts: proposal.drafts.iter().map(draft_dto).collect(),
    }
}

fn sent_dto(sent: &SentItem, work: &WorkId) -> ChatSentDto {
    ChatSentDto {
        name: sent.draft.name.to_string(),
        title: sent.draft.title.as_str().to_owned(),
        work: work.to_string(),
    }
}

const NOT_DRAWN_YET: &str = "No roost has drawn this version yet.";

fn design_picture_dto(shown: &ShownDesign, project: &ProjectId) -> DesignPictureDto {
    let name = shown.version.name.as_str().to_owned();
    let number = shown.version.version;
    let link = format!("plumage:design/{project}/{number}/{name}");
    let (picture, missing_reason, link) = match &shown.preview {
        Some(Preview::Picture(image)) => (
            Some(ImageDto {
                name: image.name.as_str().to_owned(),
                bytes: image.bytes.clone(),
            }),
            None,
            link,
        ),
        Some(Preview::Failed(failure)) => (
            None,
            Some(failure.reason.as_str().to_owned()),
            failure.link.as_str().to_owned(),
        ),
        None => (None, Some(NOT_DRAWN_YET.to_owned()), link),
    };
    DesignPictureDto {
        name,
        version: number,
        picture,
        missing_reason,
        link,
        signed_off_by: shown
            .sign_off
            .as_ref()
            .map(|signed| signed.by.as_str().to_owned()),
        signed_off_clock: shown.sign_off.as_ref().map(|signed| clock(signed.at)),
    }
}

fn chat_designs(
    message: &ChatMessage,
    designs: &[ShownDesign],
    project: &ProjectId,
) -> Vec<ChatDesignDto> {
    designs
        .iter()
        .filter(|made| made.made_in(message))
        .map(|made| ChatDesignDto {
            shown: design_picture_dto(made, project),
            earlier: designs
                .iter()
                .filter(|other| {
                    other.version.name == made.version.name
                        && other.version.version < made.version.version
                })
                .map(|other| design_picture_dto(other, project))
                .collect(),
        })
        .collect()
}

fn message_dto(
    index: usize,
    message: &ChatMessage,
    view: &ProjectView,
    designs: &[ShownDesign],
) -> ChatMessageDto {
    let proposals = view
        .ideas
        .iter()
        .flat_map(|ideas| {
            ideas
                .proposals
                .iter()
                .filter(|proposal| proposal.handled.is_none())
                .filter(move |proposal| ideas.answer_index(proposal, &view.messages) == Some(index))
        })
        .map(proposal_dto)
        .collect();
    let last_of_work = view
        .messages
        .iter()
        .rposition(|other| other.work == message.work)
        == Some(index);
    let sent = view
        .ideas
        .iter()
        .filter(|ideas| last_of_work && ideas.work == message.work)
        .flat_map(|ideas| ideas.sent.iter().map(|sent| sent_dto(sent, &ideas.work)))
        .collect();
    ChatMessageDto {
        work: message.work.to_string(),
        by: message.by.to_string(),
        is_me: message.by == person(),
        ago: ago(view.now, message.at),
        clock: clock(message.at),
        at_millis: message.at.get(),
        day: day_label(view.now, message.at),
        text: message.text.to_string(),
        images: message
            .images
            .iter()
            .map(|image| ImageDto {
                name: image.name.as_str().to_owned(),
                bytes: image.bytes.clone(),
            })
            .collect(),
        designs: chat_designs(message, designs, &view.project.id),
        proposals,
        sent,
    }
}

fn project_dto(view: &ProjectView, designs: &[ShownDesign], notice: Option<&str>) -> ProjectDto {
    ProjectDto {
        id: view.project.id.to_string(),
        title: view.project.title.as_str().to_owned(),
        open: view.open.iter().map(work_dto).collect(),
        messages: view
            .messages
            .iter()
            .enumerate()
            .map(|(index, message)| message_dto(index, message, view, designs))
            .collect(),
        notice: notice.map(str::to_owned),
    }
}

fn gate_change(operation: GateOperation, slug: &str, place: u32) -> Option<GateChange> {
    let place = usize::try_from(place).unwrap_or(usize::MAX);
    Some(match operation {
        GateOperation::Add => match Gate::parse(slug) {
            Ok(gate) => GateChange::Add {
                gate,
                place: Some(place).filter(|place| *place > 0),
            },
            Err(_unusable) => return None,
        },
        GateOperation::Choose => match Gate::parse(slug) {
            Ok(gate) => GateChange::Set(gate),
            Err(_unusable) => return None,
        },
        GateOperation::Remove => GateChange::Remove(GateKind::from_slug(slug)?),
        GateOperation::Move => GateChange::Move {
            gate: GateKind::from_slug(slug)?,
            place,
        },
    })
}

#[derive(Clone, Copy)]
pub enum GateOperation {
    Add,
    Remove,
    Move,
    Choose,
}

impl BoardClient {
    pub fn change_merge_gates(
        &self,
        project: &str,
        operation: GateOperation,
        gate: &str,
        place: u32,
    ) -> Result<(), ProjectFailure> {
        let project = project_id(project)?;
        let change =
            gate_change(operation, gate, place).ok_or_else(|| failed(ProjectProblem::BadInput))?;
        let runtime =
            runtime().map_err(|_unstartable| failed(ProjectProblem::RuntimeUnavailable))?;
        runtime
            .block_on(self.api.change_merge_gates(&project, change, &person()))
            .map(|_changed| ())
            .map_err(|error| api_failure(&error))
    }

    pub fn suspend_project(&self, project: &str) -> Result<(), ProjectFailure> {
        let project = project_id(project)?;
        let runtime =
            runtime().map_err(|_unstartable| failed(ProjectProblem::RuntimeUnavailable))?;
        runtime
            .block_on(self.api.suspend_project(&project, &person(), false))
            .map(|_suspended| ())
            .map_err(|error| api_failure(&error))
    }

    pub fn unsuspend_project(&self, project: &str) -> Result<(), ProjectFailure> {
        let project = project_id(project)?;
        let runtime =
            runtime().map_err(|_unstartable| failed(ProjectProblem::RuntimeUnavailable))?;
        runtime
            .block_on(self.api.unsuspend_project(&project, &person()))
            .map(|_ended| ())
            .map_err(|error| api_failure(&error))
    }
}

impl BoardClient {
    pub fn set_aerie_allowed(
        &self,
        project: &str,
        kind: &str,
        allowed: bool,
    ) -> Result<(), ProjectFailure> {
        let project = project_id(project)?;
        let kind = AerieKind::from_slug(kind).ok_or_else(|| failed(ProjectProblem::BadInput))?;
        let runtime =
            runtime().map_err(|_unstartable| failed(ProjectProblem::RuntimeUnavailable))?;
        runtime
            .block_on(
                self.api
                    .set_aerie_allowed(&project, kind, allowed, &person()),
            )
            .map(|_switches| ())
            .map_err(|error| api_failure(&error))
    }
}

fn project_id(raw: &str) -> Result<ProjectId, ProjectFailure> {
    ProjectId::parse(raw).map_err(|_bad| failed(ProjectProblem::BadInput))
}

fn proposal_id(raw: &str) -> Result<ProposalId, ProjectFailure> {
    ProposalId::parse(raw).map_err(|_bad| failed(ProjectProblem::BadInput))
}

fn work_id(raw: &str) -> Result<WorkId, ProjectFailure> {
    WorkId::parse(raw).map_err(|_bad| failed(ProjectProblem::BadInput))
}

fn summary_dto(listed: &ProjectOpen) -> ProjectSummaryDto {
    ProjectSummaryDto {
        id: listed.project.id.to_string(),
        title: listed.project.title.as_str().to_owned(),
        open: listed.open.iter().map(work_dto).collect(),
    }
}

fn summaries(list: &ProjectList) -> Vec<ProjectSummaryDto> {
    list.projects.iter().map(summary_dto).collect()
}

impl BoardClient {
    pub fn list_projects(&self, archived: bool) -> Result<Vec<ProjectSummaryDto>, ProjectFailure> {
        let runtime =
            runtime().map_err(|_unstartable| failed(ProjectProblem::RuntimeUnavailable))?;
        let list = runtime
            .block_on(self.api.list_projects(archived))
            .map_err(|error| api_failure(&error))?;
        Ok(summaries(&list))
    }

    pub fn start_project(&self, title: &str) -> Result<ProjectSummaryDto, ProjectFailure> {
        let title = Title::parse(title).map_err(|_bad| failed(ProjectProblem::BadInput))?;
        let runtime =
            runtime().map_err(|_unstartable| failed(ProjectProblem::RuntimeUnavailable))?;
        let started = runtime
            .block_on(self.api.start_project(&title))
            .map_err(|error| api_failure(&error))?;
        Ok(ProjectSummaryDto {
            id: started.id.to_string(),
            title: started.title.as_str().to_owned(),
            open: Vec::new(),
        })
    }

    pub fn read_project(
        &self,
        project: &str,
        only: Option<String>,
        archived: bool,
    ) -> Result<ProjectDto, ProjectFailure> {
        let project = project_id(project)?;
        let only = only.as_deref().map(work_id).transpose()?;
        let runtime =
            runtime().map_err(|_unstartable| failed(ProjectProblem::RuntimeUnavailable))?;
        let view = runtime
            .block_on(self.api.read_project(&project, only.as_ref(), archived))
            .map_err(|error| api_failure(&error))?;
        let designs = runtime
            .block_on(show_designs(&self.api, &project))
            .map_err(|error| api_failure(&error))?;
        let notice = runtime.block_on(chat_notice(self.roost.as_ref()));
        Ok(project_dto(&view, &designs, notice))
    }

    pub fn check_chat_image(&self, image: ImageDto) -> Result<(), ProjectFailure> {
        ChatImage::parse(&image.name, image.bytes)
            .map(|_image| ())
            .map_err(|error| image_failure(&error))
    }

    pub fn say_in_project(
        &self,
        project: &str,
        work: Option<String>,
        question: Option<String>,
        text: &str,
        images: Vec<ImageDto>,
    ) -> Result<(), ProjectFailure> {
        let project = project_id(project)?;
        let work = work.as_deref().map(work_id).transpose()?;
        let question = question
            .as_deref()
            .map(|raw| QuestionId::parse(raw).map_err(|_bad| failed(ProjectProblem::BadInput)))
            .transpose()?;
        let images = chat_images(images)?;
        let text = match Prose::parse(text) {
            Err(TextError::Blank) if !images.is_empty() => Prose::parse(PICTURES_ONLY),
            said => said,
        }
        .map_err(|_bad| failed(ProjectProblem::BadInput))?;
        let runtime =
            runtime().map_err(|_unstartable| failed(ProjectProblem::RuntimeUnavailable))?;
        let said = match &work {
            Some(work) => runtime.block_on(self.api.reply_in_project(
                &project,
                work,
                &person(),
                &text,
                &images,
                question.as_ref(),
            )),
            None => {
                runtime.block_on(
                    self.api
                        .say_in_project(&project, None, &person(), &text, &images),
                )
            }
        };
        said.map(|_said| ()).map_err(|error| api_failure(&error))
    }

    pub fn sign_off_design(
        &self,
        project: &str,
        name: &str,
        version: u32,
    ) -> Result<(), ProjectFailure> {
        let project = project_id(project)?;
        let name = Line::parse(name).map_err(|_bad| failed(ProjectProblem::BadInput))?;
        let runtime =
            runtime().map_err(|_unstartable| failed(ProjectProblem::RuntimeUnavailable))?;
        runtime
            .block_on(
                self.api
                    .sign_off_design(&project, &name, Some(version), &person()),
            )
            .map(|_signed| ())
            .map_err(|error| api_failure(&error))
    }

    pub fn accept_chat_proposal(
        &self,
        project: &str,
        proposal: &str,
    ) -> Result<(), ProjectFailure> {
        let project = project_id(project)?;
        let proposal = proposal_id(proposal)?;
        let runtime =
            runtime().map_err(|_unstartable| failed(ProjectProblem::RuntimeUnavailable))?;
        runtime
            .block_on(
                self.api
                    .accept_chat_proposal(&project, &proposal, &person()),
            )
            .map(|_accepted| ())
            .map_err(|error| api_failure(&error))
    }

    pub fn discard_chat_proposal(
        &self,
        project: &str,
        proposal: &str,
    ) -> Result<(), ProjectFailure> {
        let project = project_id(project)?;
        let proposal = proposal_id(proposal)?;
        let runtime =
            runtime().map_err(|_unstartable| failed(ProjectProblem::RuntimeUnavailable))?;
        runtime
            .block_on(
                self.api
                    .discard_chat_proposal(&project, &proposal, &person()),
            )
            .map_err(|error| api_failure(&error))
    }

    pub fn archive_work(
        &self,
        project: &str,
        work: Vec<String>,
        anyway: bool,
    ) -> Result<Vec<String>, ProjectFailure> {
        let project = project_id(project)?;
        let work = work
            .iter()
            .map(|raw| work_id(raw))
            .collect::<Result<Vec<_>, _>>()?;
        let runtime =
            runtime().map_err(|_unstartable| failed(ProjectProblem::RuntimeUnavailable))?;
        let archival = runtime
            .block_on(self.api.archive_work(&project, &work, anyway))
            .map_err(|error| api_failure(&error))?;
        Ok(match archival {
            Archival::Done => Vec::new(),
            Archival::Waiting(waiting) => waiting.iter().map(ToString::to_string).collect(),
        })
    }

    pub fn restore_work(&self, project: &str, work: Vec<String>) -> Result<(), ProjectFailure> {
        let project = project_id(project)?;
        let work = work
            .iter()
            .map(|raw| work_id(raw))
            .collect::<Result<Vec<_>, _>>()?;
        let runtime =
            runtime().map_err(|_unstartable| failed(ProjectProblem::RuntimeUnavailable))?;
        runtime
            .block_on(self.api.restore_work(&project, &work))
            .map_err(|error| api_failure(&error))
    }

    pub fn remove_work(&self, project: &str, work: &str) -> Result<(), ProjectFailure> {
        let project = project_id(project)?;
        let work = work_id(work)?;
        let runtime =
            runtime().map_err(|_unstartable| failed(ProjectProblem::RuntimeUnavailable))?;
        runtime
            .block_on(self.api.remove_work(&project, &work))
            .map_err(|error| api_failure(&error))
    }

    pub fn remove_project(&self, project: &str) -> Result<(), ProjectFailure> {
        let project = project_id(project)?;
        let runtime =
            runtime().map_err(|_unstartable| failed(ProjectProblem::RuntimeUnavailable))?;
        runtime
            .block_on(self.api.remove_project(&project))
            .map_err(|error| api_failure(&error))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use plumage_kernel::Approval;

    #[test]
    fn a_gate_change_needs_a_known_gate() {
        assert!(gate_change(GateOperation::Remove, "no-such-gate", 0).is_none());
        assert_eq!(
            gate_change(GateOperation::Add, "your-approval", 0),
            Some(GateChange::Add {
                gate: Gate::YourApproval(Approval::ProtectedFiles),
                place: None
            })
        );
        assert_eq!(
            gate_change(GateOperation::Move, "your-approval", 4),
            Some(GateChange::Move {
                gate: GateKind::YourApproval,
                place: 4
            })
        );
        assert_eq!(
            gate_change(GateOperation::Choose, "your-approval:everything", 0),
            Some(GateChange::Set(Gate::YourApproval(Approval::Everything)))
        );
        assert!(gate_change(GateOperation::Choose, "your-approval:sometimes", 0).is_none());
    }
}
