mod forges;
mod ports;
mod running;
mod surroundings;

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use plumage_client_acp::{AcpHarnesses, Programs, ShellChecks};
use plumage_client_api::{BadServerUrl, GrpcBoardApi};
use plumage_client_app::{
    Forge, HarnessDefinition, LoadRecordError, Pace, PlumageCommand, ResourceGovernor, Roost,
    full_reason,
};
use plumage_client_browser::Browsers;
use plumage_client_control::{SOCKET, run_folder, serve};
use plumage_client_git::{GitWorkspaces, Identity, Limits};
use plumage_client_mcp::{Door, OpenDoorError, PrivateFolder};
use plumage_client_records::RecordFiles;

pub use forges::Forges;
use ports::{Outside, SystemClock};
use running::Running;
use surroundings::{Surroundings, ssh_agent, variable};

fn applications_folders() -> Vec<PathBuf> {
    let mut folders = vec![PathBuf::from("/Applications")];
    folders.extend(variable("HOME").map(|home| home.join("Applications")));
    folders
}

#[derive(Debug, Clone)]
pub struct Options {
    pub server: String,
    pub home: PathBuf,
    pub relay: PathBuf,
    pub plumage: Option<PathBuf>,
    pub packages: Option<PathBuf>,
    pub definitions: Vec<HarnessDefinition>,
    pub pace: Pace,
}

#[derive(Debug, thiserror::Error)]
pub enum RunError {
    #[error(transparent)]
    Server(BadServerUrl),
    #[error("{} is not the plumage-relay program; name it with --relay", .0.display())]
    NoRelay(PathBuf),
    #[error("could not use the roost's private folder {}", path.display())]
    Folder {
        path: PathBuf,
        #[source]
        source: OpenDoorError,
    },
    #[error("could not use the workspaces folder")]
    Workspaces(#[source] io::Error),
    #[error("did not start, so that nothing is lost")]
    Records(#[source] LoadRecordError),
}

fn shared_cache(mut pace: Pace, home: &Path) -> Pace {
    let programs = std::env::var_os("PATH").unwrap_or_default();
    let installed = std::env::split_paths(&programs).any(|folder| folder.join("sccache").is_file());
    if installed && pace.disk.compiler_cache.is_none() {
        pace.disk.compiler_cache = Some(home.join("cache").join("sccache"));
    }
    pace
}

pub async fn run<F: Forge + 'static, G: ResourceGovernor + 'static>(
    options: Options,
    forge: F,
    governor: G,
    stop: impl Future<Output = ()>,
) -> Result<(), RunError> {
    let Options {
        server,
        home,
        relay,
        plumage,
        packages,
        definitions,
        pace,
    } = options;
    let command = plumage
        .as_deref()
        .filter(|program| program.is_file())
        .and_then(Path::parent)
        .map(|folder| PlumageCommand {
            folder: folder.to_owned(),
            server: server.clone(),
            home: home.clone(),
        });
    if command.is_none() {
        eprintln!("plumage-roost: designers cannot run plumage: it is not beside this program");
    }
    let board = GrpcBoardApi::new(&server).map_err(RunError::Server)?;
    let Some(program) = relay.to_str().filter(|_| relay.is_file()) else {
        return Err(RunError::NoRelay(relay));
    };
    let path = run_folder(&home);
    let no_folder = |source| RunError::Folder {
        path: path.clone(),
        source,
    };
    let folder = Arc::new(PrivateFolder::open(&path).map_err(no_folder)?);
    let door = Door::in_folder(&folder, program).map_err(no_folder)?;
    let workspaces = GitWorkspaces::new(
        &home.join("workspaces"),
        Identity {
            name: "Plumage".to_owned(),
            email: "plumage@localhost".to_owned(),
        },
        Limits::default(),
    )
    .map_err(RunError::Workspaces)?;
    let programs = Programs::new(packages);
    let surroundings = Surroundings {
        programs: programs.clone(),
        definitions: definitions.clone(),
        relay: relay.clone(),
        variable,
        workspaces: home.join("workspaces"),
    };
    eprintln!("plumage-roost: {}", ssh_agent());
    let look = pace.look;
    let pace = shared_cache(pace, &home);
    let outside = Outside {
        board,
        workspaces,
        harnesses: AcpHarnesses::default().with_programs(programs),
        checks: ShellChecks::default(),
        forge,
        pictures: Browsers::new(
            home.join("browser"),
            std::env::var_os("PATH"),
            applications_folders(),
        ),
        records: RecordFiles::new(home.join("records")),
        door,
        governor,
        clock: SystemClock,
        definitions,
        pace,
        command,
    };
    let (roost, keepers) = Roost::open(outside).await.map_err(RunError::Records)?;
    let (_socket, listener) = folder.listen(SOCKET).map_err(no_folder)?;
    eprintln!(
        "plumage-roost: running {} plumes",
        roost.status().plumes.len()
    );
    let running = Arc::new(Running::start(roost, keepers, surroundings));
    running.hold_to_its_limit().await;
    if let Err(error) = running.ensure_designer() {
        eprintln!(
            "plumage-roost: no designer could be added: {}",
            full_reason(&error)
        );
    }
    tokio::select! {
        () = stop => {}
        () = serve(listener, Arc::clone(&running)) => {}
        () = running.report_changes(look) => {}
    }
    eprintln!("plumage-roost: stopping; claims and workspaces stay as they are");
    running.stop().await;
    Ok(())
}
