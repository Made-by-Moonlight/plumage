use plumage_client_domain::{FeaturePage, ItemDetail, family_names};
use plumage_kernel::{Fault, ItemKind, ItemName, Spec, WorkId};

use crate::atlas::{Trouble, board_trouble};
use crate::{BoardApi, BoardApiError, ProjectApi, UnderWayActions};

/// Loading a feature's page failed.
#[derive(Debug, thiserror::Error)]
pub enum LoadFeatureError {
    #[error("could not reach the server")]
    ServerUnreachable(#[source] Fault),
    #[error("the server cannot reach its board")]
    BoardUnavailable,
    #[error("the server answered in a way this client does not understand")]
    ServerMisbehaved(#[source] Option<Fault>),
    #[error("there is no feature of that name")]
    NoSuchFeature,
}

/// One feature's page: what it is, why, its timeline, and its spec with what changed each line.
pub struct FeaturePageActions<'a, B, P> {
    pub board: &'a B,
    pub projects: &'a P,
}

impl<B: BoardApi, P: ProjectApi> FeaturePageActions<'_, B, P> {
    pub async fn load(&self, name: &ItemName) -> Result<FeaturePage, LoadFeatureError> {
        let snapshot = self.board.snapshot().await.map_err(failed)?;
        let is_feature = snapshot
            .cards
            .iter()
            .any(|card| &card.name == name && card.kind == ItemKind::Work);
        if !is_feature {
            return Err(LoadFeatureError::NoSuchFeature);
        }
        let mut details: Vec<ItemDetail> = Vec::new();
        for member in family_names(&snapshot.cards, name) {
            match self.board.detail(&member).await {
                Ok(detail) => details.push(detail),
                Err(BoardApiError::NotFound) => {}
                Err(error) => return Err(failed(error)),
            }
        }
        let work = details
            .iter()
            .find(|detail| &detail.card.name == name)
            .and_then(|detail| detail.card.decided_in.as_ref())
            .map(|decision| decision.work().clone());
        let (spec, project) = self.spec_of(work.as_ref()).await;
        FeaturePage::of(
            name,
            &snapshot.cards,
            &details,
            &spec,
            project,
            snapshot.now,
        )
        .ok_or(LoadFeatureError::NoSuchFeature)
    }

    async fn spec_of(&self, work: Option<&WorkId>) -> (Spec, Option<String>) {
        let Some(work) = work else {
            return (no_spec(), None);
        };
        let (homes, _unsigned) = UnderWayActions {
            board: self.board,
            projects: self.projects,
        }
        .homes()
        .await;
        let Some(home) = homes.get(work) else {
            return (no_spec(), None);
        };
        let spec = self
            .projects
            .read_spec(&home.id, work)
            .await
            .unwrap_or_else(|_unread| no_spec());
        (spec, Some(home.title.clone()))
    }
}

fn no_spec() -> Spec {
    Spec {
        lines: Vec::new(),
        answers: Vec::new(),
        built_differently: Vec::new(),
    }
}

fn failed(error: BoardApiError) -> LoadFeatureError {
    match board_trouble(error) {
        Trouble::Unreachable(fault) => LoadFeatureError::ServerUnreachable(fault),
        Trouble::Unavailable => LoadFeatureError::BoardUnavailable,
        Trouble::Misbehaved(fault) => LoadFeatureError::ServerMisbehaved(fault),
    }
}
