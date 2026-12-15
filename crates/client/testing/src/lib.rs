mod board_api;

pub use board_api::FakeBoardApi;

#[derive(Debug, thiserror::Error)]
#[error("fault injected by a test")]
pub struct InjectedFault;
