use std::future::{Future, ready};
use std::num::{NonZeroU32, NonZeroU64};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use plumage_client_app::{Enforcement, MachineSize, ResourceGovernor, ResourceLimit};

#[derive(Debug)]
struct State {
    machine: Option<MachineSize>,
    cannot_hold: Option<String>,
    held: Vec<Option<ResourceLimit>>,
}

#[derive(Debug, Clone)]
pub struct FakeGovernor(Arc<Mutex<State>>);

impl Default for FakeGovernor {
    fn default() -> Self {
        Self::of_size(16, 32768)
    }
}

impl FakeGovernor {
    pub fn of_size(cores: u32, memory_mib: u64) -> Self {
        let machine = MachineSize {
            cores: NonZeroU32::new(cores).unwrap_or(NonZeroU32::MIN),
            memory_mib: NonZeroU64::new(memory_mib).unwrap_or(NonZeroU64::MIN),
        };
        Self(Arc::new(Mutex::new(State {
            machine: Some(machine),
            cannot_hold: None,
            held: Vec::new(),
        })))
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn knows_no_size(&self) {
        self.state().machine = None;
    }

    pub fn cannot_hold(&self, why: &str) {
        self.state().cannot_hold = Some(why.to_owned());
    }

    pub fn held(&self) -> Vec<Option<ResourceLimit>> {
        self.state().held.clone()
    }
}

impl ResourceGovernor for FakeGovernor {
    fn machine(&self) -> impl Future<Output = Option<MachineSize>> + Send {
        ready(self.state().machine)
    }

    fn hold_to(&self, limit: Option<ResourceLimit>) -> impl Future<Output = Enforcement> + Send {
        let mut state = self.state();
        state.held.push(limit);
        let held = match (&state.cannot_hold, limit) {
            (_, None) => Enforcement::Unlimited,
            (Some(why), Some(_)) => Enforcement::Soft(why.clone()),
            (None, Some(_)) => Enforcement::Enforced,
        };
        ready(held)
    }
}
