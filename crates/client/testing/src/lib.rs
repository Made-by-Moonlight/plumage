mod board_api;
mod brain_api;
pub mod check_contract;
mod checks;
mod clock;
mod contract;
mod design_api;
mod door;
mod forge;
pub mod harness_contract;
mod harnesses;
mod records;
pub mod records_contract;
mod roost_control;
mod roost_ports;
mod services;
pub mod workspace_contract;
mod workspaces;

pub use board_api::{FakeBoardApi, PAUSE_LIMIT};
pub use brain_api::FakeBrainApi;
pub use checks::{FakeCheck, FakeChecks};
pub use clock::FakeClock;
pub use design_api::FakeDesignApi;
pub use door::{FakeAdmitted, FakeDoor};
pub use forge::{FakeForge, FakeMerge};
pub use harnesses::{
    FakeAgent, FakeEnding, FakeHarnesses, FakeSession, FakeStep, FakeTurn, login_needed,
};
pub use records::{FakeRecords, Kill, Killed};
pub use roost_control::FakeRoostControl;
pub use roost_ports::{FakeRoostPorts, LEASE};
pub use services::FakeServices;
pub use workspaces::FakeWorkspaces;

#[derive(Debug, thiserror::Error)]
#[error("fault injected by a test")]
pub struct InjectedFault;
