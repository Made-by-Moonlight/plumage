use std::path::PathBuf;
use std::process::ExitCode;

use clap::Parser;
use plumage_client_acp::{BadDefinitions, shipped_definitions};
use plumage_client_app::{Pace, full_reason};
use plumage_client_control::default_home;
use plumage_client_github::GithubForge;
use plumage_client_systemd::SystemdGovernor;
use plumage_roost::{Options, RunError, run};
use tokio::signal::unix::{Signal, SignalKind, signal};

#[derive(Debug, Parser)]
#[command(
    name = "plumage-roost",
    version,
    about = "Runs this machine's plumes until it is stopped"
)]
struct Args {
    #[arg(long, env = "PLUMAGE_SERVER", default_value = "http://127.0.0.1:7457")]
    server: String,
    #[arg(
        long,
        env = "PLUMAGE_HOME",
        help = "Where records and workspaces are kept; your data folder if left out"
    )]
    home: Option<PathBuf>,
    #[arg(
        long,
        help = "The plumage-relay program; the one beside this if left out"
    )]
    relay: Option<PathBuf>,
    #[arg(
        long,
        help = "The plumage program that designers run; the one beside this if left out"
    )]
    plumage: Option<PathBuf>,
    #[arg(
        long,
        help = "The folder with Homebrew's packages; a harness that Plumage packages is taken \
                from there before the PATH is searched"
    )]
    packages: Option<PathBuf>,
}

#[derive(Debug, thiserror::Error)]
enum StartError {
    #[error("there is no home folder to keep anything in; name a folder with --home")]
    NoHome,
    #[error("a path could not be worked out")]
    Path(#[source] std::io::Error),
    #[error("the harnesses that ship with Plumage are not usable")]
    Definitions(#[source] BadDefinitions),
    #[error("could not start the async runtime")]
    Runtime(#[source] std::io::Error),
    #[error("could not listen for signals")]
    Signals(#[source] std::io::Error),
    #[error(transparent)]
    Run(RunError),
}

fn main() -> ExitCode {
    match start(Args::parse()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("plumage-roost: {}", full_reason(&error));
            ExitCode::FAILURE
        }
    }
}

fn start(args: Args) -> Result<(), StartError> {
    let home = args
        .home
        .or_else(|| default_home(|name| std::env::var_os(name).map(PathBuf::from)))
        .ok_or(StartError::NoHome)?;
    let relay = match args.relay {
        Some(relay) => relay,
        None => std::env::current_exe()
            .map_err(StartError::Path)?
            .with_file_name("plumage-relay"),
    };
    let plumage = match args.plumage {
        Some(plumage) => plumage,
        None => std::env::current_exe()
            .map_err(StartError::Path)?
            .with_file_name("plumage"),
    };
    let options = Options {
        server: args.server,
        home: std::path::absolute(home).map_err(StartError::Path)?,
        relay: std::path::absolute(relay).map_err(StartError::Path)?,
        plumage: Some(std::path::absolute(plumage).map_err(StartError::Path)?),
        packages: args
            .packages
            .map(std::path::absolute)
            .transpose()
            .map_err(StartError::Path)?,
        definitions: shipped_definitions().map_err(StartError::Definitions)?,
        pace: Pace::default(),
    };
    let runtime = tokio::runtime::Runtime::new().map_err(StartError::Runtime)?;
    runtime.block_on(async {
        let listen = |kind| signal(kind).map_err(StartError::Signals);
        let mut asked = Asked {
            terminate: listen(SignalKind::terminate())?,
            interrupt: listen(SignalKind::interrupt())?,
            hang_up: listen(SignalKind::hangup())?,
        };
        run(
            options,
            GithubForge::new(),
            SystemdGovernor::default(),
            asked.any(),
        )
        .await
        .map_err(StartError::Run)
    })
}

struct Asked {
    terminate: Signal,
    interrupt: Signal,
    hang_up: Signal,
}

impl Asked {
    async fn any(&mut self) {
        tokio::select! {
            _ = self.terminate.recv() => {}
            _ = self.interrupt.recv() => {}
            _ = self.hang_up.recv() => {}
        }
    }
}
