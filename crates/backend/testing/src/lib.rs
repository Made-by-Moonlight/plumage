pub mod aerie_store_contract;
pub mod belonging_contract;
mod brain_store;
pub mod brain_store_contract;
pub mod chat_store_contract;
mod clock;
pub mod idea_store_contract;
mod item_store;
pub mod item_store_contract;
pub mod moved_design_contract;
pub mod presence_store_contract;
mod search;
pub mod search_corpus;
pub mod spec_store_contract;
pub mod suspension_contract;
mod tracker;
pub mod usage_store_contract;
pub mod work_wait_store_contract;

pub use brain_store::InMemoryBrainStore;
pub use clock::FixedClock;
pub use item_store::InMemoryItemStore;
pub use search::{ConceptEmbedder, InMemoryVectorCache};
pub use tracker::InMemoryTracker;

#[derive(Debug, thiserror::Error)]
#[error("fault injected by a test")]
pub struct InjectedFault;
