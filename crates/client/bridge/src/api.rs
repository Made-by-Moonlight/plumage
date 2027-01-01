use std::num::NonZeroU32;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

pub mod brain;
pub mod feature_page;
pub mod folds;
pub mod pieces;
pub mod planned;
pub mod project;
pub mod under_way;
pub mod updates;

use crate::brain_state::BrainState;
use crate::frb_generated::StreamSink;
use flutter_rust_bridge::frb;
use plumage_client_api::{GrpcBoardApi, is_on_this_machine};
use plumage_client_app::Outcome as CommandOutcome;
use plumage_client_app::{
    AnswerQuestionError, Area, AreaFocus, AreaLink, AskedQuestion, AtlasActions, BoardActions,
    BoardApi, BoardChanges, BoardView, Card, CardLinks, CardState, Clusters, Column, ColumnKind,
    DecisionGroup, DeleteItemsError, ItemChanges, ItemDetail, LineageGraph, ListPlumesError,
    ListQuestionsError, LoadBoardError, LoadClustersError, LoadFocusError, LoadLineageError,
    LocalServices, Machine, ModelPrice, Pace, PlumeActivity, PlumeRow, PlumesActions, PlumesView,
    PriceChange, Pulse, QuestionsView, RequestContextError, RoostControl as _, RoostControlError,
    ServiceState, SessionRead, WatchActions, Watched, WatchedPlume, WatchedWhat, age_label,
    date_label, full_reason, price_dollars, span_label, took_words, total_text, waiting_work,
};
use plumage_client_control::{RoostSocket, default_home};
use plumage_client_systemd::SystemdUnits;
use plumage_kernel::{
    AnswerText, CheckCommand, Decision, ItemField, ItemKind, ItemLevel, ItemName, Line, Outcome,
    PlumeName, QuestionId, Remark, RepoName, Stage, Statement, Step, Tag, TextError, Turn,
    UnixMillis,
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
    Withdrawn,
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
    pub merge_why: Option<String>,
    pub merge_gate: Option<String>,
    pub merge_pull_request: Option<String>,
    pub withdrawn: bool,
    pub can_delete: bool,
    pub project_suspended: bool,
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
    pub withdrawn: ColumnDto,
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

fn local_time(at: UnixMillis) -> Option<jiff::ZonedDateTime> {
    match jiff::Timestamp::from_millisecond(at.get()) {
        Ok(instant) => Some(jiff::ZonedDateTime::new(
            instant,
            jiff::tz::TimeZone::system(),
        )),
        Err(_unrepresentable) => None,
    }
}

pub(crate) fn clock(at: UnixMillis) -> String {
    match local_time(at) {
        Some(zoned) => zoned.strftime("%H:%M").to_string(),
        None => String::new(),
    }
}

pub(crate) fn day_label(now: UnixMillis, at: UnixMillis) -> String {
    let midnight = local_midnight(now).get();
    const MILLIS_PER_DAY: i64 = 86_400_000;
    if at.get() >= midnight {
        return "Today".to_owned();
    }
    if at.get() >= midnight - MILLIS_PER_DAY {
        return "Yesterday".to_owned();
    }
    match local_time(at) {
        Some(zoned) => zoned.strftime("%a %-d %b").to_string(),
        None => String::new(),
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
        withdrawn: column_dto(&view.withdrawn, view),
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
    let heading = match &group.project {
        Some(project) => format!("{project}: {heading}"),
        None => heading,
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
            ColumnKind::Withdrawn => ColumnId::Withdrawn,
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
        merge_why: card.merge_wait.as_ref().map(|wait| wait.why.to_string()),
        merge_gate: card
            .merge_wait
            .as_ref()
            .and_then(|wait| wait.gate)
            .map(|gate| gate.title().to_owned()),
        merge_pull_request: card
            .merge_wait
            .as_ref()
            .map(|wait| wait.pull_request.to_string()),
        withdrawn: card.withdrawn.is_some(),
        can_delete: card.can_delete(),
        project_suspended: card.suspended.is_some(),
        link_lines: links.map_or_else(Vec::new, CardLinks::lines),
        waits_summary: links.and_then(CardLinks::summary),
        chain: links.map_or_else(Vec::new, |links| {
            links.chain.iter().map(ToString::to_string).collect()
        }),
    }
}

fn all<T: ToString>(values: impl IntoIterator<Item = T>) -> Vec<String> {
    values.into_iter().map(|value| value.to_string()).collect()
}

pub(crate) fn ago(now: UnixMillis, at: UnixMillis) -> String {
    format!("{} ago", age_label(now, at))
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
        let happening = curate_runtime()?.block_on(waiting_work(self.roost.as_ref(), &name));
        let mut dto = item_dto(&detail);
        if let Some(words) = happening {
            dto.state = format!("{}; {words}", dto.state);
        }
        Ok(dto)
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

pub(crate) fn curate_refused(error: &dyn std::error::Error) -> CurateFailure {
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
        hold_for_approval: None,
        project: None,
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
                    Some(row(
                        "project",
                        card.project
                            .as_ref()
                            .map_or_else(|| "none".to_owned(), ToString::to_string),
                    )),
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
                card.design.as_ref().map(|design| {
                    let state = if design.signed_off {
                        "it no longer holds the work".to_owned()
                    } else {
                        format!(
                            "held at the gate {} until a person signs it off",
                            plumage_kernel::GateKind::DesignSignOff.title()
                        )
                    };
                    row(
                        "waits for design",
                        format!("{} in {}, {state}", design.wait.name, design.wait.project),
                    )
                }),
            ],
        ]
        .concat(),
    )
}

fn decision_section(detail: &ItemDetail) -> Option<SectionDto> {
    let decision = detail.decision.as_ref()?;
    let latest = decision.latest();
    section(
        &format!("Decided on work {}", decision.id.work()),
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
        ItemField::Project => "project was",
        ItemField::HoldForApproval => "held for approval was",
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
            Some(row("Total", span_label(taking.total))),
            taking
                .split
                .map(|split| row("Building", span_label(split.building))),
            taking
                .split
                .map(|split| row("Checking", span_label(split.checking))),
            taking
                .split
                .map(|split| row("Waiting", span_label(split.waiting))),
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
                detail.card.suspended_reason().map(|why| row("why", why)),
                detail.waits_for_repos().map(|why| row("why", why)),
            ],
            many(each_row("given back", &detail.given_back())),
            many(each_row("held back", &detail.held_back())),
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

pub struct LineageRulingDto {
    pub why: String,
    pub considered: Vec<String>,
    pub author: String,
}

pub struct LineageDecisionDto {
    pub id: String,
    pub decided: Option<String>,
    pub ruling: Option<LineageRulingDto>,
    pub work: Vec<String>,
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

fn ruling_dto(decision: &Decision, now: UnixMillis) -> LineageRulingDto {
    let latest = decision.latest();
    let author = if decision.edits.is_empty() {
        format!("Decided by {}, {}", latest.by, ago(now, latest.at))
    } else {
        format!(
            "Worded by {}, {} (first by {}, {})",
            latest.by,
            ago(now, latest.at),
            decision.first.by,
            ago(now, decision.first.at)
        )
    };
    LineageRulingDto {
        why: latest.ruling.why.to_string(),
        considered: all(&latest.ruling.considered),
        author,
    }
}

fn lineage_dto(graph: &LineageGraph, now: UnixMillis) -> LineageDto {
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
                ruling: node
                    .decision
                    .as_ref()
                    .map(|decision| ruling_dto(decision, now)),
                work: all(&node.work),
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
        let actions = AtlasActions { board: &self.api };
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
        let actions = AtlasActions { board: &self.api };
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
        let actions = AtlasActions { board: &self.api };
        let graph = atlas_runtime()?
            .block_on(actions.lineage())
            .map_err(|error| {
                atlas_failed(match error {
                    LoadLineageError::ServerUnreachable(_) => AtlasProblem::ServerUnreachable,
                    LoadLineageError::BoardUnavailable => AtlasProblem::BoardUnavailable,
                    LoadLineageError::ServerMisbehaved(_) => AtlasProblem::ServerMisbehaved,
                })
            })?;
        Ok(lineage_dto(&graph, now_millis()))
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
    pub here: bool,
    pub limit: Option<u32>,
    pub disk: Option<String>,
}

pub struct LimitFailure {
    pub reason: String,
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
        here: view.roost_here,
        limit: view.work_limit.map(NonZeroU32::get),
        disk: view.disk.as_ref().map(|disk| disk.words(view.now)),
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

pub enum WatchKindDto {
    Thought,
    Said,
    Command,
}

pub enum WatchOutcomeDto {
    Waiting,
    Running,
    Passed,
    Failed,
    Paused,
}

pub struct WatchLineDto {
    pub at: i64,
    pub kind: WatchKindDto,
    pub text: String,
    pub output: String,
    pub outcome: Option<WatchOutcomeDto>,
    pub result: String,
}

pub struct WatchEntryDto {
    pub plume: String,
    pub title: String,
    pub doing: String,
    pub is_quiet: bool,
    pub is_paused: bool,
    pub here: bool,
}

pub enum WatchPulseDto {
    Live,
    Quiet,
    Paused,
    Over,
    Elsewhere,
}

pub struct WatchDto {
    pub plume: String,
    pub title: String,
    pub sub: String,
    pub lines: Vec<WatchLineDto>,
    pub pulse: WatchPulseDto,
    pub live: String,
    pub thread: Option<String>,
}

fn watch_entry_dto(entry: &plumage_client_app::WatchEntry) -> WatchEntryDto {
    WatchEntryDto {
        plume: entry.plume.to_string(),
        title: entry
            .work
            .clone()
            .unwrap_or_else(|| entry.plume.to_string()),
        doing: entry.doing.clone(),
        is_quiet: entry.is_quiet,
        is_paused: entry.is_paused,
        here: entry.here,
    }
}

fn watch_sub(opened: &WatchedPlume) -> String {
    let Some(work) = &opened.work else {
        return format!("{} has no work", opened.plume);
    };
    let mut parts = vec![format!(
        "{} {}",
        if work.checking {
            "Being checked by"
        } else {
            "Being built by"
        },
        opened.plume
    )];
    if let Some(craft) = &work.craft {
        parts.push(format!("on {craft}"));
    }
    if let Some(span) = work.for_how_long {
        parts.push(format!("for {}", span_label(span)));
    }
    if let Some(cost) = &work.cost {
        parts.push(cost.clone());
    }
    parts.join(", ")
}

fn watch_lines(session: &Watched) -> Vec<WatchLineDto> {
    session
        .lines
        .iter()
        .map(|line| match &line.what {
            WatchedWhat::Thought(text) => WatchLineDto {
                at: line.at.get(),
                kind: WatchKindDto::Thought,
                text: text.clone(),
                output: String::new(),
                outcome: None,
                result: String::new(),
            },
            WatchedWhat::Said(text) => WatchLineDto {
                at: line.at.get(),
                kind: WatchKindDto::Said,
                text: text.clone(),
                output: String::new(),
                outcome: None,
                result: String::new(),
            },
            WatchedWhat::Command(command) => {
                let took = took_words(command.took);
                let (outcome, result) = match command.outcome {
                    CommandOutcome::Waiting => (WatchOutcomeDto::Waiting, "waiting".to_owned()),
                    CommandOutcome::Running => (WatchOutcomeDto::Running, "running".to_owned()),
                    CommandOutcome::Passed => (WatchOutcomeDto::Passed, format!("passed, {took}")),
                    CommandOutcome::Failed => (WatchOutcomeDto::Failed, format!("failed, {took}")),
                    CommandOutcome::Paused => (WatchOutcomeDto::Paused, "paused".to_owned()),
                };
                WatchLineDto {
                    at: line.at.get(),
                    kind: WatchKindDto::Command,
                    text: command.title.clone(),
                    output: command.output.clone(),
                    outcome: Some(outcome),
                    result,
                }
            }
        })
        .collect()
}

fn watch_dto(opened: &WatchedPlume) -> WatchDto {
    let title = opened
        .work
        .as_ref()
        .map_or_else(|| opened.plume.to_string(), |work| work.title.clone());
    let thread = opened.work.as_ref().and_then(|work| work.thread.clone());
    let Some(session) = &opened.session else {
        return WatchDto {
            plume: opened.plume.to_string(),
            title,
            sub: format!("{}: {}", opened.plume, opened.status),
            lines: Vec::new(),
            pulse: WatchPulseDto::Elsewhere,
            thread,
            live: format!(
                "{} works on another machine, so only its status is shown here. What a session \
                 prints stays on the machine that runs it.",
                opened.plume
            ),
        };
    };
    let sub = watch_sub(opened);
    let lines = watch_lines(session);
    WatchDto {
        plume: opened.plume.to_string(),
        title,
        sub,
        thread,
        lines,
        pulse: match session.pulse {
            Pulse::Live => WatchPulseDto::Live,
            Pulse::Quiet { .. } => WatchPulseDto::Quiet,
            Pulse::Paused => WatchPulseDto::Paused,
            Pulse::Over => WatchPulseDto::Over,
        },
        live: session.pulse_words(),
    }
}

impl BoardClient {
    pub fn watch_list(&self) -> Result<Vec<WatchEntryDto>, BoardFailure> {
        let now = now_millis();
        let pace = Pace::default();
        let actions = WatchActions {
            board: &self.api,
            roost: self.roost.as_ref(),
            pace: &pace,
        };
        let entries = runtime()?
            .block_on(actions.list(local_midnight(now), now))
            .map_err(list_plumes_failure)?;
        Ok(entries.iter().map(watch_entry_dto).collect())
    }

    pub fn watch_plume(&self, plume: String) -> Result<WatchDto, BoardFailure> {
        let now = now_millis();
        let pace = Pace::default();
        let plume =
            PlumeName::parse(&plume).map_err(|_unparsable| BoardFailure::BoardUnavailable)?;
        let actions = WatchActions {
            board: &self.api,
            roost: self.roost.as_ref(),
            pace: &pace,
        };
        let opened = runtime()?
            .block_on(actions.open(&plume, local_midnight(now), now))
            .map_err(list_plumes_failure)?;
        Ok(watch_dto(&opened))
    }
}

fn read_dto(plume: &str, title: &str, began: i64, read: &SessionRead) -> WatchDto {
    let sub = format!(
        "{plume}'s session that began {}",
        plumage_client_app::date_label(UnixMillis::new(began))
    );
    let (lines, pulse, live) = match read {
        SessionRead::Kept(session) => (
            watch_lines(session),
            WatchPulseDto::Over,
            session.pulse_words(),
        ),
        SessionRead::NotKept => (
            Vec::new(),
            WatchPulseDto::Over,
            format!(
                "This machine ran {plume}'s session but no longer has it. It keeps the last few \
                 sessions of each plume until Plumage stops."
            ),
        ),
        SessionRead::Elsewhere => (
            Vec::new(),
            WatchPulseDto::Elsewhere,
            format!(
                "{plume} ran this session on another machine. What a session prints stays on the \
                 machine that ran it, so it can only be read there."
            ),
        ),
    };
    WatchDto {
        plume: plume.to_owned(),
        title: title.to_owned(),
        sub,
        lines,
        pulse,
        live,
        thread: None,
    }
}

impl BoardClient {
    pub fn read_session(
        &self,
        plume: String,
        began: i64,
        title: String,
    ) -> Result<WatchDto, BoardFailure> {
        let now = now_millis();
        let pace = Pace::default();
        let named =
            PlumeName::parse(&plume).map_err(|_unparsable| BoardFailure::BoardUnavailable)?;
        let actions = WatchActions {
            board: &self.api,
            roost: self.roost.as_ref(),
            pace: &pace,
        };
        let read = runtime()?
            .block_on(actions.read_session(
                &named,
                UnixMillis::new(began),
                local_midnight(now),
                now,
            ))
            .map_err(list_plumes_failure)?;
        Ok(read_dto(&plume, &title, began, &read))
    }
}

impl BoardClient {
    pub fn pause_plume(&self, plume: String) -> Result<(), PauseFailure> {
        let (roost, plume) = self.roost_and_plume(&plume)?;
        runtime()
            .map_err(|_unstartable| PauseFailure {
                reason: "the app has no async runtime".to_owned(),
            })?
            .block_on(roost.pause_plume(&plume))
            .map_err(|error| PauseFailure {
                reason: error.pause_refusal_words(),
            })
    }

    pub fn resume_plume(&self, plume: String) -> Result<(), PauseFailure> {
        let (roost, plume) = self.roost_and_plume(&plume)?;
        runtime()
            .map_err(|_unstartable| PauseFailure {
                reason: "the app has no async runtime".to_owned(),
            })?
            .block_on(roost.resume_plume(&plume))
            .map_err(|error| PauseFailure {
                reason: error.pause_refusal_words(),
            })
    }

    pub fn resume_roost(&self) -> Result<(), PauseFailure> {
        let Some(roost) = self.roost.as_ref() else {
            return Err(PauseFailure {
                reason: RoostControlError::NotRunning.pause_refusal_words(),
            });
        };
        runtime()
            .map_err(|_unstartable| PauseFailure {
                reason: "the app has no async runtime".to_owned(),
            })?
            .block_on(roost.resume())
            .map_err(|error| PauseFailure {
                reason: error.pause_refusal_words(),
            })
    }

    fn roost_and_plume(&self, plume: &str) -> Result<(&RoostSocket, PlumeName), PauseFailure> {
        let Some(roost) = self.roost.as_ref() else {
            return Err(PauseFailure {
                reason: RoostControlError::NotRunning.pause_refusal_words(),
            });
        };
        let plume = PlumeName::parse(plume).map_err(|_unparsable| PauseFailure {
            reason: "that is not a plume's name".to_owned(),
        })?;
        Ok((roost, plume))
    }
}

pub struct PauseFailure {
    pub reason: String,
}

fn list_plumes_failure(error: ListPlumesError) -> BoardFailure {
    match error {
        ListPlumesError::ServerUnreachable(_) => BoardFailure::ServerUnreachable,
        ListPlumesError::BoardUnavailable => BoardFailure::BoardUnavailable,
        ListPlumesError::ServerMisbehaved(_) => BoardFailure::ServerMisbehaved,
    }
}

impl BoardClient {
    pub fn set_plume_limit(&self, limit: Option<u32>) -> Result<(), LimitFailure> {
        let Some(roost) = self.roost.as_ref() else {
            return Err(LimitFailure {
                reason: "no roost runs on this computer".to_owned(),
            });
        };
        let limit = match limit.map(NonZeroU32::new) {
            Some(None) => {
                return Err(LimitFailure {
                    reason: "at least one plume has to be allowed to work".to_owned(),
                });
            }
            Some(Some(count)) => Some(count),
            None => None,
        };
        runtime()
            .map_err(|_unstartable| LimitFailure {
                reason: "the app has no async runtime".to_owned(),
            })?
            .block_on(roost.set_work_limit(limit))
            .map_err(|error| LimitFailure {
                reason: full_reason(&error),
            })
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
    use plumage_client_app::{
        BoardView, Brief, Card, CardState, GaveUp, HeldBack, ItemDetail, Links, ProgressEntry,
    };
    use plumage_kernel::{
        Choices, ItemCost, ItemKind, ItemName, Opening, PlumeName, Prose, Question, QuestionId,
        Statement, Title, UnixMillis,
    };

    use super::{WatchPulseDto, card_dto, item_dto, read_dto};

    #[test]
    fn a_session_this_machine_did_not_run_says_it_can_only_be_read_where_it_ran() {
        let dto = read_dto(
            "wren",
            "Built",
            0,
            &plumage_client_app::SessionRead::Elsewhere,
        );
        assert!(matches!(dto.pulse, WatchPulseDto::Elsewhere));
        assert!(dto.lines.is_empty());
        assert!(dto.live.contains("can only be read there"), "{}", dto.live);
    }

    #[test]
    fn a_session_this_machine_no_longer_has_says_it_ended_and_was_not_kept() {
        let dto = read_dto(
            "wren",
            "Built",
            0,
            &plumage_client_app::SessionRead::NotKept,
        );
        assert!(matches!(dto.pulse, WatchPulseDto::Over));
        assert!(dto.live.contains("no longer has it"), "{}", dto.live);
    }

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
                suspended: None,
                waits_on_suspended: Vec::new(),
                repo_gap: None,
                needs: Vec::new(),
                reworks: None,
                decided_in: None,
                project: None,
                decision: None,
                claimed_before: false,
                picked_up_at: None,
                given_up: Vec::new(),
                held_back: Vec::new(),
                after_merge: None,
                merge_wait: None,
                design: None,
                level: plumage_kernel::ItemLevel::Standard,
                priority: false,
            },
            brief: Brief::default(),
            links: Links::default(),
            progress: Vec::new(),
            result: None,
            questions: Vec::new(),
            answered_by: Vec::new(),
            decision: None,
            edits: Vec::new(),
            repos: Vec::new(),
            sessions: Vec::new(),
            cost: ItemCost::default(),
            shared_design: Vec::new(),
            taking: None,
            steps: Vec::new(),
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
    fn a_card_of_a_suspended_project_is_marked_and_one_waiting_on_it_says_so() {
        let mut idle = bare().card;
        let view = BoardView::arrange(UnixMillis::new(120_000), vec![idle.clone()]);
        assert!(!card_dto(&idle, &view).project_suspended);

        idle.project = Some("finch".parse().unwrap());
        idle.suspended = Some(Box::new(plumage_kernel::Suspension {
            by: PlumeName::parse("ana").unwrap(),
            at: UnixMillis::new(0),
            ends_sessions: false,
        }));
        let marked = card_dto(&idle, &view);
        assert!(marked.project_suspended);
        assert_eq!(marked.subtitle, "finch was suspended by ana");

        let mut behind = bare().card;
        behind.waits_on_suspended =
            vec![(ItemName::parse("song").unwrap(), "finch".parse().unwrap())];
        let shown = card_dto(&behind, &view);
        assert!(!shown.project_suspended);
        assert_eq!(shown.subtitle, "Waits on song in finch, which is suspended");
    }

    #[test]
    fn a_held_back_card_says_which_work_it_waits_for() {
        let mut held = bare();
        held.card.held_back = vec![HeldBack {
            plume: PlumeName::parse("wren").unwrap(),
            until: UnixMillis::new(120_000 + 4 * 60_000),
            behind: vec![ItemName::parse("other").unwrap()],
        }];
        let view = BoardView::arrange(UnixMillis::new(120_000), vec![held.card.clone()]);

        assert_eq!(card_dto(&held.card, &view).when, "waits for other to end");
    }

    #[test]
    fn item_detail_says_which_work_a_held_back_item_waits_for() {
        let mut held = bare();
        held.card.held_back = vec![HeldBack {
            plume: PlumeName::parse("wren").unwrap(),
            until: UnixMillis::new(120_000 + 4 * 60_000),
            behind: vec![ItemName::parse("other").unwrap()],
        }];
        assert_eq!(
            waiting_rows(&held),
            vec![(
                "held back".to_owned(),
                "A plume put it back because it changes the same files as other; it is not offered it until that work ends, or after 4 min more".to_owned(),
            )]
        );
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

    #[test]
    fn item_detail_says_why_and_where_work_waits_for_a_person_to_merge_it() {
        let mut unmerged = bare();
        unmerged.card.state = CardState::Done {
            plume: PlumeName::parse("wren").unwrap(),
            at: UnixMillis::new(60_000),
            verdict: None,
            craft: None,
        };
        unmerged.card.merge_wait = Some(plumage_kernel::MergeWait {
            why: plumage_kernel::Line::parse("it changes guarded files: Cargo.toml").unwrap(),
            pull_request: plumage_kernel::Line::parse("https://forge.test/pull/7").unwrap(),
            gate: None,
        });
        assert_eq!(
            waiting_rows(&unmerged),
            vec![(
                "needs a person".to_owned(),
                "waits for a person to merge its pull request, https://forge.test/pull/7: it \
                 changes guarded files: Cargo.toml"
                    .to_owned(),
            )]
        );
    }
}
