mod board;
mod clock;
mod status;
mod store;
mod wire;

use plumage_backend_app::{Clock, ItemStore};
use plumage_backend_domain::{ClaimLimits, DefaultChecks};
use plumage_protocol::board::v1::board_service_server::BoardServiceServer;
use tonic::transport::server::TcpIncoming;

pub use board::BoardHandler;
pub use clock::SystemClock;
pub use store::{AnyStore, OpenStoreError};

pub async fn serve<S, C>(
    incoming: TcpIncoming,
    store: S,
    clock: C,
    limits: ClaimLimits,
    default_checks: DefaultChecks,
) -> Result<(), tonic::transport::Error>
where
    S: ItemStore + 'static,
    C: Clock + 'static,
{
    tonic::transport::Server::builder()
        .add_service(BoardServiceServer::new(BoardHandler::new(
            store,
            clock,
            limits,
            default_checks,
        )))
        .serve_with_incoming(incoming)
        .await
}
