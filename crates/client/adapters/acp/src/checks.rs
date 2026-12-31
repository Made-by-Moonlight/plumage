use std::env;
use std::ffi::OsString;
use std::io;
use std::os::fd::OwnedFd;
use std::os::unix::process::ExitStatusExt;
use std::path::Path;
use std::process::{ExitStatus, Stdio};
use std::sync::Arc;
use std::time::Duration;

use plumage_client_app::{
    CheckEnd, CheckOrder, CheckOutcome, CheckRunner, ProgramFinder, RunCheckError, SaveRecordError,
    SessionWitness, Toolchain,
};
use plumage_kernel::Fault;
use tokio::net::unix::pipe::Receiver;
use tokio::process::Command;
use tokio::task::JoinSet;
use tokio::time::sleep;

use crate::confinement::{Confinement, Launch};
use crate::leash::{LaunchError, Leash, Tail, with_toolchain};
use crate::lookup::ProgramsOnPath;

const OWN_VARIABLES: &str = "PLUMAGE_";
const KEPT_BYTES: usize = 1 << 20;
const WITHOUT_ROOM: [&str; 2] = ["no space left on device", "disk quota exceeded"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CheckLimits {
    pub before_kill: Duration,
    pub least_space: u64,
}

impl Default for CheckLimits {
    fn default() -> Self {
        Self {
            before_kill: Duration::from_secs(3),
            least_space: 1_000_000_000,
        }
    }
}

#[derive(Debug, Clone)]
pub struct ShellChecks {
    limits: CheckLimits,
    confinement: Confinement,
}

enum Happened {
    Ended(io::Result<ExitStatus>),
    Unrecorded(Option<SaveRecordError>),
    TimedOut,
}

#[derive(Debug, thiserror::Error)]
#[error("the processes of the check could no longer be watched")]
struct Unwatched;

fn cannot(source: impl std::error::Error + Send + Sync + 'static) -> RunCheckError {
    RunCheckError::CannotLaunch(Fault::new(source))
}

fn says_no_room(printed: &[u8]) -> bool {
    let text = String::from_utf8_lossy(printed).to_lowercase();
    WITHOUT_ROOM.iter().any(|phrase| text.contains(phrase))
}

fn end_of(status: ExitStatus) -> CheckEnd {
    match (status.code(), status.signal()) {
        (Some(code), _) => CheckEnd::Exited(code),
        (None, _) => CheckEnd::Killed,
    }
}

impl ShellChecks {
    pub fn new(limits: CheckLimits, confinement: Confinement) -> Self {
        Self {
            limits,
            confinement,
        }
    }

    fn space_left(folder: &Path) -> Result<u64, RunCheckError> {
        let disk = rustix::fs::statvfs(folder).map_err(cannot)?;
        Ok(disk.f_bavail.saturating_mul(disk.f_frsize))
    }

    fn look_for_space(&self, folder: &Path) -> Result<(), RunCheckError> {
        let left = Self::space_left(folder)?;
        if left < self.limits.least_space {
            return Err(RunCheckError::NoSpace { left });
        }
        Ok(())
    }
}

fn configure(
    command: &mut Command,
    order: &CheckOrder,
    printed: io::PipeWriter,
    errors: io::PipeWriter,
) {
    command.stdin(Stdio::null()).stdout(printed).stderr(errors);
    with_toolchain(command, &order.toolchain);
    for (name, _) in env::vars_os() {
        if name.to_string_lossy().starts_with(OWN_VARIABLES) {
            command.env_remove(name);
        }
    }
}

impl CheckRunner for ShellChecks {
    fn programs(&self, toolchain: &Toolchain) -> Arc<dyn ProgramFinder> {
        Arc::new(ProgramsOnPath::with(toolchain))
    }

    async fn run(
        &self,
        order: &CheckOrder,
        witness: Arc<dyn SessionWitness>,
    ) -> Result<CheckOutcome, RunCheckError> {
        if !order.folder.is_absolute() || !order.folder.is_dir() {
            return Err(RunCheckError::BadFolder(order.folder.clone()));
        }
        self.look_for_space(&order.folder)?;
        let (output, input) = io::pipe().map_err(cannot)?;
        let output = Receiver::from_owned_fd(OwnedFd::from(output)).map_err(cannot)?;
        let arguments: [OsString; 2] = ["-c".into(), order.command.as_str().into()];
        let to_run = Launch {
            workspace: &order.folder,
            toolchain: &order.toolchain,
            login_files: &[],
            mcp_servers: &[],
            command: None,
            program: Path::new("sh"),
            arguments: &arguments,
        };
        let errors = input.try_clone().map_err(cannot)?;
        let (leash, mut child, lookout) = Leash::launch(
            &self.confinement,
            &to_run,
            |command| configure(command, order, input, errors),
            witness,
        )
        .map_err(|error| match error {
            LaunchError::Cannot(why) => RunCheckError::CannotLaunch(why),
            LaunchError::Confined(why) => RunCheckError::LimitNotApplied(why),
            LaunchError::NotRecorded(why) => RunCheckError::NotRecorded(why),
        })?;
        let printed = Arc::new(Tail::of(KEPT_BYTES));
        let mut reading = JoinSet::new();
        reading.spawn({
            let printed = Arc::clone(&printed);
            async move { printed.keep(output).await }
        });
        let happened = tokio::select! {
            ended = child.wait() => Happened::Ended(ended),
            error = lookout.keep_looking() => Happened::Unrecorded(error),
            () = sleep(order.limit) => Happened::TimedOut,
        };
        leash
            .end(self.limits.before_kill)
            .await
            .map_err(RunCheckError::NotEnded)?;
        let end = match happened {
            Happened::Ended(status) => end_of(status.map_err(cannot)?),
            Happened::TimedOut => CheckEnd::TimedOut,
            Happened::Unrecorded(Some(error)) => return Err(RunCheckError::NotRecorded(error)),
            Happened::Unrecorded(None) => return Err(cannot(Unwatched)),
        };
        if end != CheckEnd::Exited(0) {
            self.look_for_space(&order.folder)?;
        }
        let printed = printed.read().await;
        if end != CheckEnd::Exited(0) && says_no_room(&printed) {
            return Err(RunCheckError::NoSpace {
                left: Self::space_left(&order.folder)?,
            });
        }
        Ok(CheckOutcome { end, printed })
    }
}
