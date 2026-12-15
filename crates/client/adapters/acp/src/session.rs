use std::collections::{BTreeSet, VecDeque};
use std::path::Path;
use std::process::Stdio;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use plumage_client_app::{
    HarnessEvent, HarnessSession, Harnesses, KnownProcess, PromptError, SessionId, SessionLaunch,
    SessionTrace, SessionWitness, StartSessionError, StopSessionError, TurnEnd,
};
use plumage_kernel::{Fault, UnixMillis};
use serde_json::{Value, json};
use tokio::io::{AsyncRead, AsyncReadExt};
use tokio::process::{Child, Command};
use tokio::sync::Notify;
use tokio::task::JoinSet;
use tokio::time::{interval, sleep, timeout};

use crate::connection::{Answer, Connection, TurnRefused, read_messages, write_messages};
use crate::permission::Gatekeeper;
use crate::process::{Marker, ProcessTree, Survivors};
use crate::wire::{self, Capabilities, Choice, WireError};

const LAST_WORDS: usize = 4096;
const TIME_TO_DRAIN: Duration = Duration::from_millis(500);
const LOOK_EVERY: Duration = Duration::from_secs(1);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    pub start_up_call: Duration,
    pub close: Duration,
    pub before_kill: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            start_up_call: Duration::from_secs(60),
            close: Duration::from_secs(5),
            before_kill: Duration::from_secs(3),
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct AcpHarnesses {
    limits: Limits,
}

impl AcpHarnesses {
    pub fn new(limits: Limits) -> Self {
        Self { limits }
    }
}

#[derive(Debug)]
struct Leash(Arc<ProcessTree>);

impl Drop for Leash {
    fn drop(&mut self) {
        drop(self.0.kill());
    }
}

#[derive(Debug)]
struct Harness {
    leash: Leash,
    connection: Arc<Connection>,
    last_words: Arc<Tail>,
    _tasks: JoinSet<()>,
}

#[derive(Debug, Default)]
struct Tail {
    bytes: Mutex<VecDeque<u8>>,
    ended: Notify,
}

impl Tail {
    async fn keep(&self, mut output: impl AsyncRead + Unpin) {
        let mut chunk = [0; 1024];
        while let Ok(read @ 1..) = output.read(&mut chunk).await {
            let mut bytes = self.bytes.lock().unwrap_or_else(PoisonError::into_inner);
            bytes.extend(chunk.iter().take(read));
            let excess = bytes.len().saturating_sub(LAST_WORDS);
            bytes.drain(..excess);
        }
        self.ended.notify_one();
    }

    async fn read(&self) -> String {
        drop(timeout(TIME_TO_DRAIN, self.ended.notified()).await);
        let mut bytes = self.bytes.lock().unwrap_or_else(PoisonError::into_inner);
        String::from_utf8_lossy(bytes.make_contiguous())
            .trim()
            .to_owned()
    }
}

#[derive(Debug, thiserror::Error)]
#[error("the harness started without its input, output or process number")]
struct IncompleteChild;

impl Harness {
    fn launch(
        launch: &SessionLaunch,
        witness: Arc<dyn SessionWitness>,
    ) -> Result<Self, StartSessionError> {
        let cannot = |source| StartSessionError::CannotLaunch {
            command: launch.harness.command.clone(),
            source,
        };
        let marker = Marker::unique();
        witness
            .starting(marker.recorded())
            .map_err(StartSessionError::NotRecorded)?;
        let mut child = Command::new(&launch.harness.command)
            .args(&launch.harness.args)
            .current_dir(&launch.workspace)
            .env(marker.name(), Marker::VALUE)
            .process_group(0)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .map_err(|error| cannot(Fault::new(error)))?;
        let root = child
            .id()
            .ok_or_else(|| cannot(Fault::new(IncompleteChild)))?;
        let leash = Leash(Arc::new(ProcessTree::new(root, marker)));
        leash.0.look().map_err(|error| cannot(Fault::new(error)))?;
        let known = leash.0.known();
        witness
            .running(&Vec::from_iter(known.iter().copied()))
            .map_err(StartSessionError::NotRecorded)?;
        let (Some(input), Some(output), Some(errors)) =
            (child.stdin.take(), child.stdout.take(), child.stderr.take())
        else {
            return Err(cannot(Fault::new(IncompleteChild)));
        };

        let (connection, sending) = Connection::new(Gatekeeper::new(launch));
        let last_words = Arc::new(Tail::default());
        let mut tasks = JoinSet::new();
        tasks.spawn(read_messages(Arc::clone(&connection), output));
        tasks.spawn(write_messages(Arc::clone(&connection), sending, input));
        tasks.spawn({
            let last_words = Arc::clone(&last_words);
            async move { last_words.keep(errors).await }
        });
        tasks.spawn(close_on_exit(Arc::clone(&connection), child));
        tasks.spawn(keep_looking(
            Arc::clone(&leash.0),
            Arc::clone(&connection),
            witness,
            known,
        ));
        Ok(Self {
            leash,
            connection,
            last_words,
            _tasks: tasks,
        })
    }

    async fn start_up_call(
        &self,
        method: &str,
        params: &Value,
        limit: Duration,
    ) -> Result<Answer, StartSessionError> {
        let Some(answer) = self.connection.call(method, params) else {
            return Err(self.exited().await);
        };
        match timeout(limit, answer).await {
            Ok(Ok(answer)) => Ok(answer),
            Ok(Err(_)) => Err(self.exited().await),
            Err(_) => Err(StartSessionError::TimedOut),
        }
    }

    async fn choose(
        &self,
        choice: Option<Choice>,
        limit: Duration,
    ) -> Result<Option<String>, StartSessionError> {
        let Some(choice) = choice else {
            return Ok(Some("the harness offers no choice".to_owned()));
        };
        match self
            .start_up_call(choice.method, &choice.params, limit)
            .await?
        {
            Ok(_) => Ok(None),
            Err(error) => Ok(Some(error.message)),
        }
    }

    async fn exited(&self) -> StartSessionError {
        StartSessionError::Exited {
            last_words: self.last_words.read().await,
        }
    }

    async fn end(&self, grace: Duration) -> Result<(), StopSessionError> {
        let tree = Arc::clone(&self.leash.0);
        let ended = tokio::task::spawn_blocking(move || tree.end(grace)).await;
        self.connection.close();
        let ended = match ended {
            Ok(ended) => ended,
            Err(_) => self.leash.0.kill(),
        };
        ended.map_err(|Survivors(pids)| StopSessionError::StillRunning(pids))
    }
}

async fn close_on_exit(connection: Arc<Connection>, mut child: Child) {
    drop(child.wait().await);
    sleep(TIME_TO_DRAIN).await;
    connection.close();
}

async fn keep_looking(
    tree: Arc<ProcessTree>,
    connection: Arc<Connection>,
    witness: Arc<dyn SessionWitness>,
    mut written: BTreeSet<KnownProcess>,
) {
    let mut ticks = interval(LOOK_EVERY);
    loop {
        ticks.tick().await;
        let (tree, witness) = (Arc::clone(&tree), Arc::clone(&witness));
        let before = std::mem::take(&mut written);
        let looked = tokio::task::spawn_blocking(move || {
            drop(tree.look_without_marks());
            let known = tree.known();
            let recorded = known == before
                || witness
                    .running(&Vec::from_iter(known.iter().copied()))
                    .is_ok();
            if !recorded {
                drop(tree.kill());
            }
            recorded.then_some(known)
        });
        match looked.await {
            Ok(Some(known)) => written = known,
            Ok(None) | Err(_) => return connection.close(),
        }
    }
}

#[derive(Debug)]
pub struct AcpSession {
    id: SessionId,
    harness: Harness,
    can_close: bool,
    before_first_prompt: Mutex<Option<String>>,
    limits: Limits,
}

impl AcpSession {
    fn params(&self) -> Value {
        json!({ "sessionId": self.id.as_str() })
    }

    fn unsent_instructions(&self) -> std::sync::MutexGuard<'_, Option<String>> {
        self.before_first_prompt
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }
}

fn workspace_of(launch: &SessionLaunch) -> Result<&str, StartSessionError> {
    let workspace: &Path = &launch.workspace;
    workspace
        .to_str()
        .filter(|_| workspace.is_absolute() && workspace.is_dir())
        .ok_or_else(|| StartSessionError::BadWorkspace(launch.workspace.clone()))
}

fn misbehaved(error: WireError) -> StartSessionError {
    StartSessionError::Misbehaved(Fault::new(error))
}

fn refused(error: wire::RpcError) -> StartSessionError {
    if error.is_login_required() {
        StartSessionError::LoginRequired
    } else {
        StartSessionError::Refused(error.message)
    }
}

impl Harnesses for AcpHarnesses {
    type Session = AcpSession;

    async fn start(
        &self,
        launch: &SessionLaunch,
        witness: Arc<dyn SessionWitness>,
    ) -> Result<AcpSession, StartSessionError> {
        let workspace = workspace_of(launch)?;
        let limit = self.limits.start_up_call;
        let harness = Harness::launch(launch, witness)?;
        let initialized = harness
            .start_up_call("initialize", &wire::initialize_params(), limit)
            .await?
            .map_err(refused)?;
        let capabilities = Capabilities::read(&initialized).map_err(misbehaved)?;
        if let Some(session) = &launch.resume {
            if !capabilities.resume {
                return Err(StartSessionError::CannotResume);
            }
            harness.connection.belongs_to(session.as_str());
        }

        let opening = wire::opening(launch, workspace, capabilities);
        let opened = harness
            .start_up_call(opening.method, &opening.params, limit)
            .await?
            .map_err(refused)?;
        let id = match &launch.resume {
            Some(session) => session.clone(),
            None => SessionId::new(
                wire::text(&opened, "sessionId")
                    .ok_or_else(|| misbehaved(WireError::NoSessionId(opening.method)))?,
            ),
        };
        harness.connection.belongs_to(id.as_str());

        if let Some(model) = &launch.model {
            let choice = wire::model_choice(&opened, &id, model);
            if let Some(reason) = harness.choose(choice, limit).await? {
                let model = model.clone();
                return Err(StartSessionError::ModelRefused { model, reason });
            }
        }
        if let Some(mode) = launch.mode.as_ref().or(launch.harness.mode.as_ref()) {
            let choice = wire::mode_choice(&opened, &id, mode);
            if let Some(reason) = harness.choose(choice, limit).await? {
                let mode = mode.clone();
                return Err(StartSessionError::ModeRefused { mode, reason });
            }
        }
        Ok(AcpSession {
            id,
            harness,
            can_close: capabilities.close,
            before_first_prompt: Mutex::new(opening.before_first_prompt),
            limits: self.limits,
        })
    }

    async fn end_traced(&self, trace: &SessionTrace) -> Result<(), StopSessionError> {
        let (trace, grace) = (trace.clone(), self.limits.before_kill);
        let ended = tokio::task::spawn_blocking(move || {
            ProcessTree::traced(&trace)
                .map_err(|blind| StopSessionError::CannotLook(Fault::new(blind)))?
                .end(grace)
                .map_err(|Survivors(pids)| StopSessionError::StillRunning(pids))
        });
        match ended.await {
            Ok(ended) => ended,
            Err(stopped) => Err(StopSessionError::CannotLook(Fault::new(stopped))),
        }
    }
}

impl HarnessSession for AcpSession {
    fn id(&self) -> &SessionId {
        &self.id
    }

    async fn prompt(&self, text: &str) -> Result<TurnEnd, PromptError> {
        let mut params = self.params();
        let instructions = self.unsent_instructions().clone();
        let text = instructions.map_or_else(
            || text.to_owned(),
            |instructions| format!("{instructions}\n\n{text}"),
        );
        if let Some(params) = params.as_object_mut() {
            params.insert(
                "prompt".to_owned(),
                json!([{ "type": "text", "text": text }]),
            );
        }
        let answer =
            self.harness
                .connection
                .start_turn(&params)
                .map_err(|refused| match refused {
                    TurnRefused::Busy => PromptError::TurnInProgress,
                    TurnRefused::Closed => PromptError::HarnessGone,
                })?;
        let result = match answer.await {
            Ok(Ok(result)) => result,
            Ok(Err(error)) => return Err(PromptError::Failed(error.message)),
            Err(_) => return Err(PromptError::HarnessGone),
        };
        *self.unsent_instructions() = None;
        wire::turn_end(&result).map_err(|error| PromptError::Misbehaved(Fault::new(error)))
    }

    async fn next_event(&self) -> Option<HarnessEvent> {
        self.harness.connection.next_event().await
    }

    fn last_activity(&self) -> UnixMillis {
        self.harness.connection.last_activity()
    }

    fn cancel(&self) {
        self.harness.connection.cancel_turn(&self.params());
    }

    async fn stop(&self) -> Result<(), StopSessionError> {
        self.cancel();
        if self.can_close
            && let Some(answer) = self
                .harness
                .connection
                .call("session/close", &self.params())
        {
            drop(timeout(self.limits.close, answer).await);
        }
        self.stop_now().await
    }

    async fn stop_now(&self) -> Result<(), StopSessionError> {
        self.harness.end(self.limits.before_kill).await
    }
}
