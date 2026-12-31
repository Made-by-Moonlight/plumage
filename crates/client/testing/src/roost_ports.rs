use std::time::Duration;

use plumage_client_app::{
    GitIdentity, HarnessDefinition, InstructionChannel, Pace, PlumageCommand, RoostPorts,
};

use crate::{
    FakeBoardApi, FakeChecks, FakeClock, FakeDoor, FakeForge, FakeGovernor, FakeHarnesses,
    FakePictures, FakeProjectApi, FakeRecords, FakeWorkspaces,
};

pub const LEASE: Duration = Duration::from_secs(60);

#[derive(Debug, Clone)]
pub struct FakeRoostPorts {
    pub clock: FakeClock,
    pub board: FakeBoardApi,
    pub projects: FakeProjectApi,
    pub workspaces: FakeWorkspaces,
    pub door: FakeDoor,
    pub harnesses: FakeHarnesses,
    pub checks: FakeChecks,
    pub forge: FakeForge,
    pub pictures: FakePictures,
    pub records: FakeRecords,
    pub governor: FakeGovernor,
    pub definitions: Vec<HarnessDefinition>,
    pub pace: Pace,
    pub command: Option<PlumageCommand>,
}

impl Default for FakeRoostPorts {
    fn default() -> Self {
        let clock = FakeClock::default();
        let (door, workspaces) = (FakeDoor::new(), FakeWorkspaces::new());
        workspaces.set_machine_identity(Some(GitIdentity {
            name: "Machine".to_owned(),
            email: "machine@example.com".to_owned(),
        }));
        let harnesses = FakeHarnesses::with_tools(&clock, &door, &workspaces);
        Self {
            board: FakeBoardApi::leasing(&clock, LEASE),
            projects: FakeProjectApi::new(&clock, LEASE),
            checks: FakeChecks::looking_at(&clock, &workspaces, &harnesses),
            harnesses,
            forge: FakeForge::following(&workspaces),
            pictures: FakePictures::default(),
            records: FakeRecords::new(),
            governor: FakeGovernor::default(),
            definitions: ["fake", "claude", "antigravity", "codex"]
                .map(harness_named)
                .to_vec(),
            pace: Pace::default(),
            command: None,
            clock,
            workspaces,
            door,
        }
    }
}

fn harness_named(name: &str) -> HarnessDefinition {
    HarnessDefinition {
        name: name.to_owned(),
        command: name.to_owned(),
        args: Vec::new(),
        instructions: InstructionChannel::FirstPrompt,
        mode: None,
        mcp_tools: Vec::new(),
        tested: true,
        bundle: None,
        install: format!("install {name}"),
        login: format!("log in to {name}"),
        own_files: Vec::new(),
        login_files: Vec::new(),
        login_env: Vec::new(),
        login_keyring: None,
        build_env: Vec::new(),
        env: Vec::new(),
    }
}

impl RoostPorts for FakeRoostPorts {
    type Board = FakeBoardApi;
    type Projects = FakeProjectApi;
    type Workspaces = FakeWorkspaces;
    type Harnesses = FakeHarnesses;
    type Checks = FakeChecks;
    type Records = FakeRecords;
    type Forge = FakeForge;
    type Pictures = FakePictures;
    type Door = FakeDoor;
    type Governor = FakeGovernor;
    type Clock = FakeClock;

    fn board(&self) -> &FakeBoardApi {
        &self.board
    }

    fn projects(&self) -> &FakeProjectApi {
        &self.projects
    }

    fn workspaces(&self) -> &FakeWorkspaces {
        &self.workspaces
    }

    fn harnesses(&self) -> &FakeHarnesses {
        &self.harnesses
    }

    fn checks(&self) -> &FakeChecks {
        &self.checks
    }

    fn forge(&self) -> &FakeForge {
        &self.forge
    }

    fn pictures(&self) -> &FakePictures {
        &self.pictures
    }

    fn records(&self) -> &FakeRecords {
        &self.records
    }

    fn door(&self) -> &FakeDoor {
        &self.door
    }

    fn governor(&self) -> &FakeGovernor {
        &self.governor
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

    fn command(&self) -> Option<&PlumageCommand> {
        self.command.as_ref()
    }
}
