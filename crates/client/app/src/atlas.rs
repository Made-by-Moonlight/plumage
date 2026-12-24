use plumage_client_domain::{AreaGraph, Focus, ItemDetail, LineageGraph, PLUME_PRESENT};
use plumage_kernel::{Decision, Fault, Tag, Thread};

use crate::{BoardApi, BoardApiError, DesignApi, DesignApiError};

/// Every area on the board and how they connect.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Clusters {
    pub graph: AreaGraph,
    /// False when the plumes could not be fetched: the areas then show no plumes, which means
    /// "not known", not "none".
    pub plumes_known: bool,
}

/// One area with the areas up to two steps from it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AreaFocus {
    pub focus: Focus,
    /// False when the plumes could not be fetched: no area then lists any plume.
    pub plumes_known: bool,
}

/// Loading the areas failed.
#[derive(Debug, thiserror::Error)]
pub enum LoadClustersError {
    #[error("could not reach the server")]
    ServerUnreachable(#[source] Fault),
    #[error("the server cannot reach its board")]
    BoardUnavailable,
    #[error("the server answered in a way this client does not understand")]
    ServerMisbehaved(#[source] Option<Fault>),
}

/// Focusing on an area failed.
#[derive(Debug, thiserror::Error)]
pub enum LoadFocusError {
    #[error("no item carries the tag {0}")]
    UnknownArea(Tag),
    #[error("could not reach the server")]
    ServerUnreachable(#[source] Fault),
    #[error("the server cannot reach its board")]
    BoardUnavailable,
    #[error("the server answered in a way this client does not understand")]
    ServerMisbehaved(#[source] Option<Fault>),
}

/// Loading the lineage failed.
#[derive(Debug, thiserror::Error)]
pub enum LoadLineageError {
    #[error("could not reach the server")]
    ServerUnreachable(#[source] Fault),
    #[error("the server cannot reach its board")]
    BoardUnavailable,
    #[error("the server answered in a way this client does not understand")]
    ServerMisbehaved(#[source] Option<Fault>),
}

enum Trouble {
    Unreachable(Fault),
    Unavailable,
    Misbehaved(Option<Fault>),
}

fn board_trouble(error: BoardApiError) -> Trouble {
    match error {
        BoardApiError::Unreachable(fault) => Trouble::Unreachable(fault),
        BoardApiError::BoardUnavailable => Trouble::Unavailable,
        BoardApiError::BadResponse(fault) => Trouble::Misbehaved(Some(fault)),
        BoardApiError::NotFound
        | BoardApiError::AlreadyExists
        | BoardApiError::UnknownVerifiedItem
        | BoardApiError::VerifiesAVerification
        | BoardApiError::MissingOutcome
        | BoardApiError::UnknownLinkedItem(_)
        | BoardApiError::ClaimedByOther { .. }
        | BoardApiError::ItemDone
        | BoardApiError::NotClaimed
        | BoardApiError::LeaseExpired
        | BoardApiError::Contended
        | BoardApiError::InvalidFields(_)
        | BoardApiError::NeedsPerson
        | BoardApiError::MissingVerdict
        | BoardApiError::VerdictOnWork
        | BoardApiError::MissingCommit
        | BoardApiError::WorkNotBuilt
        | BoardApiError::OtherCommit
        | BoardApiError::ChecksOnVerification
        | BoardApiError::NotSubmitted
        | BoardApiError::SplitRefused(_)
        | BoardApiError::ChecksDiffer
        | BoardApiError::NotVerified
        | BoardApiError::VerifiedTooOften
        | BoardApiError::AwaitsAnswer { .. }
        | BoardApiError::QuestionNotFound
        | BoardApiError::AlreadyAnswered { .. }
        | BoardApiError::QuestionWithdrawn { .. }
        | BoardApiError::ContextAlreadyWanted { .. }
        | BoardApiError::Withdrawn { .. }
        | BoardApiError::NeedsItself
        | BoardApiError::OutcomeOnVerification
        | BoardApiError::HasHistory { .. }
        | BoardApiError::NeededBy { .. }
        | BoardApiError::TooLong { .. }
        | BoardApiError::QuestionOpen { .. } => Trouble::Misbehaved(None),
    }
}

fn design_trouble(error: DesignApiError) -> Trouble {
    match error {
        DesignApiError::Unreachable(fault) => Trouble::Unreachable(fault),
        DesignApiError::BoardUnavailable => Trouble::Unavailable,
        DesignApiError::BadResponse(fault) => Trouble::Misbehaved(Some(fault)),
        DesignApiError::ThreadNotFound
        | DesignApiError::ThreadClosed { .. }
        | DesignApiError::DecisionNotFound
        | DesignApiError::UnknownDecision(_)
        | DesignApiError::DraftNotFound(_)
        | DesignApiError::DraftSent(_)
        | DesignApiError::NothingToSend
        | DesignApiError::NotFromAThread
        | DesignApiError::NameTaken(_)
        | DesignApiError::UnknownNeed(_)
        | DesignApiError::QuestionNotFound
        | DesignApiError::AlreadyAnswered { .. }
        | DesignApiError::QuestionWithdrawn { .. }
        | DesignApiError::Contended
        | DesignApiError::ProposalNotFound
        | DesignApiError::OnlyProposes { .. }
        | DesignApiError::ProposalHandled { .. }
        | DesignApiError::ReplyNotAwaited { .. }
        | DesignApiError::DraftedTwice(_)
        | DesignApiError::NoRepo(_)
        | DesignApiError::BigPicture
        | DesignApiError::ReplacesOtherDecision(_)
        | DesignApiError::TooLong { .. }
        | DesignApiError::InvalidFields(_) => Trouble::Misbehaved(None),
    }
}

fn clusters_failed(trouble: Trouble) -> LoadClustersError {
    match trouble {
        Trouble::Unreachable(fault) => LoadClustersError::ServerUnreachable(fault),
        Trouble::Unavailable => LoadClustersError::BoardUnavailable,
        Trouble::Misbehaved(fault) => LoadClustersError::ServerMisbehaved(fault),
    }
}

fn focus_failed(trouble: Trouble) -> LoadFocusError {
    match trouble {
        Trouble::Unreachable(fault) => LoadFocusError::ServerUnreachable(fault),
        Trouble::Unavailable => LoadFocusError::BoardUnavailable,
        Trouble::Misbehaved(fault) => LoadFocusError::ServerMisbehaved(fault),
    }
}

fn lineage_failed(trouble: Trouble) -> LoadLineageError {
    match trouble {
        Trouble::Unreachable(fault) => LoadLineageError::ServerUnreachable(fault),
        Trouble::Unavailable => LoadLineageError::BoardUnavailable,
        Trouble::Misbehaved(fault) => LoadLineageError::ServerMisbehaved(fault),
    }
}

/// The Atlas: the board seen as areas and as lineage, built from the board, the design threads
/// and the plumes that asked for work.
pub struct AtlasActions<'a, B, D> {
    pub board: &'a B,
    pub design: &'a D,
}

impl<B: BoardApi, D: DesignApi> AtlasActions<'_, B, D> {
    async fn areas(&self) -> Result<(AreaGraph, bool), Trouble> {
        let snapshot = self.board.snapshot().await.map_err(board_trouble)?;
        let (seen, plumes_known) = match self.board.plumes().await {
            Ok(seen) => (seen, true),
            Err(_unfetched) => (Vec::new(), false),
        };
        let graph = AreaGraph::of(&snapshot.cards, &seen, snapshot.now, PLUME_PRESENT);
        Ok((graph, plumes_known))
    }

    pub async fn clusters(&self) -> Result<Clusters, LoadClustersError> {
        let (graph, plumes_known) = self.areas().await.map_err(clusters_failed)?;
        Ok(Clusters {
            graph,
            plumes_known,
        })
    }

    pub async fn focus(&self, tag: &Tag) -> Result<AreaFocus, LoadFocusError> {
        let (graph, plumes_known) = self.areas().await.map_err(focus_failed)?;
        let focus = graph
            .focus(tag)
            .ok_or_else(|| LoadFocusError::UnknownArea(tag.clone()))?;
        Ok(AreaFocus {
            focus,
            plumes_known,
        })
    }

    pub async fn lineage(&self) -> Result<LineageGraph, LoadLineageError> {
        self.lineage_graph().await.map_err(lineage_failed)
    }

    async fn lineage_graph(&self) -> Result<LineageGraph, Trouble> {
        let snapshot = self.board.snapshot().await.map_err(board_trouble)?;
        let threads = self.design.threads().await.map_err(design_trouble)?;
        let decisions: Vec<Decision> = threads
            .threads
            .iter()
            .flat_map(|view| view.thread.decisions.iter().cloned())
            .collect();
        let mut details: Vec<ItemDetail> = Vec::new();
        for card in &snapshot.cards {
            match self.board.detail(&card.name).await {
                Ok(detail) => details.push(detail),
                Err(BoardApiError::NotFound) => {}
                Err(error) => return Err(board_trouble(error)),
            }
        }
        let made_in: Vec<Thread> = threads
            .threads
            .into_iter()
            .map(|view| view.thread)
            .collect();
        Ok(LineageGraph::of(&snapshot.cards, &details, &decisions).following(&made_in))
    }
}
