use std::fmt;
use std::sync::Arc;

use plumage_client_app::{
    AgentAnswer, AgentCall, AgentSession, BoardApi, McpServer, Standing, Workspaces,
};
use plumage_kernel::Fault;
use tokio::sync::{Mutex, watch};

use crate::sessions::{Answering, Answers, Sessions};
use crate::token::Fingerprint;

#[derive(Debug, thiserror::Error)]
pub enum AdmitError {
    #[error("no token could be made")]
    NoToken(#[source] Fault),
}

struct Desk<B, W> {
    session: Mutex<Option<AgentSession<B, W>>>,
    standing: watch::Sender<Standing>,
}

impl<B: BoardApi, W: Workspaces> Desk<B, W> {
    async fn take_call(&self, call: AgentCall) -> Option<AgentAnswer> {
        let mut session = self.session.lock().await;
        let session = session.as_mut()?;
        let answer = session.answer(call).await;
        self.standing.send_replace(session.standing());
        Some(answer)
    }
}

impl<B: BoardApi, W: Workspaces> Answers for Desk<B, W> {
    fn answer(&self, call: AgentCall) -> Answering<'_> {
        Box::pin(self.take_call(call))
    }
}

pub struct Admitted<B, W> {
    desk: Arc<Desk<B, W>>,
    ticket: Ticket,
    server: McpServer,
}

struct Ticket {
    sessions: Sessions,
    token: Fingerprint,
}

impl Drop for Ticket {
    fn drop(&mut self) {
        self.sessions.remove(&self.token);
    }
}

impl<B, W> fmt::Debug for Admitted<B, W> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Admitted").finish_non_exhaustive()
    }
}

impl<B: BoardApi + 'static, W: Workspaces + 'static> Admitted<B, W> {
    pub(crate) fn new(
        sessions: Sessions,
        token: Fingerprint,
        session: AgentSession<B, W>,
        server: McpServer,
    ) -> Self {
        let desk = Arc::new(Desk {
            standing: watch::Sender::new(session.standing()),
            session: Mutex::new(Some(session)),
        });
        sessions.add(token.clone(), desk.clone());
        Self {
            desk,
            ticket: Ticket { sessions, token },
            server,
        }
    }

    pub fn mcp_server(&self) -> &McpServer {
        &self.server
    }

    pub fn standing(&self) -> Standing {
        self.desk.standing.borrow().clone()
    }

    pub async fn end(self) -> Option<AgentSession<B, W>> {
        let Self { desk, ticket, .. } = self;
        drop(ticket);
        desk.session.lock().await.take()
    }
}
