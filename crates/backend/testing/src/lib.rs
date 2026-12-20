mod clock;
mod item_store;
pub mod item_store_contract;
pub mod presence_store_contract;
pub mod thread_store_contract;
pub mod usage_store_contract;

pub use clock::FixedClock;
pub use item_store::InMemoryItemStore;

#[derive(Debug, thiserror::Error)]
#[error("fault injected by a test")]
pub struct InjectedFault;
