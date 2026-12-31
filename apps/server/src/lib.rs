mod board;
mod brain;
mod changes;
mod clock;
mod project;
mod status;
mod store;
mod tracker;
mod wire;

use std::sync::Arc;

use std::time::Duration;

use plumage_backend_app::{
    AerieStore, BrainStore, ChatStore, Clock, Embedder, IdeaStore, ItemStore, PresenceStore,
    SpecStore, SyncIdeas, Tracker, UsageStore, VectorCache, WakeAerie, WorkWaitStore,
};
use plumage_backend_domain::{ClaimLimits, DefaultChecks};
use plumage_protocol::board::v1::board_service_server::BoardServiceServer;
use plumage_protocol::brain::v1::brain_service_server::BrainServiceServer;
use plumage_protocol::project::v1::project_service_server::ProjectServiceServer;
use tonic::transport::server::TcpIncoming;

use changes::{Announcing, Changes};

pub use board::BoardHandler;
pub use brain::{BrainHandler, MemoryBrain, NoVectorCache, OptionalEmbedder};
pub use clock::SystemClock;
pub use project::ProjectHandler;
pub use store::{AnyStore, OpenStoreError};
pub use tracker::{IssueTrackers, UnconfiguredTracker};

const MAX_MESSAGE_BYTES: usize = 128 * 1024 * 1024;

const IDEAS_EVERY: Duration = Duration::from_secs(300);
const AERIE_LOOKS_EVERY: Duration = Duration::from_secs(60);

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
    S: AerieStore
        + ItemStore
        + ChatStore
        + IdeaStore
        + PresenceStore
        + SpecStore
        + UsageStore
        + WorkWaitStore
        + 'static,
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
    S: AerieStore
        + ItemStore
        + ChatStore
        + IdeaStore
        + PresenceStore
        + SpecStore
        + UsageStore
        + WorkWaitStore
        + 'static,
    C: Clock + 'static,
    T: Tracker + 'static,
    B: BrainStore + 'static,
    E: Embedder + 'static,
    V: VectorCache + 'static,
{
    let (store, clock, tracker) = (Arc::new(store), Arc::new(clock), Arc::new(tracker));
    let brain_store = Arc::new(brain.store);
    tokio::spawn(take_ideas_in(
        Arc::clone(&store),
        Arc::clone(&tracker),
        Arc::clone(&clock),
        default_checks.clone(),
    ));
    tokio::spawn(wake_aerie_in(Arc::clone(&store), Arc::clone(&clock)));
    let project = ProjectHandler::new(
        Arc::clone(&store),
        Arc::clone(&clock),
        Arc::clone(&brain_store),
        limits.lease,
        default_checks.clone(),
    );
    let brain_handler = BrainHandler::new(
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
        .add_service(
            ProjectServiceServer::new(project).max_decoding_message_size(MAX_MESSAGE_BYTES),
        )
        .add_service(BrainServiceServer::new(brain_handler))
        .serve_with_incoming(incoming)
        .await
}

async fn take_ideas_in<S, C, T>(
    store: Arc<S>,
    tracker: Arc<T>,
    clock: Arc<C>,
    default_checks: DefaultChecks,
) where
    S: AerieStore + ItemStore + ChatStore + IdeaStore + UsageStore + WorkWaitStore + 'static,
    C: Clock + 'static,
    T: Tracker + 'static,
{
    let mut ticker = tokio::time::interval(IDEAS_EVERY);
    loop {
        ticker.tick().await;
        let synced = SyncIdeas {
            store: &*store,
            tracker: &*tracker,
            clock: &*clock,
            default_checks: &default_checks,
        }
        .run()
        .await;
        if let Err(error) = synced {
            eprintln!("plumage-server: taking ideas in: {error:?}");
        }
    }
}

async fn wake_aerie_in<S, C>(store: Arc<S>, clock: Arc<C>)
where
    S: AerieStore + ItemStore + ChatStore + UsageStore + 'static,
    C: Clock + 'static,
{
    let mut ticker = tokio::time::interval(AERIE_LOOKS_EVERY);
    loop {
        ticker.tick().await;
        let looked = WakeAerie {
            store: &*store,
            clock: &*clock,
        }
        .run()
        .await;
        if let Err(error) = looked {
            eprintln!("plumage-server: waking aerie: {error:?}");
        }
    }
}
