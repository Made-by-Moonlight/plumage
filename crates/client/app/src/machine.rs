use std::fmt::{self, Display, Formatter};
use std::future::Future;

use plumage_kernel::Fault;

use crate::{BoardActions, BoardApi, LoadBoardError, RoostControl, RoostControlError};

/// What Plumage runs in the background of a machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Program {
    Server,
    Roost,
    /// The entry in the desktop's top bar.
    Icon,
}

impl Program {
    /// A roost starts better with its server there, and the icon shows what the others do.
    const IN_ORDER: [Self; 3] = [Self::Server, Self::Roost, Self::Icon];
}

impl Display for Program {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Server => "the board server",
            Self::Roost => "the roost",
            Self::Icon => "the icon",
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServiceState {
    /// The package did not name a service for the program, or it is not on this machine.
    NotInstalled,
    Stopped,
    /// It runs, or the service manager keeps trying to run it.
    Running,
    Stopping,
}

#[derive(Debug, thiserror::Error)]
pub enum ServiceError {
    /// In the service manager's own words.
    #[error("{0}")]
    Refused(String),
    #[error("the service manager could not be asked")]
    Unavailable(#[source] Fault),
}

/// The system's service manager, for the services that Plumage's package names and no others. None
/// of this changes what starts at login.
pub trait ServiceManager: Send + Sync {
    fn state(
        &self,
        program: Program,
    ) -> impl Future<Output = Result<ServiceState, ServiceError>> + Send;

    /// Starts a service that is installed. Takes the place of a stop under way, and does nothing if
    /// the service runs.
    fn start(&self, program: Program) -> impl Future<Output = Result<(), ServiceError>> + Send;

    /// Returns once none of the service's processes is left. The service manager may not start it
    /// again by itself.
    fn stop(&self, program: Program) -> impl Future<Output = Result<(), ServiceError>> + Send;

    /// Stops a service that runs and starts it again. The service manager does it, so it also
    /// works for the program that asks.
    fn restart(&self, program: Program) -> impl Future<Output = Result<(), ServiceError>> + Send;
}

#[derive(Debug, thiserror::Error)]
pub enum QuitPlumageError {
    #[error("{program} did not stop")]
    NotStopped {
        program: Program,
        source: ServiceError,
    },
    /// Its service is stopped or was never there, so somebody started it in another way.
    #[error("{0} still runs")]
    StillRuns(Program),
}

#[derive(Debug, thiserror::Error)]
pub enum StartPlumageError {
    #[error("{program} did not start")]
    NotStarted {
        program: Program,
        source: ServiceError,
    },
    #[error("none of Plumage's services is installed on this machine")]
    NothingInstalled,
}

/// The services of this machine.
#[derive(Debug, Clone)]
pub struct LocalServices<S> {
    pub manager: S,
    /// Whether the server in use is on this machine. If not, no server is started or stopped.
    pub server_is_here: bool,
}

/// All of Plumage on this machine, to stop and start as one.
#[derive(Debug)]
pub struct Machine<'a, R, B, S> {
    pub roost: &'a R,
    pub board: &'a B,
    pub services: &'a LocalServices<S>,
}

impl<R: RoostControl, B: BoardApi, S: ServiceManager> Machine<'_, R, B, S> {
    /// Stops the roost with its sessions and then the server, and nothing after the first that
    /// stays. The icon is left for its own program to end. Claims, files and whether plumes are
    /// paused stay as they are.
    pub async fn quit(&self) -> Result<(), QuitPlumageError> {
        self.stop(Program::Roost).await?;
        if self.services.server_is_here {
            self.stop(Program::Server).await?;
        }
        Ok(())
    }

    /// Starts what is installed and does not run yet. One that does not start keeps no other from
    /// starting; the first failure is returned.
    pub async fn start(&self) -> Result<(), StartPlumageError> {
        let mut is_installed = false;
        let mut failure = None;
        for program in Program::IN_ORDER {
            match self.start_one(program).await {
                Ok(installed) => is_installed |= installed,
                Err(source) => {
                    is_installed = true;
                    failure.get_or_insert(StartPlumageError::NotStarted { program, source });
                }
            }
        }
        match failure {
            Some(failure) => Err(failure),
            None if is_installed => Ok(()),
            None => Err(StartPlumageError::NothingInstalled),
        }
    }

    /// How the service of the server in use is. One on another machine is not installed here.
    pub async fn server(&self) -> Result<ServiceState, ServiceError> {
        if self.services.server_is_here {
            self.services.manager.state(Program::Server).await
        } else {
            Ok(ServiceState::NotInstalled)
        }
    }

    async fn stop(&self, program: Program) -> Result<(), QuitPlumageError> {
        let manager = &self.services.manager;
        let stopped = match manager.state(program).await {
            Ok(ServiceState::NotInstalled | ServiceState::Stopped) => Ok(()),
            Ok(ServiceState::Running | ServiceState::Stopping) => manager.stop(program).await,
            Err(error) => Err(error),
        };
        stopped.map_err(|source| QuitPlumageError::NotStopped { program, source })?;
        if self.answers(program).await {
            return Err(QuitPlumageError::StillRuns(program));
        }
        Ok(())
    }

    async fn start_one(&self, program: Program) -> Result<bool, ServiceError> {
        let manager = &self.services.manager;
        let state = match program {
            Program::Server => self.server().await?,
            Program::Roost | Program::Icon => manager.state(program).await?,
        };
        match state {
            ServiceState::NotInstalled => return Ok(false),
            ServiceState::Running => {}
            ServiceState::Stopping => manager.start(program).await?,
            ServiceState::Stopped => {
                if !self.answers(program).await {
                    manager.start(program).await?;
                }
            }
        }
        Ok(true)
    }

    /// Whether the program can be spoken to, whoever started it. A second one would only get in its
    /// way and be started over and over.
    pub(crate) async fn answers(&self, program: Program) -> bool {
        match program {
            Program::Roost => !matches!(
                self.roost.status().await,
                Err(RoostControlError::NotRunning)
            ),
            Program::Server => !matches!(
                BoardActions { api: self.board }.load().await,
                Err(LoadBoardError::ServerUnreachable(_))
            ),
            Program::Icon => false,
        }
    }
}
