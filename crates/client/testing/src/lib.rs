mod board_api;
pub mod harness_contract;
mod harnesses;

pub use board_api::FakeBoardApi;
pub use harnesses::{FakeEnding, FakeHarnesses, FakeSession, FakeTurn};

#[derive(Debug, thiserror::Error)]
#[error("fault injected by a test")]
pub struct InjectedFault;
