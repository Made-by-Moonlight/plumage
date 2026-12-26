use std::collections::VecDeque;
use std::ffi::OsString;
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use plumage_client_app::{Sandbox, SandboxError, SandboxPolicy, Wrapped};

#[derive(Debug, Default)]
struct World {
    failures: VecDeque<SandboxError>,
    confined: Vec<SandboxPolicy>,
}

#[derive(Debug, Clone, Default)]
pub struct FakeSandbox(Arc<Mutex<World>>);

impl FakeSandbox {
    pub fn new() -> Self {
        Self::default()
    }

    fn world(&self) -> MutexGuard<'_, World> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn fail_next(&self, error: SandboxError) {
        self.world().failures.push_back(error);
    }

    pub fn confined(&self) -> Vec<SandboxPolicy> {
        self.world().confined.clone()
    }
}

impl Sandbox for FakeSandbox {
    fn confine(&self, policy: &SandboxPolicy) -> Result<(), SandboxError> {
        let mut world = self.world();
        if let Some(error) = world.failures.pop_front() {
            return Err(error);
        }
        world.confined.push(policy.clone());
        Ok(())
    }

    fn wrap(
        &self,
        policy: &SandboxPolicy,
        program: &Path,
        arguments: &[OsString],
    ) -> Result<Wrapped, SandboxError> {
        self.confine(policy)?;
        Ok(Wrapped {
            program: program.to_path_buf(),
            arguments: arguments.to_vec(),
        })
    }
}
