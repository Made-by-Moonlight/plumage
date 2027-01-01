use std::collections::{HashMap, HashSet, VecDeque};
use std::future::{Future, poll_fn, ready};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::task::{Poll, Waker};

use std::time::Duration;

use plumage_client_app::{
    AgentCall, Clock as _, HarnessDefinition, HarnessEvent, HarnessMissing, HarnessSession,
    Harnesses, KnownProcess, LoginNeeded, PromptError, Sandbox as _, SandboxPolicy,
    SaveRecordError, SessionId, SessionLaunch, SessionMarker, SessionTrace, SessionWitness,
    StartSessionError, StopSessionError, Toolchain, TurnEnd,
};
use plumage_kernel::{TokenUsage, UnixMillis};

use crate::workspace_contract::Hands as _;
use crate::{FakeClock, FakeDoor, FakeSandbox, FakeWorkspaces};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FakeStep {
    Call(AgentCall),
    Event(HarnessEvent),
    Wait(Duration),
    Write(&'static str, &'static str),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FakeAgent {
    pub steps: Vec<FakeStep>,
    pub ending: FakeEnding,
}

#[derive(Debug, Clone, Default)]
struct Tools {
    door: FakeDoor,
    files: FakeWorkspaces,
}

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
    LoggedOut,
    UsageLimit(String),
    Exits,
}

pub fn login_needed() -> LoginNeeded {
    LoginNeeded {
        harness: "fake".to_owned(),
        login: "log in to fake".to_owned(),
    }
}

#[derive(Debug, Default)]
struct World {
    clock: FakeClock,
    tools: Tools,
    agents: VecDeque<FakeAgent>,
    every_agent: Option<FakeAgent>,
    outlives_the_roost: bool,
    sessions: Vec<(SessionTrace, Arc<Mutex<State>>)>,
    turns: HashMap<String, FakeTurn>,
    start_failures: VecDeque<StartSessionError>,
    missing: bool,
    installed: Option<Vec<String>>,
    logged_out: Vec<String>,
    only_in: Option<PathBuf>,
    stop_failures: VecDeque<StopSessionError>,
    start_takes: Duration,
    stop_takes: Duration,
    launches: Vec<SessionLaunch>,
    prompts: Vec<String>,
    answers: Vec<String>,
    known: HashSet<SessionId>,
    usage: Option<TokenUsage>,
    sandbox: Option<FakeSandbox>,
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

    pub fn with_tools(clock: &FakeClock, door: &FakeDoor, files: &FakeWorkspaces) -> Self {
        let world = World {
            clock: clock.clone(),
            tools: Tools {
                door: door.clone(),
                files: files.clone(),
            },
            ..World::default()
        };
        Self(Arc::new(Mutex::new(world)))
    }

    pub fn confined_by(&self, sandbox: &FakeSandbox) {
        lock(&self.0).sandbox = Some(sandbox.clone());
    }

    pub fn reports_usage(&self, usage: TokenUsage) {
        lock(&self.0).usage = Some(usage);
    }

    pub fn set_now(&self, now: UnixMillis) {
        let clock = lock(&self.0).clock.clone();
        clock.set(now);
    }

    pub fn next_agent(&self, agent: FakeAgent) {
        lock(&self.0).agents.push_back(agent);
    }

    pub fn every_agent(&self, agent: FakeAgent) {
        lock(&self.0).every_agent = Some(agent);
    }

    pub fn outlive_the_roost(&self) {
        lock(&self.0).outlives_the_roost = true;
    }

    pub fn on_prompt(&self, text: &str, turn: FakeTurn) {
        lock(&self.0).turns.insert(text.to_owned(), turn);
    }

    pub fn start_after(&self, delay: Duration) {
        lock(&self.0).start_takes = delay;
    }

    pub fn stop_after(&self, delay: Duration) {
        lock(&self.0).stop_takes = delay;
    }

    pub fn set_missing(&self, missing: bool) {
        lock(&self.0).missing = missing;
    }

    pub fn install_only(&self, names: &[&str]) {
        lock(&self.0).installed = Some(names.iter().map(|name| (*name).to_owned()).collect());
    }

    pub fn log_out_of(&self, names: &[&str]) {
        lock(&self.0).logged_out = names.iter().map(|name| (*name).to_owned()).collect();
    }

    pub fn install_only_in(&self, folder: &Path) {
        lock(&self.0).only_in = Some(folder.to_owned());
    }

    fn find(
        &self,
        harness: &HarnessDefinition,
        toolchain: &Toolchain,
    ) -> Result<(), HarnessMissing> {
        let world = lock(&self.0);
        let elsewhere = world
            .only_in
            .as_ref()
            .is_some_and(|folder| !toolchain.folders().contains(folder));
        let uninstalled = world
            .installed
            .as_ref()
            .is_some_and(|names| !names.contains(&harness.name));
        if world.missing || elsewhere || uninstalled {
            Err(HarnessMissing {
                harness: harness.name.clone(),
                install: harness.install.clone(),
            })
        } else {
            Ok(())
        }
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

    pub fn answers(&self) -> Vec<String> {
        lock(&self.0).answers.clone()
    }

    pub fn running(&self) -> usize {
        let sessions = lock(&self.0).sessions.clone();
        sessions
            .iter()
            .filter(|(_, state)| lock(state).running)
            .count()
    }

    fn start_now(
        &self,
        launch: &SessionLaunch,
        witness: &dyn SessionWitness,
    ) -> Result<FakeSession, StartSessionError> {
        self.find(&launch.harness, &launch.toolchain)
            .map_err(StartSessionError::Missing)?;
        let mut world = lock(&self.0);
        world.launches.push(launch.clone());
        if let Some(sandbox) = &world.sandbox {
            let policy = SandboxPolicy {
                workspace: launch.workspace.clone(),
                build_output: Vec::new(),
                harness_login: Vec::new(),
                tools: launch.toolchain.folders().to_vec(),
                changing_tools: Vec::new(),
                mirrors: Vec::new(),
            };
            sandbox
                .confine(&policy)
                .map_err(StartSessionError::LimitNotApplied)?;
        }
        if let Some(error) = world.start_failures.pop_front() {
            return Err(error);
        }
        if world.logged_out.contains(&launch.harness.name) {
            return Err(StartSessionError::LoginRequired(LoginNeeded {
                harness: launch.harness.name.clone(),
                login: format!("log in to {}", launch.harness.name),
            }));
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
        drop(world);
        let process = self
            .start_process(witness)
            .map_err(StartSessionError::NotRecorded)?;
        Ok(FakeSession {
            id,
            launch: launch.clone(),
            world: Arc::clone(&self.0),
            process,
        })
    }

    pub(crate) fn start_process(
        &self,
        witness: &dyn SessionWitness,
    ) -> Result<FakeProcess, SaveRecordError> {
        let (number, last_activity) = {
            let world = lock(&self.0);
            let number = u32::try_from(world.sessions.len()).unwrap_or(u32::MAX);
            (number, world.clock.now())
        };
        let trace = SessionTrace {
            marker: SessionMarker::new(format!("FAKE_SESSION_{number}")),
            processes: vec![KnownProcess {
                id: 5_000_000 + number,
                started: u64::from(number),
            }],
        };
        witness.starting(&trace.marker)?;
        let state = Arc::new(Mutex::new(State {
            running: true,
            in_turn: false,
            cancelled: false,
            events: VecDeque::new(),
            last_activity,
            wakers: Vec::new(),
        }));
        lock(&self.0)
            .sessions
            .push((trace.clone(), Arc::clone(&state)));
        let process = FakeProcess {
            world: Arc::clone(&self.0),
            state,
        };
        witness.running(&trace.processes)?;
        Ok(process)
    }

    fn end_traced_now(&self, trace: &SessionTrace) -> Result<(), StopSessionError> {
        let mut world = lock(&self.0);
        if let Some(error) = world.stop_failures.pop_front() {
            return Err(error);
        }
        let sessions = world.sessions.clone();
        drop(world);
        for (known, state) in sessions {
            let same_process = known
                .processes
                .iter()
                .any(|process| trace.processes.contains(process));
            if known.marker == trace.marker || same_process {
                lock(&state).exit();
            }
        }
        Ok(())
    }
}

impl Harnesses for FakeHarnesses {
    type Session = FakeSession;

    fn look_for(
        &self,
        harness: &HarnessDefinition,
        toolchain: &Toolchain,
    ) -> Result<(), HarnessMissing> {
        self.find(harness, toolchain)
    }

    async fn start(
        &self,
        launch: &SessionLaunch,
        witness: Arc<dyn SessionWitness>,
    ) -> Result<FakeSession, StartSessionError> {
        let started = self.start_now(launch, &*witness);
        let (clock, delay) = {
            let world = lock(&self.0);
            (world.clock.clone(), world.start_takes)
        };
        clock.sleep(delay).await;
        started
    }

    async fn end_traced(&self, trace: &SessionTrace) -> Result<(), StopSessionError> {
        let (clock, delay) = {
            let world = lock(&self.0);
            (world.clock.clone(), world.stop_takes)
        };
        clock.sleep(delay).await;
        self.end_traced_now(trace)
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
    fn exit(&mut self) {
        self.running = false;
        self.wake();
    }

    fn wake(&mut self) {
        for waker in self.wakers.drain(..) {
            waker.wake();
        }
    }
}

#[derive(Debug)]
pub struct FakeSession {
    id: SessionId,
    launch: SessionLaunch,
    world: Arc<Mutex<World>>,
    process: FakeProcess,
}

#[derive(Debug)]
pub(crate) struct FakeProcess {
    world: Arc<Mutex<World>>,
    state: Arc<Mutex<State>>,
}

impl FakeProcess {
    pub(crate) fn exit(&self) {
        lock(&self.state).exit();
    }
}

impl FakeSession {
    fn exit(&self) {
        self.process.exit();
    }

    async fn act(&self, agent: FakeAgent) -> FakeEnding {
        let (clock, tools) = {
            let world = lock(&self.world);
            (world.clock.clone(), world.tools.clone())
        };
        for step in agent.steps {
            match step {
                FakeStep::Call(call) => {
                    if let Some(server) = self.launch.mcp_servers.first()
                        && let Some(answer) = tools.door.call(server, call).await
                    {
                        lock(&self.world).answers.push(answer.text);
                    }
                }
                FakeStep::Event(event) => {
                    let mut state = lock(&self.process.state);
                    state.events.push_back(event);
                    state.wake();
                }
                FakeStep::Wait(duration) => {
                    clock.sleep(duration).await;
                    continue;
                }
                FakeStep::Write(file, text) => {
                    tools.files.write(&self.launch.workspace, file, text);
                }
            }
            lock(&self.process.state).last_activity = clock.now();
        }
        agent.ending
    }

    fn next_agent(&self) -> Option<FakeAgent> {
        let mut world = lock(&self.world);
        let next = world.agents.pop_front();
        next.or_else(|| world.every_agent.clone())
    }

    fn begin(&self, text: &str) -> Result<FakeEnding, PromptError> {
        let mut state = lock(&self.process.state);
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
        state.last_activity = world.clock.now();
        drop(world);
        state.in_turn = true;
        state.cancelled = false;
        state.events.extend(turn.events);
        state.wake();
        Ok(turn.ending)
    }

    async fn until_cancelled(&self) -> Result<TurnEnd, PromptError> {
        poll_fn(|context| {
            let mut state = lock(&self.process.state);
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

impl Drop for FakeProcess {
    fn drop(&mut self) {
        if !lock(&self.world).outlives_the_roost {
            self.exit();
        }
    }
}

impl HarnessSession for FakeSession {
    fn id(&self) -> &SessionId {
        &self.id
    }

    async fn prompt(&self, text: &str) -> Result<TurnEnd, PromptError> {
        let mut ending = self.begin(text)?;
        if let Some(agent) = self.next_agent() {
            ending = self.act(agent).await;
        }
        let end = match ending {
            FakeEnding::Ends(end) => Ok(end),
            FakeEnding::Fails(reason) => Err(PromptError::Failed(reason)),
            FakeEnding::LoggedOut => Err(PromptError::LoginRequired(login_needed())),
            FakeEnding::UsageLimit(said) => Err(PromptError::UsageLimit(said)),
            FakeEnding::WaitsForCancel => self.until_cancelled().await,
            FakeEnding::Exits => {
                self.exit();
                Err(PromptError::HarnessGone)
            }
        };
        lock(&self.process.state).in_turn = false;
        end
    }

    fn next_event(&self) -> impl Future<Output = Option<HarnessEvent>> {
        poll_fn(|context| {
            let mut state = lock(&self.process.state);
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

    fn usage(&self) -> Option<TokenUsage> {
        lock(&self.world).usage
    }

    fn last_activity(&self) -> UnixMillis {
        lock(&self.process.state).last_activity
    }

    fn cancel(&self) {
        let mut state = lock(&self.process.state);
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
