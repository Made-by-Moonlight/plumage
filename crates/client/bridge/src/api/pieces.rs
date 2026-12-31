use plumage_client_app::{
    FeaturePieces, LoadFeatureError, Piece, PieceActions, PieceLog, PieceRow, PieceSaid, PieceSpan,
    PieceStep, PieceTick, SessionRef, TimeShare,
};
use plumage_kernel::ItemName;

use super::feature_page::{FeaturePageFailure, FeaturePageProblem};
use super::under_way::{StepKindDto, StretchDto, kind_dto};
use super::{BoardClient, runtime};

pub struct PieceSpanDto {
    pub stretch: StretchDto,
    pub who: Option<String>,
    pub words: String,
}

pub struct PieceRowDto {
    pub name: String,
    pub title: String,
    pub spans: Vec<PieceSpanDto>,
    pub state: String,
    pub merged: bool,
    pub at_work: bool,
}

pub struct TimeShareDto {
    pub kind: StepKindDto,
    pub words: String,
    pub millis: i64,
}

pub struct PieceTickDto {
    pub label: String,
    pub place: u32,
}

pub struct PieceSaidDto {
    pub place: u32,
    pub text: String,
}

pub struct FeaturePiecesDto {
    pub name: String,
    pub title: String,
    pub project: Option<String>,
    pub summary: String,
    pub rows: Vec<PieceRowDto>,
    pub where_time: Vec<TimeShareDto>,
    pub ticks: Vec<PieceTickDto>,
    pub said: Vec<PieceSaidDto>,
    pub now_at: String,
}

pub struct PieceLogDto {
    pub at: String,
    pub text: String,
    pub failed: bool,
}

pub struct SessionRefDto {
    pub plume: String,
    pub began: i64,
}

pub struct PieceStepDto {
    pub kind: StepKindDto,
    pub when: String,
    pub title: String,
    pub who: String,
    pub took: String,
    pub say: String,
    pub log: Vec<PieceLogDto>,
    pub sessions: Vec<SessionRefDto>,
}

pub struct PieceDto {
    pub name: String,
    pub title: String,
    pub feature: Option<String>,
    pub project: Option<String>,
    pub summary: String,
    pub steps: Vec<PieceStepDto>,
}

fn problem(error: &LoadFeatureError) -> FeaturePageFailure {
    FeaturePageFailure {
        problem: match error {
            LoadFeatureError::ServerUnreachable(_) => FeaturePageProblem::ServerUnreachable,
            LoadFeatureError::BoardUnavailable => FeaturePageProblem::BoardUnavailable,
            LoadFeatureError::ServerMisbehaved(_) => FeaturePageProblem::ServerMisbehaved,
            LoadFeatureError::NoSuchFeature => FeaturePageProblem::NoSuchFeature,
        },
    }
}

fn span_dto(span: &PieceSpan) -> PieceSpanDto {
    PieceSpanDto {
        stretch: StretchDto {
            kind: kind_dto(span.stretch.kind),
            from: span.stretch.from,
            to: span.stretch.to,
        },
        who: span.who.as_ref().map(ToString::to_string),
        words: span.words.clone(),
    }
}

fn row_dto(row: &PieceRow) -> PieceRowDto {
    PieceRowDto {
        name: row.name.to_string(),
        title: row.title.as_str().to_owned(),
        spans: row.spans.iter().map(span_dto).collect(),
        state: row.state.clone(),
        merged: row.merged,
        at_work: row.at_work,
    }
}

fn share_dto(share: &TimeShare) -> TimeShareDto {
    TimeShareDto {
        kind: kind_dto(share.kind),
        words: share.words.clone(),
        millis: share.millis,
    }
}

pub(crate) fn tick_dto(tick: &PieceTick) -> PieceTickDto {
    PieceTickDto {
        label: tick.label.clone(),
        place: tick.place,
    }
}

fn said_dto(said: &PieceSaid) -> PieceSaidDto {
    PieceSaidDto {
        place: said.place,
        text: said.text.clone(),
    }
}

pub(crate) fn feature_pieces_dto(pieces: &FeaturePieces) -> FeaturePiecesDto {
    FeaturePiecesDto {
        name: pieces.name.to_string(),
        title: pieces.title.as_str().to_owned(),
        project: pieces.project.clone(),
        summary: pieces.summary.clone(),
        rows: pieces.rows.iter().map(row_dto).collect(),
        where_time: pieces.where_time.iter().map(share_dto).collect(),
        ticks: pieces.ticks.iter().map(tick_dto).collect(),
        said: pieces.said.iter().map(said_dto).collect(),
        now_at: pieces.now_at.clone(),
    }
}

fn log_dto(line: &PieceLog) -> PieceLogDto {
    PieceLogDto {
        at: line.at.clone(),
        text: line.text.clone(),
        failed: line.failed,
    }
}

fn session_dto(session: &SessionRef) -> SessionRefDto {
    SessionRefDto {
        plume: session.plume.to_string(),
        began: session.began.get(),
    }
}

fn step_dto(step: &PieceStep) -> PieceStepDto {
    PieceStepDto {
        kind: kind_dto(step.kind),
        when: step.when.clone(),
        title: step.title.clone(),
        who: step.who.clone(),
        took: step.took.clone(),
        say: step.say.clone(),
        log: step.log.iter().map(log_dto).collect(),
        sessions: step.sessions.iter().map(session_dto).collect(),
    }
}

pub(crate) fn piece_dto(piece: &Piece) -> PieceDto {
    PieceDto {
        name: piece.name.to_string(),
        title: piece.title.as_str().to_owned(),
        feature: piece.feature.as_ref().map(ToString::to_string),
        project: piece.project.clone(),
        summary: piece.summary.clone(),
        steps: piece.steps.iter().map(step_dto).collect(),
    }
}

fn name_of(raw: &str) -> Result<ItemName, FeaturePageFailure> {
    ItemName::parse(raw).map_err(|_unnamed| FeaturePageFailure {
        problem: FeaturePageProblem::NoSuchFeature,
    })
}

impl BoardClient {
    pub fn feature_pieces(&self, feature: String) -> Result<FeaturePiecesDto, FeaturePageFailure> {
        let runtime = runtime().map_err(|_unstartable| FeaturePageFailure {
            problem: FeaturePageProblem::RuntimeUnavailable,
        })?;
        let feature = name_of(&feature)?;
        let actions = PieceActions {
            board: &self.api,
            projects: &self.api,
        };
        let shown = runtime
            .block_on(actions.pieces(&feature))
            .map_err(|error| problem(&error))?;
        Ok(feature_pieces_dto(&shown))
    }

    pub fn piece(&self, piece: String, feature: String) -> Result<PieceDto, FeaturePageFailure> {
        let runtime = runtime().map_err(|_unstartable| FeaturePageFailure {
            problem: FeaturePageProblem::RuntimeUnavailable,
        })?;
        let piece = name_of(&piece)?;
        let feature = name_of(&feature)?;
        let actions = PieceActions {
            board: &self.api,
            projects: &self.api,
        };
        let shown = runtime
            .block_on(actions.piece(&piece, &feature))
            .map_err(|error| problem(&error))?;
        Ok(piece_dto(&shown))
    }
}

#[cfg(test)]
mod tests {
    use plumage_kernel::{StepKind, UnixMillis};

    use super::*;

    #[test]
    fn a_session_reference_carries_when_it_began() {
        let dto = session_dto(&SessionRef {
            plume: plumage_kernel::PlumeName::parse("wren").unwrap(),
            began: UnixMillis::new(42),
        });
        assert_eq!((dto.plume.as_str(), dto.began), ("wren", 42));
    }

    #[test]
    fn every_problem_of_loading_has_one_in_the_dto() {
        assert!(matches!(
            problem(&LoadFeatureError::NoSuchFeature).problem,
            FeaturePageProblem::NoSuchFeature
        ));
        assert!(matches!(
            problem(&LoadFeatureError::BoardUnavailable).problem,
            FeaturePageProblem::BoardUnavailable
        ));
        assert!(matches!(kind_dto(StepKind::Merged), StepKindDto::Merged));
    }
}
