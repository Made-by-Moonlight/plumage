use std::time::{Duration, SystemTime, UNIX_EPOCH};

use plumage_client_acp::{AcpHarnesses, ShellChecks};
use plumage_client_api::GrpcBoardApi;
use plumage_client_app::{Clock, Forge, HarnessDefinition, Pace, PlumageCommand, RoostPorts};
use plumage_client_browser::Browsers;
use plumage_client_git::GitWorkspaces;
use plumage_client_mcp::Door;
use plumage_client_records::RecordFiles;
use plumage_client_systemd::SystemdGovernor;
use plumage_kernel::UnixMillis;

#[derive(Clone)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> UnixMillis {
        let since = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default();
        UnixMillis::new(i64::try_from(since.as_millis()).unwrap_or(i64::MAX))
    }

    fn sleep(&self, duration: Duration) -> impl Future<Output = ()> + Send {
        tokio::time::sleep(duration)
    }
}

pub struct Outside<F> {
    pub board: GrpcBoardApi,
    pub workspaces: GitWorkspaces,
    pub harnesses: AcpHarnesses,
    pub checks: ShellChecks,
    pub forge: F,
    pub pictures: Browsers,
    pub records: RecordFiles,
    pub door: Door,
    pub governor: SystemdGovernor,
    pub clock: SystemClock,
    pub definitions: Vec<HarnessDefinition>,
    pub pace: Pace,
    pub command: Option<PlumageCommand>,
}

impl<F: Forge + 'static> RoostPorts for Outside<F> {
    type Board = GrpcBoardApi;
    type Projects = GrpcBoardApi;
    type Workspaces = GitWorkspaces;
    type Harnesses = AcpHarnesses;
    type Checks = ShellChecks;
    type Records = RecordFiles;
    type Forge = F;
    type Pictures = Browsers;
    type Door = Door;
    type Governor = SystemdGovernor;
    type Clock = SystemClock;

    fn board(&self) -> &GrpcBoardApi {
        &self.board
    }

    fn projects(&self) -> &GrpcBoardApi {
        &self.board
    }

    fn workspaces(&self) -> &GitWorkspaces {
        &self.workspaces
    }

    fn harnesses(&self) -> &AcpHarnesses {
        &self.harnesses
    }

    fn checks(&self) -> &ShellChecks {
        &self.checks
    }

    fn forge(&self) -> &F {
        &self.forge
    }

    fn pictures(&self) -> &Browsers {
        &self.pictures
    }

    fn records(&self) -> &RecordFiles {
        &self.records
    }

    fn governor(&self) -> &SystemdGovernor {
        &self.governor
    }

    fn door(&self) -> &Door {
        &self.door
    }

    fn clock(&self) -> &SystemClock {
        &self.clock
    }

    fn definitions(&self) -> &[HarnessDefinition] {
        &self.definitions
    }

    fn pace(&self) -> &Pace {
        &self.pace
    }

    fn command(&self) -> Option<&PlumageCommand> {
        self.command.as_ref()
    }
}
