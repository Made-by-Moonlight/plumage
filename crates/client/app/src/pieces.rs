use plumage_client_domain::{FeaturePieces, ItemDetail, Piece, family_names, pieces_of};
use plumage_kernel::{ItemKind, ItemName};

use crate::atlas::{Trouble, board_trouble};
use crate::{BoardApi, BoardApiError, LoadFeatureError, ProjectApi, UnderWayActions};

/// A feature's pieces on one timeline, and the steps of one piece.
pub struct PieceActions<'a, B, P> {
    pub board: &'a B,
    pub projects: &'a P,
}

impl<B: BoardApi, P: ProjectApi> PieceActions<'_, B, P> {
    /// The timeline of every piece of a feature.
    pub async fn pieces(&self, feature: &ItemName) -> Result<FeaturePieces, LoadFeatureError> {
        let snapshot = self.board.snapshot().await.map_err(failed)?;
        if !is_work(&snapshot.cards, feature) {
            return Err(LoadFeatureError::NoSuchFeature);
        }
        let mut roots = pieces_of(&snapshot.cards, feature);
        if roots.is_empty() {
            roots.push(feature.clone());
        }
        let details = self.details_of(&snapshot.cards, &roots).await?;
        let project = self.project_of(&snapshot.cards, feature).await;
        FeaturePieces::of(feature, &snapshot.cards, &details, project, snapshot.now)
            .ok_or(LoadFeatureError::NoSuchFeature)
    }

    /// Every step one piece went through.
    pub async fn piece(
        &self,
        piece: &ItemName,
        feature: &ItemName,
    ) -> Result<Piece, LoadFeatureError> {
        let snapshot = self.board.snapshot().await.map_err(failed)?;
        if !is_work(&snapshot.cards, piece) {
            return Err(LoadFeatureError::NoSuchFeature);
        }
        let mut roots = pieces_of(&snapshot.cards, feature);
        if !roots.contains(piece) {
            roots.push(piece.clone());
        }
        let details = self.details_of(&snapshot.cards, &roots).await?;
        let project = self.project_of(&snapshot.cards, feature).await;
        Piece::of(
            piece,
            Some(feature.clone()),
            &snapshot.cards,
            &details,
            project,
            snapshot.now,
        )
        .ok_or(LoadFeatureError::NoSuchFeature)
    }

    async fn details_of(
        &self,
        cards: &[plumage_client_domain::Card],
        roots: &[ItemName],
    ) -> Result<Vec<ItemDetail>, LoadFeatureError> {
        let mut details = Vec::new();
        for root in roots {
            for member in family_names(cards, root) {
                match self.board.detail(&member).await {
                    Ok(detail) => details.push(detail),
                    Err(BoardApiError::NotFound) => {}
                    Err(error) => return Err(failed(error)),
                }
            }
        }
        Ok(details)
    }

    async fn project_of(
        &self,
        cards: &[plumage_client_domain::Card],
        feature: &ItemName,
    ) -> Option<String> {
        let project = cards
            .iter()
            .find(|card| &card.name == feature)
            .and_then(|card| card.project.as_ref())?;
        let (homes, _unsigned) = UnderWayActions {
            board: self.board,
            projects: self.projects,
        }
        .homes()
        .await;
        homes.get(project).map(|home| home.title.clone())
    }
}

fn is_work(cards: &[plumage_client_domain::Card], name: &ItemName) -> bool {
    cards
        .iter()
        .any(|card| &card.name == name && card.kind == ItemKind::Work)
}

fn failed(error: BoardApiError) -> LoadFeatureError {
    match board_trouble(error) {
        Trouble::Unreachable(fault) => LoadFeatureError::ServerUnreachable(fault),
        Trouble::Unavailable => LoadFeatureError::BoardUnavailable,
        Trouble::Misbehaved(fault) => LoadFeatureError::ServerMisbehaved(fault),
    }
}
