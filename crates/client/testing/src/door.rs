use std::future::{Future, ready};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use plumage_client_app::{
    AdmitError, Admittance, AgentAnswer, AgentCall, AgentDoor, AgentSession, McpServer, Standing,
};
use plumage_kernel::Fault;

use crate::{FakeBoardApi, FakeWorkspaces, InjectedFault};

type Session = AgentSession<FakeBoardApi, FakeWorkspaces>;

#[derive(Debug)]
struct Desk {
    session: Mutex<Option<Session>>,
    standing: Mutex<Standing>,
}

#[derive(Debug, Default)]
struct State {
    desks: Vec<(String, Arc<Desk>)>,
    admitted: usize,
    refusals: usize,
}

#[derive(Debug, Clone, Default)]
pub struct FakeDoor(Arc<Mutex<State>>);

#[derive(Debug)]
pub struct FakeAdmitted {
    door: FakeDoor,
    desk: Arc<Desk>,
    server: McpServer,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl FakeDoor {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn refuse_next(&self) {
        lock(&self.0).refusals += 1;
    }

    pub async fn call(&self, server: &McpServer, call: AgentCall) -> Option<AgentAnswer> {
        let desk = lock(&self.0)
            .desks
            .iter()
            .find(|(command, _)| *command == server.command)
            .map(|(_, desk)| Arc::clone(desk))?;
        let mut session = lock(&desk.session).take()?;
        let answer = session.answer(call).await;
        *lock(&desk.standing) = session.standing();
        *lock(&desk.session) = Some(session);
        Some(answer)
    }
}

impl AgentDoor<FakeBoardApi, FakeWorkspaces> for FakeDoor {
    type Admitted = FakeAdmitted;

    fn admit(&self, session: Session) -> Result<FakeAdmitted, AdmitError> {
        let mut state = lock(&self.0);
        if state.refusals > 0 {
            state.refusals -= 1;
            return Err(AdmitError::NoToken(Fault::new(InjectedFault)));
        }
        state.admitted += 1;
        let command = format!("fake-relay-{}", state.admitted);
        let desk = Arc::new(Desk {
            standing: Mutex::new(session.standing()),
            session: Mutex::new(Some(session)),
        });
        state.desks.push((command.clone(), Arc::clone(&desk)));
        Ok(FakeAdmitted {
            door: self.clone(),
            desk,
            server: McpServer {
                name: "plumage".to_owned(),
                command,
                args: Vec::new(),
                env: Vec::new(),
                always_allowed: true,
            },
        })
    }
}

impl Drop for FakeAdmitted {
    fn drop(&mut self) {
        lock(&self.door.0)
            .desks
            .retain(|(command, _)| *command != self.server.command);
    }
}

impl Admittance<FakeBoardApi, FakeWorkspaces> for FakeAdmitted {
    fn mcp_server(&self) -> &McpServer {
        &self.server
    }

    fn standing(&self) -> Standing {
        lock(&self.desk.standing).clone()
    }

    fn end(self) -> impl Future<Output = Option<Session>> {
        ready(lock(&self.desk.session).take())
    }
}
