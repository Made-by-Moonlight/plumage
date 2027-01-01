use std::ffi::OsString;
use std::path::Path;
use std::process::Stdio;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use plumage_client_app::{
    HarnessDefinition, HarnessEvent, HarnessMissing, HarnessSession, Harnesses, LoginNeeded,
    PromptError, SessionId, SessionLaunch, SessionTrace, SessionWitness, StartSessionError,
    StopSessionError, Toolchain, TurnEnd,
};
use plumage_kernel::{Fault, TokenUsage, UnixMillis};
use serde_json::{Value, json};
use tokio::process::{Child, Command};
use tokio::task::JoinSet;
use tokio::time::{sleep, timeout};

use crate::confinement::{Confinement, Launch};
use crate::connection::{Answer, Connection, TurnRefused, read_messages, write_messages};
use crate::leash::{
    IncompleteChild, LaunchError, Leash, TIME_TO_DRAIN, Tail, remove_scratch_of, with_identity,
    with_plumage, with_toolchain,
};
use crate::lookup::{Program, Programs, is_program};
use crate::permission::Gatekeeper;
use crate::process::{ProcessTree, Survivors};
use crate::wire::{self, Capabilities, Choice, WireError};

const LAST_WORDS: usize = 4096;
const BETWEEN_LOOKS_AT_THE_PROGRAM: Duration = Duration::from_secs(1);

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

#[derive(Debug, Clone)]
pub struct AcpHarnesses {
    limits: Limits,
    programs: Programs,
    confinement: Confinement,
}

impl AcpHarnesses {
    pub fn new(limits: Limits, confinement: Confinement) -> Self {
        Self {
            limits,
            programs: Programs::default(),
            confinement,
        }
    }

    #[must_use]
    pub fn with_programs(self, programs: Programs) -> Self {
        Self { programs, ..self }
    }
}

#[derive(Debug)]
struct Harness {
    leash: Leash,
    connection: Arc<Connection>,
    last_words: Arc<Tail>,
    _tasks: JoinSet<()>,
}

impl Harness {
    fn launch(
        launch: &SessionLaunch,
        program: &Path,
        confinement: &Confinement,
        witness: Arc<dyn SessionWitness>,
    ) -> Result<Self, StartSessionError> {
        let cannot = |source| StartSessionError::CannotLaunch {
            command: launch.harness.command.clone(),
            source,
        };
        let arguments: Vec<OsString> = launch.harness.args.iter().map(OsString::from).collect();
        let to_run = Launch {
            workspace: &launch.workspace,
            toolchain: &launch.toolchain,
            own_files: &launch.harness.own_files,
            login_files: &launch.harness.login_files,
            login_env: &launch.harness.login_env,
            login_keyring: launch.harness.login_keyring.as_ref(),
            mcp_servers: &launch.mcp_servers,
            command: launch.command.as_ref(),
            mirrors: &launch.mirrors,
            program,
            arguments: &arguments,
        };
        let configure = |command: &mut Command| {
            command
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped());
            with_toolchain(command, &launch.toolchain);
            let env = &launch.harness.env;
            command.envs(env.iter().map(|var| (&var.name, &var.value)));
            if launch.builds {
                let build_env = &launch.harness.build_env;
                command.envs(build_env.iter().map(|var| (&var.name, &var.value)));
            }
            with_identity(command, &launch.identity);
            if let Some(access) = &launch.command {
                with_plumage(command, &launch.toolchain, access);
            }
        };
        let (leash, mut child, lookout) = Leash::launch(confinement, &to_run, configure, witness)
            .map_err(|error| match error {
            LaunchError::Cannot(source) => cannot(source),
            LaunchError::Confined(error) => StartSessionError::LimitNotApplied(error),
            LaunchError::NotRecorded(error) => StartSessionError::NotRecorded(error),
        })?;
        let (Some(input), Some(output), Some(errors)) =
            (child.stdin.take(), child.stdout.take(), child.stderr.take())
        else {
            return Err(cannot(Fault::new(IncompleteChild)));
        };

        let (connection, sending) = Connection::new(Gatekeeper::new(launch));
        let last_words = Arc::new(Tail::of(LAST_WORDS));
        let mut tasks = JoinSet::new();
        tasks.spawn(read_messages(Arc::clone(&connection), output));
        tasks.spawn(write_messages(Arc::clone(&connection), sending, input));
        tasks.spawn({
            let last_words = Arc::clone(&last_words);
            async move { last_words.keep(errors).await }
        });
        tasks.spawn(close_on_exit(Arc::clone(&connection), child));
        tasks.spawn({
            let connection = Arc::clone(&connection);
            async move {
                lookout.keep_looking().await;
                connection.close();
            }
        });
        if program.is_absolute() {
            let (connection, program) = (Arc::clone(&connection), program.to_owned());
            tasks.spawn(async move {
                while is_program(&program) {
                    sleep(BETWEEN_LOOKS_AT_THE_PROGRAM).await;
                }
                connection.close();
            });
        }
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
            last_words: String::from_utf8_lossy(&self.last_words.read().await)
                .trim()
                .to_owned(),
        }
    }

    async fn end(&self, grace: Duration) -> Result<(), StopSessionError> {
        let ended = self.leash.end(grace).await;
        self.connection.close();
        ended
    }
}

async fn close_on_exit(connection: Arc<Connection>, mut child: Child) {
    drop(child.wait().await);
    sleep(TIME_TO_DRAIN).await;
    connection.close();
}

#[derive(Debug)]
pub struct AcpSession {
    id: SessionId,
    harness: Harness,
    login: LoginNeeded,
    can_close: bool,
    before_first_prompt: Mutex<Option<String>>,
    usage: Mutex<Option<TokenUsage>>,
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

fn refused(error: wire::RpcError, login: &LoginNeeded) -> StartSessionError {
    if error.is_login_required() {
        StartSessionError::LoginRequired(login.clone())
    } else {
        StartSessionError::Refused(error.message)
    }
}

impl Harnesses for AcpHarnesses {
    type Session = AcpSession;

    fn look_for(
        &self,
        harness: &HarnessDefinition,
        toolchain: &Toolchain,
    ) -> Result<(), HarnessMissing> {
        self.programs.find(harness, toolchain).map(drop)
    }

    async fn start(
        &self,
        launch: &SessionLaunch,
        witness: Arc<dyn SessionWitness>,
    ) -> Result<AcpSession, StartSessionError> {
        let workspace = workspace_of(launch)?;
        let limit = self.limits.start_up_call;
        let Program { command, login } = self
            .programs
            .find(&launch.harness, &launch.toolchain)
            .map_err(StartSessionError::Missing)?;
        let login = LoginNeeded {
            harness: launch.harness.name.clone(),
            login,
        };
        let harness = Harness::launch(launch, &command, &self.confinement, witness)?;
        let initialized = harness
            .start_up_call("initialize", &wire::initialize_params(), limit)
            .await?
            .map_err(|error| refused(error, &login))?;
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
            .map_err(|error| refused(error, &login))?;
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
            login,
            can_close: capabilities.close,
            before_first_prompt: Mutex::new(opening.before_first_prompt),
            usage: Mutex::new(None),
            limits: self.limits,
        })
    }

    async fn end_traced(&self, trace: &SessionTrace) -> Result<(), StopSessionError> {
        let (trace, grace) = (trace.clone(), self.limits.before_kill);
        let ended = tokio::task::spawn_blocking(move || {
            let ended = ProcessTree::traced(&trace)
                .map_err(|blind| StopSessionError::CannotLook(Fault::new(blind)))?
                .end(grace)
                .map_err(|Survivors(pids)| StopSessionError::StillRunning(pids));
            if ended.is_ok() {
                remove_scratch_of(&trace.marker);
            }
            ended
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
            Ok(Err(error)) if error.is_login_required() => {
                return Err(PromptError::LoginRequired(self.login.clone()));
            }
            Ok(Err(error)) if error.is_usage_limit() => {
                return Err(PromptError::UsageLimit(error.message));
            }
            Ok(Err(error)) => return Err(PromptError::Failed(error.message)),
            Err(_) => return Err(PromptError::HarnessGone),
        };
        *self.unsent_instructions() = None;
        if let Some(spent) = wire::turn_usage(&result) {
            let mut total = self.usage.lock().unwrap_or_else(PoisonError::into_inner);
            *total = Some(total.unwrap_or_default() + spent);
        }
        wire::turn_end(&result).map_err(|error| PromptError::Misbehaved(Fault::new(error)))
    }

    fn usage(&self) -> Option<TokenUsage> {
        *self.usage.lock().unwrap_or_else(PoisonError::into_inner)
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
