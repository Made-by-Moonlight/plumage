mod board_api;
pub mod check_contract;
mod checks;
mod clock;
mod contract;
mod door;
mod forge;
pub mod forge_contract;
mod governor;
pub mod harness_contract;
mod harnesses;
mod keyring;
mod pictures;
mod project_api;
mod records;
pub mod records_contract;
mod roost_control;
mod roost_ports;
mod sandbox;
mod services;
mod updates;
pub mod workspace_contract;
mod workspaces;

pub use board_api::{FakeBoardApi, FakeChanges, PAUSE_LIMIT};
pub use checks::{FakeCheck, FakeChecks};
pub use clock::FakeClock;
pub use door::{FakeAdmitted, FakeDoor};
pub use forge::{FakeForge, FakeMerge};
pub use governor::FakeGovernor;
pub use harnesses::{
    FakeAgent, FakeEnding, FakeHarnesses, FakeSession, FakeStep, FakeTurn, login_needed,
};
pub use keyring::FakeKeyring;
pub use pictures::{FakePictures, PNG};
pub use project_api::FakeProjectApi;
pub use records::{FakeRecords, Kill, Killed};
pub use roost_control::FakeRoostControl;
pub use roost_ports::{FakeRoostPorts, LEASE};
pub use sandbox::FakeSandbox;
pub use services::FakeServices;
pub use updates::{FakeBoardBackup, FakePackages, FakeReleases, FakeUpdateNotes};
pub use workspaces::FakeWorkspaces;

#[derive(Debug, thiserror::Error)]
#[error("fault injected by a test")]
pub struct InjectedFault;
