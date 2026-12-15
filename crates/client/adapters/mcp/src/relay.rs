use std::fmt;
use std::future::ready;
use std::io;
use std::path::PathBuf;
use std::time::Duration;

use plumage_client_app::AgentAnswer;
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, Implementation,
    ListToolsResult, PaginatedRequestParams, ServerCapabilities, ServerConfig,
};
use rmcp::service::{RequestContext, RoleServer, ServerInitializeError};
use rmcp::transport::stdio;
use rmcp::{ErrorData, ServerHandler, ServiceExt};
use serde_json::{Map, Value};
use tokio::io::BufReader;
use tokio::net::UnixStream;
use tokio::task::JoinError;
use tokio::time::timeout;

use crate::wire::{self, MAX_ARGUMENTS, MAX_REPLY, Reply, Request, WireError};
use crate::{SOCKET_VARIABLE, TOKEN_VARIABLE, tools};

const TO_REACH_THE_ROOST: Duration = Duration::from_secs(5);
const WITHOUT_A_SIGN_OF_LIFE: Duration = Duration::from_secs(30);

#[derive(Debug, thiserror::Error)]
pub enum RelayError {
    #[error("the harness did not start the conversation as MCP asks")]
    NotStarted(#[source] Box<ServerInitializeError>),
    #[error("the relay stopped halfway")]
    Stopped(#[source] JoinError),
}

#[derive(Debug, thiserror::Error)]
enum CallError {
    #[error("The call was too long, so nothing was done. Make it shorter.")]
    TooLong,
    #[error(
        "Plumage did not start this tool server properly, so its tools do not work in this \
         session. End your turn now."
    )]
    NotSetUp,
    #[error(
        "Plumage cannot be reached, so nothing was done. Make the same call again. If it fails \
         three times in a row, end your turn."
    )]
    Unreachable(#[source] Option<io::Error>),
    #[error(
        "Plumage stopped answering, so the call may or may not have worked. Call `whoami` to see \
         where you stand. If that fails three times in a row, end your turn."
    )]
    NoAnswer(#[source] Option<WireError>),
}

struct Roost {
    socket: PathBuf,
    token: String,
}

pub struct Relay {
    roost: Option<Roost>,
}

impl fmt::Debug for Relay {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Relay").finish_non_exhaustive()
    }
}

impl Relay {
    pub fn from_env() -> Self {
        let roost = match (
            std::env::var_os(SOCKET_VARIABLE),
            std::env::var(TOKEN_VARIABLE),
        ) {
            (Some(socket), Ok(token)) => Some(Roost {
                socket: PathBuf::from(socket),
                token,
            }),
            (None, _) | (_, Err(_)) => None,
        };
        Self { roost }
    }

    pub async fn serve_stdio(self) -> Result<(), RelayError> {
        let running = match self.serve(stdio()).await {
            Ok(running) => running,
            Err(ServerInitializeError::ConnectionClosed(_)) => return Ok(()),
            Err(error) => return Err(RelayError::NotStarted(Box::new(error))),
        };
        running
            .waiting()
            .await
            .map(|_reason| ())
            .map_err(RelayError::Stopped)
    }

    async fn forward(
        &self,
        tool: String,
        arguments: Map<String, Value>,
    ) -> Result<AgentAnswer, CallError> {
        if tool.len() + Value::Object(arguments.clone()).to_string().len() > MAX_ARGUMENTS {
            return Err(CallError::TooLong);
        }
        let roost = self.roost.as_ref().ok_or(CallError::NotSetUp)?;
        let stream = timeout(TO_REACH_THE_ROOST, UnixStream::connect(&roost.socket))
            .await
            .map_err(|_elapsed| CallError::Unreachable(None))?
            .map_err(|error| CallError::Unreachable(Some(error)))?;
        let (from, mut to) = stream.into_split();
        let request = Request {
            token: roost.token.clone(),
            tool,
            arguments,
        };
        let sent = timeout(TO_REACH_THE_ROOST, wire::send(&mut to, &request)).await;
        let mut from = BufReader::new(from);
        loop {
            let reply = timeout(WITHOUT_A_SIGN_OF_LIFE, wire::receive(&mut from, MAX_REPLY)).await;
            match reply {
                Ok(Ok(Reply::Working)) => {}
                Ok(Ok(Reply::Answer { text, failed })) => return Ok(AgentAnswer { text, failed }),
                Ok(Err(_)) | Err(_) if !matches!(sent, Ok(Ok(()))) => {
                    return Err(CallError::Unreachable(None));
                }
                Ok(Err(error)) => return Err(CallError::NoAnswer(Some(error))),
                Err(_) => return Err(CallError::NoAnswer(None)),
            }
        }
    }
}

impl ServerHandler for Relay {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new("plumage", env!("CARGO_PKG_VERSION")))
            .with_instructions(
                "Plumage gives you one item to work on. Call `whoami` first and follow what it \
                 returns.",
            )
    }

    fn list_tools(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> impl Future<Output = Result<ListToolsResult, ErrorData>> + Send {
        ready(Ok(ListToolsResult::with_all_items(tools::definitions())))
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        let arguments = request.arguments.unwrap_or_default();
        let result = match self.forward(request.name.into_owned(), arguments).await {
            Ok(AgentAnswer {
                text,
                failed: false,
            }) => CallToolResult::success(vec![ContentBlock::text(text)]),
            Ok(AgentAnswer { text, failed: true }) => {
                CallToolResult::error(vec![ContentBlock::text(text)])
            }
            Err(error) => CallToolResult::error(vec![ContentBlock::text(error.to_string())]),
        };
        Ok(result.into())
    }
}
