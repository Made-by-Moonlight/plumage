use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use plumage_client_app::{
    CheckEnd, CheckOrder, CheckOutcome, CheckRunner, Clock as _, ProgramFinder, RunCheckError,
    SessionWitness, Toolchain,
};

use crate::workspace_contract::Hands as _;
use crate::{FakeClock, FakeHarnesses, FakeWorkspaces};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FakeCheck {
    Ends(CheckEnd, Vec<u8>),
    Expects(&'static str, &'static str),
    Takes(Duration),
}

#[derive(Debug, Default)]
struct World {
    checks: HashMap<String, FakeCheck>,
    failures: VecDeque<RunCheckError>,
    ran: Vec<CheckOrder>,
}

#[derive(Debug, Clone, Default)]
pub struct FakeChecks {
    clock: FakeClock,
    files: FakeWorkspaces,
    harnesses: FakeHarnesses,
    world: Arc<Mutex<World>>,
}

impl FakeChecks {
    pub fn looking_at(clock: &FakeClock, files: &FakeWorkspaces, on: &FakeHarnesses) -> Self {
        Self {
            clock: clock.clone(),
            files: files.clone(),
            harnesses: on.clone(),
            world: Arc::default(),
        }
    }

    fn world(&self) -> MutexGuard<'_, World> {
        self.world.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn on(&self, command: &str, check: FakeCheck) {
        self.world().checks.insert(command.to_owned(), check);
    }

    pub fn fail_next(&self, error: RunCheckError) {
        self.world().failures.push_back(error);
    }

    pub fn ran(&self) -> Vec<CheckOrder> {
        self.world().ran.clone()
    }
}

fn outcome(end: CheckEnd, printed: &[u8]) -> CheckOutcome {
    CheckOutcome {
        end,
        printed: printed.to_vec(),
    }
}

const PROGRAMS: [&str; 4] = ["just", "cargo", "mise", "flutter"];

#[derive(Debug)]
struct FakePrograms;

impl ProgramFinder for FakePrograms {
    fn finds(&self, program: &str) -> bool {
        PROGRAMS.contains(&program)
    }
}

impl CheckRunner for FakeChecks {
    fn programs(&self, _toolchain: &Toolchain) -> Arc<dyn ProgramFinder> {
        Arc::new(FakePrograms)
    }

    async fn run(
        &self,
        order: &CheckOrder,
        witness: Arc<dyn SessionWitness>,
    ) -> Result<CheckOutcome, RunCheckError> {
        if !order.folder.is_absolute() {
            return Err(RunCheckError::BadFolder(order.folder.clone()));
        }
        let check = {
            let mut world = self.world();
            if let Some(error) = world.failures.pop_front() {
                return Err(error);
            }
            world.checks.get(order.command.as_str()).cloned()
        };
        let process = self
            .harnesses
            .start_process(&*witness)
            .map_err(RunCheckError::NotRecorded)?;
        self.world().ran.push(order.clone());
        let ended = match check {
            None => outcome(CheckEnd::Exited(0), b""),
            Some(FakeCheck::Ends(end, printed)) => outcome(end, &printed),
            Some(FakeCheck::Expects(file, text)) => {
                let found = self.files.read(&order.folder, file);
                if found.as_deref() == Some(text) {
                    outcome(CheckEnd::Exited(0), b"as expected")
                } else {
                    let why = format!("{file} must say {text}");
                    outcome(CheckEnd::Exited(1), why.as_bytes())
                }
            }
            Some(FakeCheck::Takes(time)) if time <= order.limit => {
                self.clock.sleep(time).await;
                outcome(CheckEnd::Exited(0), b"")
            }
            Some(FakeCheck::Takes(_)) => {
                self.clock.sleep(order.limit).await;
                outcome(CheckEnd::TimedOut, b"")
            }
        };
        process.exit();
        Ok(ended)
    }
}
