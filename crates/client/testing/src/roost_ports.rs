use std::time::Duration;

use plumage_client_app::{HarnessDefinition, InstructionChannel, Pace, RoostPorts};

use crate::{FakeBoardApi, FakeClock, FakeDoor, FakeHarnesses, FakeRecords, FakeWorkspaces};

pub const LEASE: Duration = Duration::from_secs(60);

#[derive(Debug, Clone)]
pub struct FakeRoostPorts {
    pub clock: FakeClock,
    pub board: FakeBoardApi,
    pub workspaces: FakeWorkspaces,
    pub door: FakeDoor,
    pub harnesses: FakeHarnesses,
    pub records: FakeRecords,
    pub definitions: Vec<HarnessDefinition>,
    pub pace: Pace,
}

impl Default for FakeRoostPorts {
    fn default() -> Self {
        let clock = FakeClock::default();
        let (door, workspaces) = (FakeDoor::new(), FakeWorkspaces::new());
        Self {
            board: FakeBoardApi::leasing(&clock, LEASE),
            harnesses: FakeHarnesses::with_tools(&clock, &door, &workspaces),
            records: FakeRecords::new(),
            definitions: vec![HarnessDefinition {
                name: "fake".to_owned(),
                command: "fake".to_owned(),
                args: Vec::new(),
                instructions: InstructionChannel::FirstPrompt,
                mode: None,
                mcp_tools: Vec::new(),
                tested: true,
            }],
            pace: Pace::default(),
            clock,
            workspaces,
            door,
        }
    }
}

impl RoostPorts for FakeRoostPorts {
    type Board = FakeBoardApi;
    type Workspaces = FakeWorkspaces;
    type Harnesses = FakeHarnesses;
    type Records = FakeRecords;
    type Door = FakeDoor;
    type Clock = FakeClock;

    fn board(&self) -> &FakeBoardApi {
        &self.board
    }

    fn workspaces(&self) -> &FakeWorkspaces {
        &self.workspaces
    }

    fn harnesses(&self) -> &FakeHarnesses {
        &self.harnesses
    }

    fn records(&self) -> &FakeRecords {
        &self.records
    }

    fn door(&self) -> &FakeDoor {
        &self.door
    }

    fn clock(&self) -> &FakeClock {
        &self.clock
    }

    fn definitions(&self) -> &[HarnessDefinition] {
        &self.definitions
    }

    fn pace(&self) -> &Pace {
        &self.pace
    }
}
