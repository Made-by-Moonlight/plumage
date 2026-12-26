mod ports;
mod running;
mod surroundings;

use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use plumage_client_acp::{AcpHarnesses, Confinement, Programs, Reach, ShellChecks};
use plumage_client_api::{BadServerUrl, GrpcBoardApi};
use plumage_client_app::{
    Forge, HarnessDefinition, LoadRecordError, Pace, PlumageCommand, Roost, Sandbox, SandboxError,
    SandboxPolicy, Wrapped, full_reason,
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
    pub plumage: Option<PathBuf>,
    pub packages: Option<PathBuf>,
    pub definitions: Vec<HarnessDefinition>,
    pub pace: Pace,
    pub sandbox: Arc<dyn Sandbox>,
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

#[derive(Debug)]
pub struct Unavailable;

impl Sandbox for Unavailable {
    fn confine(&self, _policy: &SandboxPolicy) -> Result<(), SandboxError> {
        Err(SandboxError::Unsupported)
    }

    fn wrap(
        &self,
        _policy: &SandboxPolicy,
        _program: &Path,
        _arguments: &[OsString],
    ) -> Result<Wrapped, SandboxError> {
        Err(SandboxError::Unsupported)
    }
}

pub fn sandbox_or_refusal() -> Arc<dyn Sandbox> {
    system_sandbox().unwrap_or_else(|_| Arc::new(Unavailable))
}

pub fn system_sandbox() -> Result<Arc<dyn Sandbox>, SandboxError> {
    if cfg!(target_os = "macos") {
        Ok(Arc::new(Seatbelt::found()?))
    } else {
        Ok(Arc::new(Bubblewrap::found()?))
    }
}

const HARNESS_LOGINS: [&str; 6] = [
    ".claude",
    ".claude.json",
    ".codex",
    ".config/opencode",
    ".local/share/opencode",
    ".gemini",
];

fn confinement(
    sandbox: Arc<dyn Sandbox>,
    home: &Path,
    relay: &Path,
    (packages, plumage): (Option<&Path>, Option<&Path>),
) -> Confinement {
    let probe = SandboxPolicy {
        workspace: home.join("workspaces"),
        build_output: Vec::new(),
        harness_login: Vec::new(),
        tools: Vec::new(),
    };
    if let Err(error) = sandbox.confine(&probe) {
        eprintln!(
            "plumage-roost: agents and checks cannot be sandboxed, so none will start: {}",
            full_reason(&error)
        );
    }
    Confinement::new(sandbox, reach(home, relay, packages, plumage))
}

fn reach(home: &Path, relay: &Path, packages: Option<&Path>, plumage: Option<&Path>) -> Reach {
    let user = std::env::var_os("HOME").map(PathBuf::from);
    let tools = relay
        .parent()
        .into_iter()
        .chain(packages)
        .chain(plumage)
        .map(Path::to_path_buf)
        .collect();
    let harness_login = user
        .iter()
        .flat_map(|user| HARNESS_LOGINS.map(|login| user.join(login)))
        .collect();
    Reach {
        tools,
        harness_login,
        build_output: vec![run_folder(home), home.join("cache")],
    }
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
        plumage,
        packages,
        definitions,
        pace,
        sandbox,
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
    let folders = (
        packages.as_deref(),
        command.as_ref().map(|one| one.folder.as_path()),
    );
    let confinement = confinement(sandbox, &home, &relay, folders);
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
        harnesses: AcpHarnesses::default()
            .with_programs(programs)
            .confined_by(confinement.clone()),
        checks: ShellChecks::default().confined_by(confinement),
        forge,
        records: RecordFiles::new(home.join("records")),
        door,
        clock: SystemClock,
        definitions,
        pace,
        command,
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
