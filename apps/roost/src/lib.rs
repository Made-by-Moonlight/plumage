mod ports;
mod running;
mod surroundings;

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use plumage_client_acp::{
    AcpHarnesses, CheckLimits, Confinement, Limits as SessionLimits, Programs, ShellChecks,
};
use plumage_client_api::{BadServerUrl, GrpcBoardApi};
use plumage_client_app::{
    Forge, HarnessDefinition, LoadRecordError, Pace, Roost, Sandbox, SandboxError, full_reason,
};
use plumage_client_bubblewrap::Bubblewrap;
use plumage_client_control::{SOCKET, run_folder, serve};
use plumage_client_git::{GitWorkspaces, Identity, Limits};
use plumage_client_mcp::{Door, OpenDoorError, PrivateFolder};
use plumage_client_records::RecordFiles;
use plumage_client_seatbelt::Seatbelt;

use ports::{Outside, SystemClock};
use running::Running;
use surroundings::{Surroundings, ssh_agent, variable};

#[derive(Debug, Clone)]
pub struct Options {
    pub server: String,
    pub home: PathBuf,
    pub relay: PathBuf,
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
    #[error("there is no home folder to find the harnesses' logins in; set HOME")]
    NoUserHome,
    #[error("agents and checks cannot be confined on this machine, and they do not run without it")]
    Unconfined(#[source] SandboxError),
    #[error("did not start, so that nothing is lost")]
    Records(#[source] LoadRecordError),
}

const TOOL_FOLDERS: [&str; 7] = [
    ".rustup",
    ".local/share/mise",
    ".nvm",
    ".volta",
    ".pyenv",
    ".bun",
    ".local/share/pnpm",
];

fn confinement(home: &Path, user_home: &Path) -> Result<Confinement, RunError> {
    let sandbox: Arc<dyn Sandbox> = if cfg!(target_os = "macos") {
        Arc::new(Seatbelt::found().map_err(RunError::Unconfined)?)
    } else {
        Arc::new(Bubblewrap::found().map_err(RunError::Unconfined)?)
    };
    let confinement = Confinement::new(sandbox, user_home)
        .with_build_output([home.join("cache")])
        .with_tools(TOOL_FOLDERS.map(|folder| user_home.join(folder)));
    confinement.check(home).map_err(RunError::Unconfined)?;
    Ok(confinement)
}

fn shared_cache(mut pace: Pace, home: &Path) -> Pace {
    let programs = std::env::var_os("PATH").unwrap_or_default();
    let installed = std::env::split_paths(&programs).any(|folder| folder.join("sccache").is_file());
    if installed && pace.disk.compiler_cache.is_none() {
        pace.disk.compiler_cache = Some(home.join("cache").join("sccache"));
    }
    pace
}

pub async fn run<F: Forge + 'static>(
    options: Options,
    forge: F,
    stop: impl Future<Output = ()>,
) -> Result<(), RunError> {
    let Options {
        server,
        home,
        relay,
        packages,
        definitions,
        pace,
    } = options;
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
    let user_home = variable("HOME").ok_or(RunError::NoUserHome)?;
    let confinement = confinement(&home, &user_home)?;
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
        harnesses: AcpHarnesses::new(SessionLimits::default(), confinement.clone())
            .with_programs(programs),
        checks: ShellChecks::new(CheckLimits::default(), confinement),
        forge,
        records: RecordFiles::new(home.join("records")),
        door,
        clock: SystemClock,
        definitions,
        pace,
    };
    let (roost, keepers) = Roost::open(outside).await.map_err(RunError::Records)?;
    let (_socket, listener) = folder.listen(SOCKET).map_err(no_folder)?;
    eprintln!("plumage-roost: running {} plumes", keepers.len());
    let running = Arc::new(Running::start(roost, keepers, surroundings));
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
