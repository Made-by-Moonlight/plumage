use plumage_client_domain::{
    FeaturePage, FeatureThread, ItemDetail, Thread, ThreadRead, family_names,
};
use plumage_kernel::{ChatMessage, Fault, ItemKind, ItemName, PlumeName, ProjectId, Spec};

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

/// One feature's page: what it is, why, its timeline, its spec with what changed each line, and
/// its thread of the project's chat, read as `me` reads it.
pub struct FeaturePageActions<'a, B, P> {
    pub board: &'a B,
    pub projects: &'a P,
}

impl<B: BoardApi, P: ProjectApi> FeaturePageActions<'_, B, P> {
    pub async fn load(
        &self,
        name: &ItemName,
        me: &PlumeName,
    ) -> Result<FeaturePage, LoadFeatureError> {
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
        let own = snapshot.cards.iter().find(|card| &card.name == name);
        let project = self
            .title_of(own.and_then(|card| card.project.as_ref()))
            .await;
        let spec = self.spec_of(own.and_then(Thread::of)).await;
        let thread = self.thread_of(own.and_then(FeatureThread::of)).await;
        FeaturePage::of(
            name,
            &snapshot.cards,
            &details,
            &spec,
            project,
            ThreadRead {
                thread: &thread,
                me,
            },
            snapshot.now,
        )
        .ok_or(LoadFeatureError::NoSuchFeature)
    }

    async fn title_of(&self, project: Option<&ProjectId>) -> Option<String> {
        let project = project?;
        let (homes, _unsigned) = UnderWayActions {
            board: self.board,
            projects: self.projects,
        }
        .homes()
        .await;
        homes.get(project).map(|home| home.title.clone())
    }

    async fn thread_of(&self, thread: Option<FeatureThread>) -> Vec<ChatMessage> {
        let Some(thread) = thread else {
            return Vec::new();
        };
        self.projects
            .read_project(&thread.project, Some(&thread.work), false)
            .await
            .map(|view| view.messages)
            .unwrap_or_default()
    }

    async fn spec_of(&self, thread: Option<Thread>) -> Spec {
        let Some(thread) = thread else {
            return no_spec();
        };
        self.projects
            .read_spec(&thread.project, &thread.work)
            .await
            .unwrap_or_else(|_unread| no_spec())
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
