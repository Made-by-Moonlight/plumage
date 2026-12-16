mod clock;
mod icon;
mod keep;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
mod open;

use std::path::PathBuf;
use std::process::ExitCode;

use clap::Parser;
use plumage_client_api::{BadServerUrl, GrpcBoardApi};
use plumage_client_app::{TopBar, full_reason};
use plumage_client_control::{RoostSocket, default_home};
use tokio::runtime::Runtime;
use tokio::sync::mpsc;

use clock::SystemClock;
use icon::{IconError, Icons};
use open::{Opener, Surroundings};

#[derive(Debug, Parser)]
#[command(
    name = "plumage-tray",
    version,
    about = "Shows this machine's plumes in the desktop's top bar until you quit it"
)]
struct Args {
    #[arg(long, env = "PLUMAGE_SERVER", default_value = "http://127.0.0.1:7457")]
    server: String,
    #[arg(
        long,
        env = "PLUMAGE_HOME",
        help = "The folder of this machine's roost; the one in your data folder if left out"
    )]
    home: Option<PathBuf>,
}

#[derive(Debug, thiserror::Error)]
enum StartError {
    #[error(transparent)]
    Server(BadServerUrl),
    #[error("there is no home folder to find the roost in; name its folder with --home")]
    NoHome,
    #[error(transparent)]
    Icons(IconError),
    #[error("could not start the async runtime")]
    Runtime(#[source] std::io::Error),
    #[cfg(target_os = "macos")]
    #[error(transparent)]
    Bar(macos::BarError),
}

type Bar = TopBar<RoostSocket, GrpcBoardApi, SystemClock>;

struct Ready {
    bar: Bar,
    opener: Option<Opener>,
    icons: Icons,
}

fn main() -> ExitCode {
    match start(Args::parse()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("plumage-tray: {}", full_reason(&error));
            ExitCode::FAILURE
        }
    }
}

fn start(Args { server, home }: Args) -> Result<(), StartError> {
    let variable = |name: &str| std::env::var_os(name).map(PathBuf::from);
    let mut applications = vec![PathBuf::from("/Applications")];
    applications.extend(variable("HOME").map(|home| home.join("Applications")));
    let surroundings = Surroundings {
        path: std::env::var_os("PATH"),
        applications,
        is_a_systemd_service: variable("INVOCATION_ID").is_some(),
        server: &server,
        home: home.as_deref(),
    };
    let opener = surroundings.opener();
    let home = home
        .or_else(|| default_home(variable))
        .ok_or(StartError::NoHome)?;
    let runtime = Runtime::new().map_err(StartError::Runtime)?;
    let _inside_runtime = runtime.enter();
    let board = GrpcBoardApi::new(&server).map_err(StartError::Server)?;
    let window = opener.as_ref().map(|opener| opener.window);
    let ready = Ready {
        bar: TopBar::new(RoostSocket::of(&home), board, SystemClock, window),
        opener,
        icons: Icons::load().map_err(StartError::Icons)?,
    };
    #[cfg(target_os = "linux")]
    run(runtime, ready);
    #[cfg(target_os = "macos")]
    run(runtime, ready).map_err(StartError::Bar)?;
    Ok(())
}

#[cfg(target_os = "linux")]
fn run(runtime: Runtime, ready: Ready) {
    let Ready { bar, opener, icons } = ready;
    let (choose, choices) = mpsc::unbounded_channel();
    let (show, panels) = tokio::sync::watch::channel(bar.panel());
    runtime.block_on(async move {
        let shown = linux::show_in_the_bar(icons, panels, choose);
        let kept = keep::keep(bar, opener, choices, move |panel| {
            drop(show.send_replace(panel));
        });
        tokio::select! {
            () = kept => {}
            () = shown => {}
        }
    });
    runtime.shutdown_background();
}

#[cfg(target_os = "macos")]
fn run(runtime: Runtime, ready: Ready) -> Result<(), macos::BarError> {
    let Ready { bar, opener, icons } = ready;
    let (choose, choices) = mpsc::unbounded_channel();
    std::thread::spawn(move || {
        runtime.block_on(keep::keep(bar, opener, choices, move |panel| {
            macos::show(&icons, panel);
        }));
        std::process::exit(0);
    });
    macos::run(choose)
}
