use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

use plumage_client_app::HarnessEvent;
use plumage_kernel::UnixMillis;
use serde_json::Value;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::sync::{Notify, mpsc, oneshot};

use crate::permission::{Gatekeeper, cancelled};
use crate::wire::{self, Incoming, RpcError, ToolCalls};

const MAX_LINE: usize = 16 * 1024 * 1024;
const MAX_EVENTS: usize = 4096;

pub type Answer = Result<Value, RpcError>;

#[derive(Debug)]
struct State {
    next_id: u64,
    waiting: HashMap<u64, oneshot::Sender<Answer>>,
    turn: Option<u64>,
    cancelling: bool,
    closed: bool,
    session: Option<String>,
    events: VecDeque<HarnessEvent>,
    calls: ToolCalls,
    last_activity: UnixMillis,
}

#[derive(Debug)]
pub struct Connection {
    state: Mutex<State>,
    changed: Notify,
    outbox: mpsc::UnboundedSender<Value>,
    gatekeeper: Gatekeeper,
}

#[derive(Debug, PartialEq, Eq)]
pub enum TurnRefused {
    Busy,
    Closed,
}

fn now() -> UnixMillis {
    let since = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    UnixMillis::new(0).plus(since)
}

impl Connection {
    pub fn new(gatekeeper: Gatekeeper) -> (Arc<Self>, mpsc::UnboundedReceiver<Value>) {
        let (outbox, sending) = mpsc::unbounded_channel();
        let connection = Arc::new(Self {
            state: Mutex::new(State {
                next_id: 1,
                waiting: HashMap::new(),
                turn: None,
                cancelling: false,
                closed: false,
                session: None,
                events: VecDeque::new(),
                calls: ToolCalls::default(),
                last_activity: now(),
            }),
            changed: Notify::new(),
            outbox,
            gatekeeper,
        });
        (connection, sending)
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn send(&self, message: Value) {
        if self.outbox.send(message).is_err() {
            self.close();
        }
    }

    pub fn close(&self) {
        let mut state = self.state();
        state.closed = true;
        state.turn = None;
        state.waiting.clear();
        drop(state);
        self.changed.notify_waiters();
    }

    pub fn belongs_to(&self, session: &str) {
        self.state().session = Some(session.to_owned());
    }

    pub fn call(&self, method: &str, params: &Value) -> Option<oneshot::Receiver<Answer>> {
        let (id, answer) = Self::register(&mut self.state())?;
        self.send(wire::request(id, method, params));
        Some(answer)
    }

    pub fn start_turn(&self, params: &Value) -> Result<oneshot::Receiver<Answer>, TurnRefused> {
        let mut state = self.state();
        if state.turn.is_some() {
            return Err(TurnRefused::Busy);
        }
        let (id, answer) = Self::register(&mut state).ok_or(TurnRefused::Closed)?;
        state.turn = Some(id);
        state.cancelling = false;
        state.last_activity = now();
        drop(state);
        self.send(wire::request(id, "session/prompt", params));
        Ok(answer)
    }

    fn register(state: &mut State) -> Option<(u64, oneshot::Receiver<Answer>)> {
        if state.closed {
            return None;
        }
        let (sender, receiver) = oneshot::channel();
        let id = state.next_id;
        state.next_id += 1;
        state.waiting.insert(id, sender);
        Some((id, receiver))
    }

    pub fn cancel_turn(&self, params: &Value) {
        let mut state = self.state();
        if state.turn.is_none() {
            return;
        }
        state.cancelling = true;
        drop(state);
        self.send(wire::notification("session/cancel", params));
    }

    pub fn last_activity(&self) -> UnixMillis {
        self.state().last_activity
    }

    pub async fn next_event(&self) -> Option<HarnessEvent> {
        loop {
            let changed = self.changed.notified();
            tokio::pin!(changed);
            changed.as_mut().enable();
            {
                let mut state = self.state();
                if let Some(event) = state.events.pop_front() {
                    return Some(event);
                }
                if state.closed {
                    return None;
                }
            }
            changed.await;
        }
    }

    fn receive(&self, line: &[u8]) {
        match wire::parse(line) {
            None => {}
            Some(Incoming::Response { id, result }) => self.finish(id, result),
            Some(Incoming::Notification { method, params }) => {
                if method == "session/update" {
                    self.observe(&params);
                }
            }
            Some(Incoming::Request { id, method, params }) => {
                let reply = if method == "session/request_permission" {
                    wire::answer(&id, &self.permit(&params))
                } else {
                    wire::refusal(
                        &id,
                        wire::METHOD_NOT_FOUND,
                        &format!("Plumage does not offer {method}"),
                    )
                };
                self.send(reply);
            }
        }
    }

    fn finish(&self, id: u64, result: Answer) {
        let mut state = self.state();
        if state.turn == Some(id) {
            state.turn = None;
            state.cancelling = false;
            state.calls.clear();
            state.last_activity = now();
        }
        if let Some(waiting) = state.waiting.remove(&id) {
            drop(waiting.send(result));
        }
    }

    fn observe(&self, params: &Value) {
        let Some(update) = params.get("update").filter(|update| update.is_object()) else {
            return;
        };
        let mut state = self.state();
        if state.session.is_none() || state.session.as_deref() != wire::text(params, "sessionId") {
            return;
        }
        state.last_activity = now();
        let Some(event) = wire::event(update, &mut state.calls) else {
            return;
        };
        if state.events.len() == MAX_EVENTS {
            state.events.pop_front();
        }
        state.events.push_back(event);
        drop(state);
        self.changed.notify_waiters();
    }

    fn permit(&self, params: &Value) -> Value {
        let mut state = self.state();
        if state.cancelling {
            return cancelled();
        }
        state.last_activity = now();
        let call = params.get("toolCall").cloned().unwrap_or_default();
        let call = state.calls.with_what_is_known(&call);
        drop(state);
        self.gatekeeper
            .answer(&call, params.get("options").unwrap_or(&Value::Null))
    }
}

pub async fn read_messages(connection: Arc<Connection>, output: impl AsyncRead + Unpin) {
    let mut output = BufReader::new(output);
    let mut line = Vec::new();
    let mut too_long = false;
    loop {
        let (used, ended) = match output.fill_buf().await {
            Ok([]) | Err(_) => break,
            Ok(chunk) => {
                let end = chunk.iter().position(|byte| *byte == b'\n');
                let piece = end.map_or(chunk, |end| chunk.get(..end).unwrap_or(chunk));
                if too_long || line.len() + piece.len() > MAX_LINE {
                    too_long = true;
                    line = Vec::new();
                } else {
                    line.extend_from_slice(piece);
                }
                (end.map_or(chunk.len(), |end| end + 1), end.is_some())
            }
        };
        output.consume(used);
        if ended {
            if !too_long {
                connection.receive(&line);
            }
            line.clear();
            too_long = false;
        }
    }
    connection.close();
}

pub async fn write_messages(
    connection: Arc<Connection>,
    mut sending: mpsc::UnboundedReceiver<Value>,
    mut input: impl AsyncWrite + Unpin,
) {
    while let Some(message) = sending.recv().await {
        let line = format!("{message}\n");
        if input.write_all(line.as_bytes()).await.is_err() || input.flush().await.is_err() {
            break;
        }
    }
    connection.close();
}

#[cfg(test)]
mod tests {
    use plumage_client_app::{HarnessEvent, PermissionPolicy};
    use serde_json::json;

    use super::{Connection, MAX_EVENTS, MAX_LINE, read_messages};
    use crate::permission::Gatekeeper;

    fn gatekeeper() -> Gatekeeper {
        Gatekeeper::with_policy(PermissionPolicy::AllowAll)
    }

    #[tokio::test]
    async fn skips_a_line_too_long_to_hold_and_reads_the_next() {
        let (connection, _sending) = Connection::new(gatekeeper());
        let answer = connection.call("initialize", &json!({})).unwrap();
        let mut output = vec![b'x'; MAX_LINE + 1];
        output.extend_from_slice(b"\n{\"id\":1,\"result\":7}\n");
        read_messages(std::sync::Arc::clone(&connection), output.as_slice()).await;
        assert_eq!(answer.await.unwrap(), Ok(json!(7)));
        assert!(connection.call("too late", &json!({})).is_none());
    }

    #[tokio::test]
    async fn drops_the_oldest_events_when_nobody_reads_them() {
        let (connection, _sending) = Connection::new(gatekeeper());
        connection.belongs_to("s");
        for number in 0..=MAX_EVENTS {
            connection.observe(&json!({ "sessionId": "s", "update": {
                "sessionUpdate": "agent_message_chunk",
                "content": { "type": "text", "text": number.to_string() },
            } }));
        }
        assert_eq!(
            connection.next_event().await,
            Some(HarnessEvent::Text("1".to_owned()))
        );
    }
}
