use std::path::PathBuf;
use std::sync::OnceLock;

use flutter_rust_bridge::frb;
use plumage_client_api::{GrpcBoardApi, is_on_this_machine};
use plumage_client_app::{
    AnswerQuestionError, AskedQuestion, BoardActions, BoardView, Card, CardState, Column,
    ColumnKind, ListQuestionsError, LoadBoardError, LocalServices, Machine, QuestionsView,
    RequestContextError, ServiceState, age_label, full_reason,
};
use plumage_client_control::{RoostSocket, default_home};
use plumage_client_systemd::SystemdUnits;
use plumage_kernel::{
    AnswerText, ItemKind, PlumeName, QuestionId, Remark, Stage, Statement, Step, TextError, Turn,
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

#[frb(init)]
pub fn init_app() {
    flutter_rust_bridge::setup_default_user_utils();
}
