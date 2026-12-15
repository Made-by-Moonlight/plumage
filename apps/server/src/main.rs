use std::net::SocketAddr;
use std::process::ExitCode;
use std::time::Duration;

use clap::Parser;
use plumage_backend_domain::Lease;
use plumage_server::{AnyStore, OpenStoreError, SystemClock};
use tonic::transport::server::TcpIncoming;

#[derive(Debug, Parser)]
#[command(name = "plumage-server", about = "Serves a swarm's board over gRPC")]
struct Args {
    #[arg(long, default_value = "127.0.0.1:7457")]
    listen: SocketAddr,
    #[arg(
        long,
        default_value = "sqlite://plumage.db",
        value_name = "sqlite://PATH | postgres://URL"
    )]
    database: String,
    #[arg(long, default_value_t = 60, value_name = "SECONDS")]
    lease: u64,
}

#[derive(Debug, thiserror::Error)]
enum ServeError {
    #[error("could not open the board database")]
    Open(#[source] OpenStoreError),
    #[error("could not start the async runtime")]
    Runtime(#[source] std::io::Error),
    #[error("could not listen on {addr}")]
    Bind {
        addr: SocketAddr,
        #[source]
        source: std::io::Error,
    },
    #[error("the gRPC server stopped")]
    Transport(#[source] tonic::transport::Error),
}

fn main() -> ExitCode {
    let args = Args::parse();
    match serve(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("plumage-server: {}", report(&error));
            ExitCode::FAILURE
        }
    }
}

fn report(error: &dyn std::error::Error) -> String {
    let mut text = error.to_string();
    let mut source = error.source();
    while let Some(cause) = source {
        text.push_str(": ");
        text.push_str(&cause.to_string());
        source = cause.source();
    }
    text
}

fn serve(args: &Args) -> Result<(), ServeError> {
    let runtime = tokio::runtime::Runtime::new().map_err(ServeError::Runtime)?;
    runtime.block_on(async {
        let store = AnyStore::open(&args.database)
            .await
            .map_err(ServeError::Open)?;
        let incoming = TcpIncoming::bind(args.listen).map_err(|source| ServeError::Bind {
            addr: args.listen,
            source,
        })?;
        eprintln!("plumage-server: serving the board on {}", args.listen);
        let lease = Lease {
            ttl: Duration::from_secs(args.lease),
        };
        plumage_server::serve(incoming, store, SystemClock, lease)
            .await
            .map_err(ServeError::Transport)
    })
}
