mod forges;
mod ports;
mod running;
mod surroundings;
mod unconfined;

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use plumage_client_acp::{
    AcpHarnesses, CheckLimits, Confinement, Limits as SessionLimits, Programs, ShellChecks,
};
use plumage_client_api::{BadServerUrl, GrpcBoardApi};
use plumage_client_app::{
    Forge, HarnessDefinition, LoadRecordError, Pace, PlumageCommand, ResourceGovernor, Roost,
    Sandbox, SandboxError, full_reason,
};
use plumage_client_browser::Browsers;
use plumage_client_bubblewrap::Bubblewrap;
use plumage_client_control::{SOCKET, run_folder, serve};
use plumage_client_git::{GitWorkspaces, Identity, Limits};
use plumage_client_keyring::SecretService;
use plumage_client_mcp::{Door, OpenDoorError, PrivateFolder};
use plumage_client_records::RecordFiles;
use plumage_client_seatbelt::Seatbelt;

pub use forges::Forges;
use ports::{Outside, SystemClock};
use running::Running;
use surroundings::{Surroundings, ssh_agent, variable};
use unconfined::confined_or_refusing;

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

const TOOL_FOLDERS: [&str; 8] = [
    ".rustup",
    ".local/share/mise",
    ".config/mise",
    ".nvm",
    ".volta",
    ".pyenv",
    ".bun",
    ".local/share/pnpm",
];

const CHANGING_TOOL_FOLDERS: [&str; 5] = [
    ".local/share/mise/installs/flutter",
    ".asdf/installs/flutter",
    ".fvm",
    "flutter",
    "development/flutter",
];

fn sandbox(packages: Option<&Path>) -> Result<Arc<dyn Sandbox>, SandboxError> {
    if cfg!(target_os = "macos") {
        return Ok(Arc::new(Seatbelt::found()?));
    }
    let path = std::env::var_os("PATH");
    let bubblewrap = Bubblewrap::found_in(path.as_deref(), packages)?;
    if let Some(shortfall) = bubblewrap.shortfall() {
        eprintln!("plumage-roost: {shortfall}");
    }
    Ok(Arc::new(bubblewrap))
}

pub fn with_persons_tools(confinement: Confinement, user_home: &Path) -> Confinement {
    confinement
        .with_tools(TOOL_FOLDERS.map(|folder| user_home.join(folder)))
        .with_changing_tools(CHANGING_TOOL_FOLDERS.map(|folder| user_home.join(folder)))
}

fn confinement(
    home: &Path,
    user_home: &Path,
    packages: Option<&Path>,
) -> (Confinement, Option<String>) {
    let cache = home.join("cache");
    let shape = |sandbox| {
        let confinement = Confinement::new(sandbox, user_home)
            .with_build_output([cache.clone()])
            .with_caches(&cache)
            .with_mirrors(home.join("workspaces").join("mirrors"))
            .with_keyring(Arc::new(SecretService::on_the_session_bus()));
        with_persons_tools(confinement, user_home)
    };
    let (confinement, unconfined) = confined_or_refusing(sandbox(packages), home, shape);
    if let Some(why) = &unconfined {
        eprintln!("plumage-roost: {why}");
    }
    (confinement, unconfined)
}

fn account_home(from_environment: Option<PathBuf>, roost_home: &Path) -> PathBuf {
    from_environment.unwrap_or_else(|| roost_home.to_path_buf())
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
            socket: run_folder(&home).join(SOCKET),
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
    let user_home = account_home(variable("HOME"), &home);
    let (confinement, unconfined) = confinement(&home, &user_home, packages.as_deref());
    let programs = Programs::new(packages);
    let surroundings = Surroundings {
        programs: programs.clone(),
        definitions: definitions.clone(),
        relay: relay.clone(),
        variable,
        workspaces: home.join("workspaces"),
        unconfined,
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

#[cfg(test)]
mod account_home_tests {
    use std::path::{Path, PathBuf};

    use super::account_home;

    #[test]
    fn a_roost_without_a_home_variable_still_starts_and_uses_its_own_folder() {
        let own = Path::new("/roost/home");
        assert_eq!(account_home(None, own), own);
        assert_eq!(
            account_home(Some(PathBuf::from("/home/me")), own),
            Path::new("/home/me")
        );
    }
}
