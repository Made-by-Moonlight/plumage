mod board;
mod brain;
mod changes;
mod clock;
mod design;
mod project;
mod status;
mod store;
mod tracker;
mod wire;

use std::sync::Arc;

use plumage_backend_app::{
    BrainStore, ChatStore, Clock, Embedder, ItemStore, OpenQuestionThreads,
    OpenQuestionThreadsError, PresenceStore, ThreadStore, Tracker, UsageStore, VectorCache,
};
use plumage_backend_domain::{ClaimLimits, DefaultChecks};
use plumage_protocol::board::v1::board_service_server::BoardServiceServer;
use plumage_protocol::brain::v1::brain_service_server::BrainServiceServer;
use plumage_protocol::design::v1::design_service_server::DesignServiceServer;
use plumage_protocol::project::v1::project_service_server::ProjectServiceServer;
use tonic::transport::server::TcpIncoming;

use changes::{Announcing, Changes};

pub use board::BoardHandler;
pub use brain::{BrainHandler, MemoryBrain, NoVectorCache, OptionalEmbedder};
pub use clock::SystemClock;
pub use design::DesignHandler;
pub use project::ProjectHandler;
pub use store::{AnyStore, OpenStoreError};
pub use tracker::{IssueTrackers, UnconfiguredTracker};

pub struct BrainServices<B, E, V> {
    pub store: B,
    pub embedder: E,
    pub vectors: V,
}

pub async fn serve<S, C, T>(
    incoming: TcpIncoming,
    store: S,
    clock: C,
    tracker: T,
    limits: ClaimLimits,
    default_checks: DefaultChecks,
) -> Result<(), tonic::transport::Error>
where
    S: ItemStore + ThreadStore + ChatStore + PresenceStore + UsageStore + 'static,
    C: Clock + 'static,
    T: Tracker + 'static,
{
    serve_with_brain(
        incoming,
        store,
        clock,
        tracker,
        limits,
        default_checks,
        BrainServices {
            store: MemoryBrain::default(),
            embedder: OptionalEmbedder::Unavailable,
            vectors: NoVectorCache,
        },
    )
    .await
}

pub async fn serve_with_brain<S, C, T, B, E, V>(
    incoming: TcpIncoming,
    store: S,
    clock: C,
    tracker: T,
    limits: ClaimLimits,
    default_checks: DefaultChecks,
    brain: BrainServices<B, E, V>,
) -> Result<(), tonic::transport::Error>
where
    S: ItemStore + ThreadStore + ChatStore + PresenceStore + UsageStore + 'static,
    C: Clock + 'static,
    T: Tracker + 'static,
    B: BrainStore + 'static,
    E: Embedder + 'static,
    V: VectorCache + 'static,
{
    let (store, clock, tracker) = (Arc::new(store), Arc::new(clock), Arc::new(tracker));
    let gathering = OpenQuestionThreads {
        store: &*store,
        clock: &*clock,
    };
    match gathering.run().await {
        Ok(opened) => {
            for thread in opened {
                eprintln!("plumage-server: opened design thread {thread} for an open question");
            }
        }
        Err(error @ OpenQuestionThreadsError::Contended) => {
            eprintln!("plumage-server: no thread opened for older questions: {error}");
        }
        Err(OpenQuestionThreadsError::Unavailable(fault)) => {
            eprintln!("plumage-server: no thread opened for older questions: {fault}");
        }
    }
    let design = DesignHandler::new(
        Arc::clone(&store),
        Arc::clone(&clock),
        default_checks.clone(),
        limits.lease,
    );
    let brain_store = Arc::new(brain.store);
    let project = ProjectHandler::new(
        Arc::clone(&store),
        Arc::clone(&clock),
        Arc::clone(&brain_store),
        limits.lease,
        default_checks.clone(),
    );
    let brain_handler = BrainHandler::new(
        Arc::clone(&store),
        Arc::clone(&clock),
        brain_store,
        Arc::new(brain.embedder),
        Arc::new(brain.vectors),
    );
    let changes = Changes::new();
    tonic::transport::Server::builder()
        .layer(Announcing::new(changes.clone()))
        .add_service(BoardServiceServer::new(BoardHandler::new(
            store,
            clock,
            tracker,
            limits,
            default_checks,
            changes,
        )))
        .add_service(DesignServiceServer::new(design))
        .add_service(ProjectServiceServer::new(project))
        .add_service(BrainServiceServer::new(brain_handler))
        .serve_with_incoming(incoming)
        .await
}
