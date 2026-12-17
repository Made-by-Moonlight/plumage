use std::sync::OnceLock;

use flutter_rust_bridge::frb;
use plumage_client_api::GrpcBoardApi;
use plumage_client_app::{
    AnswerQuestionError, AskedQuestion, BoardActions, BoardView, Card, CardState, Column,
    ColumnKind, ListQuestionsError, LoadBoardError, QuestionsView, age_label,
};
use plumage_kernel::{AnswerText, ItemKind, PlumeName, QuestionId, TextError, UnixMillis};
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
    Contended,
    RuntimeUnavailable,
    ServerUnreachable,
    BoardUnavailable,
    ServerMisbehaved,
}

pub struct AnswerFailure {
    pub problem: AnswerProblem,
    pub answered_by: Option<String>,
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

pub struct AnswerDto {
    pub text: String,
    pub given: String,
}

pub struct QuestionDto {
    pub id: String,
    pub item: String,
    pub item_title: String,
    pub outcome: Option<String>,
    pub plume: String,
    pub age: String,
    pub question: String,
    pub considered: String,
    pub choices: Vec<String>,
    pub answer: Option<AnswerDto>,
}

pub struct QuestionsDto {
    pub open: Vec<QuestionDto>,
    pub answered: Vec<QuestionDto>,
}

#[frb(opaque)]
pub struct BoardClient {
    api: GrpcBoardApi,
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
            .map(|api| BoardClient { api })
            .map_err(|_bad_url| BoardFailure::BadServerUrl)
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
        let question = QuestionId::parse(question_id)
            .map_err(|_not_an_id| not_answered(AnswerProblem::QuestionGone))?;
        let text = AnswerText::parse(text).map_err(|error| {
            not_answered(match error {
                TextError::Blank => AnswerProblem::Blank,
                TextError::TooLong { .. } => AnswerProblem::TooLong,
                TextError::Space | TextError::ControlCharacter(_) | TextError::NotABranch => {
                    AnswerProblem::Unreadable
                }
            })
        })?;
        let person = PlumeName::for_person(&std::env::var("USER").unwrap_or_default());
        let actions = BoardActions { api: &self.api };
        runtime()
            .map_err(|_unstartable| not_answered(AnswerProblem::RuntimeUnavailable))?
            .block_on(actions.answer(&question, &person, &text))
            .map(|_answered| ())
            .map_err(|error| refused_answer(&error))
    }
}

fn not_answered(problem: AnswerProblem) -> AnswerFailure {
    AnswerFailure {
        problem,
        answered_by: None,
    }
}

fn refused_answer(error: &AnswerQuestionError) -> AnswerFailure {
    match error {
        AnswerQuestionError::NotFound => not_answered(AnswerProblem::QuestionGone),
        AnswerQuestionError::AlreadyAnswered { by } => AnswerFailure {
            problem: AnswerProblem::AlreadyAnswered,
            answered_by: Some(by.to_string()),
        },
        AnswerQuestionError::Contended => not_answered(AnswerProblem::Contended),
        AnswerQuestionError::InvalidFields(_) | AnswerQuestionError::ServerMisbehaved(_) => {
            not_answered(AnswerProblem::ServerMisbehaved)
        }
        AnswerQuestionError::ServerUnreachable(_) => not_answered(AnswerProblem::ServerUnreachable),
        AnswerQuestionError::BoardUnavailable => not_answered(AnswerProblem::BoardUnavailable),
    }
}

fn questions_dto(view: &QuestionsView) -> QuestionsDto {
    let all = |asked: &[AskedQuestion]| {
        let questions = asked.iter().map(|asked| question_dto(asked, view.now));
        questions.collect()
    };
    QuestionsDto {
        open: all(&view.open),
        answered: all(&view.answered),
    }
}

fn question_dto(asked: &AskedQuestion, now: UnixMillis) -> QuestionDto {
    let question = &asked.question;
    let choices = question.choices.as_slice();
    QuestionDto {
        id: question.id.to_string(),
        item: question.item.to_string(),
        item_title: asked.title.as_str().to_owned(),
        outcome: asked.outcome.as_ref().map(ToString::to_string),
        plume: question.plume.to_string(),
        age: format!("{} ago", age_label(now, question.asked_at)),
        question: question.text.to_string(),
        considered: question.considered.to_string(),
        choices: choices.iter().map(ToString::to_string).collect(),
        answer: question.answer.as_ref().map(|answer| AnswerDto {
            text: answer.text.to_string(),
            given: format!("{}, {} ago", answer.by, age_label(now, answer.at)),
        }),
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
