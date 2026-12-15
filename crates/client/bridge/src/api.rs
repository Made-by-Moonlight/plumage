use std::sync::OnceLock;

use flutter_rust_bridge::frb;
use plumage_client_api::GrpcBoardApi;
use plumage_client_app::{BoardActions, LoadBoardError};
use plumage_client_app::{BoardView, Card, CardState, ColumnKind};
use plumage_kernel::ItemKind;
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

pub enum CardStatus {
    Open,
    InProgress,
    Done,
}

pub enum ColumnId {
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
}

pub struct ColumnDto {
    pub id: ColumnId,
    pub heading: String,
    pub cards: Vec<CardDto>,
}

pub struct BoardDto {
    pub columns: Vec<ColumnDto>,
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
}

fn board_dto(view: &BoardView) -> BoardDto {
    BoardDto {
        columns: view
            .columns
            .iter()
            .map(|column| ColumnDto {
                id: match column.kind {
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
            })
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
            CardState::Claimed { .. } => CardStatus::InProgress,
            CardState::Done { .. } => CardStatus::Done,
        },
        holder: card.holder().map(ToString::to_string),
        when: card.when(view.now),
        tags: card.tags.iter().map(ToString::to_string).collect(),
    }
}

#[frb(init)]
pub fn init_app() {
    flutter_rust_bridge::setup_default_user_utils();
}
