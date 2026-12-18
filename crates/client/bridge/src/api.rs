use std::path::PathBuf;
use std::sync::OnceLock;

use flutter_rust_bridge::frb;
use plumage_client_api::{GrpcBoardApi, is_on_this_machine};
use plumage_client_app::{
    AnswerQuestionError, AskedQuestion, BoardActions, BoardView, Card, CardState, CloseThreadError,
    Column, ColumnKind, DecideQuestionError, DesignActions, DesignView, Designing,
    DiscardDraftError, DraftWorkError, EditDecisionError, ListQuestionsError, LoadBoardError,
    LoadThreadsError, LocalServices, Machine, NewThread, ProposalActionError, QuestionsView,
    RecordDecisionError, RequestContextError, SayInThreadError, SendDraftsError, ServiceState,
    StartThreadError, SwitchDesignAgentError, ThreadView, age_label, full_reason,
};
use plumage_client_control::{RoostSocket, default_home};
use plumage_client_systemd::SystemdUnits;
use plumage_kernel::{
    AnswerText, CheckCommand, Decision, DecisionId, DraftItem, ItemKind, ItemName, Line, Outcome,
    PlumeName, Proposal, ProposalId, Prose, QuestionId, Recorded, Remark, RepoName, Ruling, Stage,
    Statement, Step, Tag, TextError, ThreadId, Title, Turn, UnixMillis,
};
use tokio::runtime::Runtime;

pub enum BoardFailure {
    BadServerUrl,
    RuntimeUnavailable,
    ServerUnreachable,
    BoardUnavailable,
    ServerMisbehaved,
}

pub enum CardKind {
    Work,
    Verification,
}

pub enum AnswerProblem {
    Blank,
    TooLong,
    Unreadable,
    QuestionGone,
    AlreadyAnswered,
    Withdrawn,
    ContextAlreadyWanted,
    Contended,
    RuntimeUnavailable,
    ServerUnreachable,
    BoardUnavailable,
    ServerMisbehaved,
}

pub struct AnswerFailure {
    pub problem: AnswerProblem,
    pub settled_by: Option<String>,
}

pub enum CardStatus {
    Open,
    Waiting,
    InProgress,
    Done,
}

pub enum ColumnId {
    Waiting,
    InProgress,
    Open,
    DoneRecently,
}

pub struct CardDto {
    pub name: String,
    pub subtitle: String,
    pub kind: CardKind,
    pub status: CardStatus,
    pub holder: Option<String>,
    pub when: String,
    pub tags: Vec<String>,
    pub question_id: Option<String>,
}

pub struct ColumnDto {
    pub id: ColumnId,
    pub heading: String,
    pub cards: Vec<CardDto>,
}

pub struct BoardDto {
    pub waiting: ColumnDto,
    pub columns: Vec<ColumnDto>,
}

pub struct ChoiceDto {
    pub text: String,
    pub leads_to: String,
}

pub struct StatementDto {
    pub question: String,
    pub why_it_matters: String,
    pub facts: String,
    pub choices: Vec<ChoiceDto>,
}

pub enum TurnKind {
    Asked,
    Explained,
    MoreWanted,
    Answered,
    Withdrawn,
}

pub struct TurnDto {
    pub kind: TurnKind,
    pub by: String,
    pub age: String,
    pub words: Option<String>,
    pub statement: Option<StatementDto>,
}

pub enum QuestionStage {
    AwaitsPerson,
    AwaitsPlume,
    Settled,
}

pub struct QuestionDto {
    pub id: String,
    pub item: String,
    pub item_title: String,
    pub outcome: Option<String>,
    pub plume: String,
    pub age: String,
    pub stage: QuestionStage,
    pub awaited_plume: Option<String>,
    pub statement: StatementDto,
    pub turns: Vec<TurnDto>,
}

pub struct QuestionsDto {
    pub open: Vec<QuestionDto>,
    pub unclear: Vec<QuestionDto>,
    pub settled: Vec<QuestionDto>,
}

pub enum ServerHere {
    Unknown,
    Stopped,
    Running,
}

pub struct StartFailure {
    pub reason: String,
}

struct Local {
    roost: RoostSocket,
    services: LocalServices<SystemdUnits>,
}

#[frb(opaque)]
pub struct BoardClient {
    api: GrpcBoardApi,
    local: Option<Local>,
}

fn local(server: &str) -> Option<Local> {
    let list = std::env::var("PLUMAGE_SERVICES").unwrap_or_default();
    let manager = match SystemdUnits::from_list(&list) {
        Ok(_) if list.is_empty() => return None,
        Ok(manager) => manager,
        Err(error) => {
            eprintln!("plumage-desktop: PLUMAGE_SERVICES is not usable: {error}");
            return None;
        }
    };
    let variable = |name: &str| std::env::var_os(name).map(PathBuf::from);
    let home = variable("PLUMAGE_HOME").or_else(|| default_home(variable))?;
    Some(Local {
        roost: RoostSocket::of(&home),
        services: LocalServices {
            manager,
            server_is_here: is_on_this_machine(server),
        },
    })
}

fn runtime() -> Result<&'static Runtime, BoardFailure> {
    static RUNTIME: OnceLock<std::io::Result<Runtime>> = OnceLock::new();
    match RUNTIME.get_or_init(Runtime::new) {
        Ok(runtime) => Ok(runtime),
        Err(_unstartable) => Err(BoardFailure::RuntimeUnavailable),
    }
}

impl BoardClient {
    pub fn connect(server: &str) -> Result<BoardClient, BoardFailure> {
        let _inside_runtime = runtime()?.enter();
        GrpcBoardApi::new(server)
            .map(|api| BoardClient {
                api,
                local: local(server),
            })
            .map_err(|_bad_url| BoardFailure::BadServerUrl)
    }

    fn machine<'a>(
        &'a self,
        local: &'a Local,
    ) -> Machine<'a, RoostSocket, GrpcBoardApi, SystemdUnits> {
        Machine {
            roost: &local.roost,
            board: &self.api,
            services: &local.services,
        }
    }

    pub fn server_here(&self) -> ServerHere {
        let (Ok(runtime), Some(local)) = (runtime(), &self.local) else {
            return ServerHere::Unknown;
        };
        match runtime.block_on(self.machine(local).server()) {
            Ok(ServiceState::Stopped | ServiceState::Stopping) => ServerHere::Stopped,
            Ok(ServiceState::Running) => ServerHere::Running,
            Ok(ServiceState::NotInstalled) | Err(_) => ServerHere::Unknown,
        }
    }

    pub fn start_plumage(&self) -> Result<(), StartFailure> {
        let failed = |reason: &str| StartFailure {
            reason: reason.to_owned(),
        };
        let local = self.local.as_ref();
        let local = local.ok_or_else(|| failed("its services are not known"))?;
        runtime()
            .map_err(|_unstartable| failed("the app has no async runtime"))?
            .block_on(self.machine(local).start())
            .map_err(|error| failed(&full_reason(&error)))
    }

    pub fn load(&self) -> Result<BoardDto, BoardFailure> {
        let view = runtime()?
            .block_on(BoardActions { api: &self.api }.load())
            .map_err(|error| match error {
                LoadBoardError::ServerUnreachable(_) => BoardFailure::ServerUnreachable,
                LoadBoardError::BoardUnavailable => BoardFailure::BoardUnavailable,
                LoadBoardError::ServerMisbehaved(_) => BoardFailure::ServerMisbehaved,
            })?;
        Ok(board_dto(&view))
    }

    pub fn questions(&self) -> Result<QuestionsDto, BoardFailure> {
        let view = runtime()?
            .block_on(BoardActions { api: &self.api }.questions())
            .map_err(|error| match error {
                ListQuestionsError::ServerUnreachable(_) => BoardFailure::ServerUnreachable,
                ListQuestionsError::BoardUnavailable => BoardFailure::BoardUnavailable,
                ListQuestionsError::ServerMisbehaved(_) => BoardFailure::ServerMisbehaved,
            })?;
        Ok(questions_dto(&view))
    }

    pub fn answer(&self, question_id: &str, text: &str) -> Result<(), AnswerFailure> {
        let question = question_id_in(question_id)?;
        let text = AnswerText::parse(text).map_err(|error| bad_text(&error))?;
        let actions = BoardActions { api: &self.api };
        runtime()
            .map_err(|_unstartable| not_answered(AnswerProblem::RuntimeUnavailable))?
            .block_on(actions.answer(&question, &person(), &text))
            .map(|_answered| ())
            .map_err(|error| refused_answer(&error))
    }

    pub fn request_context(&self, question_id: &str, missing: &str) -> Result<(), AnswerFailure> {
        let question = question_id_in(question_id)?;
        let missing = (!missing.trim().is_empty())
            .then(|| Remark::parse(missing).map_err(|error| bad_text(&error)))
            .transpose()?;
        let actions = BoardActions { api: &self.api };
        runtime()
            .map_err(|_unstartable| not_answered(AnswerProblem::RuntimeUnavailable))?
            .block_on(actions.request_context(&question, &person(), missing.as_ref()))
            .map(|_unclear| ())
            .map_err(|error| refused_request(&error))
    }
}

fn person() -> PlumeName {
    PlumeName::for_person(&std::env::var("USER").unwrap_or_default())
}

fn question_id_in(raw: &str) -> Result<QuestionId, AnswerFailure> {
    QuestionId::parse(raw).map_err(|_not_an_id| not_answered(AnswerProblem::QuestionGone))
}

fn bad_text(error: &TextError) -> AnswerFailure {
    not_answered(match error {
        TextError::Blank => AnswerProblem::Blank,
        TextError::TooLong { .. } => AnswerProblem::TooLong,
        TextError::Space | TextError::ControlCharacter(_) | TextError::NotABranch => {
            AnswerProblem::Unreadable
        }
    })
}

fn settled(problem: AnswerProblem, by: &PlumeName) -> AnswerFailure {
    AnswerFailure {
        problem,
        settled_by: Some(by.to_string()),
    }
}

fn not_answered(problem: AnswerProblem) -> AnswerFailure {
    AnswerFailure {
        problem,
        settled_by: None,
    }
}

fn refused_answer(error: &AnswerQuestionError) -> AnswerFailure {
    match error {
        AnswerQuestionError::NotFound => not_answered(AnswerProblem::QuestionGone),
        AnswerQuestionError::AlreadyAnswered { by } => settled(AnswerProblem::AlreadyAnswered, by),
        AnswerQuestionError::Withdrawn { by } => settled(AnswerProblem::Withdrawn, by),
        AnswerQuestionError::Contended => not_answered(AnswerProblem::Contended),
        AnswerQuestionError::InvalidFields(_) | AnswerQuestionError::ServerMisbehaved(_) => {
            not_answered(AnswerProblem::ServerMisbehaved)
        }
        AnswerQuestionError::ServerUnreachable(_) => not_answered(AnswerProblem::ServerUnreachable),
        AnswerQuestionError::BoardUnavailable => not_answered(AnswerProblem::BoardUnavailable),
    }
}

fn refused_request(error: &RequestContextError) -> AnswerFailure {
    match error {
        RequestContextError::NotFound => not_answered(AnswerProblem::QuestionGone),
        RequestContextError::AlreadyAnswered { by } => settled(AnswerProblem::AlreadyAnswered, by),
        RequestContextError::Withdrawn { by } => settled(AnswerProblem::Withdrawn, by),
        RequestContextError::AlreadyWanted { by } => {
            settled(AnswerProblem::ContextAlreadyWanted, by)
        }
        RequestContextError::Contended => not_answered(AnswerProblem::Contended),
        RequestContextError::InvalidFields(_) | RequestContextError::ServerMisbehaved(_) => {
            not_answered(AnswerProblem::ServerMisbehaved)
        }
        RequestContextError::ServerUnreachable(_) => not_answered(AnswerProblem::ServerUnreachable),
        RequestContextError::BoardUnavailable => not_answered(AnswerProblem::BoardUnavailable),
    }
}

fn questions_dto(view: &QuestionsView) -> QuestionsDto {
    let all = |asked: &[AskedQuestion]| {
        let questions = asked.iter().map(|asked| question_dto(asked, view.now));
        questions.collect()
    };
    QuestionsDto {
        open: all(&view.open),
        unclear: all(&view.unclear),
        settled: all(&view.settled),
    }
}

fn statement_dto(statement: &Statement) -> StatementDto {
    let choices = statement.choices.as_slice().iter().map(|choice| ChoiceDto {
        text: choice.text.to_string(),
        leads_to: choice.leads_to.to_string(),
    });
    StatementDto {
        question: statement.question.to_string(),
        why_it_matters: statement.why_it_matters.to_string(),
        facts: statement.facts.to_string(),
        choices: choices.collect(),
    }
}

fn turn_dto(turn: &Turn, is_first: bool, now: UnixMillis) -> TurnDto {
    let (kind, words, statement) = match &turn.step {
        Step::Stated(stated) if is_first => (TurnKind::Asked, None, Some(statement_dto(stated))),
        Step::Stated(stated) => (TurnKind::Explained, None, Some(statement_dto(stated))),
        Step::MoreWanted(missing) => (
            TurnKind::MoreWanted,
            missing.as_ref().map(ToString::to_string),
            None,
        ),
        Step::Answered(answer) => (TurnKind::Answered, Some(answer.to_string()), None),
        Step::Withdrawn(reason) => (TurnKind::Withdrawn, Some(reason.to_string()), None),
    };
    TurnDto {
        kind,
        by: turn.by.to_string(),
        age: format!("{} ago", age_label(now, turn.at)),
        words,
        statement,
    }
}

fn question_dto(asked: &AskedQuestion, now: UnixMillis) -> QuestionDto {
    let question = &asked.question;
    let (stage, awaited_plume) = match question.stage() {
        Stage::AwaitsPerson => (QuestionStage::AwaitsPerson, None),
        Stage::AwaitsPlume { .. } => (QuestionStage::AwaitsPlume, Some(asked.awaited_plume())),
        Stage::Settled(_) => (QuestionStage::Settled, None),
    };
    let turns = question.turns().enumerate();
    QuestionDto {
        id: question.id.to_string(),
        item: question.item.to_string(),
        item_title: asked.title.as_str().to_owned(),
        outcome: asked.outcome.as_ref().map(ToString::to_string),
        plume: question.asked_by().to_string(),
        age: format!("{} ago", age_label(now, question.opening.at)),
        stage,
        awaited_plume,
        statement: statement_dto(question.statement()),
        turns: turns
            .map(|(number, turn)| turn_dto(&turn, number == 0, now))
            .collect(),
    }
}

fn board_dto(view: &BoardView) -> BoardDto {
    BoardDto {
        waiting: column_dto(&view.waiting, view),
        columns: view
            .columns
            .iter()
            .map(|column| column_dto(column, view))
            .collect(),
    }
}

fn column_dto(column: &Column, view: &BoardView) -> ColumnDto {
    ColumnDto {
        id: match column.kind {
            ColumnKind::WaitingForAnswer => ColumnId::Waiting,
            ColumnKind::InProgress => ColumnId::InProgress,
            ColumnKind::Open => ColumnId::Open,
            ColumnKind::DoneRecently => ColumnId::DoneRecently,
        },
        heading: column.kind.heading().to_owned(),
        cards: column
            .cards
            .iter()
            .map(|card| card_dto(card, view))
            .collect(),
    }
}

fn card_dto(card: &Card, view: &BoardView) -> CardDto {
    CardDto {
        name: card.name.to_string(),
        subtitle: card.subtitle(),
        kind: match card.kind {
            ItemKind::Work => CardKind::Work,
            ItemKind::Verification => CardKind::Verification,
        },
        status: match card.state {
            CardState::Open => CardStatus::Open,
            CardState::Waiting(_) => CardStatus::Waiting,
            CardState::Claimed { .. } => CardStatus::InProgress,
            CardState::Done { .. } => CardStatus::Done,
        },
        holder: card.holder().map(ToString::to_string),
        when: card.when(view.now),
        tags: card.tags.iter().map(ToString::to_string).collect(),
        question_id: card.question().map(|question| question.id.to_string()),
    }
}

pub enum DesignProblem {
    Blank,
    TooLong,
    Unreadable,
    BadName,
    ThreadGone,
    Closed,
    DecisionGone,
    UnknownDecision,
    DraftSent,
    NoSuchDraft,
    NothingToSend,
    NameTaken,
    UnknownNeed,
    QuestionGone,
    AlreadyAnswered,
    Withdrawn,
    NotFromAThread,
    OnlyProposes,
    ProposalGone,
    ProposalHandled,
    Contended,
    RuntimeUnavailable,
    ServerUnreachable,
    BoardUnavailable,
    ServerMisbehaved,
}

pub struct DesignFailure {
    pub problem: DesignProblem,
    pub field: Option<String>,
    pub by: Option<String>,
    pub named: Option<String>,
}

pub struct MessageDto {
    pub by: String,
    pub age: String,
    pub text: String,
    pub designer: bool,
}

pub struct ProposalDto {
    pub id: String,
    pub by: String,
    pub age: String,
    pub decided: Option<String>,
    pub why: Option<String>,
    pub considered: Vec<String>,
    pub drafts: Vec<DraftDto>,
    pub handled_by: Option<String>,
    pub accepted: bool,
}

pub enum DesigningKind {
    Off,
    Ready,
    Writing,
    Waiting,
    NobodyAround,
}

pub struct WordingDto {
    pub by: String,
    pub age: String,
    pub decided: String,
    pub why: String,
    pub considered: Vec<String>,
}

pub struct DecisionDto {
    pub id: String,
    pub answers: Option<String>,
    pub first_by: String,
    pub first_age: String,
    pub now: WordingDto,
    pub earlier: Vec<WordingDto>,
}

pub struct DraftDto {
    pub name: String,
    pub title: String,
    pub decision: String,
    pub outcome: String,
    pub why: Option<String>,
    pub repo: Option<String>,
    pub tags: Vec<String>,
    pub checks: Vec<String>,
    pub paths: Vec<String>,
    pub out_of_scope: Vec<String>,
    pub needs: Vec<String>,
}

pub struct SentDto {
    pub draft: DraftDto,
    pub by: String,
    pub age: String,
}

pub enum EntryKind {
    Message,
    Decision,
    Question,
    Proposal,
}

pub struct EntryDto {
    pub kind: EntryKind,
    pub message: Option<MessageDto>,
    pub decision: Option<DecisionDto>,
    pub question: Option<QuestionDto>,
    pub proposal: Option<ProposalDto>,
}

pub struct ThreadDto {
    pub id: String,
    pub title: String,
    pub tags: Vec<String>,
    pub repo: Option<String>,
    pub started_by: String,
    pub active: String,
    pub closed_by: Option<String>,
    pub summary: String,
    pub entries: Vec<EntryDto>,
    pub decisions: Vec<DecisionDto>,
    pub open_questions: Vec<QuestionDto>,
    pub drafts: Vec<DraftDto>,
    pub sent: Vec<SentDto>,
    pub design_agent: bool,
    pub designing: DesigningKind,
    pub designing_by: Option<String>,
    pub open_proposals: Vec<ProposalDto>,
}

pub struct DesignDto {
    pub threads: Vec<ThreadDto>,
    pub waiting_questions: u32,
}

pub struct DraftInput {
    pub name: String,
    pub title: String,
    pub decision: String,
    pub outcome: String,
    pub why: String,
    pub repo: String,
    pub tags: String,
    pub checks: Vec<String>,
    pub paths: Vec<String>,
    pub out_of_scope: Vec<String>,
    pub needs: String,
}

pub struct RulingInput {
    pub decided: String,
    pub why: String,
    pub considered: Vec<String>,
}

impl BoardClient {
    pub fn design(&self) -> Result<DesignDto, BoardFailure> {
        let view = runtime()?
            .block_on(DesignActions { api: &self.api }.load())
            .map_err(|error| match error {
                LoadThreadsError::ServerUnreachable(_) => BoardFailure::ServerUnreachable,
                LoadThreadsError::BoardUnavailable => BoardFailure::BoardUnavailable,
                LoadThreadsError::ServerMisbehaved(_) => BoardFailure::ServerMisbehaved,
            })?;
        Ok(design_dto(&view))
    }

    pub fn start_thread(
        &self,
        title: &str,
        tags: &str,
        repo: &str,
        first: &str,
        design_agent: bool,
    ) -> Result<String, DesignFailure> {
        let new = NewThread {
            title: Title::parse(title)
                .map_err(|_untitled| field(DesignProblem::Unreadable, "title"))?,
            tags: words(tags, "tags", Tag::parse)?,
            repo: given(repo, "repo", RepoName::parse)?,
            by: person(),
            first: given(first, "text", Prose::parse)?,
            design_agent,
        };
        let started = design_runtime()?.block_on(DesignActions { api: &self.api }.start(&new));
        started
            .map(|thread| thread.id.to_string())
            .map_err(|error| start_thread_refused(&error))
    }

    pub fn say(&self, thread: &str, text: &str) -> Result<(), DesignFailure> {
        let (id, text) = (thread_id(thread)?, text_in(text, "text", Prose::parse)?);
        let said =
            design_runtime()?.block_on(DesignActions { api: &self.api }.say(&id, &person(), &text));
        said.map(|_thread| ())
            .map_err(|error| say_in_thread_refused(&error))
    }

    pub fn close_thread(&self, thread: &str, reopen: bool) -> Result<(), DesignFailure> {
        let id = thread_id(thread)?;
        let closed = design_runtime()?.block_on(DesignActions { api: &self.api }.close(
            &id,
            &person(),
            reopen,
        ));
        closed
            .map(|_thread| ())
            .map_err(|error| close_thread_refused(&error))
    }

    pub fn switch_design_agent(&self, thread: &str, on: bool) -> Result<(), DesignFailure> {
        let id = thread_id(thread)?;
        let switched = design_runtime()?
            .block_on(DesignActions { api: &self.api }.switch_design_agent(&id, on));
        switched
            .map(|_thread| ())
            .map_err(|error| switch_refused(&error))
    }

    pub fn accept_proposal(
        &self,
        proposal: &str,
        edited: Option<RulingInput>,
    ) -> Result<(), DesignFailure> {
        let id = name_in(proposal, "proposal", ProposalId::parse)?;
        let edited = edited.as_ref().map(ruling_in).transpose()?;
        let accepted = design_runtime()?.block_on(
            DesignActions { api: &self.api }.accept_proposal(&id, &person(), edited.as_ref()),
        );
        accepted
            .map(|_thread| ())
            .map_err(|error| proposal_refused(&error))
    }

    pub fn discard_proposal(&self, proposal: &str) -> Result<(), DesignFailure> {
        let id = name_in(proposal, "proposal", ProposalId::parse)?;
        let discarded = design_runtime()?
            .block_on(DesignActions { api: &self.api }.discard_proposal(&id, &person()));
        discarded
            .map(|_thread| ())
            .map_err(|error| proposal_refused(&error))
    }

    pub fn record_decision(
        &self,
        thread: &str,
        ruling: RulingInput,
    ) -> Result<String, DesignFailure> {
        let (id, ruling) = (thread_id(thread)?, ruling_in(&ruling)?);
        let decided = design_runtime()?.block_on(DesignActions { api: &self.api }.decide(
            &id,
            &person(),
            &ruling,
        ));
        decided
            .map(|decision| decision.id.to_string())
            .map_err(|error| record_decision_refused(&error))
    }

    pub fn edit_decision(&self, decision: &str, ruling: RulingInput) -> Result<(), DesignFailure> {
        let id = name_in(decision, "decision", DecisionId::parse)?;
        let ruling = ruling_in(&ruling)?;
        let edited = design_runtime()?.block_on(DesignActions { api: &self.api }.edit(
            &id,
            &person(),
            &ruling,
        ));
        edited
            .map(|_decision| ())
            .map_err(|error| edit_decision_refused(&error))
    }

    pub fn draft_work(&self, thread: &str, draft: DraftInput) -> Result<(), DesignFailure> {
        let id = thread_id(thread)?;
        let draft = DraftItem {
            name: name_in(&draft.name, "name", ItemName::parse)?,
            title: Title::parse(&draft.title)
                .map_err(|_untitled| field(DesignProblem::Unreadable, "title"))?,
            decision: name_in(&draft.decision, "decision", DecisionId::parse)?,
            tags: words(&draft.tags, "tags", Tag::parse)?
                .into_iter()
                .collect(),
            outcome: text_in(&draft.outcome, "outcome", Outcome::parse)?,
            why: given(&draft.why, "why", Prose::parse)?,
            repo: given(&draft.repo, "repo", RepoName::parse)?,
            checks: lines(&draft.checks, "checks", CheckCommand::parse)?,
            paths: lines(&draft.paths, "paths", Line::parse)?,
            out_of_scope: lines(&draft.out_of_scope, "out_of_scope", Line::parse)?,
            needs: words(&draft.needs, "needs", ItemName::parse)?
                .into_iter()
                .collect(),
        };
        let drafted =
            design_runtime()?.block_on(DesignActions { api: &self.api }.draft(&id, &draft));
        drafted
            .map(|_thread| ())
            .map_err(|error| draft_work_refused(&error))
    }

    pub fn discard_draft(&self, thread: &str, name: &str) -> Result<(), DesignFailure> {
        let (id, name) = (thread_id(thread)?, name_in(name, "name", ItemName::parse)?);
        let discarded =
            design_runtime()?.block_on(DesignActions { api: &self.api }.discard(&id, &name));
        discarded
            .map(|_thread| ())
            .map_err(|error| discard_draft_refused(&error))
    }

    pub fn send_drafts(&self, thread: &str) -> Result<Vec<String>, DesignFailure> {
        let id = thread_id(thread)?;
        let sent =
            design_runtime()?.block_on(DesignActions { api: &self.api }.send(&id, &person()));
        sent.map(|sent| sent.items.iter().map(ToString::to_string).collect())
            .map_err(|error| send_drafts_refused(&error))
    }

    pub fn decide_question(
        &self,
        question_id: &str,
        answer: &str,
        ruling: RulingInput,
    ) -> Result<(), DesignFailure> {
        let question = name_in(question_id, "question", QuestionId::parse)?;
        let answer = text_in(answer, "answer", AnswerText::parse)?;
        let ruling = ruling_in(&ruling)?;
        let actions = DesignActions { api: &self.api };
        let decided = design_runtime()?.block_on(actions.decide_question(
            &question,
            &person(),
            &answer,
            &ruling,
        ));
        decided
            .map(|_decided| ())
            .map_err(|error| decide_question_refused(&error))
    }
}

fn refused(problem: DesignProblem) -> DesignFailure {
    DesignFailure {
        problem,
        field: None,
        by: None,
        named: None,
    }
}

fn field(problem: DesignProblem, name: &str) -> DesignFailure {
    DesignFailure {
        field: Some(name.to_owned()),
        ..refused(problem)
    }
}

fn by_whom(problem: DesignProblem, by: &PlumeName) -> DesignFailure {
    DesignFailure {
        by: Some(by.to_string()),
        ..refused(problem)
    }
}

fn naming(problem: DesignProblem, named: &impl ToString) -> DesignFailure {
    DesignFailure {
        named: Some(named.to_string()),
        ..refused(problem)
    }
}

fn design_runtime() -> Result<&'static Runtime, DesignFailure> {
    runtime().map_err(|_unstartable| refused(DesignProblem::RuntimeUnavailable))
}

fn text_problem(error: &TextError) -> DesignProblem {
    match error {
        TextError::Blank => DesignProblem::Blank,
        TextError::TooLong { .. } => DesignProblem::TooLong,
        TextError::Space | TextError::ControlCharacter(_) | TextError::NotABranch => {
            DesignProblem::Unreadable
        }
    }
}

fn text_in<T>(
    raw: &str,
    name: &str,
    parse: impl Fn(&str) -> Result<T, TextError>,
) -> Result<T, DesignFailure> {
    parse(raw.trim()).map_err(|error| field(text_problem(&error), name))
}

fn given<T>(
    raw: &str,
    name: &str,
    parse: impl Fn(&str) -> Result<T, TextError>,
) -> Result<Option<T>, DesignFailure> {
    (!raw.trim().is_empty())
        .then(|| text_in(raw, name, &parse))
        .transpose()
}

fn lines<T>(
    raw: &[String],
    name: &str,
    parse: impl Fn(&str) -> Result<T, TextError>,
) -> Result<Vec<T>, DesignFailure> {
    raw.iter()
        .filter(|line| !line.trim().is_empty())
        .map(|line| text_in(line, name, &parse))
        .collect()
}

fn name_in<T, E>(
    raw: &str,
    name: &str,
    parse: impl Fn(&str) -> Result<T, E>,
) -> Result<T, DesignFailure> {
    parse(raw.trim()).map_err(|_bad_name| field(DesignProblem::BadName, name))
}

fn words<T, E>(
    raw: &str,
    name: &str,
    parse: impl Fn(&str) -> Result<T, E>,
) -> Result<Vec<T>, DesignFailure> {
    raw.split([' ', ','])
        .filter(|word| !word.is_empty())
        .map(|word| name_in(word, name, &parse))
        .collect()
}

fn thread_id(raw: &str) -> Result<ThreadId, DesignFailure> {
    ThreadId::parse(raw).map_err(|_not_an_id| refused(DesignProblem::ThreadGone))
}

fn ruling_in(ruling: &RulingInput) -> Result<Ruling, DesignFailure> {
    Ok(Ruling {
        decided: text_in(&ruling.decided, "decided", Line::parse)?,
        why: text_in(&ruling.why, "why", Prose::parse)?,
        considered: lines(&ruling.considered, "considered", Line::parse)?,
    })
}

fn start_thread_refused(error: &StartThreadError) -> DesignFailure {
    match error {
        StartThreadError::Contended => refused(DesignProblem::Contended),
        StartThreadError::InvalidFields(_) => refused(DesignProblem::ServerMisbehaved),
        StartThreadError::ServerUnreachable(_) => refused(DesignProblem::ServerUnreachable),
        StartThreadError::BoardUnavailable => refused(DesignProblem::BoardUnavailable),
        StartThreadError::ServerMisbehaved(_) => refused(DesignProblem::ServerMisbehaved),
    }
}

fn say_in_thread_refused(error: &SayInThreadError) -> DesignFailure {
    match error {
        SayInThreadError::NotFound => refused(DesignProblem::ThreadGone),
        SayInThreadError::Closed { by } => by_whom(DesignProblem::Closed, by),
        SayInThreadError::Contended => refused(DesignProblem::Contended),
        SayInThreadError::InvalidFields(_) => refused(DesignProblem::ServerMisbehaved),
        SayInThreadError::ServerUnreachable(_) => refused(DesignProblem::ServerUnreachable),
        SayInThreadError::BoardUnavailable => refused(DesignProblem::BoardUnavailable),
        SayInThreadError::ServerMisbehaved(_) => refused(DesignProblem::ServerMisbehaved),
    }
}

fn close_thread_refused(error: &CloseThreadError) -> DesignFailure {
    match error {
        CloseThreadError::NotFound => refused(DesignProblem::ThreadGone),
        CloseThreadError::Contended => refused(DesignProblem::Contended),
        CloseThreadError::InvalidFields(_) => refused(DesignProblem::ServerMisbehaved),
        CloseThreadError::ServerUnreachable(_) => refused(DesignProblem::ServerUnreachable),
        CloseThreadError::BoardUnavailable => refused(DesignProblem::BoardUnavailable),
        CloseThreadError::ServerMisbehaved(_) => refused(DesignProblem::ServerMisbehaved),
    }
}

fn switch_refused(error: &SwitchDesignAgentError) -> DesignFailure {
    match error {
        SwitchDesignAgentError::NotFound => refused(DesignProblem::ThreadGone),
        SwitchDesignAgentError::Closed { by } => by_whom(DesignProblem::Closed, by),
        SwitchDesignAgentError::Contended => refused(DesignProblem::Contended),
        SwitchDesignAgentError::InvalidFields(_) => refused(DesignProblem::ServerMisbehaved),
        SwitchDesignAgentError::ServerUnreachable(_) => refused(DesignProblem::ServerUnreachable),
        SwitchDesignAgentError::BoardUnavailable => refused(DesignProblem::BoardUnavailable),
        SwitchDesignAgentError::ServerMisbehaved(_) => refused(DesignProblem::ServerMisbehaved),
    }
}

fn proposal_refused(error: &ProposalActionError) -> DesignFailure {
    match error {
        ProposalActionError::NotFound => refused(DesignProblem::ProposalGone),
        ProposalActionError::Closed { by } => by_whom(DesignProblem::Closed, by),
        ProposalActionError::OnlyProposes { by } => by_whom(DesignProblem::OnlyProposes, by),
        ProposalActionError::AlreadyHandled { by, .. } => {
            by_whom(DesignProblem::ProposalHandled, by)
        }
        ProposalActionError::NameTaken(item) => naming(DesignProblem::NameTaken, item),
        ProposalActionError::UnknownNeed(item) => naming(DesignProblem::UnknownNeed, item),
        ProposalActionError::Contended => refused(DesignProblem::Contended),
        ProposalActionError::InvalidFields(_) => refused(DesignProblem::ServerMisbehaved),
        ProposalActionError::ServerUnreachable(_) => refused(DesignProblem::ServerUnreachable),
        ProposalActionError::BoardUnavailable => refused(DesignProblem::BoardUnavailable),
        ProposalActionError::ServerMisbehaved(_) => refused(DesignProblem::ServerMisbehaved),
    }
}

fn record_decision_refused(error: &RecordDecisionError) -> DesignFailure {
    match error {
        RecordDecisionError::NotFound => refused(DesignProblem::ThreadGone),
        RecordDecisionError::Closed { by } => by_whom(DesignProblem::Closed, by),
        RecordDecisionError::OnlyProposes { by } => by_whom(DesignProblem::OnlyProposes, by),
        RecordDecisionError::Contended => refused(DesignProblem::Contended),
        RecordDecisionError::InvalidFields(_) => refused(DesignProblem::ServerMisbehaved),
        RecordDecisionError::ServerUnreachable(_) => refused(DesignProblem::ServerUnreachable),
        RecordDecisionError::BoardUnavailable => refused(DesignProblem::BoardUnavailable),
        RecordDecisionError::ServerMisbehaved(_) => refused(DesignProblem::ServerMisbehaved),
    }
}

fn edit_decision_refused(error: &EditDecisionError) -> DesignFailure {
    match error {
        EditDecisionError::NotFound => refused(DesignProblem::DecisionGone),
        EditDecisionError::OnlyProposes { by } => by_whom(DesignProblem::OnlyProposes, by),
        EditDecisionError::Contended => refused(DesignProblem::Contended),
        EditDecisionError::InvalidFields(_) => refused(DesignProblem::ServerMisbehaved),
        EditDecisionError::ServerUnreachable(_) => refused(DesignProblem::ServerUnreachable),
        EditDecisionError::BoardUnavailable => refused(DesignProblem::BoardUnavailable),
        EditDecisionError::ServerMisbehaved(_) => refused(DesignProblem::ServerMisbehaved),
    }
}

fn draft_work_refused(error: &DraftWorkError) -> DesignFailure {
    match error {
        DraftWorkError::NotFound => refused(DesignProblem::ThreadGone),
        DraftWorkError::Closed { by } => by_whom(DesignProblem::Closed, by),
        DraftWorkError::UnknownDecision(decision) => {
            naming(DesignProblem::UnknownDecision, decision)
        }
        DraftWorkError::AlreadySent(item) => naming(DesignProblem::DraftSent, item),
        DraftWorkError::NameTaken(item) => naming(DesignProblem::NameTaken, item),
        DraftWorkError::UnknownNeed(item) => naming(DesignProblem::UnknownNeed, item),
        DraftWorkError::Contended => refused(DesignProblem::Contended),
        DraftWorkError::InvalidFields(_) => refused(DesignProblem::ServerMisbehaved),
        DraftWorkError::ServerUnreachable(_) => refused(DesignProblem::ServerUnreachable),
        DraftWorkError::BoardUnavailable => refused(DesignProblem::BoardUnavailable),
        DraftWorkError::ServerMisbehaved(_) => refused(DesignProblem::ServerMisbehaved),
    }
}

fn discard_draft_refused(error: &DiscardDraftError) -> DesignFailure {
    match error {
        DiscardDraftError::NotFound => refused(DesignProblem::ThreadGone),
        DiscardDraftError::Closed { by } => by_whom(DesignProblem::Closed, by),
        DiscardDraftError::AlreadySent(item) => naming(DesignProblem::DraftSent, item),
        DiscardDraftError::NoSuchDraft(item) => naming(DesignProblem::NoSuchDraft, item),
        DiscardDraftError::Contended => refused(DesignProblem::Contended),
        DiscardDraftError::InvalidFields(_) => refused(DesignProblem::ServerMisbehaved),
        DiscardDraftError::ServerUnreachable(_) => refused(DesignProblem::ServerUnreachable),
        DiscardDraftError::BoardUnavailable => refused(DesignProblem::BoardUnavailable),
        DiscardDraftError::ServerMisbehaved(_) => refused(DesignProblem::ServerMisbehaved),
    }
}

fn send_drafts_refused(error: &SendDraftsError) -> DesignFailure {
    match error {
        SendDraftsError::NotFound => refused(DesignProblem::ThreadGone),
        SendDraftsError::Closed { by } => by_whom(DesignProblem::Closed, by),
        SendDraftsError::NothingToSend => refused(DesignProblem::NothingToSend),
        SendDraftsError::OnlyProposes { by } => by_whom(DesignProblem::OnlyProposes, by),
        SendDraftsError::NameTaken(item) => naming(DesignProblem::NameTaken, item),
        SendDraftsError::UnknownNeed(item) => naming(DesignProblem::UnknownNeed, item),
        SendDraftsError::Contended => refused(DesignProblem::Contended),
        SendDraftsError::InvalidFields(_) => refused(DesignProblem::ServerMisbehaved),
        SendDraftsError::ServerUnreachable(_) => refused(DesignProblem::ServerUnreachable),
        SendDraftsError::BoardUnavailable => refused(DesignProblem::BoardUnavailable),
        SendDraftsError::ServerMisbehaved(_) => refused(DesignProblem::ServerMisbehaved),
    }
}

fn decide_question_refused(error: &DecideQuestionError) -> DesignFailure {
    match error {
        DecideQuestionError::NotFound => refused(DesignProblem::QuestionGone),
        DecideQuestionError::NotFromAThread => refused(DesignProblem::NotFromAThread),
        DecideQuestionError::AlreadyAnswered { by } => by_whom(DesignProblem::AlreadyAnswered, by),
        DecideQuestionError::Withdrawn { by } => by_whom(DesignProblem::Withdrawn, by),
        DecideQuestionError::Closed { by } => by_whom(DesignProblem::Closed, by),
        DecideQuestionError::OnlyProposes { by } => by_whom(DesignProblem::OnlyProposes, by),
        DecideQuestionError::Contended => refused(DesignProblem::Contended),
        DecideQuestionError::InvalidFields(_) => refused(DesignProblem::ServerMisbehaved),
        DecideQuestionError::ServerUnreachable(_) => refused(DesignProblem::ServerUnreachable),
        DecideQuestionError::BoardUnavailable => refused(DesignProblem::BoardUnavailable),
        DecideQuestionError::ServerMisbehaved(_) => refused(DesignProblem::ServerMisbehaved),
    }
}

fn ago(now: UnixMillis, at: UnixMillis) -> String {
    format!("{} ago", age_label(now, at))
}

fn wording_dto(wording: &Recorded, now: UnixMillis) -> WordingDto {
    WordingDto {
        by: wording.by.to_string(),
        age: ago(now, wording.at),
        decided: wording.ruling.decided.to_string(),
        why: wording.ruling.why.to_string(),
        considered: wording
            .ruling
            .considered
            .iter()
            .map(ToString::to_string)
            .collect(),
    }
}

fn decision_dto(decision: &Decision, now: UnixMillis) -> DecisionDto {
    let earlier = decision.wordings().take(decision.edits.len());
    DecisionDto {
        id: decision.id.to_string(),
        answers: decision.answers.as_ref().map(ToString::to_string),
        first_by: decision.first.by.to_string(),
        first_age: ago(now, decision.first.at),
        now: wording_dto(decision.latest(), now),
        earlier: earlier.map(|wording| wording_dto(wording, now)).collect(),
    }
}

fn all<T: ToString>(values: impl IntoIterator<Item = T>) -> Vec<String> {
    values.into_iter().map(|value| value.to_string()).collect()
}

fn draft_dto(draft: &DraftItem) -> DraftDto {
    DraftDto {
        name: draft.name.to_string(),
        title: draft.title.as_str().to_owned(),
        decision: draft.decision.to_string(),
        outcome: draft.outcome.to_string(),
        why: draft.why.as_ref().map(ToString::to_string),
        repo: draft.repo.as_ref().map(ToString::to_string),
        tags: all(&draft.tags),
        checks: all(&draft.checks),
        paths: all(&draft.paths),
        out_of_scope: all(&draft.out_of_scope),
        needs: all(&draft.needs),
    }
}

fn counted(count: usize, one: &str, many: &str) -> Option<String> {
    match count {
        0 => None,
        1 => Some(format!("1 {one}")),
        count => Some(format!("{count} {many}")),
    }
}

fn proposal_dto(proposal: &Proposal, now: UnixMillis) -> ProposalDto {
    let ruling = proposal.ruling.as_ref();
    ProposalDto {
        id: proposal.id.to_string(),
        by: proposal.by.to_string(),
        age: ago(now, proposal.at),
        decided: ruling.map(|ruling| ruling.decided.to_string()),
        why: ruling.map(|ruling| ruling.why.to_string()),
        considered: ruling
            .map(|ruling| all(&ruling.considered))
            .unwrap_or_default(),
        drafts: proposal.drafts.iter().map(draft_dto).collect(),
        handled_by: proposal
            .handled
            .as_ref()
            .map(|handled| handled.by.to_string()),
        accepted: proposal
            .handled
            .as_ref()
            .is_some_and(|handled| handled.accepted),
    }
}

fn thread_dto(view: &ThreadView, design: &DesignView) -> ThreadDto {
    let now = design.now;
    let thread = &view.thread;
    let (designing, designing_by) = match design.designing(view) {
        Designing::Off => (DesigningKind::Off, None),
        Designing::Ready => (DesigningKind::Ready, None),
        Designing::Writing { by } => (DesigningKind::Writing, Some(by.to_string())),
        Designing::Waiting => (DesigningKind::Waiting, None),
        Designing::NobodyAround => (DesigningKind::NobodyAround, None),
    };
    let waiting = view.open_questions().count();
    let summary = [
        thread
            .closed
            .as_ref()
            .map(|closing| format!("closed by {}", closing.by)),
        counted(thread.decisions.len(), "decision", "decisions"),
        counted(waiting, "question", "questions"),
        (!thread.drafts.is_empty()).then(|| "drafting".to_owned()),
    ];
    let summary: Vec<String> = summary.into_iter().flatten().collect();
    let entry = |kind| EntryDto {
        kind,
        message: None,
        decision: None,
        question: None,
        proposal: None,
    };
    let mut timed: Vec<(UnixMillis, EntryDto)> = Vec::new();
    for message in &thread.messages {
        let said = MessageDto {
            by: message.by.to_string(),
            age: ago(now, message.at),
            text: message.text.to_string(),
            designer: message.designer,
        };
        timed.push((
            message.at,
            EntryDto {
                message: Some(said),
                ..entry(EntryKind::Message)
            },
        ));
    }
    for decision in &thread.decisions {
        let shown = decision_dto(decision, now);
        timed.push((
            decision.first.at,
            EntryDto {
                decision: Some(shown),
                ..entry(EntryKind::Decision)
            },
        ));
    }
    for asked in &view.questions {
        let shown = question_dto(asked, now);
        timed.push((
            asked.question.opening.at,
            EntryDto {
                question: Some(shown),
                ..entry(EntryKind::Question)
            },
        ));
    }
    for proposal in &thread.proposals {
        let shown = proposal_dto(proposal, now);
        timed.push((
            proposal.at,
            EntryDto {
                proposal: Some(shown),
                ..entry(EntryKind::Proposal)
            },
        ));
    }
    timed.sort_by_key(|(at, _entry)| *at);
    ThreadDto {
        id: thread.id.to_string(),
        title: thread.title.as_str().to_owned(),
        tags: all(&thread.tags),
        repo: thread.repo.as_ref().map(ToString::to_string),
        started_by: thread.started_by.to_string(),
        active: ago(now, thread.last_active()),
        closed_by: thread.closed.as_ref().map(|closing| closing.by.to_string()),
        summary: if summary.is_empty() {
            "Nothing decided yet".to_owned()
        } else {
            summary.join(", ")
        },
        entries: timed.into_iter().map(|(_at, entry)| entry).collect(),
        decisions: thread
            .decisions
            .iter()
            .map(|decision| decision_dto(decision, now))
            .collect(),
        open_questions: view
            .open_questions()
            .map(|asked| question_dto(asked, now))
            .collect(),
        drafts: thread.drafts.iter().map(draft_dto).collect(),
        sent: thread
            .sent
            .iter()
            .map(|sent| SentDto {
                draft: draft_dto(&sent.draft),
                by: sent.by.to_string(),
                age: ago(now, sent.at),
            })
            .collect(),
        design_agent: thread.design_agent,
        designing,
        designing_by,
        open_proposals: thread
            .proposals
            .iter()
            .filter(|proposal| proposal.handled.is_none())
            .map(|proposal| proposal_dto(proposal, now))
            .collect(),
    }
}

fn design_dto(view: &DesignView) -> DesignDto {
    DesignDto {
        threads: view
            .threads
            .iter()
            .map(|thread| thread_dto(thread, view))
            .collect(),
        waiting_questions: u32::try_from(view.waiting_questions()).unwrap_or(u32::MAX),
    }
}

#[frb(init)]
pub fn init_app() {
    flutter_rust_bridge::setup_default_user_utils();
}
