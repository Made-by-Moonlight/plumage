mod clock;
mod icon;
mod keep;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
mod open;
mod updates;

use std::path::PathBuf;
use std::process::ExitCode;

use clap::Parser;
use plumage_client_api::{BadServerUrl, GrpcBoardApi, is_on_this_machine};
use plumage_client_app::{LocalServices, Machine, StartPlumageError, TopBar, full_reason};
use plumage_client_control::{RoostSocket, default_home};
use plumage_client_github::GithubReleases;
use plumage_client_homebrew::Homebrew;
use plumage_client_records::UpdateFile;
use plumage_client_systemd::{BadServices, SystemdUnits};
use tokio::runtime::Runtime;
use tokio::sync::mpsc;

use clock::SystemClock;
use icon::{IconError, Icons};
use open::Surroundings;
use updates::Updates;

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
    #[arg(
        long,
        env = "PLUMAGE_SERVICES",
        value_name = "LIST",
        help = "The systemd services that are Plumage's, as server=FILE:roost=FILE:icon=FILE with \
                whole paths; the package sets this. Without it only the icon can be quit"
    )]
    services: Option<String>,
    #[arg(
        long,
        help = "Start the server, the roost and the icon as far as they are installed, then end"
    )]
    start: bool,
}

#[derive(Debug, thiserror::Error)]
enum StartError {
    #[error(transparent)]
    Server(BadServerUrl),
    #[error("there is no home folder to find the roost in; name its folder with --home")]
    NoHome,
    #[error(transparent)]
    Services(BadServices),
    #[error("nothing says which services are Plumage's; name them with --services")]
    NoServices,
    #[error(transparent)]
    NotStarted(StartPlumageError),
    #[error(transparent)]
    Icons(IconError),
    #[error("could not start the async runtime")]
    Runtime(#[source] std::io::Error),
    #[cfg(target_os = "macos")]
    #[error(transparent)]
    Bar(macos::BarError),
}

type Bar = TopBar<RoostSocket, GrpcBoardApi, GrpcBoardApi, SystemClock, SystemdUnits>;

struct Ready {
    bar: Bar,
    surroundings: Surroundings,
    icons: Icons,
    updates: Option<Updates>,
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

async fn start_plumage(
    roost: &RoostSocket,
    board: &GrpcBoardApi,
    services: &LocalServices<SystemdUnits>,
) -> Result<(), StartError> {
    let machine = Machine {
        roost,
        board,
        services,
    };
    let started = machine.start().await;
    #[cfg(target_os = "linux")]
    if let Err(error) = &started {
        linux::tell("Plumage did not start", &full_reason(error)).await;
    }
    started.map_err(StartError::NotStarted)
}

fn start(args: Args) -> Result<(), StartError> {
    let Args { server, home, .. } = args;
    let variable = |name: &str| std::env::var_os(name).map(PathBuf::from);
    let mut applications = vec![PathBuf::from("/Applications")];
    applications.extend(variable("HOME").map(|home| home.join("Applications")));
    let surroundings = Surroundings {
        path: std::env::var_os("PATH"),
        applications,
        is_a_systemd_service: variable("INVOCATION_ID").is_some(),
        server: server.clone(),
        home: home.clone(),
    };
    let home = home
        .or_else(|| default_home(variable))
        .ok_or(StartError::NoHome)?;
    let runtime = Runtime::new().map_err(StartError::Runtime)?;
    let _inside_runtime = runtime.enter();
    let board = GrpcBoardApi::new(&server).map_err(StartError::Server)?;
    let roost = RoostSocket::of(&home);
    let named = args.services.filter(|list| !list.is_empty());
    let units = named.as_deref().map(SystemdUnits::from_list);
    let units = units.transpose().map_err(StartError::Services)?;
    let services = units.map(|manager| LocalServices {
        manager,
        server_is_here: is_on_this_machine(&server),
    });
    if args.start {
        let services = services.ok_or(StartError::NoServices)?;
        return runtime.block_on(start_plumage(&roost, &board, &services));
    }
    let homebrew = Homebrew::of_running_program();
    let bar = TopBar::new(
        roost,
        board.clone(),
        board.clone(),
        SystemClock,
        server,
        services.clone(),
        env!("CARGO_PKG_VERSION"),
    );
    let watch = bar.update_watch();
    let updates = services
        .clone()
        .zip(homebrew)
        .map(|(services, homebrew)| Updates {
            roost: RoostSocket::of(&home),
            board: board.clone(),
            services,
            homebrew,
            releases: GithubReleases::default(),
            notes: UpdateFile::in_home(&home),
            watch,
        });
    let ready = Ready {
        bar,
        surroundings,
        icons: Icons::load().map_err(StartError::Icons)?,
        updates,
    };
    #[cfg(target_os = "linux")]
    run(runtime, ready);
    #[cfg(target_os = "macos")]
    run(runtime, ready).map_err(StartError::Bar)?;
    Ok(())
}

#[cfg(target_os = "linux")]
fn run(runtime: Runtime, ready: Ready) {
    let Ready {
        bar,
        surroundings,
        icons,
        updates,
    } = ready;
    let (choose, choices) = mpsc::unbounded_channel();
    let (show, panels) = tokio::sync::watch::channel(bar.panel());
    runtime.block_on(async move {
        let shown = linux::show_in_the_bar(icons, panels, choose);
        let kept = keep::keep(bar, surroundings, choices, move |panel| {
            drop(show.send_replace(panel));
        });
        let updated = async move {
            match updates {
                Some(updates) => updates.keep_up().await,
                None => std::future::pending().await,
            }
        };
        tokio::select! {
            () = kept => {}
            () = shown => {}
            () = updated => {}
        }
    });
    runtime.shutdown_background();
}

#[cfg(target_os = "macos")]
fn run(runtime: Runtime, ready: Ready) -> Result<(), macos::BarError> {
    let Ready {
        bar,
        surroundings,
        icons,
        updates,
    } = ready;
    let (choose, choices) = mpsc::unbounded_channel();
    if let Some(updates) = updates {
        runtime.spawn(updates.keep_up());
    }
    std::thread::spawn(move || {
        runtime.block_on(keep::keep(bar, surroundings, choices, move |panel| {
            macos::show(&icons, panel);
        }));
        std::process::exit(0);
    });
    macos::run(choose)
}
