mod board;
mod clock;
mod status;
mod store;
mod wire;

use plumage_backend_app::{Clock, ItemStore};
use plumage_backend_domain::Lease;
use plumage_protocol::board::v1::board_service_server::BoardServiceServer;
use tonic::transport::server::TcpIncoming;

pub use board::BoardHandler;
pub use clock::SystemClock;
pub use store::{AnyStore, OpenStoreError};

pub async fn serve<S, C>(
    incoming: TcpIncoming,
    store: S,
    clock: C,
    lease: Lease,
) -> Result<(), tonic::transport::Error>
where
    S: ItemStore + 'static,
    C: Clock + 'static,
{
    tonic::transport::Server::builder()
        .add_service(BoardServiceServer::new(BoardHandler::new(
            store, clock, lease,
        )))
        .serve_with_incoming(incoming)
        .await
}
