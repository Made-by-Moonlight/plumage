use std::fmt;
use std::future::Future;
use std::path::PathBuf;
use std::sync::Arc;

use plumage_kernel::{Fault, PlumeName, TokenUsage, UnixMillis};

use crate::{GitIdentity, KeyringLogin, SandboxError, SaveRecordError, Toolchain};

/// Everything Plumage knows about one agent harness. Adding a harness means adding one of these,
/// not code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HarnessDefinition {
    pub name: String,
    pub command: String,
    pub args: Vec<String>,
    pub instructions: InstructionChannel,
    /// The mode a session starts in when the caller names none.
    pub mode: Option<String>,
    /// How this harness names tools that come from an attached MCP server. Any match will do.
    pub mcp_tools: Vec<McpToolMark>,
    /// Whether a person has seen this harness work with Plumage.
    pub tested: bool,
    /// The package in which Plumage ships the version it was tested with. It is preferred to one
    /// that a person installed.
    pub bundle: Option<String>,
    /// The shell command that puts it on a machine.
    pub install: String,
    /// The shell command that logs in to a harness that is not from [`bundle`](Self::bundle).
    pub login: String,
    /// Files and folders under the home folder that the harness keeps its settings, records and
    /// login in. A sandboxed session gets an empty copy of its own in their place, holding only
    /// the [login files](Self::login_files), so it cannot change what the person's own sessions
    /// run or read their records.
    pub own_files: Vec<String>,
    /// Files under the home folder, inside the [own files](Self::own_files), that hold the login.
    /// A session gets them in its copy, and a login it renews there is written back, so that the
    /// next session and the person find it.
    pub login_files: Vec<String>,
    /// Variables of the roost's environment that tell the harness where its login is, or hold it.
    /// A sandboxed session gets these and no other of the roost's variables besides the ones every
    /// program needs; a value that is a folder or file is copied like an own file, with the login
    /// files of the same names inside it.
    pub login_env: Vec<String>,
    /// A login the harness keeps in the desktop's keyring, which a sandboxed session gets as a
    /// file in its copy of the [own files](Self::own_files).
    pub login_keyring: Option<KeyringLogin>,
    /// Environment variables for a session that builds, so that it can commit and merge in its
    /// workspace. Sessions that judge or design do not get them.
    pub build_env: Vec<EnvVar>,
    /// Environment variables for every session, such as one that turns off notes the harness keeps
    /// between sessions: a verifier must start without what the builder learned.
    pub env: Vec<EnvVar>,
}

/// A harness is not on this machine, or not where the roost looks.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("the roost finds no {harness} on this machine; install it with `{install}`")]
pub struct HarnessMissing {
    pub harness: String,
    pub install: String,
}

/// A harness needs a person to log in to it. Plumage never sees the login itself.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error(
    "{harness} is not logged in on this machine; run `{login}` here, and then `plumage retry` to \
     go on at once"
)]
pub struct LoginNeeded {
    pub harness: String,
    pub login: String,
}

/// How a harness takes role instructions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InstructionChannel {
    /// The standard `systemPrompt` field, if the harness says it has one; otherwise the first
    /// prompt.
    SystemPrompt,
    /// `_meta.<vendor>.systemPrompt.append`.
    MetaExtension { vendor: String },
    /// Put in front of the first prompt.
    FirstPrompt,
}

/// A place in a tool call that says which MCP server the tool belongs to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct McpToolMark {
    /// JSON pointer into the tool call. Point at something the harness fills in itself: a title
    /// may be a shell command, whose text the agent chooses.
    pub at: String,
    /// What is found there. `{server}` stands for the server's name and `{tool}` for any tool
    /// name; a mark without `{server}` matches nothing.
    pub is: String,
}

/// An MCP server the harness starts for the session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct McpServer {
    pub name: String,
    pub command: String,
    pub args: Vec<String>,
    pub env: Vec<EnvVar>,
    /// Set for Plumage's own server: its tools never need the caller's permission.
    pub always_allowed: bool,
}

/// One environment variable. Its value is left out of debug output because it may be a token.
#[derive(Clone, PartialEq, Eq)]
pub struct EnvVar {
    pub name: String,
    pub value: String,
}

impl fmt::Debug for EnvVar {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("EnvVar")
            .field("name", &self.name)
            .finish_non_exhaustive()
    }
}

/// The harness's own name for a session, needed to resume it later.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SessionId(String);

impl SessionId {
    pub fn new(raw: impl Into<String>) -> Self {
        Self(raw.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// The name of an environment variable that only one session's processes carry.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SessionMarker(String);

impl SessionMarker {
    pub fn new(raw: impl Into<String>) -> Self {
        Self(raw.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// A process, told apart from a later one that was given the same number by when it started.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct KnownProcess {
    pub id: u32,
    /// In whole seconds, as the system reports it.
    pub started: u64,
}

/// What it takes to find a session's processes again once the roost that ran it is gone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionTrace {
    pub marker: SessionMarker,
    pub processes: Vec<KnownProcess>,
}

/// Writes down what a session runs, so that it can be stopped after a crash. A session whose
/// processes cannot be written down is ended.
pub trait SessionWitness: Send + Sync {
    /// Called before anything is started.
    fn starting(&self, marker: &SessionMarker) -> Result<(), SaveRecordError>;

    /// Called with everything the session runs, as soon as that is known and whenever it changes.
    fn running(&self, processes: &[KnownProcess]) -> Result<(), SaveRecordError>;
}

/// Writes nothing down, for a session nobody will clean up after.
impl SessionWitness for () {
    fn starting(&self, _marker: &SessionMarker) -> Result<(), SaveRecordError> {
        Ok(())
    }

    fn running(&self, _processes: &[KnownProcess]) -> Result<(), SaveRecordError> {
        Ok(())
    }
}

/// What a session needs to start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionLaunch {
    pub harness: HarnessDefinition,
    /// The absolute directory the harness runs and works in.
    pub workspace: PathBuf,
    pub mcp_servers: Vec<McpServer>,
    /// Role instructions. Empty for none.
    pub instructions: String,
    pub model: Option<String>,
    /// Takes the place of the harness's default mode.
    pub mode: Option<String>,
    pub permissions: PermissionPolicy,
    /// Continue this session instead of starting a new one.
    pub resume: Option<SessionId>,
    /// Put in front of the `PATH` the harness and its commands get.
    pub toolchain: Toolchain,
    /// Whether the session builds, and so commits in its workspace.
    pub builds: bool,
    /// What the harness's commits carry, as `GIT_AUTHOR_*` and `GIT_COMMITTER_*`.
    pub identity: GitIdentity,
    /// Lets the session run the `plumage` command against its own roost. `None` for a session
    /// that only works through its tools.
    pub command: Option<CommandAccess>,
    /// Git mirrors a sandboxed session may read and not write: the folders its workspace fetches
    /// from. Only the roost chooses them, as no file in the workspace may.
    pub mirrors: Vec<PathBuf>,
}

/// Where a roost's own `plumage` command is, and the server and home it runs against.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlumageCommand {
    /// The folder that holds the `plumage` program, put first on a session's `PATH`.
    pub folder: PathBuf,
    pub server: String,
    pub home: PathBuf,
    /// The roost's own socket, which the command talks to. Of the roost's folder, a sandboxed
    /// session can reach only this.
    pub socket: PathBuf,
}

/// The variable that names the plume a `plumage` command acts as, in a designer's session.
pub const DESIGNER_VARIABLE: &str = "PLUMAGE_DESIGNER";
/// The variable that names the person a designer's `plumage` command acts for.
pub const ASKED_BY_VARIABLE: &str = "PLUMAGE_ASKED_BY";
/// The variable that names the roost's server for the `plumage` command.
pub const SERVER_VARIABLE: &str = "PLUMAGE_SERVER";
/// The variable that names the roost's folder for the `plumage` command.
pub const HOME_VARIABLE: &str = "PLUMAGE_HOME";
/// The variable that tells the relay, Plumage's MCP server, which socket reaches its roost. A
/// sandboxed session can write to that socket and to no other value of a server's variables.
pub const RELAY_SOCKET_VARIABLE: &str = "PLUMAGE_RELAY_SOCKET";

/// What a designer's session gets to run `plumage` as itself, for the person it answers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandAccess {
    pub command: PlumageCommand,
    /// Whose name the command records the changes under.
    pub designer: PlumeName,
    /// The person whose message the session answers. `None` if no person wrote.
    pub asked_by: Option<PlumeName>,
}

impl CommandAccess {
    /// The variables the session gets, besides the folder in front of `PATH`.
    pub fn variables(&self) -> Vec<(&'static str, String)> {
        let mut variables = vec![
            (SERVER_VARIABLE, self.command.server.clone()),
            (
                HOME_VARIABLE,
                self.command.home.to_string_lossy().into_owned(),
            ),
            (DESIGNER_VARIABLE, self.designer.as_str().to_owned()),
        ];
        if let Some(person) = &self.asked_by {
            variables.push((ASKED_BY_VARIABLE, person.as_str().to_owned()));
        }
        variables
    }
}

/// What to answer when a harness asks before using a tool that is not always allowed.
///
/// The harness says what kind of tool it is, so this steers a harness that cooperates. It does
/// not contain one that does not.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PermissionPolicy {
    AllowAll,
    /// Allow only these kinds. An empty list refuses everything.
    AllowOnly(Vec<ToolKind>),
}

impl PermissionPolicy {
    pub fn allows(&self, kind: ToolKind) -> bool {
        match self {
            Self::AllowAll => true,
            Self::AllowOnly(kinds) => kinds.contains(&kind),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ToolKind {
    Read,
    Edit,
    Delete,
    Move,
    Search,
    Execute,
    Think,
    Fetch,
    SwitchMode,
    /// Anything else, including a kind this version does not know.
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolStatus {
    Pending,
    Running,
    Succeeded,
    Failed,
}

/// A tool call as it stands now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolCall {
    pub id: String,
    /// The harness's own description, often the command itself. May contain secrets.
    pub title: String,
    pub kind: ToolKind,
    pub status: ToolStatus,
    /// What the tool has printed so far, as far as the harness says. Empty if it said nothing.
    pub output: String,
}

/// Something the agent did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HarnessEvent {
    ToolStarted(ToolCall),
    ToolUpdated(ToolCall),
    /// The next piece of what the agent is saying.
    Text(String),
    /// The next piece of what the agent is thinking. It is kept for people who watch and goes
    /// nowhere else.
    Thought(String),
}

/// How a turn ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TurnEnd {
    Finished,
    OutOfTokens,
    OutOfRequests,
    Refused,
    Cancelled,
}

/// Starting a session failed. Nothing it started is left running.
#[derive(Debug, thiserror::Error)]
pub enum StartSessionError {
    #[error("{} is not an absolute path to a directory", .0.display())]
    BadWorkspace(PathBuf),
    #[error(transparent)]
    Missing(HarnessMissing),
    #[error("could not launch {command}")]
    CannotLaunch {
        command: String,
        #[source]
        source: Fault,
    },
    /// `last_words` is the end of its error output, which may contain secrets.
    #[error("the harness exited while starting: {last_words}")]
    Exited { last_words: String },
    #[error("the harness did not answer in time while starting")]
    TimedOut,
    #[error("the sandbox could not be set up")]
    LimitNotApplied(#[source] SandboxError),
    #[error(transparent)]
    LoginRequired(LoginNeeded),
    #[error("this harness cannot resume a session")]
    CannotResume,
    #[error("the harness does not accept the model {model}: {reason}")]
    ModelRefused { model: String, reason: String },
    #[error("the harness does not accept the mode {mode}: {reason}")]
    ModeRefused { mode: String, reason: String },
    /// Also the answer to resuming a session the harness no longer has.
    #[error("the harness refused to start a session: {0}")]
    Refused(String),
    #[error("the harness answered in a way Plumage does not understand")]
    Misbehaved(#[source] Fault),
    /// It could not have been found again after a crash.
    #[error("the session could not be written down")]
    NotRecorded(#[source] SaveRecordError),
}

impl StartSessionError {
    /// Whether the harness itself did not work, so that another one may.
    pub fn is_the_harness(&self) -> bool {
        match self {
            Self::Missing(_)
            | Self::CannotLaunch { .. }
            | Self::Exited { .. }
            | Self::TimedOut
            | Self::LoginRequired(_)
            | Self::ModelRefused { .. }
            | Self::ModeRefused { .. }
            | Self::Refused(_)
            | Self::Misbehaved(_) => true,
            Self::BadWorkspace(_)
            | Self::LimitNotApplied(_)
            | Self::CannotResume
            | Self::NotRecorded(_) => false,
        }
    }
}

/// A turn did not run to an end.
#[derive(Debug, thiserror::Error)]
pub enum PromptError {
    /// A turn that was cancelled is still running until the harness says it ended.
    #[error("the session is still busy with an earlier prompt")]
    TurnInProgress,
    #[error("the harness is no longer running")]
    HarnessGone,
    /// Some harnesses say so only now, and a login can run out in the middle of the work.
    #[error(transparent)]
    LoginRequired(LoginNeeded),
    /// The account behind the harness has used up what it may use until a reset. The plume is
    /// not at fault, and trying again before the reset only fails again.
    #[error("the harness has reached its usage limit: {0}")]
    UsageLimit(String),
    #[error("the harness failed the prompt: {0}")]
    Failed(String),
    #[error("the harness answered in a way Plumage does not understand")]
    Misbehaved(#[source] Fault),
}

/// Stopping a session failed.
#[derive(Debug, thiserror::Error)]
pub enum StopSessionError {
    #[error("processes {0:?} are still running after being killed")]
    StillRunning(Vec<u32>),
    #[error("the running processes could not be listed")]
    CannotLook(#[source] Fault),
}

/// Runs agent harnesses. Implemented over the Agent Client Protocol in `client/adapters/acp`.
pub trait Harnesses: Send + Sync {
    type Session: HarnessSession;

    /// Whether the harness is on this machine now, where a session with this toolchain would find
    /// it. It may be installed or removed at any time.
    fn look_for(
        &self,
        harness: &HarnessDefinition,
        toolchain: &Toolchain,
    ) -> Result<(), HarnessMissing>;

    /// Starts a new harness process for one session. If this fails or is dropped, everything it
    /// started is killed.
    fn start(
        &self,
        launch: &SessionLaunch,
        witness: Arc<dyn SessionWitness>,
    ) -> impl Future<Output = Result<Self::Session, StartSessionError>> + Send;

    /// Ends whatever still runs of a session that nobody follows any more, and says so only once
    /// nothing is left. It is fine if nothing was. A process that cannot be tied to the trace is
    /// never touched, even if it has the number of one that was.
    fn end_traced(
        &self,
        trace: &SessionTrace,
    ) -> impl Future<Output = Result<(), StopSessionError>> + Send;
}

/// One agent session in its own harness process. Dropping it kills the harness and everything the
/// harness started, without warning them first.
pub trait HarnessSession: Send + Sync {
    fn id(&self) -> &SessionId;

    /// Runs one turn. There is no time limit: use [`cancel`](Self::cancel) or
    /// [`stop_now`](Self::stop_now) to cut it short. Dropping the future does not end the turn.
    fn prompt(&self, text: &str) -> impl Future<Output = Result<TurnEnd, PromptError>> + Send;

    /// The tokens the harness reported for this session so far, all turns together. `None` if it
    /// never reported any, which is not the same as having used none.
    fn usage(&self) -> Option<TokenUsage>;

    /// The next event, in order, or `None` once the harness is gone. If nobody reads them, the
    /// oldest events are dropped.
    fn next_event(&self) -> impl Future<Output = Option<HarnessEvent>> + Send;

    /// When the agent last did anything, or was last prompted. Being alive does not count.
    fn last_activity(&self) -> UnixMillis;

    /// Asks the harness to end the current turn, which then ends as [`TurnEnd::Cancelled`]. Does
    /// nothing between turns.
    fn cancel(&self);

    /// Closes the session, then ends every process as [`stop_now`](Self::stop_now) does.
    fn stop(&self) -> impl Future<Output = Result<(), StopSessionError>> + Send;

    /// Ends the harness and everything it started: asks them to exit, then kills what is left
    /// after a short wait.
    fn stop_now(&self) -> impl Future<Output = Result<(), StopSessionError>> + Send;
}

#[cfg(test)]
mod tests {
    use super::{EnvVar, PermissionPolicy, ToolKind};

    #[test]
    fn a_policy_allows_only_the_kinds_it_names() {
        let policy = PermissionPolicy::AllowOnly(vec![ToolKind::Read, ToolKind::Search]);
        assert!(policy.allows(ToolKind::Read));
        assert!(!policy.allows(ToolKind::Execute));
        assert!(!PermissionPolicy::AllowOnly(Vec::new()).allows(ToolKind::Read));
        assert!(PermissionPolicy::AllowAll.allows(ToolKind::Other));
    }

    #[test]
    fn debug_output_hides_values_that_may_be_tokens() {
        let token = EnvVar {
            name: "PLUMAGE_TOKEN".to_owned(),
            value: "s3cret".to_owned(),
        };
        let shown = format!("{token:?}");
        assert!(shown.contains("PLUMAGE_TOKEN"));
        assert!(!shown.contains("s3cret"));
    }
}
