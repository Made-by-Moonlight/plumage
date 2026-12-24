use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

pub mod brain;
pub mod project;
pub mod updates;

use crate::brain_state::BrainState;
use crate::frb_generated::StreamSink;
use flutter_rust_bridge::frb;
use plumage_client_api::{GrpcBoardApi, is_on_this_machine};
use plumage_client_app::{
    AddProposedReposError, AnswerQuestionError, Area, AreaFocus, AreaLink, AskedQuestion,
    AtlasActions, BoardActions, BoardApi, BoardChanges, BoardView, Card, CardLinks, CardState,
    CloseThreadError, Clusters, Column, ColumnKind, DecideQuestionError, DecisionGroup,
    DeleteItemsError, DesignActions, DesignView, Designing, DiscardDraftError, DraftWorkError,
    EditDecisionError, ItemChanges, ItemDetail, LineageGraph, ListPlumesError, ListQuestionsError,
    LoadBoardError, LoadClustersError, LoadFocusError, LoadLineageError, LoadThreadsError,
    LocalServices, Machine, ModelPrice, NewThread, PlumeActivity, PlumeRow, PlumesActions,
    PlumesView, PriceChange, ProposalAcceptance, ProposalActionError, QuestionsView,
    RecordDecisionError, RequestContextError, SayInThreadError, SendDraftsError, ServiceState,
    StartThreadError, SwitchDesignAgentError, ThreadView, add_proposed_repos, age_label,
    date_label, full_reason, price_dollars, replaced_words, span_label, total_text,
};
use plumage_client_control::{RoostSocket, default_home};
use plumage_client_systemd::SystemdUnits;
use plumage_kernel::{
    AnswerText, CheckCommand, Decision, DecisionId, DraftItem, DraftLabels, ItemField, ItemKind,
    ItemLevel, ItemName, Line, Outcome, PlumeName, Proposal, ProposalId, Prose, QuestionId,
    Recorded, Remark, RepoName, Ruling, Stage, Statement, Step, Tag, TextError, ThreadFiling,
    ThreadId, ThreadKind, Title, Turn, UnixMillis,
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

#[derive(Clone, Copy)]
pub enum CardLevel {
    Light,
    Standard,
    Deep,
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
    pub title: String,
    pub subtitle: String,
    pub kind: CardKind,
    pub level: CardLevel,
    pub priority: bool,
    pub status: CardStatus,
    pub holder: Option<String>,
    pub holder_craft: Option<String>,
    pub when: String,
    pub tags: Vec<String>,
    pub question_id: Option<String>,
    pub withdrawn: bool,
    pub link_lines: Vec<String>,
    pub waits_summary: Option<String>,
    pub chain: Vec<String>,
}

pub struct TreeRowDto {
    pub depth: u32,
    pub card: CardDto,
}

pub struct DecisionGroupDto {
    pub heading: String,
    pub decision_id: Option<String>,
    pub rows: Vec<TreeRowDto>,
}

pub struct ColumnDto {
    pub id: ColumnId,
    pub heading: String,
    pub cards: Vec<CardDto>,
}

pub struct BoardDto {
    pub waiting: ColumnDto,
    pub columns: Vec<ColumnDto>,
    pub decisions: Vec<DecisionGroupDto>,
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
    pub age: String,
    pub stage: QuestionStage,
    pub awaited_context: Option<String>,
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
    roost: Option<RoostSocket>,
    local: Option<Local>,
    brain: Mutex<BrainState>,
}

fn roost_socket() -> Option<RoostSocket> {
    let variable = |name: &str| std::env::var_os(name).map(PathBuf::from);
    let home = variable("PLUMAGE_HOME").or_else(|| default_home(variable))?;
    Some(RoostSocket::of(&home))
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
    let roost = roost_socket()?;
    Some(Local {
        roost,
        services: LocalServices {
            manager,
            server_is_here: is_on_this_machine(server),
        },
    })
}

fn now_millis() -> UnixMillis {
    let since = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    UnixMillis::new(i64::try_from(since.as_millis()).unwrap_or(i64::MAX))
}

fn day_start_utc(now: UnixMillis) -> UnixMillis {
    const MILLIS_PER_DAY: i64 = 86_400_000;
    UnixMillis::new(now.get().div_euclid(MILLIS_PER_DAY) * MILLIS_PER_DAY)
}

fn local_midnight(now: UnixMillis) -> UnixMillis {
    let Ok(instant) = jiff::Timestamp::from_millisecond(now.get()) else {
        return day_start_utc(now);
    };
    match jiff::ZonedDateTime::new(instant, jiff::tz::TimeZone::system()).start_of_day() {
        Ok(start) => UnixMillis::new(start.timestamp().as_millisecond()),
        Err(_unrepresentable) => day_start_utc(now),
    }
}

pub(crate) fn runtime() -> Result<&'static Runtime, BoardFailure> {
    static RUNTIME: OnceLock<std::io::Result<Runtime>> = OnceLock::new();
    match RUNTIME.get_or_init(Runtime::new) {
        Ok(runtime) => Ok(runtime),
        Err(_unstartable) => Err(BoardFailure::RuntimeUnavailable),
    }
}

pub enum BoardPulse {
    Changed,
    Lost,
}

impl BoardClient {
    pub fn watch(&self, pulses: StreamSink<BoardPulse>) -> Result<(), BoardFailure> {
        let mut changes = self.api.watch();
        runtime()?.spawn(async move {
            loop {
                let pulse = match changes.next().await {
                    Ok(()) => BoardPulse::Changed,
                    Err(_lost) => BoardPulse::Lost,
                };
                if pulses.add(pulse).is_err() {
                    break;
                }
            }
        });
        Ok(())
    }

    pub fn connect(server: &str) -> Result<BoardClient, BoardFailure> {
        let _inside_runtime = runtime()?.enter();
        GrpcBoardApi::new(server)
            .map(|api| BoardClient {
                api,
                roost: roost_socket(),
                local: local(server),
                brain: Mutex::default(),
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
        TextError::Space
        | TextError::ControlCharacter(_)
        | TextError::NotABranch
        | TextError::NotOneSentence
        | TextError::NamesACommit
        | TextError::NamesAnItem => AnswerProblem::Unreadable,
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

pub(crate) fn statement_dto(statement: &Statement) -> StatementDto {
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
    let (stage, awaited_context) = match question.stage() {
        Stage::AwaitsPerson => (QuestionStage::AwaitsPerson, None),
        Stage::AwaitsPlume { .. } => (QuestionStage::AwaitsPlume, Some(asked.awaited_context())),
        Stage::Settled(_) => (QuestionStage::Settled, None),
    };
    let turns = question.turns().enumerate();
    QuestionDto {
        id: question.id.to_string(),
        item: question.item.to_string(),
        item_title: asked.title.as_str().to_owned(),
        outcome: asked.outcome.as_ref().map(ToString::to_string),
        age: format!("{} ago", age_label(now, question.opening.at)),
        stage,
        awaited_context,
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
        decisions: view
            .decisions
            .iter()
            .map(|group| decision_group_dto(group, view))
            .collect(),
    }
}

fn decision_group_dto(group: &DecisionGroup, view: &BoardView) -> DecisionGroupDto {
    let heading = match (&group.wording, &group.decision) {
        (Some(wording), _) => wording.to_string(),
        (None, Some(id)) => id.to_string(),
        (None, None) => "No decision".to_owned(),
    };
    DecisionGroupDto {
        heading,
        decision_id: group.decision.as_ref().map(ToString::to_string),
        rows: group
            .rows
            .iter()
            .filter_map(|row| {
                let card = view.card(&row.name)?;
                Some(TreeRowDto {
                    depth: u32::try_from(row.depth).unwrap_or(u32::MAX),
                    card: card_dto(card, view),
                })
            })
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

fn card_level(level: ItemLevel) -> CardLevel {
    match level {
        ItemLevel::Light => CardLevel::Light,
        ItemLevel::Standard => CardLevel::Standard,
        ItemLevel::Deep => CardLevel::Deep,
    }
}

fn item_level(level: CardLevel) -> ItemLevel {
    match level {
        CardLevel::Light => ItemLevel::Light,
        CardLevel::Standard => ItemLevel::Standard,
        CardLevel::Deep => ItemLevel::Deep,
    }
}

fn card_dto(card: &Card, view: &BoardView) -> CardDto {
    let links = view.links.get(&card.name);
    CardDto {
        name: card.name.to_string(),
        title: card.title.as_str().to_owned(),
        subtitle: card.subtitle(),
        kind: match card.kind {
            ItemKind::Work => CardKind::Work,
            ItemKind::Verification => CardKind::Verification,
        },
        level: card_level(card.level),
        priority: card.priority,
        status: match card.state {
            CardState::Open => CardStatus::Open,
            CardState::Waiting(_) => CardStatus::Waiting,
            CardState::Claimed { .. } => CardStatus::InProgress,
            CardState::Done { .. } => CardStatus::Done,
        },
        holder: card.holder().map(ToString::to_string),
        holder_craft: card.craft().map(ToString::to_string),
        when: card.when(view.now),
        tags: card.tags.iter().map(ToString::to_string).collect(),
        question_id: card.question().map(|question| question.id.to_string()),
        withdrawn: card.withdrawn.is_some(),
        link_lines: links.map_or_else(Vec::new, CardLinks::lines),
        waits_summary: links.and_then(CardLinks::summary),
        chain: links.map_or_else(Vec::new, |links| {
            links.chain.iter().map(ToString::to_string).collect()
        }),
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
    BigPicture,
    ReplacesOtherDecision,
    NoRepo,
    RepoNotAdded,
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
    pub threads: Vec<ProposedThreadDto>,
    pub repos: Vec<ProposedRepoDto>,
    pub handled_by: Option<String>,
    pub accepted: bool,
    pub refused_by: Option<String>,
    pub refusal: Option<String>,
}

pub struct ProposedRepoDto {
    pub name: String,
    pub remote: String,
}

pub struct ProposedThreadDto {
    pub title: String,
    pub about: String,
    pub follows: Vec<String>,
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
    pub reads: Vec<String>,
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
    pub untitled: bool,
    pub big_picture: bool,
    pub follows: Vec<String>,
    pub tags: Vec<String>,
    pub repo: Option<String>,
    pub reads: Vec<String>,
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
    pub longest_waiting: Option<String>,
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

pub struct FilingInput {
    pub title: String,
    pub tags: String,
}

pub struct LabelsInput {
    pub name: String,
    pub tags: Vec<String>,
    pub repo: String,
    pub reads: Vec<String>,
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

    pub fn open_big_picture(&self) -> Result<String, DesignFailure> {
        let opened = design_runtime()?
            .block_on(DesignActions { api: &self.api }.open_big_picture(&person()));
        opened
            .map(|thread| thread.id.to_string())
            .map_err(|error| start_thread_refused(&error))
    }

    pub fn start_thread(
        &self,
        first: &str,
        tags: &str,
        follows: Vec<String>,
    ) -> Result<String, DesignFailure> {
        let new = NewThread {
            title: None,
            tags: words(tags, "tags", Tag::parse)?,
            repo: None,
            reads: Vec::new(),
            by: person(),
            first: Some(text_in(first, "what you say", Prose::parse)?),
            follows: follows
                .iter()
                .map(|raw| name_in(raw, "follows", DecisionId::parse))
                .collect::<Result<_, _>>()?,
        };
        let started = design_runtime()?.block_on(DesignActions { api: &self.api }.start(&new));
        started
            .map(|thread| thread.id.to_string())
            .map_err(|error| start_thread_refused(&error))
    }

    pub fn file_thread(&self, thread: &str, filing: FilingInput) -> Result<(), DesignFailure> {
        let id = thread_id(thread)?;
        let title = Title::parse(&filing.title)
            .map_err(|_untitled| field(DesignProblem::Blank, "title"))?;
        let filing = ThreadFiling {
            title: Some(title),
            tags: Some(
                words(&filing.tags, "tags", Tag::parse)?
                    .into_iter()
                    .collect(),
            ),
            repo: None,
            reads: None,
            issues: Default::default(),
        };
        let filed = design_runtime()?.block_on(DesignActions { api: &self.api }.file(&id, &filing));
        filed
            .map(|_thread| ())
            .map_err(|error| say_in_thread_refused(&error))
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
        replace: bool,
        labels: Vec<LabelsInput>,
    ) -> Result<Vec<String>, DesignFailure> {
        let id = name_in(proposal, "proposal", ProposalId::parse)?;
        let acceptance = ProposalAcceptance {
            by: person(),
            edited: edited.as_ref().map(ruling_in).transpose()?,
            replace,
            labels: labels.iter().map(labels_in).collect::<Result<_, _>>()?,
        };
        let runtime = design_runtime()?;
        let accepted = runtime
            .block_on(DesignActions { api: &self.api }.accept_proposal(&id, &acceptance))
            .map_err(|error| proposal_refused(&error))?;
        let proposed = accepted.thread.proposal(&id);
        match (proposed, &self.local) {
            (Some(proposal), Some(local)) => {
                let added = runtime.block_on(add_proposed_repos(&local.roost, proposal));
                added.map_err(|error| match error {
                    AddProposedReposError::NotAdded { repo, .. } => {
                        naming(DesignProblem::RepoNotAdded, &repo)
                    }
                })?;
            }
            (Some(proposal), None) => {
                if let Some(repo) = proposal.repos.first() {
                    return Err(naming(DesignProblem::RepoNotAdded, &repo.name));
                }
            }
            (None, Some(_) | None) => {}
        }
        Ok(all(&accepted.items))
    }

    pub fn rename_thread(&self, thread: &str, title: &str) -> Result<(), DesignFailure> {
        let id = thread_id(thread)?;
        let filing = ThreadFiling {
            title: Some(
                Title::parse(title).map_err(|_untitled| field(DesignProblem::Blank, "title"))?,
            ),
            ..ThreadFiling::default()
        };
        let filed = design_runtime()?.block_on(DesignActions { api: &self.api }.file(&id, &filing));
        filed
            .map(|_thread| ())
            .map_err(|error| say_in_thread_refused(&error))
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
            reads: std::collections::BTreeSet::new(),
            needs: words(&draft.needs, "needs", ItemName::parse)?
                .into_iter()
                .collect(),
            issues: Default::default(),
            priority: false,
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
        TextError::Space
        | TextError::ControlCharacter(_)
        | TextError::NotABranch
        | TextError::NotOneSentence
        | TextError::NamesACommit
        | TextError::NamesAnItem => DesignProblem::Unreadable,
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

fn labels_in(input: &LabelsInput) -> Result<DraftLabels, DesignFailure> {
    let many = |raw: &[String], name| words(&raw.join(" "), name, RepoName::parse);
    Ok(DraftLabels {
        name: name_in(&input.name, "name", ItemName::parse)?,
        tags: words(&input.tags.join(" "), "tags", Tag::parse)?
            .into_iter()
            .collect(),
        repo: given(&input.repo, "repo", RepoName::parse)?,
        reads: many(&input.reads, "reads")?.into_iter().collect(),
    })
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
        StartThreadError::UnknownDecision(decision) => {
            naming(DesignProblem::UnknownDecision, decision)
        }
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
        ProposalActionError::NoRepo(item) => naming(DesignProblem::NoRepo, item),
        ProposalActionError::Replaces(replaced) => naming(
            DesignProblem::ReplacesOtherDecision,
            &replaced_words(replaced),
        ),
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
        DraftWorkError::BigPicture => refused(DesignProblem::BigPicture),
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
        SendDraftsError::NoRepo(item) => naming(DesignProblem::NoRepo, item),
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

pub(crate) fn ago(now: UnixMillis, at: UnixMillis) -> String {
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
        reads: all(&draft.reads),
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
        considered: ruling.map_or_else(Default::default, |ruling| all(&ruling.considered)),
        drafts: proposal.drafts.iter().map(draft_dto).collect(),
        threads: proposal
            .threads
            .iter()
            .map(|split| ProposedThreadDto {
                title: split.title.as_str().to_owned(),
                about: split.about.to_string(),
                follows: all(&split.follows),
            })
            .collect(),
        repos: proposal
            .repos
            .iter()
            .map(|repo| ProposedRepoDto {
                name: repo.name.to_string(),
                remote: repo.remote.to_string(),
            })
            .collect(),
        handled_by: proposal
            .handled
            .as_ref()
            .map(|handled| handled.by.to_string()),
        accepted: proposal
            .handled
            .as_ref()
            .is_some_and(|handled| handled.accepted),
        refused_by: proposal.refused.as_ref().map(|it| it.by.to_string()),
        refusal: proposal.refused.as_ref().map(|it| it.reason.to_string()),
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
        untitled: thread.untitled,
        big_picture: thread.kind == ThreadKind::BigPicture,
        follows: all(&thread.follows),
        tags: all(&thread.tags),
        repo: thread.repo.as_ref().map(ToString::to_string),
        reads: all(&thread.reads),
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
        longest_waiting: view
            .longest_waiting()
            .map(|waiting| waiting.thread.id.to_string()),
    }
}

#[derive(Clone)]
pub struct RowDto {
    pub label: String,
    pub value: String,
}

pub struct SectionDto {
    pub heading: String,
    pub rows: Vec<RowDto>,
}

pub struct WithdrawnDto {
    pub by: String,
    pub age: String,
    pub reason: String,
}

pub struct EditInput {
    pub outcome: Option<String>,
    pub checks: Option<String>,
    pub needs: Option<String>,
    pub paths: Option<String>,
    pub out_of_scope: Option<String>,
    pub tags: Option<String>,
    pub reads: Option<String>,
    pub repo: Option<String>,
    pub level: Option<CardLevel>,
    pub give_back: bool,
}

pub struct ItemDto {
    pub name: String,
    pub title: String,
    pub kind: CardKind,
    pub level: CardLevel,
    pub state: String,
    pub withdrawn: Option<WithdrawnDto>,
    pub can_change: bool,
    pub can_delete: bool,
    pub is_held: bool,
    pub current: EditInput,
    pub sections: Vec<SectionDto>,
    pub repo: Option<String>,
    pub reads: Vec<String>,
    pub tags: Vec<String>,
    pub found_by: Option<String>,
    pub proposal: Option<String>,
}

pub struct PriceDto {
    pub model: String,
    pub input: String,
    pub output: String,
    pub cache_read: Option<String>,
    pub cache_write: Option<String>,
    pub set_on: String,
}

pub struct PriceInput {
    pub model: String,
    pub input: String,
    pub output: String,
    pub cache_read: String,
    pub cache_write: String,
}

pub struct PriceFailure {
    pub reason: String,
}

fn price_dto(price: &ModelPrice) -> PriceDto {
    PriceDto {
        model: price.model.clone(),
        input: price_dollars(price.input),
        output: price_dollars(price.output),
        cache_read: price.cache_read.map(price_dollars),
        cache_write: price.cache_write.map(price_dollars),
        set_on: date_label(price.set_at),
    }
}

fn price_refused(error: &dyn std::error::Error) -> PriceFailure {
    PriceFailure {
        reason: full_reason(error),
    }
}

fn price_runtime() -> Result<&'static Runtime, PriceFailure> {
    runtime().map_err(|_unstartable| PriceFailure {
        reason: "the app has no async runtime".to_owned(),
    })
}

impl BoardClient {
    pub fn prices(&self) -> Result<Vec<PriceDto>, PriceFailure> {
        let prices = price_runtime()?
            .block_on(BoardActions { api: &self.api }.prices())
            .map_err(|error| price_refused(&error))?;
        Ok(prices.iter().map(price_dto).collect())
    }

    pub fn set_price(&self, input: PriceInput) -> Result<PriceDto, PriceFailure> {
        let change = PriceChange::typed(
            &input.model,
            &input.input,
            &input.output,
            &input.cache_read,
            &input.cache_write,
        )
        .map_err(|error| price_refused(&error))?;
        let kept = price_runtime()?
            .block_on(BoardActions { api: &self.api }.set_price(&change))
            .map_err(|error| price_refused(&error))?;
        Ok(price_dto(&kept))
    }
}

pub struct CurateFailure {
    pub reason: String,
    pub needed_by: Vec<String>,
}

impl BoardClient {
    pub fn item(&self, name: &str) -> Result<ItemDto, CurateFailure> {
        let name = item_name(name)?;
        let detail = curate_runtime()?
            .block_on(BoardActions { api: &self.api }.show(&name))
            .map_err(|error| curate_refused(&error))?;
        let came_from = curate_runtime()?
            .block_on(DesignActions { api: &self.api }.proposal_of(&name))
            .map_err(|error| curate_refused(&error))?;
        Ok(ItemDto {
            found_by: came_from.as_ref().map(|it| it.by.to_string()),
            proposal: came_from.as_ref().map(|it| it.id.to_string()),
            ..item_dto(&detail)
        })
    }

    pub fn withdraw(&self, name: &str, reason: &str) -> Result<(), CurateFailure> {
        let name = item_name(name)?;
        let reason =
            Remark::parse(reason.trim()).map_err(|error| unreadable("the reason", &error))?;
        curate_runtime()?
            .block_on(BoardActions { api: &self.api }.withdraw(&name, &person(), &reason))
            .map(|_card| ())
            .map_err(|error| curate_refused(&error))
    }

    pub fn edit_item(&self, name: &str, changes: EditInput) -> Result<bool, CurateFailure> {
        let name = item_name(name)?;
        let changes = changes_in(&changes)?;
        curate_runtime()?
            .block_on(BoardActions { api: &self.api }.edit(&name, &person(), &changes))
            .map(|edited| edited.edit.is_some())
            .map_err(|error| curate_refused(&error))
    }

    pub fn delete_items(&self, names: Vec<String>) -> Result<(), CurateFailure> {
        let names = names
            .iter()
            .map(|name| item_name(name))
            .collect::<Result<Vec<_>, _>>()?;
        let deleted = curate_runtime()?.block_on(BoardActions { api: &self.api }.delete(&names));
        deleted.map_err(|error| match &error {
            DeleteItemsError::NeededBy { by, .. } => CurateFailure {
                reason: full_reason(&error),
                needed_by: all(by),
            },
            DeleteItemsError::NotFound
            | DeleteItemsError::HasHistory { .. }
            | DeleteItemsError::Contended
            | DeleteItemsError::InvalidFields(_)
            | DeleteItemsError::ServerUnreachable(_)
            | DeleteItemsError::BoardUnavailable
            | DeleteItemsError::ServerMisbehaved(_) => curate_refused(&error),
        })
    }
}

fn unreadable(field: &str, error: &impl std::fmt::Display) -> CurateFailure {
    CurateFailure {
        reason: format!("{field} cannot be read: {error}"),
        needed_by: Vec::new(),
    }
}

fn curate_refused(error: &dyn std::error::Error) -> CurateFailure {
    CurateFailure {
        reason: full_reason(error),
        needed_by: Vec::new(),
    }
}

fn curate_runtime() -> Result<&'static Runtime, CurateFailure> {
    runtime().map_err(|_unstartable| CurateFailure {
        reason: "the app has no async runtime".to_owned(),
        needed_by: Vec::new(),
    })
}

fn item_name(raw: &str) -> Result<ItemName, CurateFailure> {
    ItemName::parse(raw.trim()).map_err(|error| unreadable("the item", &error))
}

fn listed<T>(
    raw: Option<&String>,
    field: &'static str,
    parse: impl Fn(&str) -> Result<T, TextError>,
) -> Result<Option<Vec<T>>, CurateFailure> {
    raw.map(|text| {
        text.lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .map(|line| parse(line).map_err(|error| unreadable(field, &error)))
            .collect()
    })
    .transpose()
}

fn named_words<T, E: std::fmt::Display>(
    raw: Option<&String>,
    field: &'static str,
    parse: impl Fn(&str) -> Result<T, E>,
) -> Result<Option<Vec<T>>, CurateFailure> {
    raw.map(|text| {
        text.split([' ', ',', '\n'])
            .filter(|word| !word.is_empty())
            .map(|word| parse(word).map_err(|error| unreadable(field, &error)))
            .collect()
    })
    .transpose()
}

fn changes_in(input: &EditInput) -> Result<ItemChanges, CurateFailure> {
    let outcome = input
        .outcome
        .as_ref()
        .map(|text| Outcome::parse(text.trim()).map_err(|error| unreadable("the outcome", &error)))
        .transpose()?;
    Ok(ItemChanges {
        outcome,
        checks: listed(input.checks.as_ref(), "a check", CheckCommand::parse)?,
        needs: named_words(input.needs.as_ref(), "needs", ItemName::parse)?,
        paths: listed(input.paths.as_ref(), "a path", Line::parse)?,
        out_of_scope: listed(input.out_of_scope.as_ref(), "out of scope", Line::parse)?,
        tags: named_words(input.tags.as_ref(), "tags", Tag::parse)?,
        reads: named_words(input.reads.as_ref(), "reads", RepoName::parse)?,
        repo: input
            .repo
            .as_ref()
            .map(|raw| RepoName::parse(raw.trim()).map_err(|error| unreadable("the repo", &error)))
            .transpose()?,
        level: input.level.map(item_level),
        priority: None,
        give_back: input.give_back,
    })
}

fn row(label: &str, value: impl ToString) -> RowDto {
    RowDto {
        label: label.to_owned(),
        value: value.to_string(),
    }
}

fn each_row<T: std::fmt::Display>(label: &str, values: &[T]) -> Vec<RowDto> {
    values
        .iter()
        .enumerate()
        .map(|(at, value)| row(if at == 0 { label } else { "" }, value))
        .collect()
}

fn section(heading: &str, rows: Vec<Option<RowDto>>) -> Option<SectionDto> {
    let rows: Vec<RowDto> = rows.into_iter().flatten().collect();
    (!rows.is_empty()).then(|| SectionDto {
        heading: heading.to_owned(),
        rows,
    })
}

fn many(rows: Vec<RowDto>) -> Vec<Option<RowDto>> {
    rows.into_iter().map(Some).collect()
}

fn goal_and_scope(detail: &ItemDetail) -> [Option<SectionDto>; 3] {
    let (brief, card) = (&detail.brief, &detail.card);
    [
        section(
            "Goal",
            vec![
                brief.outcome.as_ref().map(|one| row("outcome", one)),
                brief.why.as_ref().map(|one| row("why", one)),
            ],
        ),
        section(
            "Scope",
            [
                vec![
                    Some(row("level", card.level)),
                    brief.repo.as_ref().map(|one| row("repo", one)),
                ],
                many(each_row("reads", &brief.reads)),
                vec![
                    brief
                        .base_commit
                        .as_ref()
                        .map(|one| row("base commit", one)),
                ],
                many(each_row("tags", &card.tags)),
                many(each_row("paths", &brief.paths)),
                many(each_row("out of scope", &brief.out_of_scope)),
            ]
            .concat(),
        ),
        section(
            "Done when",
            [
                many(each_row("checks", &brief.checks)),
                many(each_row("judge", &brief.judge)),
                vec![
                    brief
                        .verify
                        .reason()
                        .map(|one| row("verified after merge", one)),
                ],
            ]
            .concat(),
        ),
    ]
}

fn links_section(detail: &ItemDetail) -> Option<SectionDto> {
    let (links, card) = (&detail.links, &detail.card);
    let waiting: Vec<String> = card
        .waits_on_withdrawn
        .iter()
        .map(|need| format!("{need}, which is withdrawn"))
        .collect();
    section(
        "Links",
        [
            vec![links.parent.as_ref().map(|one| row("parent", one))],
            many(each_row("needs", &links.needs)),
            many(each_row("waits on", &waiting)),
            vec![
                card.verifies.as_ref().map(|one| row("verifies", one)),
                links.reworks.as_ref().map(|one| row("reworks", one)),
                links.decision.as_ref().map(|one| row("decision", one)),
                links.decided_in.as_ref().map(|one| row("decided in", one)),
            ],
        ]
        .concat(),
    )
}

fn decision_section(detail: &ItemDetail) -> Option<SectionDto> {
    let decision = detail.decision.as_ref()?;
    let latest = decision.latest();
    section(
        &format!("Decided in design thread {}", decision.id.thread()),
        [
            vec![
                Some(row("decided", &latest.ruling.decided)),
                Some(row("why", &latest.ruling.why)),
            ],
            many(each_row("considered", &latest.ruling.considered)),
            vec![Some(row(
                "by",
                format!("{}, {}", latest.by, ago(detail.now, latest.at)),
            ))],
        ]
        .concat(),
    )
}

fn claim_section(detail: &ItemDetail) -> Option<SectionDto> {
    let failed = match &detail.card.state {
        CardState::Claimed { failed_tries, .. } if *failed_tries > 0 => {
            Some(row("failed tries", failed_tries))
        }
        CardState::Open
        | CardState::Waiting(_)
        | CardState::Claimed { .. }
        | CardState::Done { .. } => None,
    };
    let craft = detail.card.craft().map(|craft| row("worked with", craft));
    section("Claim", vec![craft, failed])
}

fn questions_section(detail: &ItemDetail) -> Option<SectionDto> {
    let rows = detail.questions.iter().flat_map(|question| {
        let latest = question.turns().last().map(|turn| {
            let said = match &turn.step {
                Step::Stated(stated) => stated.question.to_string(),
                Step::MoreWanted(missing) => missing.as_ref().map_or_else(
                    || "wants more context".to_owned(),
                    |missing| format!("wants more context: {missing}"),
                ),
                Step::Answered(answer) => format!("answered: {answer}"),
                Step::Withdrawn(reason) => format!("withdrawn: {reason}"),
            };
            row("  latest", said)
        });
        let waits = match question.stage() {
            Stage::AwaitsPerson => "waits for your answer",
            Stage::AwaitsPlume { .. } => "waits for more context, nothing for you to do yet",
            Stage::Settled(_) => "settled",
        };
        let asked = row(
            waits,
            format!(
                "{}, asked {}",
                question.statement().question,
                ago(detail.now, question.opening.at)
            ),
        );
        [Some(asked), latest]
    });
    section("Questions", rows.collect())
}

fn status_section(detail: &ItemDetail) -> Option<SectionDto> {
    let rows = detail.status_rows().into_iter().flat_map(|status| {
        [
            Some(row(
                status.label,
                format!("{}, {} ago", status.line, status.age),
            )),
            status.problem.map(|problem| row("problem", problem)),
        ]
    });
    section("Status", rows.collect())
}

fn progress_section(detail: &ItemDetail) -> Option<SectionDto> {
    let rows = detail.progress.iter().flat_map(|entry| {
        [
            Some(row(
                &format!("{}, {}", entry.plume, ago(detail.now, entry.at)),
                &entry.done,
            )),
            entry.learned.as_ref().map(|one| row("  learned", one)),
            entry.left.as_ref().map(|one| row("  left", one)),
            entry.branch.as_ref().map(|one| row("  branch", one)),
            entry.commit.as_ref().map(|one| row("  commit", one)),
        ]
    });
    section("Progress", rows.collect())
}

fn result_section(detail: &ItemDetail) -> Option<SectionDto> {
    let result = detail.result.as_ref()?;
    let runs = result.checked.iter().flat_map(|checked| &checked.runs);
    let run_rows = runs.flat_map(|run| {
        let verdict = if run.passed { "  passed" } else { "  failed" };
        [
            Some(row(verdict, &run.command)),
            run.output
                .as_ref()
                .filter(|_| !run.passed)
                .map(|output| row("    output", output)),
        ]
    });
    section(
        "Result",
        [
            Some(row("summary", &result.summary)),
            result.final_commit.as_ref().map(|one| row("commit", one)),
            result
                .checked
                .as_ref()
                .map(|checked| row("checked", ago(detail.now, checked.at))),
        ]
        .into_iter()
        .chain(run_rows)
        .collect(),
    )
}

fn field_label(field: ItemField) -> &'static str {
    match field {
        ItemField::Outcome => "outcome was",
        ItemField::Checks => "checks were",
        ItemField::Needs => "needs were",
        ItemField::Paths => "paths were",
        ItemField::OutOfScope => "out of scope was",
        ItemField::Tags => "tags were",
        ItemField::Reads => "repos to read were",
        ItemField::Repo => "repo was",
        ItemField::Level => "level was",
        ItemField::Priority => "priority was",
    }
}

fn taking_section(detail: &ItemDetail) -> Option<SectionDto> {
    let taking = detail.taking?;
    section(
        "Time",
        vec![
            Some(row(
                "First picked up",
                format!("{} ago", age_label(detail.now, taking.started_at)),
            )),
            Some(row("Total", span_label(taking.total()))),
            Some(row("Building", span_label(taking.building))),
            Some(row("Checking", span_label(taking.checking))),
            Some(row("Waiting", span_label(taking.waiting))),
        ],
    )
}

fn cost_section(detail: &ItemDetail) -> Option<SectionDto> {
    if !detail.has_cost() {
        return None;
    }
    let runs = detail
        .sessions
        .iter()
        .map(|run| Some(row(&detail.run_label(run), run.summary())));
    let total = std::iter::once(Some(row("Total", total_text(&detail.cost))));
    let shared = detail
        .shared_design
        .iter()
        .map(|design| Some(row(&design.label(), design.summary())));
    section("Cost", runs.chain(total).chain(shared).collect())
}

fn edits_section(detail: &ItemDetail) -> Option<SectionDto> {
    let rows = detail.edits.iter().flat_map(|edit| {
        let changes = edit.changes.iter().map(|change| {
            let was = if change.was.is_empty() {
                "nothing".to_owned()
            } else {
                change.was.join("\n")
            };
            Some(row(&format!("  {}", field_label(change.field)), was))
        });
        std::iter::once(Some(row(
            &edit.by.to_string(),
            format!("changed it {}", ago(detail.now, edit.at)),
        )))
        .chain(changes)
        .collect::<Vec<_>>()
    });
    section("Edits", rows.collect())
}

fn joined_lines<T: std::fmt::Display>(values: &[T]) -> String {
    all(values).join("\n")
}

fn waiting_section(detail: &ItemDetail) -> Option<SectionDto> {
    section(
        "Waiting",
        [
            vec![
                detail
                    .needs_person_reason()
                    .map(|why| row("needs a person", why)),
                detail.waits_for_repos().map(|why| row("why", why)),
            ],
            many(each_row("given back", &detail.given_back())),
        ]
        .concat(),
    )
}

fn item_dto(detail: &ItemDetail) -> ItemDto {
    let card = &detail.card;
    let [goal, scope, done_when] = goal_and_scope(detail);
    let sections = [
        waiting_section(detail),
        goal,
        scope,
        done_when,
        links_section(detail),
        decision_section(detail),
        claim_section(detail),
        status_section(detail),
        questions_section(detail),
        progress_section(detail),
        result_section(detail),
        taking_section(detail),
        cost_section(detail),
        edits_section(detail),
    ];
    ItemDto {
        name: card.name.to_string(),
        title: card.title.as_str().to_owned(),
        kind: match card.kind {
            ItemKind::Work => CardKind::Work,
            ItemKind::Verification => CardKind::Verification,
        },
        level: card_level(card.level),
        state: format!("{}, {}", card.hands(), card.when(detail.now)),
        withdrawn: card.withdrawn.as_ref().map(|withdrawal| WithdrawnDto {
            by: withdrawal.by.to_string(),
            age: ago(detail.now, withdrawal.at),
            reason: withdrawal.reason.to_string(),
        }),
        can_change: card.can_change(),
        can_delete: card.can_delete(),
        is_held: matches!(
            (&card.state, &card.withdrawn),
            (CardState::Claimed { .. }, None)
        ),
        current: EditInput {
            outcome: detail.brief.outcome.as_ref().map(ToString::to_string),
            checks: Some(joined_lines(&detail.brief.checks)),
            needs: Some(all(&detail.links.needs).join(" ")),
            paths: Some(joined_lines(&detail.brief.paths)),
            out_of_scope: Some(joined_lines(&detail.brief.out_of_scope)),
            tags: Some(all(&card.tags).join(" ")),
            reads: Some(all(&detail.brief.reads).join(" ")),
            repo: detail.brief.repo.as_ref().map(ToString::to_string),
            level: Some(card_level(card.level)),
            give_back: false,
        },
        sections: sections.into_iter().flatten().collect(),
        repo: detail.brief.repo.as_ref().map(ToString::to_string),
        reads: all(&detail.brief.reads),
        tags: all(&card.tags),
        found_by: None,
        proposal: None,
    }
}

pub enum AtlasProblem {
    UnknownArea,
    RuntimeUnavailable,
    ServerUnreachable,
    BoardUnavailable,
    ServerMisbehaved,
}

pub struct AtlasFailure {
    pub problem: AtlasProblem,
}

pub struct AreaDto {
    pub tag: String,
    pub items: u32,
    pub open: u32,
    pub waiting: u32,
    pub plumes: Option<Vec<String>>,
    pub plume_crafts: Option<Vec<PlumeCraftDto>>,
}

pub struct PlumeCraftDto {
    pub plume: String,
    pub craft: String,
}

pub struct AreaLinkDto {
    pub first: String,
    pub second: String,
    pub shared: u32,
}

pub struct ClustersDto {
    pub areas: Vec<AreaDto>,
    pub links: Vec<AreaLinkDto>,
}

pub struct NeighbourDto {
    pub area: AreaDto,
    pub steps: u32,
}

pub struct FocusDto {
    pub area: AreaDto,
    pub neighbours: Vec<NeighbourDto>,
    pub links: Vec<AreaLinkDto>,
}

pub struct LineageDecisionDto {
    pub id: String,
    pub decided: Option<String>,
    pub work: Vec<String>,
    pub follows: Vec<String>,
}

pub struct LineageItemDto {
    pub name: String,
    pub title: String,
    pub status: CardStatus,
    pub decision: Option<String>,
    pub reworks: Option<String>,
    pub verifies: Option<String>,
    pub verifications: Vec<String>,
    pub questions: Vec<String>,
    pub waiting_on: Option<String>,
}

pub struct LineageQuestionDto {
    pub id: String,
    pub item: String,
    pub asked: String,
    pub answered_by: Option<String>,
}

pub struct ReworkDto {
    pub work: String,
    pub rework: String,
}

pub struct LineageDto {
    pub decisions: Vec<LineageDecisionDto>,
    pub work: Vec<LineageItemDto>,
    pub verifications: Vec<LineageItemDto>,
    pub questions: Vec<LineageQuestionDto>,
    pub reworks: Vec<ReworkDto>,
}

fn atlas_runtime() -> Result<&'static Runtime, AtlasFailure> {
    runtime().map_err(|_unstartable| atlas_failed(AtlasProblem::RuntimeUnavailable))
}

fn atlas_failed(problem: AtlasProblem) -> AtlasFailure {
    AtlasFailure { problem }
}

fn count(value: usize) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
}

fn status_of(card: &Card) -> CardStatus {
    match card.state {
        CardState::Open => CardStatus::Open,
        CardState::Waiting(_) => CardStatus::Waiting,
        CardState::Claimed { .. } => CardStatus::InProgress,
        CardState::Done { .. } => CardStatus::Done,
    }
}

fn area_dto(area: &Area, plumes_known: bool) -> AreaDto {
    AreaDto {
        tag: area.tag.to_string(),
        items: count(area.items),
        open: count(area.open),
        waiting: count(area.waiting),
        plumes: plumes_known.then(|| all(&area.plumes)),
        plume_crafts: plumes_known.then(|| {
            area.crafts
                .iter()
                .map(|(plume, craft)| PlumeCraftDto {
                    plume: plume.to_string(),
                    craft: craft.to_string(),
                })
                .collect()
        }),
    }
}

fn link_dto(link: &AreaLink) -> AreaLinkDto {
    AreaLinkDto {
        first: link.first.to_string(),
        second: link.second.to_string(),
        shared: count(link.shared),
    }
}

fn clusters_dto(clusters: &Clusters) -> ClustersDto {
    ClustersDto {
        areas: clusters
            .graph
            .areas
            .iter()
            .map(|area| area_dto(area, clusters.plumes_known))
            .collect(),
        links: clusters.graph.links.iter().map(link_dto).collect(),
    }
}

fn focus_dto(focus: &AreaFocus) -> FocusDto {
    FocusDto {
        area: area_dto(&focus.focus.area, focus.plumes_known),
        neighbours: focus
            .focus
            .neighbours
            .iter()
            .map(|neighbour| NeighbourDto {
                area: area_dto(&neighbour.area, focus.plumes_known),
                steps: count(neighbour.steps),
            })
            .collect(),
        links: focus.focus.links.iter().map(link_dto).collect(),
    }
}

fn lineage_dto(graph: &LineageGraph) -> LineageDto {
    LineageDto {
        decisions: graph
            .decisions
            .iter()
            .map(|node| LineageDecisionDto {
                id: node.id.to_string(),
                decided: node
                    .decision
                    .as_ref()
                    .map(|decision| decision.latest().ruling.decided.to_string()),
                work: all(&node.work),
                follows: all(&node.follows),
            })
            .collect(),
        work: graph
            .work
            .iter()
            .map(|node| LineageItemDto {
                name: node.card.name.to_string(),
                title: node.card.title.as_str().to_owned(),
                status: status_of(&node.card),
                decision: node.decision.as_ref().map(ToString::to_string),
                reworks: node.reworks.as_ref().map(ToString::to_string),
                verifies: None,
                verifications: all(&node.verifications),
                questions: all(&node.questions),
                waiting_on: node.waiting_on.as_ref().map(ToString::to_string),
            })
            .collect(),
        verifications: graph
            .verifications
            .iter()
            .map(|node| LineageItemDto {
                name: node.card.name.to_string(),
                title: node.card.title.as_str().to_owned(),
                status: status_of(&node.card),
                decision: None,
                reworks: None,
                verifies: Some(node.verifies.to_string()),
                verifications: Vec::new(),
                questions: all(&node.questions),
                waiting_on: node.waiting_on.as_ref().map(ToString::to_string),
            })
            .collect(),
        questions: graph
            .questions
            .iter()
            .map(|node| LineageQuestionDto {
                id: node.question.id.to_string(),
                item: node.question.item.to_string(),
                asked: node.question.opening.statement.question.to_string(),
                answered_by: node.answered_by.as_ref().map(ToString::to_string),
            })
            .collect(),
        reworks: graph
            .reworks
            .iter()
            .map(|link| ReworkDto {
                work: link.work.to_string(),
                rework: link.rework.to_string(),
            })
            .collect(),
    }
}

impl BoardClient {
    pub fn atlas_clusters(&self) -> Result<ClustersDto, AtlasFailure> {
        let actions = AtlasActions {
            board: &self.api,
            design: &self.api,
        };
        let clusters = atlas_runtime()?
            .block_on(actions.clusters())
            .map_err(|error| {
                atlas_failed(match error {
                    LoadClustersError::ServerUnreachable(_) => AtlasProblem::ServerUnreachable,
                    LoadClustersError::BoardUnavailable => AtlasProblem::BoardUnavailable,
                    LoadClustersError::ServerMisbehaved(_) => AtlasProblem::ServerMisbehaved,
                })
            })?;
        Ok(clusters_dto(&clusters))
    }

    pub fn atlas_focus(&self, tag: &str) -> Result<FocusDto, AtlasFailure> {
        let tag = Tag::parse(tag.trim())
            .map_err(|_unreadable| atlas_failed(AtlasProblem::UnknownArea))?;
        let actions = AtlasActions {
            board: &self.api,
            design: &self.api,
        };
        let focus = atlas_runtime()?
            .block_on(actions.focus(&tag))
            .map_err(|error| {
                atlas_failed(match error {
                    LoadFocusError::UnknownArea(_) => AtlasProblem::UnknownArea,
                    LoadFocusError::ServerUnreachable(_) => AtlasProblem::ServerUnreachable,
                    LoadFocusError::BoardUnavailable => AtlasProblem::BoardUnavailable,
                    LoadFocusError::ServerMisbehaved(_) => AtlasProblem::ServerMisbehaved,
                })
            })?;
        Ok(focus_dto(&focus))
    }

    pub fn atlas_lineage(&self) -> Result<LineageDto, AtlasFailure> {
        let actions = AtlasActions {
            board: &self.api,
            design: &self.api,
        };
        let graph = atlas_runtime()?
            .block_on(actions.lineage())
            .map_err(|error| {
                atlas_failed(match error {
                    LoadLineageError::ServerUnreachable(_) => AtlasProblem::ServerUnreachable,
                    LoadLineageError::BoardUnavailable => AtlasProblem::BoardUnavailable,
                    LoadLineageError::ServerMisbehaved(_) => AtlasProblem::ServerMisbehaved,
                })
            })?;
        Ok(lineage_dto(&graph))
    }
}

pub enum PlumeActivityDto {
    Working,
    Replying,
    Idle,
    Attention,
}

pub struct PlumeRowDto {
    pub plume: String,
    pub activity: PlumeActivityDto,
    pub doing: String,
    pub running_on: Option<String>,
    pub today: Option<String>,
}

pub struct PlumesDto {
    pub paused: Option<String>,
    pub plumes: Vec<PlumeRowDto>,
}

fn plume_row_dto(row: &PlumeRow) -> PlumeRowDto {
    PlumeRowDto {
        plume: row.plume.to_string(),
        activity: match row.activity {
            PlumeActivity::Working => PlumeActivityDto::Working,
            PlumeActivity::Replying => PlumeActivityDto::Replying,
            PlumeActivity::Idle => PlumeActivityDto::Idle,
            PlumeActivity::Attention => PlumeActivityDto::Attention,
        },
        doing: row.doing.clone(),
        running_on: row.running_on.clone(),
        today: row.today.as_ref().map(total_text),
    }
}

fn plumes_dto(view: &PlumesView) -> PlumesDto {
    PlumesDto {
        paused: view
            .paused_since
            .map(|since| format!("Paused since {} ago", age_label(view.now, since))),
        plumes: view.plumes.iter().map(plume_row_dto).collect(),
    }
}

impl BoardClient {
    pub fn plumes(&self) -> Result<PlumesDto, BoardFailure> {
        let now = now_millis();
        let since = local_midnight(now);
        let actions = PlumesActions {
            board: &self.api,
            roost: self.roost.as_ref(),
        };
        let view = runtime()?
            .block_on(actions.load(since, now))
            .map_err(|error| match error {
                ListPlumesError::ServerUnreachable(_) => BoardFailure::ServerUnreachable,
                ListPlumesError::BoardUnavailable => BoardFailure::BoardUnavailable,
                ListPlumesError::ServerMisbehaved(_) => BoardFailure::ServerMisbehaved,
            })?;
        Ok(plumes_dto(&view))
    }
}

pub struct LinkFailure {
    pub reason: String,
}

const OPENED_LINKS: [&str; 3] = ["https://", "http://", "mailto:"];

pub fn open_link(url: &str) -> Result<(), LinkFailure> {
    if !OPENED_LINKS.iter().any(|scheme| url.starts_with(scheme)) {
        return Err(LinkFailure {
            reason: "only web and mail links open".to_owned(),
        });
    }
    let program = if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    std::process::Command::new(program)
        .arg(url)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map(|mut child| {
            std::thread::spawn(move || child.wait());
        })
        .map_err(|error| LinkFailure {
            reason: format!("{program} could not be started: {error}"),
        })
}

#[frb(init)]
pub fn init_app() {
    flutter_rust_bridge::setup_default_user_utils();
}

#[cfg(test)]
mod tests {
    use plumage_client_app::{Brief, Card, CardState, GaveUp, ItemDetail, Links, ProgressEntry};
    use plumage_kernel::{
        Choices, ItemCost, ItemKind, ItemName, Opening, PlumeName, Prose, Question, QuestionId,
        Statement, Title, UnixMillis,
    };

    use super::item_dto;

    fn bare() -> ItemDetail {
        ItemDetail {
            now: UnixMillis::new(120_000),
            card: Card {
                name: ItemName::parse("token-rotation").unwrap(),
                title: Title::parse("Rotate plume tokens daily").unwrap(),
                kind: ItemKind::Work,
                verifies: None,
                tags: Vec::new(),
                added_at: UnixMillis::new(0),
                state: CardState::Open,
                needs_person: false,
                to_explain: None,
                withdrawn: None,
                waits_on_withdrawn: Vec::new(),
                needs: Vec::new(),
                reworks: None,
                decided_in: None,
                decision: None,
                claimed_before: false,
                picked_up_at: None,
                given_up: Vec::new(),
                after_merge: None,
                level: plumage_kernel::ItemLevel::Standard,
                priority: false,
            },
            brief: Brief::default(),
            links: Links::default(),
            progress: Vec::new(),
            result: None,
            questions: Vec::new(),
            decision: None,
            edits: Vec::new(),
            repos: Vec::new(),
            sessions: Vec::new(),
            cost: ItemCost::default(),
            shared_design: Vec::new(),
            taking: None,
            reported: None,
            observed: None,
        }
    }

    fn waiting_rows(detail: &ItemDetail) -> Vec<(String, String)> {
        let dto = item_dto(detail);
        dto.sections
            .into_iter()
            .find(|section| section.heading == "Waiting")
            .map_or_else(Default::default, |section| {
                section
                    .rows
                    .into_iter()
                    .map(|row| (row.label, row.value))
                    .collect()
            })
    }

    #[test]
    fn item_detail_lists_plumes_that_gave_up_and_needs_person_reason() {
        assert_eq!(waiting_rows(&bare()), Vec::new());

        let wren = PlumeName::parse("wren").unwrap();
        let snowy = PlumeName::parse("snowy").unwrap();
        let mut once = bare();
        once.card.given_up = vec![GaveUp {
            plume: wren.clone(),
            until: UnixMillis::new(120_000 + 30 * 60_000),
        }];
        assert_eq!(
            waiting_rows(&once),
            vec![(
                "given back".to_owned(),
                "A plume that gave it up is not offered it for 30 min more, unless it changes first".to_owned(),
            )]
        );

        let mut flagged = bare();
        flagged.card.needs_person = true;
        flagged.card.given_up = vec![
            GaveUp {
                plume: snowy.clone(),
                until: UnixMillis::new(120_000 + 45 * 60_000),
            },
            GaveUp {
                plume: wren.clone(),
                until: UnixMillis::new(120_000 + 30 * 60_000),
            },
        ];
        flagged.progress = vec![ProgressEntry {
            plume: snowy.clone(),
            at: UnixMillis::new(100_000),
            done: Prose::given_up_by_several(2),
            learned: None,
            left: None,
            branch: None,
            commit: None,
        }];
        assert_eq!(
            waiting_rows(&flagged),
            vec![
                (
                    "needs a person".to_owned(),
                    "2 plumes each gave this feature up, so no plume may take it until a person allows it."
                        .to_owned(),
                ),
                (
                    "given back".to_owned(),
                    "A plume that gave it up is not offered it for 45 min more, unless it changes first".to_owned(),
                ),
                (
                    String::new(),
                    "A plume that gave it up is not offered it for 30 min more, unless it changes first".to_owned(),
                ),
            ]
        );

        let item = ItemName::parse("token-rotation").unwrap();
        let question = Question {
            id: QuestionId::of(&item, 1),
            item,
            opening: Opening {
                by: wren,
                at: UnixMillis::new(60_000),
                statement: Statement {
                    question: "Hello or hi?".parse().unwrap(),
                    why_it_matters: "Every page starts with it.".parse().unwrap(),
                    facts: "Both are used.".parse().unwrap(),
                    choices: Choices::default(),
                },
            },
            later: Vec::new(),
        };
        let mut asked = bare();
        asked.card.state = CardState::Waiting(Box::new(question));
        asked.card.needs_person = true;
        assert_eq!(
            waiting_rows(&asked),
            vec![(
                "needs a person".to_owned(),
                "waits for an answer to token-rotation-q1: Hello or hi?".to_owned(),
            )]
        );
    }
}
