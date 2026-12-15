use std::collections::{HashMap, HashSet, VecDeque};
use std::future::{Future, poll_fn, ready};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::task::{Poll, Waker};

use plumage_client_app::{
    HarnessEvent, HarnessSession, Harnesses, PromptError, SessionId, SessionLaunch,
    StartSessionError, StopSessionError, TurnEnd,
};
use plumage_kernel::UnixMillis;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FakeTurn {
    pub events: Vec<HarnessEvent>,
    pub ending: FakeEnding,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FakeEnding {
    Ends(TurnEnd),
    WaitsForCancel,
    Fails(String),
    Exits,
}

#[derive(Debug, Default)]
struct World {
    now: Option<UnixMillis>,
    turns: HashMap<String, FakeTurn>,
    start_failures: VecDeque<StartSessionError>,
    stop_failures: VecDeque<StopSessionError>,
    launches: Vec<SessionLaunch>,
    prompts: Vec<String>,
    known: HashSet<SessionId>,
    running: usize,
}

impl World {
    fn now(&self) -> UnixMillis {
        self.now.unwrap_or(UnixMillis::new(0))
    }
}

#[derive(Debug, Clone, Default)]
pub struct FakeHarnesses(Arc<Mutex<World>>);

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl FakeHarnesses {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_now(&self, now: UnixMillis) {
        lock(&self.0).now = Some(now);
    }

    pub fn on_prompt(&self, text: &str, turn: FakeTurn) {
        lock(&self.0).turns.insert(text.to_owned(), turn);
    }

    pub fn fail_next_start(&self, error: StartSessionError) {
        lock(&self.0).start_failures.push_back(error);
    }

    pub fn fail_next_stop(&self, error: StopSessionError) {
        lock(&self.0).stop_failures.push_back(error);
    }

    pub fn launches(&self) -> Vec<SessionLaunch> {
        lock(&self.0).launches.clone()
    }

    pub fn prompts(&self) -> Vec<String> {
        lock(&self.0).prompts.clone()
    }

    pub fn running(&self) -> usize {
        lock(&self.0).running
    }

    fn start_now(&self, launch: &SessionLaunch) -> Result<FakeSession, StartSessionError> {
        let mut world = lock(&self.0);
        world.launches.push(launch.clone());
        if let Some(error) = world.start_failures.pop_front() {
            return Err(error);
        }
        let id = match &launch.resume {
            Some(id) if world.known.contains(id) => id.clone(),
            Some(_) => {
                return Err(StartSessionError::Refused(
                    "there is no such session".to_owned(),
                ));
            }
            None => SessionId::new(format!("fake-{}", world.known.len() + 1)),
        };
        world.known.insert(id.clone());
        world.running += 1;
        let last_activity = world.now();
        Ok(FakeSession {
            id,
            world: Arc::clone(&self.0),
            state: Mutex::new(State {
                running: true,
                in_turn: false,
                cancelled: false,
                events: VecDeque::new(),
                last_activity,
                wakers: Vec::new(),
            }),
        })
    }
}

impl Harnesses for FakeHarnesses {
    type Session = FakeSession;

    fn start(
        &self,
        launch: &SessionLaunch,
    ) -> impl Future<Output = Result<FakeSession, StartSessionError>> {
        ready(self.start_now(launch))
    }
}

#[derive(Debug)]
struct State {
    running: bool,
    in_turn: bool,
    cancelled: bool,
    events: VecDeque<HarnessEvent>,
    last_activity: UnixMillis,
    wakers: Vec<Waker>,
}

impl State {
    fn wake(&mut self) {
        for waker in self.wakers.drain(..) {
            waker.wake();
        }
    }
}

#[derive(Debug)]
pub struct FakeSession {
    id: SessionId,
    world: Arc<Mutex<World>>,
    state: Mutex<State>,
}

impl FakeSession {
    fn exit(&self) {
        let mut state = lock(&self.state);
        if state.running {
            state.running = false;
            lock(&self.world).running -= 1;
        }
        state.wake();
    }

    fn begin(&self, text: &str) -> Result<FakeEnding, PromptError> {
        let mut state = lock(&self.state);
        if !state.running {
            return Err(PromptError::HarnessGone);
        }
        if state.in_turn {
            return Err(PromptError::TurnInProgress);
        }
        let mut world = lock(&self.world);
        world.prompts.push(text.to_owned());
        let turn = world.turns.get(text).cloned().unwrap_or(FakeTurn {
            events: Vec::new(),
            ending: FakeEnding::Ends(TurnEnd::Finished),
        });
        state.last_activity = world.now();
        drop(world);
        state.in_turn = true;
        state.cancelled = false;
        state.events.extend(turn.events);
        state.wake();
        Ok(turn.ending)
    }

    async fn until_cancelled(&self) -> Result<TurnEnd, PromptError> {
        poll_fn(|context| {
            let mut state = lock(&self.state);
            if !state.running {
                Poll::Ready(Err(PromptError::HarnessGone))
            } else if state.cancelled {
                Poll::Ready(Ok(TurnEnd::Cancelled))
            } else {
                state.wakers.push(context.waker().clone());
                Poll::Pending
            }
        })
        .await
    }

    fn stop_once(&self) -> Result<(), StopSessionError> {
        if let Some(error) = lock(&self.world).stop_failures.pop_front() {
            return Err(error);
        }
        self.exit();
        Ok(())
    }
}

impl Drop for FakeSession {
    fn drop(&mut self) {
        self.exit();
    }
}

impl HarnessSession for FakeSession {
    fn id(&self) -> &SessionId {
        &self.id
    }

    async fn prompt(&self, text: &str) -> Result<TurnEnd, PromptError> {
        let end = match self.begin(text)? {
            FakeEnding::Ends(end) => Ok(end),
            FakeEnding::Fails(reason) => Err(PromptError::Failed(reason)),
            FakeEnding::WaitsForCancel => self.until_cancelled().await,
            FakeEnding::Exits => {
                self.exit();
                Err(PromptError::HarnessGone)
            }
        };
        lock(&self.state).in_turn = false;
        end
    }

    fn next_event(&self) -> impl Future<Output = Option<HarnessEvent>> {
        poll_fn(|context| {
            let mut state = lock(&self.state);
            if let Some(event) = state.events.pop_front() {
                Poll::Ready(Some(event))
            } else if state.running {
                state.wakers.push(context.waker().clone());
                Poll::Pending
            } else {
                Poll::Ready(None)
            }
        })
    }

    fn last_activity(&self) -> UnixMillis {
        lock(&self.state).last_activity
    }

    fn cancel(&self) {
        let mut state = lock(&self.state);
        state.cancelled = state.in_turn;
        state.wake();
    }

    fn stop(&self) -> impl Future<Output = Result<(), StopSessionError>> {
        ready(self.stop_once())
    }

    fn stop_now(&self) -> impl Future<Output = Result<(), StopSessionError>> {
        ready(self.stop_once())
    }
}
