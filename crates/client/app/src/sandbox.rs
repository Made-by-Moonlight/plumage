use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// Which limit of a [`SandboxPolicy`] is meant.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Limit {
    Workspace,
    BuildOutput,
    HarnessLogin,
    Tools,
    Mirrors,
}

/// What an agent or check may touch. Everything else on the machine is out of reach. The network
/// is open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SandboxPolicy {
    /// The absolute directory it may read and write.
    pub workspace: PathBuf,
    /// Where builds may write, outside the workspace.
    pub build_output: Vec<PathBuf>,
    /// Where the harness keeps its settings, records and login. The program finds its own copy in
    /// their place, so that nothing it writes there reaches the person's own sessions.
    pub harness_login: Vec<OwnCopy>,
    /// The folders its tools are installed in, which it may read and run from.
    pub tools: Vec<PathBuf>,
    /// Tool folders that their tools write to as they start, as Flutter does. The program may
    /// write there, and the folders on disk do not change.
    pub changing_tools: Vec<PathBuf>,
    /// The repositories its workspace fetches from, and the folder of the repos and designs it is
    /// told to read, which it may read and not write.
    pub mirrors: Vec<PathBuf>,
}

/// A file or folder of the person's that the program finds `copy` in place of. When `copy` does
/// not exist, the program finds nothing there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OwnCopy {
    pub person: PathBuf,
    pub copy: PathBuf,
}

/// A sandbox could not be set up.
#[derive(Debug, thiserror::Error)]
pub enum SandboxError {
    /// Starting without it would run the agent with more reach than the policy gives.
    #[error("the {limit:?} limit could not be applied: {reason}")]
    LimitNotApplied { limit: Limit, reason: String },
    #[error("this machine has no way to apply the limits")]
    Unsupported,
}

/// A program and its arguments, to be started in place of the one that was asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Wrapped {
    pub program: PathBuf,
    pub arguments: Vec<OsString>,
}

/// Confines what a session or check may touch. Implemented with bubblewrap on Linux and Seatbelt
/// on macOS.
pub trait Sandbox: std::fmt::Debug + Send + Sync {
    /// The command line that runs `program` with `arguments` inside the limits of the policy. The
    /// caller starts it in the workspace of the policy, with the environment it wants the program
    /// to have.
    fn wrap(
        &self,
        policy: &SandboxPolicy,
        program: &Path,
        arguments: &[OsString],
    ) -> Result<Wrapped, SandboxError>;

    /// Applies every limit of the policy, or none.
    fn confine(&self, policy: &SandboxPolicy) -> Result<(), SandboxError>;

    /// Whether the program finds the `copy` of each [`OwnCopy`] in place of the person's file.
    /// When it does not, as with Seatbelt, it works in the person's own folders, and nothing is
    /// copied between the two, so that Plumage never reads or writes where a session put a link.
    fn puts_copies_in_place(&self) -> bool;
}
