use std::future::Future;
use std::time::Duration;

use plumage_kernel::{Fault, UnixMillis};

use crate::{
    AgentSession, BoardApi, BrainApi, CheckRunner, DesignPictures, Forge, HarnessDefinition,
    Harnesses, McpServer, Pace, PlumageCommand, PlumeRecords, ProjectApi, ResourceGovernor,
    Standing, Workspaces,
};

/// The time on this machine. It may jump, for example when the machine wakes up.
pub trait Clock: Send + Sync {
    fn now(&self) -> UnixMillis;

    fn sleep(&self, duration: Duration) -> impl Future<Output = ()> + Send;
}

/// A session could not be given its tools.
#[derive(Debug, thiserror::Error)]
pub enum AdmitError {
    #[error("no token could be made")]
    NoToken(#[source] Fault),
}

/// Where agents' tool calls come in. Implemented over a private socket in `client/adapters/mcp`.
pub trait AgentDoor<B, W>: Send + Sync {
    type Admitted: Admittance<B, W>;

    /// Lets one agent call the tools of this session.
    fn admit(&self, session: AgentSession<B, W>) -> Result<Self::Admitted, AdmitError>;
}

/// One agent's way in. Its calls are refused once this is ended or dropped, but one that is being
/// answered then still runs to its end.
pub trait Admittance<B, W>: Send + Sync {
    /// The tools, for the harness to start.
    fn mcp_server(&self) -> &McpServer;

    /// How the session stood after its last answered call.
    fn standing(&self) -> Standing;

    /// Closes the way in, waits for a call that is being answered, and hands the session back.
    /// `None` if it was handed back before.
    fn end(self) -> impl Future<Output = Option<AgentSession<B, W>>> + Send;
}

/// Everything a roost needs from the outside, chosen by its composition root.
pub trait RoostPorts: Send + Sync + 'static {
    type Board: BoardApi + BrainApi + Clone + 'static;
    type Projects: ProjectApi + Clone + 'static;
    type Workspaces: Workspaces + Clone + 'static;
    type Harnesses: Harnesses;
    type Checks: CheckRunner;
    type Records: PlumeRecords;
    type Forge: Forge;
    type Pictures: DesignPictures;
    type Door: AgentDoor<Self::Board, Self::Workspaces>;
    type Governor: ResourceGovernor;
    type Clock: Clock + Clone + 'static;

    fn board(&self) -> &Self::Board;
    fn projects(&self) -> &Self::Projects;
    fn workspaces(&self) -> &Self::Workspaces;
    fn harnesses(&self) -> &Self::Harnesses;
    fn checks(&self) -> &Self::Checks;
    fn records(&self) -> &Self::Records;
    fn forge(&self) -> &Self::Forge;
    fn pictures(&self) -> &Self::Pictures;
    fn door(&self) -> &Self::Door;
    fn governor(&self) -> &Self::Governor;
    fn clock(&self) -> &Self::Clock;
    /// Every harness a plume can run on.
    fn definitions(&self) -> &[HarnessDefinition];
    fn pace(&self) -> &Pace;
    /// The `plumage` command designers' sessions run. `None` if this roost has none to give.
    fn command(&self) -> Option<&PlumageCommand>;
}
