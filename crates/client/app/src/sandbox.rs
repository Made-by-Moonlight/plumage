use std::path::PathBuf;

/// Which limit of a [`SandboxPolicy`] is meant.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Limit {
    Workspace,
    BuildOutput,
    HarnessLogin,
    Tools,
}

/// What an agent or check may touch. Everything else on the machine is out of reach. The network
/// is open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SandboxPolicy {
    /// The absolute directory it may read and write.
    pub workspace: PathBuf,
    /// Where builds may write, outside the workspace.
    pub build_output: Vec<PathBuf>,
    /// What the harness reads to stay logged in.
    pub harness_login: Vec<PathBuf>,
    /// The folders its tools are installed in, which it may read and run from.
    pub tools: Vec<PathBuf>,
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

/// Confines what a session or check may touch. Implemented with bubblewrap on Linux and Seatbelt
/// on macOS.
pub trait Sandbox: Send + Sync {
    /// Applies every limit of the policy, or none.
    fn confine(&self, policy: &SandboxPolicy) -> Result<(), SandboxError>;
}
