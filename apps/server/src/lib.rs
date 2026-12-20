mod board;
mod clock;
mod design;
mod status;
mod store;
mod tracker;
mod wire;

use std::sync::Arc;

use plumage_backend_app::{
    Clock, ItemStore, OpenQuestionThreads, OpenQuestionThreadsError, PresenceStore, ThreadStore,
    Tracker, UsageStore,
};
use plumage_backend_domain::{ClaimLimits, DefaultChecks};
use plumage_protocol::board::v1::board_service_server::BoardServiceServer;
use plumage_protocol::design::v1::design_service_server::DesignServiceServer;
use tonic::transport::server::TcpIncoming;

pub use board::BoardHandler;
pub use clock::SystemClock;
pub use design::DesignHandler;
pub use store::{AnyStore, OpenStoreError};
pub use tracker::UnconfiguredTracker;

pub async fn serve<S, C, T>(
    incoming: TcpIncoming,
    store: S,
    clock: C,
    tracker: T,
    limits: ClaimLimits,
    default_checks: DefaultChecks,
) -> Result<(), tonic::transport::Error>
where
    S: ItemStore + ThreadStore + PresenceStore + UsageStore + 'static,
    C: Clock + 'static,
    T: Tracker + 'static,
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
    tonic::transport::Server::builder()
        .add_service(BoardServiceServer::new(BoardHandler::new(
            store,
            clock,
            tracker,
            limits,
            default_checks,
        )))
        .add_service(DesignServiceServer::new(design))
        .serve_with_incoming(incoming)
        .await
}
