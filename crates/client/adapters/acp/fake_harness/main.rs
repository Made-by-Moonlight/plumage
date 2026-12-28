use std::fs::{OpenOptions, create_dir_all, write};
use std::io::{self, BufRead, Stdout, Write, stdin, stdout};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio, exit};
use std::thread::sleep;
use std::time::Duration;

use serde_json::{Value, json};

const LINGER: Duration = Duration::from_secs(60);

fn main() -> io::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let [command, pid_file] = args.as_slice()
        && command == "linger"
    {
        write(pid_file, std::process::id().to_string())?;
        sleep(LINGER);
        return Ok(());
    }
    if args.iter().any(|arg| arg == "environment") {
        let lines: Vec<String> = std::env::vars()
            .map(|(name, value)| format!("{name}={value}"))
            .collect();
        write("environment", lines.join("\n"))?;
    }
    let mut harness = Fake {
        args,
        out: stdout(),
        session: String::new(),
        waiting: None,
        asking: None,
    };
    for line in stdin().lock().lines() {
        let line = line?;
        record(&line)?;
        if let Ok(message) = serde_json::from_str::<Value>(&line) {
            harness.handle(&message)?;
        }
    }
    Ok(())
}

fn record(line: &str) -> io::Result<()> {
    let mut log = OpenOptions::new()
        .create(true)
        .append(true)
        .open("received.jsonl")?;
    writeln!(log, "{line}")
}

struct Fake {
    args: Vec<String>,
    out: Stdout,
    session: String,
    waiting: Option<Value>,
    asking: Option<Value>,
}

impl Fake {
    fn told(&self, behaviour: &str) -> bool {
        self.args.iter().any(|arg| arg == behaviour)
    }

    fn send(&mut self, message: &Value) -> io::Result<()> {
        if self.told("clutter") {
            self.clutter()?;
        }
        writeln!(self.out, "{message}")?;
        self.out.flush()
    }

    fn clutter(&mut self) -> io::Result<()> {
        self.out.write_all(
            b"npm warn old lockfile\n\n{\"jsonrpc\":\n[1,2]\n\xff\xfe\x00\n{\"id\":{}}\n{\"method\":7,\"id\":1}\n{\"id\":99999,\"result\":{}}\n",
        )?;
        let other = json!({ "sessionId": "someone-else", "update": { "sessionUpdate": "agent_message_chunk", "content": { "type": "text", "text": "not yours" } } });
        for message in [
            json!({ "jsonrpc": "2.0", "method": "_vendor/banner", "params": { "motd": "hi" } }),
            json!({ "jsonrpc": "2.0", "method": "session/update" }),
            json!({ "jsonrpc": "2.0", "method": "session/update", "params": { "sessionId": self.session, "update": { "sessionUpdate": "mood_update" } } }),
            json!({ "jsonrpc": "2.0", "method": "session/update", "params": other }),
        ] {
            writeln!(self.out, "{message}")?;
        }
        Ok(())
    }

    fn answer(&mut self, id: &Value, result: &Value) -> io::Result<()> {
        self.send(&json!({ "jsonrpc": "2.0", "id": id, "result": result }))
    }

    fn refuse(&mut self, id: &Value, code: i64, message: &str) -> io::Result<()> {
        self.send(
            &json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } }),
        )
    }

    fn update(&mut self, update: &Value) -> io::Result<()> {
        let params = json!({ "sessionId": self.session, "update": update });
        self.send(&json!({ "jsonrpc": "2.0", "method": "session/update", "params": params }))
    }

    fn say(&mut self, text: &str) -> io::Result<()> {
        self.update(&json!({ "sessionUpdate": "agent_message_chunk", "content": { "type": "text", "text": text } }))
    }

    fn end_turn(&mut self, id: &Value, reason: &str) -> io::Result<()> {
        self.answer(id, &json!({ "stopReason": reason }))
    }

    fn handle(&mut self, message: &Value) -> io::Result<()> {
        let id = message.get("id").cloned().unwrap_or_default();
        let params = message.get("params").cloned().unwrap_or_default();
        match message.get("method").and_then(Value::as_str) {
            Some("initialize") => self.initialize(&id),
            Some("session/new") => self.open(&id),
            Some("session/resume") => self.resume(&id, &params),
            Some("session/set_config_option" | "session/set_mode") => self.choose(&id, &params),
            Some("session/prompt") => {
                let text = params
                    .pointer("/prompt/0/text")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                self.prompt(&id, text)
            }
            Some("session/cancel") => match self.waiting.take() {
                Some(id) => self.end_turn(&id, "cancelled"),
                None => Ok(()),
            },
            Some("session/close") => self.answer(&id, &json!({})),
            Some(_) => self.refuse(&id, -32601, "no such method"),
            None => match self.asking.take() {
                Some(id) => {
                    let told = message.get("result").or_else(|| message.get("error"));
                    self.say(&told.cloned().unwrap_or_default().to_string())?;
                    self.end_turn(&id, "end_turn")
                }
                None => Ok(()),
            },
        }
    }

    fn initialize(&mut self, id: &Value) -> io::Result<()> {
        if self.told("exits-at-start") {
            eprintln!("no licence found");
            exit(3);
        }
        if self.told("silent-at-start") {
            return Ok(());
        }
        let version = i32::from(!self.told("old-protocol"));
        let abilities = if self.told("bare") {
            json!({})
        } else {
            json!({ "resume": {}, "close": {}, "systemPrompt": {} })
        };
        self.answer(
            id,
            &json!({ "protocolVersion": version, "agentCapabilities": { "sessionCapabilities": abilities } }),
        )
    }

    fn open(&mut self, id: &Value) -> io::Result<()> {
        if self.told("logged-out") {
            return self.refuse(id, -32000, "Authentication required");
        }
        if self.told("silent-when-opening") {
            return spawn_stubborn("orphan");
        }
        if self.told("forgets-session-id") {
            return self.answer(id, &json!({}));
        }
        self.session = format!("session-{}", std::process::id());
        create_dir_all("sessions")?;
        write(Path::new("sessions").join(&self.session), "")?;
        let session = self.session.clone();
        self.answer(id, &self.opened(&session))
    }

    fn opened(&self, session: &str) -> Value {
        let modes = json!({ "currentModeId": "ask", "availableModes": [{ "id": "ask" }, { "id": "auto" }] });
        if self.told("bare") {
            json!({ "sessionId": session })
        } else if self.told("modes-only") {
            json!({ "sessionId": session, "modes": modes })
        } else {
            json!({ "sessionId": session, "modes": modes, "configOptions": [
                { "id": "mode", "category": "mode", "type": "select", "currentValue": "ask" },
                { "id": "llm", "category": "model", "type": "select", "currentValue": "small" },
            ] })
        }
    }

    fn resume(&mut self, id: &Value, params: &Value) -> io::Result<()> {
        let session = params
            .get("sessionId")
            .and_then(Value::as_str)
            .unwrap_or_default();
        if !Path::new("sessions").join(session).is_file() {
            return self.refuse(id, -32002, "Resource not found");
        }
        session.clone_into(&mut self.session);
        self.answer(id, &self.opened(session))
    }

    fn choose(&mut self, id: &Value, params: &Value) -> io::Result<()> {
        let value = params.get("value").or_else(|| params.get("modeId"));
        if value == Some(&json!("impossible")) {
            self.refuse(id, -32602, "Unknown value")
        } else {
            self.answer(id, &json!({}))
        }
    }

    fn prompt(&mut self, id: &Value, text: &str) -> io::Result<()> {
        let (what, rest) = text.split_once(' ').unwrap_or((text, ""));
        match (what, rest) {
            ("contract:", "use a tool, then say done") => self.work(id),
            ("contract:", "say waiting, then wait to be cancelled") => {
                self.waiting = Some(id.clone());
                self.say("waiting")
            }
            ("contract:", "exit in the middle of the turn") => exit(1),
            ("ignore-everything", _) => Ok(()),
            ("think", _) => {
                for update in [
                    json!({ "sessionUpdate": "agent_thought_chunk", "content": { "type": "text", "text": "one " } }),
                    json!({ "sessionUpdate": "agent_thought_chunk", "content": "two " }),
                    json!({ "sessionUpdate": "agent_thought_chunk", "content": { "thought": "three" } }),
                ] {
                    self.update(&update)?;
                }
                self.end_turn(id, "end_turn")
            }
            ("close-output", _) => Err(Command::new("sleep")
                .arg("60")
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .exec()),
            ("leave-child", kind) => {
                spawn_stubborn(kind)?;
                exit(1)
            }
            ("log-out", _) => self.refuse(id, -32000, "Authentication required"),
            ("fail", reason) => self.refuse(id, -32603, reason),
            ("end", reason) => self.end_turn(id, reason),
            ("spend", counts) => {
                let mut counts = counts
                    .split(' ')
                    .map(|count| count.parse::<u64>().unwrap_or(0));
                let usage = json!({
                    "inputTokens": counts.next(),
                    "outputTokens": counts.next(),
                    "cachedReadTokens": counts.next(),
                });
                self.answer(id, &json!({ "stopReason": "end_turn", "usage": usage }))
            }
            ("spawn", kinds) => {
                for kind in kinds.split(' ') {
                    spawn_stubborn(kind)?;
                }
                self.end_turn(id, "end_turn")
            }
            ("ask", request) => {
                self.asking = Some(id.clone());
                let mut params: Value = serde_json::from_str(request).unwrap_or_default();
                if let Some(mut call) = params.get("earlier").cloned() {
                    if let Some(call) = call.as_object_mut() {
                        call.insert("sessionUpdate".to_owned(), json!("tool_call"));
                    }
                    self.update(&call)?;
                }
                if let Some(params) = params.as_object_mut() {
                    params.insert("sessionId".to_owned(), json!(self.session));
                }
                self.send(&json!({ "jsonrpc": "2.0", "id": "ask-1", "method": "session/request_permission", "params": params }))
            }
            ("request", method) => {
                self.asking = Some(id.clone());
                self.send(&json!({ "jsonrpc": "2.0", "id": 0, "method": method, "params": {} }))
            }
            _ => self.end_turn(id, "end_turn"),
        }
    }

    fn work(&mut self, id: &Value) -> io::Result<()> {
        self.update(&json!({ "sessionUpdate": "tool_call", "toolCallId": "call-1", "title": "contract tool", "kind": "execute", "status": "in_progress" }))?;
        self.update(&json!({ "sessionUpdate": "tool_call_update", "toolCallId": "call-1", "rawOutput": "partial" }))?;
        self.update(&json!({ "sessionUpdate": "tool_call_update", "toolCallId": "call-1", "status": "completed" }))?;
        self.say("done")?;
        self.end_turn(id, "end_turn")
    }
}

fn spawn_stubborn(kind: &str) -> io::Result<()> {
    create_dir_all("pids")?;
    let pid_file: PathBuf = std::env::current_dir()?.join("pids").join(kind);
    let script = match kind {
        "orphan" => "trap '' TERM HUP INT; \"$0\" linger \"$1\" &",
        "scrubbed" => "trap '' TERM HUP INT; env -i \"$0\" linger \"$1\"; true",
        _ => "trap '' TERM HUP INT; \"$0\" linger \"$1\"; true",
    };
    let mut command = Command::new("sh");
    command
        .args(["-c", script])
        .arg(std::env::current_exe()?)
        .arg(&pid_file)
        .stdin(Stdio::null());
    if kind != "child" {
        command.process_group(0);
    }
    let mut child = command.spawn()?;
    if kind == "orphan" {
        child.wait()?;
    }
    while !pid_file.is_file() {
        sleep(Duration::from_millis(5));
    }
    Ok(())
}
