use std::collections::VecDeque;
use std::future::ready;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use plumage_client_app::{Program, ServiceError, ServiceManager, ServiceState};

use crate::{FakeBoardApi, FakeRoostControl};

#[derive(Debug)]
struct State {
    states: Vec<(Program, ServiceState)>,
    refusals: VecDeque<ServiceError>,
    orders: Vec<(&'static str, Program)>,
    broken: Vec<Program>,
}

#[derive(Debug, Clone)]
pub struct FakeServices {
    state: Arc<Mutex<State>>,
    roost: FakeRoostControl,
    board: FakeBoardApi,
}

impl FakeServices {
    pub fn running(roost: &FakeRoostControl, board: &FakeBoardApi) -> Self {
        let all = [Program::Server, Program::Roost, Program::Icon];
        Self {
            state: Arc::new(Mutex::new(State {
                states: all.map(|program| (program, ServiceState::Running)).into(),
                refusals: VecDeque::new(),
                orders: Vec::new(),
                broken: Vec::new(),
            })),
            roost: roost.clone(),
            board: board.clone(),
        }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn set(&self, program: Program, now: ServiceState) {
        let mut state = self.lock();
        state.states.retain(|(known, _)| *known != program);
        state.states.push((program, now));
    }

    pub fn refuse_next(&self, error: ServiceError) {
        self.lock().refusals.push_back(error);
    }

    pub fn break_down(&self, program: Program, broken: bool) {
        let mut state = self.lock();
        state.broken.retain(|known| *known != program);
        if broken {
            state.broken.push(program);
        }
    }

    pub fn orders(&self) -> Vec<(&'static str, Program)> {
        self.lock().orders.clone()
    }

    fn state_of(&self, program: Program) -> ServiceState {
        let state = self.lock();
        let mut states = state.states.iter();
        let known = states.find(|(known, _)| *known == program);
        known.map_or(ServiceState::NotInstalled, |(_, state)| *state)
    }

    fn order(&self, order: &'static str, program: Program) -> Result<(), ServiceError> {
        let mut state = self.lock();
        state.orders.push((order, program));
        state.refusals.pop_front().map_or(Ok(()), Err)
    }

    fn start_now(&self, program: Program) -> Result<(), ServiceError> {
        self.order("start", program)?;
        self.set(program, ServiceState::Running);
        if self.lock().broken.contains(&program) {
            return Ok(());
        }
        match program {
            Program::Server => self.board.go_offline(false),
            Program::Roost => self.roost.come_back(),
            Program::Icon => {}
        }
        Ok(())
    }

    fn restart_now(&self, program: Program) -> Result<(), ServiceError> {
        self.order("restart", program)?;
        self.set(program, ServiceState::Running);
        Ok(())
    }

    fn stop_now(&self, program: Program) -> Result<(), ServiceError> {
        self.order("stop", program)?;
        self.set(program, ServiceState::Stopped);
        match program {
            Program::Server => self.board.go_offline(true),
            Program::Roost => self.roost.leave(),
            Program::Icon => {}
        }
        Ok(())
    }
}

impl ServiceManager for FakeServices {
    fn state(&self, program: Program) -> impl Future<Output = Result<ServiceState, ServiceError>> {
        ready(Ok(self.state_of(program)))
    }

    fn start(&self, program: Program) -> impl Future<Output = Result<(), ServiceError>> {
        ready(self.start_now(program))
    }

    fn stop(&self, program: Program) -> impl Future<Output = Result<(), ServiceError>> {
        ready(self.stop_now(program))
    }

    fn restart(&self, program: Program) -> impl Future<Output = Result<(), ServiceError>> {
        ready(self.restart_now(program))
    }
}
