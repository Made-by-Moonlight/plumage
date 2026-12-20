use std::collections::BTreeMap;
use std::sync::{Mutex, MutexGuard, PoisonError};

use plumage_client_app::{BrainGraph, BrainLayout, BrainView};
use plumage_kernel::EntryName;

#[derive(Default)]
pub struct BrainState {
    pub view: Option<BrainView>,
    pub graph: Option<(BrainGraph, BrainLayout)>,
    pub placed: BTreeMap<EntryName, (f32, f32)>,
}

impl BrainState {
    pub fn held(state: &Mutex<Self>) -> MutexGuard<'_, Self> {
        state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
