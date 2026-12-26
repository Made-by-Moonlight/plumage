use std::env;
use std::ffi::OsString;
use std::io::{self, PipeWriter};
use std::os::fd::OwnedFd;
use std::os::unix::process::ExitStatusExt;
use std::path::Path;
use std::process::{ExitStatus, Stdio};
use std::sync::Arc;
use std::time::Duration;

use plumage_client_app::{
    CheckEnd, CheckOrder, CheckOutcome, CheckRunner, RunCheckError, SandboxError, SaveRecordError,
    SessionWitness,
};
use plumage_kernel::Fault;
use tokio::net::unix::pipe::Receiver;
use tokio::process::Command;
use tokio::task::JoinSet;
use tokio::time::sleep;

use crate::confinement::{Confinement, command_for};
use crate::leash::{LaunchError, Leash, Tail, with_toolchain};

const OWN_VARIABLES: &str = "PLUMAGE_";
const KEPT_BYTES: usize = 1 << 20;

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

#[derive(Debug, Clone, Default)]
pub struct ShellChecks {
    limits: CheckLimits,
    confinement: Option<Confinement>,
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

fn end_of(status: ExitStatus) -> CheckEnd {
    match (status.code(), status.signal()) {
        (Some(code), _) => CheckEnd::Exited(code),
        (None, _) => CheckEnd::Killed,
    }
}

impl ShellChecks {
    pub fn new(limits: CheckLimits) -> Self {
        Self {
            limits,
            confinement: None,
        }
    }

    #[must_use]
    pub fn confined_by(self, confinement: Confinement) -> Self {
        Self {
            confinement: Some(confinement),
            ..self
        }
    }

    fn look_for_space(&self, folder: &Path) -> Result<(), RunCheckError> {
        let disk = rustix::fs::statvfs(folder).map_err(cannot)?;
        let left = disk.f_bavail.saturating_mul(disk.f_frsize);
        if left < self.limits.least_space {
            return Err(RunCheckError::NoSpace { left });
        }
        Ok(())
    }
}

fn prepared(
    order: &CheckOrder,
    confinement: Option<&Confinement>,
    (stdout, stderr): (PipeWriter, PipeWriter),
    scratch: &Path,
) -> Result<Command, SandboxError> {
    let arguments = [OsString::from("-c"), OsString::from(order.command.as_str())];
    let mut command = command_for(
        confinement,
        Path::new("sh"),
        &arguments,
        &order.folder,
        &order.toolchain,
        scratch,
    )?;
    command.stdin(Stdio::null()).stdout(stdout).stderr(stderr);
    with_toolchain(&mut command, &order.toolchain);
    for (name, _) in env::vars_os() {
        if name.to_string_lossy().starts_with(OWN_VARIABLES) {
            command.env_remove(name);
        }
    }
    Ok(command)
}

fn pipe() -> io::Result<(Receiver, (PipeWriter, PipeWriter))> {
    let (output, input) = io::pipe()?;
    let output = Receiver::from_owned_fd(OwnedFd::from(output))?;
    let errors = input.try_clone()?;
    Ok((output, (input, errors)))
}

impl CheckRunner for ShellChecks {
    async fn run(
        &self,
        order: &CheckOrder,
        witness: Arc<dyn SessionWitness>,
    ) -> Result<CheckOutcome, RunCheckError> {
        if !order.folder.is_absolute() || !order.folder.is_dir() {
            return Err(RunCheckError::BadFolder(order.folder.clone()));
        }
        self.look_for_space(&order.folder)?;
        let (output, writers) = pipe().map_err(cannot)?;
        let (leash, mut child, lookout) = Leash::launch(
            |scratch| prepared(order, self.confinement.as_ref(), writers, scratch),
            witness,
        )
        .map_err(|error| match error {
            LaunchError::Cannot(why) => RunCheckError::CannotLaunch(why),
            LaunchError::Unconfined(why) => cannot(why),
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
        Ok(CheckOutcome {
            end,
            printed: printed.read().await,
        })
    }
}
