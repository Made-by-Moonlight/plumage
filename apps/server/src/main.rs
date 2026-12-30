mod repo_check;

use std::net::SocketAddr;
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;

use clap::Parser;
use plumage_backend_brain_embedder::Model2VecEmbedder;
use plumage_backend_brain_folder::FolderBrain;
use plumage_backend_brain_vectors::FolderVectors;
use plumage_backend_domain::{ClaimLimits, DefaultChecks, Lease, PauseLimit};
use plumage_backend_github::{GITHUB_API, GitHubTracker};
use plumage_backend_gitlab::GitLabTracker;
use plumage_backend_linear::{LINEAR_API, LinearTracker};
use plumage_server::{
    AnyStore, BrainServices, IssueTrackers, OpenStoreError, OptionalEmbedder, SystemClock,
};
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
        value_name = "PATH",
        help = "Folder holding the brain's Markdown pages; beside the SQLite file if left out"
    )]
    brain: Option<PathBuf>,
    #[arg(
        long,
        env = "PLUMAGE_MODEL_DIR",
        value_name = "PATH",
        help = "Folder holding the local embedding model; keyword search only when left out"
    )]
    model_dir: Option<PathBuf>,
    #[arg(
        long,
        env = "PLUMAGE_GITHUB_TOKEN",
        hide_env_values = true,
        value_name = "TOKEN",
        help = "The token the server reads linked GitHub issues with; the machine's `gh` login, then no login, when left out"
    )]
    github_token: Option<String>,
    #[arg(
        long,
        env = "PLUMAGE_GITLAB_TOKEN",
        hide_env_values = true,
        value_name = "TOKEN",
        help = "The token the server reads linked GitLab issues with"
    )]
    gitlab_token: Option<String>,
    #[arg(
        long,
        env = "PLUMAGE_LINEAR_KEY",
        hide_env_values = true,
        value_name = "KEY",
        help = "The API key the server takes ideas in from Linear with"
    )]
    linear_key: Option<String>,
}

#[derive(Debug, thiserror::Error)]
enum ServeError {
    #[error("could not open the board database")]
    Open(#[source] OpenStoreError),
    #[error("invalid GitLab tracker configuration")]
    GitLab(#[source] plumage_backend_gitlab::ConfigError),
    #[error("invalid Linear tracker configuration")]
    Linear(#[source] plumage_backend_linear::LinearSetupError),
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

fn build_gitlab_tracker(token: Option<&str>) -> Result<Option<GitLabTracker>, ServeError> {
    token
        .map(GitLabTracker::new)
        .transpose()
        .map_err(ServeError::GitLab)
}

fn build_linear_tracker(key: Option<&str>) -> Result<Option<LinearTracker>, ServeError> {
    key.map(|key| LinearTracker::new(LINEAR_API, key))
        .transpose()
        .map_err(ServeError::Linear)
}

fn serve(args: &Args) -> Result<(), ServeError> {
    let gitlab_tracker = build_gitlab_tracker(args.gitlab_token.as_deref())?;
    if gitlab_tracker.is_some() {
        eprintln!("plumage-server: reading linked GitLab issues with the configured token");
    }
    let linear_tracker = build_linear_tracker(args.linear_key.as_deref())?;
    if linear_tracker.is_some() {
        eprintln!("plumage-server: taking ideas in from Linear with the configured key");
    }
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
        let brain_dir = args
            .brain
            .clone()
            .unwrap_or_else(|| default_brain_dir(&args.database));
        let vectors_file = brain_dir.with_extension("vectors");
        let embedder = match &args.model_dir {
            Some(dir) => match Model2VecEmbedder::load(dir) {
                Ok(loaded) => OptionalEmbedder::Loaded(loaded),
                Err(error) => {
                    eprintln!(
                        "plumage-server: embedding model not loaded ({error}); using keywords only"
                    );
                    OptionalEmbedder::Unavailable
                }
            },
            None => OptionalEmbedder::Unavailable,
        };
        let brain = BrainServices {
            store: FolderBrain::new(brain_dir),
            embedder,
            vectors: FolderVectors::new(vectors_file),
        };
        let trackers = IssueTrackers {
            github: Some(GitHubTracker::new(
                GITHUB_API,
                args.github_token.clone(),
                "gh",
            )),
            gitlab: gitlab_tracker,
            linear: linear_tracker,
        };
        plumage_server::serve_with_brain(
            incoming,
            store,
            SystemClock,
            trackers,
            limits,
            default_checks,
            brain,
        )
        .await
        .map_err(ServeError::Transport)
    })
}

fn default_brain_dir(database: &str) -> PathBuf {
    if let Some(rest) = database.strip_prefix("sqlite://") {
        let path = rest.split('?').next().unwrap_or(rest);
        let db = PathBuf::from(path);
        if let Some(parent) = db.parent().filter(|p| !p.as_os_str().is_empty()) {
            return parent.join("brain");
        }
    }
    PathBuf::from("brain")
}
