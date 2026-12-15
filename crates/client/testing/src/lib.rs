mod board_api;
mod contract;
pub mod harness_contract;
mod harnesses;
pub mod workspace_contract;
mod workspaces;

pub use board_api::FakeBoardApi;
pub use harnesses::{FakeEnding, FakeHarnesses, FakeSession, FakeTurn};
pub use workspaces::FakeWorkspaces;

#[derive(Debug, thiserror::Error)]
#[error("fault injected by a test")]
pub struct InjectedFault;
