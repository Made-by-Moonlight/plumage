mod repo_check;

use std::net::SocketAddr;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use clap::Parser;
use plumage_backend_brain_embedder::{Model2VecEmbedder, ModelError};
use plumage_backend_brain_folder::FolderBrain;
use plumage_backend_brain_vectors::FolderVectors;
use plumage_backend_domain::{ClaimLimits, DefaultChecks, Lease, PauseLimit};
use plumage_server::{AnyStore, BrainHandler, Meaning, OpenStoreError, SystemClock};
use repo_check::RepoCheck;
use tonic::transport::server::TcpIncoming;

#[derive(Debug, Parser)]
#[command(
    name = "plumage-server",
    version,
    about = "Serves a swarm's board over gRPC"
)]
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
    #[arg(
        long,
        default_value_t = PauseLimit::default().most.as_secs(),
        value_name = "SECONDS",
        help = "How long a paused plume keeps its item before others can have it"
    )]
    pause_limit: u64,
    #[arg(
        long = "default-check",
        value_name = "REPO=COMMAND",
        help = "A check given to new work in REPO that names no checks of its own; repeat for more"
    )]
    default_checks: Vec<RepoCheck>,
    #[arg(
        long,
        value_name = "FOLDER",
        help = "Serve the brain: a folder of Markdown pages, one per entry"
    )]
    brain: Option<PathBuf>,
    #[arg(
        long,
        value_name = "FOLDER",
        requires = "brain",
        help = "A model2vec model (potion-retrieval-32M) for searching the brain by meaning"
    )]
    brain_model: Option<PathBuf>,
    #[arg(
        long,
        default_value = "plumage-brain-vectors.txt",
        value_name = "FILE",
        requires = "brain",
        help = "Where this machine keeps the brain's vectors"
    )]
    brain_vectors: PathBuf,
}

#[derive(Debug, thiserror::Error)]
enum ServeError {
    #[error("could not open the board database")]
    Open(#[source] OpenStoreError),
    #[error("could not load the brain's embedding model")]
    Model(#[source] ModelError),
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
        let limits = ClaimLimits {
            lease: Lease {
                ttl: Duration::from_secs(args.lease),
            },
            pause: PauseLimit {
                most: Duration::from_secs(args.pause_limit),
            },
        };
        let mut default_checks = DefaultChecks::default();
        for RepoCheck { repo, check } in &args.default_checks {
            default_checks.add(repo.clone(), check.clone());
        }
        let brain = match &args.brain {
            None => None,
            Some(folder) => {
                let meaning = match &args.brain_model {
                    None => Meaning::NoModel,
                    Some(dir) => {
                        Meaning::Model(Model2VecEmbedder::load(dir).map_err(ServeError::Model)?)
                    }
                };
                eprintln!("plumage-server: serving the brain in {}", folder.display());
                Some(BrainHandler::new(
                    Arc::new(FolderBrain::new(folder)),
                    meaning,
                    FolderVectors::new(&args.brain_vectors),
                    Arc::new(SystemClock),
                ))
            }
        };
        plumage_server::serve_with_brain(
            incoming,
            store,
            SystemClock,
            limits,
            default_checks,
            brain,
        )
        .await
        .map_err(ServeError::Transport)
    })
}
