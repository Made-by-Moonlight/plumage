use std::collections::HashMap;

use plumage_client_app::{
    HarnessEvent, InstructionChannel, SessionId, SessionLaunch, ToolCall, ToolKind, ToolStatus,
    TurnEnd,
};
use plumage_kernel::TokenUsage;
use serde_json::{Map, Value, json};

pub const PROTOCOL_VERSION: u64 = 1;
pub const METHOD_NOT_FOUND: i64 = -32601;
const LOGIN_REQUIRED: i64 = -32000;

#[derive(Debug, thiserror::Error)]
pub enum WireError {
    #[error("the harness speaks protocol version {0}, not {PROTOCOL_VERSION}")]
    WrongVersion(Value),
    #[error("the answer to {0} has no session id")]
    NoSessionId(&'static str),
    #[error("{0} is not a known reason to stop")]
    UnknownStopReason(Value),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RpcError {
    pub code: i64,
    pub message: String,
}

impl RpcError {
    pub fn is_usage_limit(&self) -> bool {
        let message = self.message.to_lowercase();
        message.contains("usage limit") || message.contains("individual quota reached")
    }

    pub fn is_login_required(&self) -> bool {
        self.code == LOGIN_REQUIRED
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Incoming {
    Request {
        id: Value,
        method: String,
        params: Value,
    },
    Notification {
        method: String,
        params: Value,
    },
    Response {
        id: u64,
        result: Result<Value, RpcError>,
    },
}

pub fn parse(line: &[u8]) -> Option<Incoming> {
    let Ok(Value::Object(mut message)) = serde_json::from_slice(line) else {
        return None;
    };
    let id = message.remove("id").filter(|id| !id.is_null());
    let params = message.remove("params").unwrap_or_default();
    match (message.remove("method"), id) {
        (Some(Value::String(method)), Some(id)) => Some(Incoming::Request { id, method, params }),
        (Some(Value::String(method)), None) => Some(Incoming::Notification { method, params }),
        (None, Some(id)) => Some(Incoming::Response {
            id: id.as_u64()?,
            result: match message.remove("error") {
                Some(error) if !error.is_null() => Err(rpc_error(&error)),
                Some(_) | None => Ok(message.remove("result").unwrap_or_default()),
            },
        }),
        (Some(_) | None, _) => None,
    }
}

fn rpc_error(error: &Value) -> RpcError {
    let message = text(error, "message").unwrap_or("no reason given");
    let detail = match error.get("data") {
        Some(Value::String(detail)) => Some(detail.as_str()),
        Some(data) => text(data, "details").or_else(|| text(data, "message")),
        None => None,
    };
    RpcError {
        code: error.get("code").and_then(Value::as_i64).unwrap_or(0),
        message: detail.map_or_else(
            || message.to_owned(),
            |detail| format!("{message}: {detail}"),
        ),
    }
}

pub fn text<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

pub fn request(id: u64, method: &str, params: &Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params })
}

pub fn notification(method: &str, params: &Value) -> Value {
    json!({ "jsonrpc": "2.0", "method": method, "params": params })
}

pub fn answer(id: &Value, result: &Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "result": result })
}

pub fn refusal(id: &Value, code: i64, message: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}

pub fn initialize_params() -> Value {
    json!({
        "protocolVersion": PROTOCOL_VERSION,
        "clientCapabilities": {},
        "clientInfo": { "name": "plumage", "version": env!("CARGO_PKG_VERSION") },
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Capabilities {
    pub resume: bool,
    pub close: bool,
    pub system_prompt: bool,
}

impl Capabilities {
    pub fn read(initialized: &Value) -> Result<Self, WireError> {
        let version = initialized
            .get("protocolVersion")
            .cloned()
            .unwrap_or_default();
        if version != json!(PROTOCOL_VERSION) {
            return Err(WireError::WrongVersion(version));
        }
        let has = |name: &str| {
            initialized
                .pointer("/agentCapabilities/sessionCapabilities")
                .and_then(|session| session.get(name))
                .is_some_and(|capability| !capability.is_null() && capability != &json!(false))
        };
        Ok(Self {
            resume: has("resume"),
            close: has("close"),
            system_prompt: has("systemPrompt"),
        })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Opening {
    pub method: &'static str,
    pub params: Value,
    pub before_first_prompt: Option<String>,
}

pub fn opening(launch: &SessionLaunch, workspace: &str, capabilities: Capabilities) -> Opening {
    let mut params = Map::new();
    params.insert("cwd".to_owned(), json!(workspace));
    params.insert("mcpServers".to_owned(), mcp_servers(launch));
    let instructions = launch.instructions.as_str();
    let mut before_first_prompt = None;
    if !instructions.is_empty() {
        match &launch.harness.instructions {
            InstructionChannel::SystemPrompt if capabilities.system_prompt => {
                params.insert(
                    "systemPrompt".to_owned(),
                    json!({ "mode": "append", "content": [{ "type": "text", "text": instructions }] }),
                );
            }
            InstructionChannel::MetaExtension { vendor } => {
                params.insert(
                    "_meta".to_owned(),
                    json!({ vendor: { "systemPrompt": { "append": instructions } } }),
                );
            }
            InstructionChannel::SystemPrompt | InstructionChannel::FirstPrompt => {
                before_first_prompt = Some(instructions.to_owned());
            }
        }
    }
    match &launch.resume {
        Some(session) => {
            params.insert("sessionId".to_owned(), json!(session.as_str()));
            Opening {
                method: "session/resume",
                params: Value::Object(params),
                before_first_prompt: None,
            }
        }
        None => Opening {
            method: "session/new",
            params: Value::Object(params),
            before_first_prompt,
        },
    }
}

fn mcp_servers(launch: &SessionLaunch) -> Value {
    launch
        .mcp_servers
        .iter()
        .map(|server| {
            let env: Vec<Value> = server
                .env
                .iter()
                .map(|var| json!({ "name": var.name, "value": var.value }))
                .collect();
            json!({
                "name": server.name,
                "command": server.command,
                "args": server.args,
                "env": env,
            })
        })
        .collect()
}

#[derive(Debug, Clone, PartialEq)]
pub struct Choice {
    pub method: &'static str,
    pub params: Value,
}

pub fn model_choice(opened: &Value, session: &SessionId, model: &str) -> Option<Choice> {
    option_choice(opened, session, "model", model)
}

pub fn mode_choice(opened: &Value, session: &SessionId, mode: &str) -> Option<Choice> {
    option_choice(opened, session, "mode", mode).or_else(|| {
        opened
            .pointer("/modes/availableModes")
            .is_some_and(Value::is_array)
            .then(|| Choice {
                method: "session/set_mode",
                params: json!({ "sessionId": session.as_str(), "modeId": mode }),
            })
    })
}

fn option_choice(
    opened: &Value,
    session: &SessionId,
    category: &str,
    value: &str,
) -> Option<Choice> {
    let options = opened.get("configOptions")?.as_array()?;
    let with = |key: &str| {
        options
            .iter()
            .find(|option| text(option, key) == Some(category))
    };
    let option = text(with("id").or_else(|| with("category"))?, "id")?;
    Some(Choice {
        method: "session/set_config_option",
        params: json!({ "sessionId": session.as_str(), "configId": option, "value": value }),
    })
}

pub fn turn_end(result: &Value) -> Result<TurnEnd, WireError> {
    match text(result, "stopReason") {
        Some("end_turn") => Ok(TurnEnd::Finished),
        Some("max_tokens") => Ok(TurnEnd::OutOfTokens),
        Some("max_turn_requests") => Ok(TurnEnd::OutOfRequests),
        Some("refusal") => Ok(TurnEnd::Refused),
        Some("cancelled") => Ok(TurnEnd::Cancelled),
        Some(_) | None => Err(WireError::UnknownStopReason(
            result.get("stopReason").cloned().unwrap_or_default(),
        )),
    }
}

pub fn turn_usage(result: &Value) -> Option<TokenUsage> {
    let usage = result.get("usage")?;
    let count = |key: &str| usage.get(key).and_then(Value::as_u64);
    Some(TokenUsage {
        input: count("inputTokens")?,
        output: count("outputTokens")?,
        cache_read: count("cachedReadTokens").unwrap_or(0),
        cache_write: count("cachedWriteTokens").unwrap_or(0),
    })
}

pub fn tool_kind(call: &Value) -> ToolKind {
    match text(call, "kind") {
        Some("read") => ToolKind::Read,
        Some("edit") => ToolKind::Edit,
        Some("delete") => ToolKind::Delete,
        Some("move") => ToolKind::Move,
        Some("search") => ToolKind::Search,
        Some("execute") => ToolKind::Execute,
        Some("think") => ToolKind::Think,
        Some("fetch") => ToolKind::Fetch,
        Some("switch_mode") => ToolKind::SwitchMode,
        Some(_) | None => ToolKind::Other,
    }
}

fn tool_status(call: &Value) -> ToolStatus {
    match text(call, "status") {
        Some("in_progress") => ToolStatus::Running,
        Some("completed") => ToolStatus::Succeeded,
        Some("failed") => ToolStatus::Failed,
        Some(_) | None => ToolStatus::Pending,
    }
}

fn tool_call(id: &str, known: &Value) -> Option<ToolCall> {
    Some(ToolCall {
        id: id.to_owned(),
        title: text(known, "title")?.to_owned(),
        kind: tool_kind(known),
        status: tool_status(known),
        output: tool_output(known),
    })
}

fn tool_output(call: &Value) -> String {
    let shown = call.get("content").and_then(Value::as_array);
    shown
        .into_iter()
        .flatten()
        .filter(|part| text(part, "type") == Some("content"))
        .filter_map(|part| part.pointer("/content/text").and_then(Value::as_str))
        .collect::<Vec<_>>()
        .join("\n")
}

const REMEMBERED: [&str; 7] = [
    "title", "name", "kind", "status", "rawInput", "_meta", "content",
];

#[derive(Debug, Default)]
pub struct ToolCalls(HashMap<String, Value>);

impl ToolCalls {
    pub fn clear(&mut self) {
        self.0.clear();
    }

    pub fn with_what_is_known(&self, call: &Value) -> Value {
        let known = text(call, "toolCallId").and_then(|id| self.0.get(id));
        merged(known, call)
    }

    fn update(&mut self, update: &Value) -> Option<HarnessEvent> {
        let id = text(update, "toolCallId")?;
        let before = self.0.get(id);
        let after = merged(before, update);
        let was = before.and_then(|known| tool_call(id, known));
        let is = tool_call(id, &after);
        self.0.insert(id.to_owned(), after);
        match (was, is?) {
            (None, call) => Some(HarnessEvent::ToolStarted(call)),
            (Some(was), call) if was == call => None,
            (Some(_), call) => Some(HarnessEvent::ToolUpdated(call)),
        }
    }
}

fn merged(known: Option<&Value>, newer: &Value) -> Value {
    REMEMBERED
        .iter()
        .filter_map(|field| {
            let value = newer
                .get(field)
                .filter(|value| !value.is_null())
                .or_else(|| known.and_then(|known| known.get(field)))?;
            Some(((*field).to_owned(), value.clone()))
        })
        .collect::<Map<String, Value>>()
        .into()
}

pub fn event(update: &Value, calls: &mut ToolCalls) -> Option<HarnessEvent> {
    match text(update, "sessionUpdate")? {
        "tool_call" | "tool_call_update" => calls.update(update),
        "agent_message_chunk" => update
            .pointer("/content/text")
            .and_then(Value::as_str)
            .filter(|text| !text.is_empty())
            .map(|text| HarnessEvent::Text(text.to_owned())),
        "agent_thought_chunk" => thought(update).map(HarnessEvent::Thought),
        _ => None,
    }
}

fn thought(update: &Value) -> Option<String> {
    let content = update.get("content");
    let inside = match content {
        Some(Value::String(text)) => Some(text.as_str()),
        Some(content @ (Value::Object(_) | Value::Array(_))) => {
            text(content, "text").or_else(|| text(content, "thought"))
        }
        Some(Value::Null | Value::Bool(_) | Value::Number(_)) | None => None,
    };
    inside
        .or_else(|| text(update, "thought"))
        .filter(|text| !text.is_empty())
        .map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use plumage_client_app::{HarnessEvent, ToolKind, ToolStatus};
    use serde_json::{Value, json};

    use super::{Incoming, RpcError, ToolCalls, event, parse, tool_kind};

    fn parsed(message: &Value) -> Option<Incoming> {
        parse(message.to_string().as_bytes())
    }

    #[test]
    fn tells_requests_notifications_and_answers_apart() {
        assert_eq!(
            parsed(&json!({ "id": "a", "method": "fs/read", "params": 1 })),
            Some(Incoming::Request {
                id: json!("a"),
                method: "fs/read".to_owned(),
                params: json!(1),
            })
        );
        assert_eq!(
            parsed(&json!({ "method": "session/update" })),
            Some(Incoming::Notification {
                method: "session/update".to_owned(),
                params: Value::Null,
            })
        );
        assert_eq!(
            parsed(&json!({ "id": 4, "result": { "ok": true }, "error": null })),
            Some(Incoming::Response {
                id: 4,
                result: Ok(json!({ "ok": true })),
            })
        );
        assert_eq!(
            parsed(
                &json!({ "id": 4, "error": { "code": -1, "message": "Internal error", "data": { "details": "no quota" } } })
            ),
            Some(Incoming::Response {
                id: 4,
                result: Err(RpcError {
                    code: -1,
                    message: "Internal error: no quota".to_owned(),
                }),
            })
        );
    }

    #[test]
    fn ignores_what_is_not_a_message() {
        for line in ["", "warning: old node", "[1]", "7", "{\"id\":{}}", "{"] {
            assert_eq!(parse(line.as_bytes()), None, "{line}");
        }
        let deep = "[".repeat(100_000);
        assert_eq!(parse(deep.as_bytes()), None);
    }

    #[test]
    fn a_thought_is_read_in_each_shape_it_comes_in() {
        let mut calls = ToolCalls::default();
        let shapes = [
            json!({ "sessionUpdate": "agent_thought_chunk", "content": { "type": "text", "text": "hm" } }),
            json!({ "sessionUpdate": "agent_thought_chunk", "content": "hm" }),
            json!({ "sessionUpdate": "agent_thought_chunk", "content": { "thought": "hm" } }),
            json!({ "sessionUpdate": "agent_thought_chunk", "thought": "hm" }),
        ];
        for shape in shapes {
            assert_eq!(
                event(&shape, &mut calls),
                Some(HarnessEvent::Thought("hm".to_owned())),
                "{shape}"
            );
        }
        let empty = json!({ "sessionUpdate": "agent_thought_chunk", "content": { "text": "" } });
        assert_eq!(event(&empty, &mut calls), None);
    }

    #[test]
    fn a_kind_from_the_future_is_other() {
        assert_eq!(tool_kind(&json!({ "kind": "telepathy" })), ToolKind::Other);
        assert_eq!(tool_kind(&json!({})), ToolKind::Other);
    }

    #[test]
    fn an_update_keeps_what_it_does_not_mention() {
        let mut calls = ToolCalls::default();
        let start = json!({ "sessionUpdate": "tool_call", "toolCallId": "1", "name": "Bash", "title": "Terminal", "kind": "execute" });
        assert!(matches!(
            event(&start, &mut calls),
            Some(HarnessEvent::ToolStarted(call)) if call.status == ToolStatus::Pending
        ));
        let renamed = json!({ "sessionUpdate": "tool_call_update", "toolCallId": "1", "title": "ls", "kind": null });
        assert!(matches!(
            event(&renamed, &mut calls),
            Some(HarnessEvent::ToolUpdated(call)) if call.title == "ls" && call.kind == ToolKind::Execute
        ));
        assert_eq!(event(&renamed, &mut calls), None);
        assert_eq!(
            calls.with_what_is_known(&json!({ "toolCallId": "1" }))["name"],
            "Bash"
        );
    }

    #[test]
    fn an_update_for_a_call_nobody_described_is_not_an_event() {
        let update = json!({ "sessionUpdate": "tool_call_update", "toolCallId": "9", "status": "completed" });
        assert_eq!(event(&update, &mut ToolCalls::default()), None);
        assert_eq!(
            event(
                &json!({ "sessionUpdate": "tool_call" }),
                &mut ToolCalls::default()
            ),
            None
        );
    }
}
