use std::io;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use plumage_client_app::{
    AdmitError, AgentAnswer, AgentDoor, AgentSession, BoardApi, BrainApi, EnvVar, McpServer,
    Replies, Workspaces,
};
use plumage_kernel::Fault;
use tokio::io::{AsyncWrite, BufReader};
use tokio::net::{UnixListener, UnixStream};
use tokio::sync::Semaphore;
use tokio::task::JoinHandle;
use tokio::time::{interval, sleep, timeout};

use crate::admission::Admitted;
use crate::folder::{PrivateFolder, PrivateSocket};
use crate::sessions::Sessions;
use crate::token::{Fingerprint, Token};
use crate::wire::{self, MAX_REQUEST, Reply, Request, WireError};
use crate::{SOCKET_VARIABLE, TOKEN_VARIABLE, tools};

const SOCKET: &str = "roost.sock";
const CONNECTIONS: usize = 256;
const TO_ASK: Duration = Duration::from_secs(5);
const TO_TAKE_A_REPLY: Duration = Duration::from_secs(5);
const HEARTBEAT: Duration = Duration::from_secs(5);
const AFTER_A_FAILED_ACCEPT: Duration = Duration::from_millis(100);

const STRANGER: &str = "Plumage does not know this session, or it is over. Nothing you do now \
                        counts. End your turn now.";

#[derive(Debug, thiserror::Error)]
pub enum OpenDoorError {
    #[error("the socket's path is {length} bytes long and can be at most {max}")]
    PathTooLong { length: usize, max: usize },
    #[error("the socket's path is not UTF-8")]
    PathNotUnicode,
    #[error("the socket's folder is not a folder that only this user can open")]
    NotPrivate,
    #[error("another roost is using the socket's folder")]
    InUse,
    #[error("the socket could not be made")]
    Unavailable(#[source] io::Error),
}

#[derive(Debug)]
pub struct Door {
    _socket: PrivateSocket,
    address: String,
    relay: String,
    sessions: Sessions,
    listening: JoinHandle<()>,
}

impl Door {
    pub fn open(folder: &Path, relay: impl Into<String>) -> Result<Self, OpenDoorError> {
        Self::in_folder(&Arc::new(PrivateFolder::open(folder)?), relay)
    }

    pub fn in_folder(
        folder: &Arc<PrivateFolder>,
        relay: impl Into<String>,
    ) -> Result<Self, OpenDoorError> {
        let (socket, listener) = folder.listen(SOCKET)?;
        let address = socket
            .path()
            .to_str()
            .ok_or(OpenDoorError::PathNotUnicode)?
            .to_owned();
        let sessions = Sessions::default();
        Ok(Self {
            _socket: socket,
            address,
            relay: relay.into(),
            listening: tokio::spawn(listen(listener, sessions.clone())),
            sessions,
        })
    }
}

impl<B, W> AgentDoor<B, W> for Door
where
    B: BoardApi + Replies + BrainApi + 'static,
    W: Workspaces + 'static,
{
    type Admitted = Admitted<B, W>;

    fn admit(&self, session: AgentSession<B, W>) -> Result<Admitted<B, W>, AdmitError> {
        let token = Token::random().map_err(|error| AdmitError::NoToken(Fault::new(error)))?;
        let fingerprint = token.fingerprint();
        let server = McpServer {
            name: "plumage".to_owned(),
            command: self.relay.clone(),
            args: Vec::new(),
            env: vec![
                EnvVar {
                    name: SOCKET_VARIABLE.to_owned(),
                    value: self.address.clone(),
                },
                EnvVar {
                    name: TOKEN_VARIABLE.to_owned(),
                    value: token.reveal(),
                },
            ],
            always_allowed: true,
        };
        Ok(Admitted::new(
            self.sessions.clone(),
            fingerprint,
            session,
            server,
        ))
    }
}

impl Drop for Door {
    fn drop(&mut self) {
        self.listening.abort();
    }
}

async fn listen(listener: UnixListener, sessions: Sessions) {
    let room = Arc::new(Semaphore::new(CONNECTIONS));
    while let Ok(place) = room.clone().acquire_owned().await {
        match listener.accept().await {
            Ok((stream, _)) => {
                let sessions = sessions.clone();
                tokio::spawn(async move {
                    serve(stream, &sessions, HEARTBEAT).await;
                    drop(place);
                });
            }
            Err(_) => sleep(AFTER_A_FAILED_ACCEPT).await,
        }
    }
}

async fn serve(stream: UnixStream, sessions: &Sessions, heartbeat: Duration) {
    let (from, mut to) = stream.into_split();
    let mut from = BufReader::new(from);
    let request = match timeout(TO_ASK, wire::receive(&mut from, MAX_REQUEST)).await {
        Ok(Ok(request)) => request,
        Ok(Err(WireError::TooLong)) => {
            reply(&mut to, refuse("The call was too long. Make it shorter.")).await;
            return;
        }
        Ok(Err(WireError::Malformed(_))) => {
            reply(
                &mut to,
                refuse("The call could not be read. Make it again."),
            )
            .await;
            return;
        }
        Ok(Err(WireError::Closed | WireError::Broken(_))) | Err(_) => return,
    };
    let answer = answer(request, sessions, &mut to, heartbeat).await;
    reply(&mut to, answer).await;
}

async fn answer<W: AsyncWrite + Unpin>(
    request: Request,
    sessions: &Sessions,
    to: &mut W,
    heartbeat: Duration,
) -> AgentAnswer {
    let Some(entry) = sessions.find(&Fingerprint::of(&request.token)) else {
        return refuse(STRANGER);
    };
    let call = match tools::parse(&request.tool, request.arguments) {
        Ok(call) => call,
        Err(problem) => {
            return refuse(format!(
                "Nothing was done: {problem}. Correct the call and make it again."
            ));
        }
    };
    let Ok(_turn) = entry.calls.try_acquire() else {
        return refuse(
            "Nothing was done: too many of your calls are still waiting. Wait for their answers, \
             and make one call at a time.",
        );
    };
    let mut answering = entry.agent.answer(call);
    let mut beat = interval(heartbeat);
    let mut heard = true;
    loop {
        tokio::select! {
            answer = &mut answering => return answer.unwrap_or_else(|| refuse(STRANGER)),
            _ = beat.tick(), if heard => heard = send(to, &Reply::Working).await,
        }
    }
}

fn refuse(text: impl Into<String>) -> AgentAnswer {
    AgentAnswer {
        text: text.into(),
        failed: true,
    }
}

async fn reply<W: AsyncWrite + Unpin>(to: &mut W, answer: AgentAnswer) {
    let AgentAnswer { text, failed } = answer;
    send(to, &Reply::Answer { text, failed }).await;
}

async fn send<W: AsyncWrite + Unpin>(to: &mut W, reply: &Reply) -> bool {
    matches!(
        timeout(TO_TAKE_A_REPLY, wire::send(to, reply)).await,
        Ok(Ok(()))
    )
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    use super::{Request, serve};
    use crate::sessions::{Answering, Answers, Sessions};
    use crate::token::Fingerprint;
    use crate::wire::{self, MAX_REPLY, Reply};
    use plumage_client_app::{AgentAnswer, AgentCall};
    use serde_json::Map;
    use tokio::io::BufReader;
    use tokio::net::UnixStream;
    use tokio::sync::Notify;

    #[derive(Default)]
    struct Slow {
        go: Notify,
        finished: AtomicUsize,
    }

    impl Answers for Slow {
        fn answer(&self, _call: AgentCall) -> Answering<'_> {
            Box::pin(async {
                self.go.notified().await;
                self.finished.fetch_add(1, Ordering::SeqCst);
                Some(AgentAnswer {
                    text: "done".to_owned(),
                    failed: false,
                })
            })
        }
    }

    fn slow_session() -> (Sessions, Arc<Slow>) {
        let (sessions, slow) = (Sessions::default(), Arc::new(Slow::default()));
        sessions.add(Fingerprint::of("secret"), slow.clone());
        (sessions, slow)
    }

    async fn ask(sessions: &Sessions) -> (BufReader<UnixStream>, tokio::task::JoinHandle<()>) {
        let (mut ours, theirs) = UnixStream::pair().unwrap();
        let sessions = sessions.clone();
        let serving = tokio::spawn(async move {
            serve(theirs, &sessions, Duration::from_millis(5)).await;
        });
        let request = Request {
            token: "secret".to_owned(),
            tool: "whoami".to_owned(),
            arguments: Map::new(),
        };
        wire::send(&mut ours, &request).await.unwrap();
        (BufReader::new(ours), serving)
    }

    async fn next(from: &mut BufReader<UnixStream>) -> Reply {
        wire::receive(from, MAX_REPLY).await.unwrap()
    }

    #[tokio::test]
    async fn a_slow_call_shows_signs_of_life() {
        let (sessions, slow) = slow_session();
        let (mut relay, _serving) = ask(&sessions).await;
        for _ in 0..3 {
            assert_eq!(next(&mut relay).await, Reply::Working);
        }
        slow.go.notify_one();
        loop {
            match next(&mut relay).await {
                Reply::Working => {}
                Reply::Answer { text, .. } => {
                    assert_eq!(text, "done");
                    break;
                }
            }
        }
    }

    #[tokio::test]
    async fn a_call_is_finished_even_when_its_relay_is_gone() {
        let (sessions, slow) = slow_session();
        let (mut relay, serving) = ask(&sessions).await;
        next(&mut relay).await;
        drop(relay);
        tokio::time::sleep(Duration::from_millis(20)).await;
        slow.go.notify_one();
        serving.await.unwrap();
        assert_eq!(slow.finished.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn one_session_cannot_queue_calls_without_end() {
        let (sessions, _slow) = slow_session();
        let mut waiting = Vec::new();
        for _ in 0..4 {
            let (mut relay, serving) = ask(&sessions).await;
            assert_eq!(next(&mut relay).await, Reply::Working);
            waiting.push((relay, serving));
        }
        let (mut relay, _serving) = ask(&sessions).await;
        let Reply::Answer { text, failed } = next(&mut relay).await else {
            panic!("expected a refusal");
        };
        assert!(failed && text.contains("too many of your calls"), "{text}");
    }
}
