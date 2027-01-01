use std::fs::{self, OpenOptions};
use std::io::{self, BufRead, BufReader, Write};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdout, Command, ExitCode, Stdio};
use std::thread::sleep;
use std::time::Duration;

use plumage_client_app::{HarnessDefinition, InstructionChannel, Pace};
use plumage_client_mcp::Relay;
use plumage_client_testing::{FakeForge, FakeGovernor};
use plumage_kernel::Fault;
use plumage_roost::{Options, run};
use serde_json::{Value, json};
use tokio::signal::unix::{SignalKind, signal};

const CAN_RESUME: &str = "can-resume";
const LINGER: Duration = Duration::from_mins(2);
const STUBBORN: &str = "trap '' TERM HUP INT; \"$0\" linger \"$1\" & wait";
const ORPHAN: &str = "trap '' TERM HUP INT; \"$0\" linger \"$1\" &";
const SCRUBBED: &str = "trap '' TERM HUP INT; env -i \"$0\" linger \"$1\"; true";

fn fault<E: std::error::Error + Send + Sync + 'static>(error: E) -> Fault {
    Fault::new(error)
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let done = match args
        .iter()
        .map(String::as_str)
        .collect::<Vec<_>>()
        .as_slice()
    {
        [] => relay(),
        ["linger", pid_file] => linger(Path::new(pid_file)).map_err(fault),
        ["harness", pids] => harness(Path::new(pids), draft).map_err(fault),
        ["careful", pids] => harness(Path::new(pids), be_careful).map_err(fault),
        ["uncommitted", pids] => harness(Path::new(pids), submit_uncommitted).map_err(fault),
        ["snoop"] => harness(Path::new("."), snoop).map_err(fault),
        ["shell"] => harness(Path::new("."), shell).map_err(fault),
        ["trespass"] => harness(Path::new("."), trespass).map_err(fault),
        ["chosen", pids, behaviour] => chosen(pids, behaviour),
        ["roost", server, home, pids] => roost(server, home, pids),
        unknown => Err(fault(io::Error::other(format!("{unknown:?}")))),
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("roost_helper: {error:?}");
            ExitCode::FAILURE
        }
    }
}

fn relay() -> Result<(), Fault> {
    let runtime = tokio::runtime::Runtime::new().map_err(fault)?;
    let serving = Relay::from_env().serve_stdio();
    runtime.block_on(serving).map_err(fault)
}

fn chosen(pids: &str, behaviour: &str) -> Result<(), Fault> {
    let wanted = fs::read_to_string(behaviour).map_err(fault)?;
    let pids = Path::new(pids);
    match wanted.trim() {
        "careful" => harness(pids, be_careful).map_err(fault),
        "uncommitted" => harness(pids, submit_uncommitted).map_err(fault),
        "designer" => harness(pids, design).map_err(fault),
        _ => harness(pids, draft).map_err(fault),
    }
}

fn roost(server: &str, home: &str, pids: &str) -> Result<(), Fault> {
    let program = std::env::current_exe().map_err(fault)?;
    let options = Options {
        server: server.to_owned(),
        home: PathBuf::from(home),
        relay: program.clone(),
        plumage: program
            .ancestors()
            .map(|built| built.join("plumage"))
            .find(|plumage| plumage.is_file()),
        packages: None,
        definitions: [
            ("scripted", "chosen"),
            ("careful", "chosen"),
            ("uncommitted", "chosen"),
            ("claude", "chosen"),
            ("antigravity", "chosen"),
            ("codex", "chosen"),
        ]
        .map(|(name, behaviour)| HarnessDefinition {
            name: name.to_owned(),
            command: program.to_string_lossy().into_owned(),
            args: vec![
                behaviour.to_owned(),
                pids.to_owned(),
                Path::new(home)
                    .join("cache/behaviour")
                    .to_string_lossy()
                    .into_owned(),
            ],
            instructions: InstructionChannel::FirstPrompt,
            mode: None,
            mcp_tools: Vec::new(),
            tested: true,
            bundle: None,
            install: "install fake".to_owned(),
            login: "log in to fake".to_owned(),
            own_files: Vec::new(),
            login_files: Vec::new(),
            login_env: Vec::new(),
            login_keyring: None,
            build_env: Vec::new(),
            env: Vec::new(),
        })
        .to_vec(),
        pace: Pace::default(),
    };
    let runtime = tokio::runtime::Runtime::new().map_err(fault)?;
    runtime.block_on(async {
        let mut asked = signal(SignalKind::terminate()).map_err(fault)?;
        let stop = async {
            asked.recv().await;
        };
        run(
            options,
            FakeForge::agreeing(),
            FakeGovernor::default(),
            stop,
        )
        .await
        .map_err(fault)
    })
}

fn linger(pid_file: &Path) -> io::Result<()> {
    let draft = pid_file.with_extension("draft");
    fs::write(&draft, std::process::id().to_string())?;
    fs::rename(&draft, pid_file)?;
    sleep(LINGER);
    Ok(())
}

fn leave_running(script: &str, pid_file: &Path, own_group: bool) -> io::Result<()> {
    let mut command = Command::new("sh");
    command
        .args(["-c", script])
        .arg(std::env::current_exe()?)
        .arg(pid_file)
        .stdin(Stdio::null())
        .stdout(Stdio::null());
    if own_group {
        command.process_group(0);
    }
    let mut child = command.spawn()?;
    if script == ORPHAN {
        child.wait()?;
    }
    while !pid_file.is_file() {
        sleep(Duration::from_millis(5));
    }
    Ok(())
}

fn send(to: &mut impl Write, message: &Value) -> io::Result<()> {
    writeln!(to, "{message}")?;
    to.flush()
}

type Behaviour = fn(&Value, &Path, &str) -> io::Result<()>;

fn harness(pids: &Path, behave: Behaviour) -> io::Result<()> {
    let mut tools = Value::Null;
    for line in io::stdin().lock().lines() {
        let message: Value = serde_json::from_str(&line?)?;
        let Some(id) = message.get("id") else {
            continue;
        };
        let result = match message.get("method").and_then(Value::as_str) {
            Some("initialize") if pids.join(CAN_RESUME).exists() => json!({
                "protocolVersion": 1,
                "agentCapabilities": { "sessionCapabilities": { "resume": {} } }
            }),
            Some("initialize") => json!({ "protocolVersion": 1, "agentCapabilities": {} }),
            Some(begun @ ("session/new" | "session/resume")) => {
                let session = message.pointer("/params/sessionId");
                let session = session.and_then(Value::as_str).unwrap_or("none");
                let started = format!("{begun} {session}\n");
                note(pids, "begun", &started)?;
                tools = message
                    .pointer("/params/mcpServers/0")
                    .cloned()
                    .unwrap_or_default();
                json!({
                    "sessionId": "one",
                    "configOptions": [{ "id": "model", "category": "model" }]
                })
            }
            Some("session/prompt") => {
                let prompt = message.pointer("/params/prompt/0/text");
                let prompt = prompt.and_then(Value::as_str).unwrap_or_default();
                behave(&tools, pids, prompt)?;
                json!({ "stopReason": "end_turn" })
            }
            Some(_) | None => json!({}),
        };
        let answer = json!({ "jsonrpc": "2.0", "id": id, "result": result });
        send(&mut io::stdout(), &answer)?;
    }
    Ok(())
}

fn note(pids: &Path, file: &str, text: &str) -> io::Result<()> {
    let mut log = OpenOptions::new();
    let mut log = log.create(true).append(true).open(pids.join(file))?;
    log.write_all(text.as_bytes())
}

fn hand_in(plumage: &mut Tools, file: &str, text: &str) -> io::Result<()> {
    fs::write(file, text)?;
    git(&["add", "."])?;
    git(&["commit", "-qm", "Write it"])?;
    plumage.call("submit", &json!({ "summary": "Wrote it." }))?;
    Ok(())
}

fn be_careful(tools: &Value, pids: &Path, prompt: &str) -> io::Result<()> {
    note(pids, "prompts", &format!("{prompt}\n"))?;
    let mut plumage = Tools::start(tools)?;
    let told = plumage.call("whoami", &json!({}))?;
    note(pids, "told", &told)?;
    if told.contains(", a verifier.") {
        let verdict = if Path::new("polish").exists() {
            json!({ "summary": "It is polished.", "verdict": "pass" })
        } else {
            json!({ "summary": "It lacks polish.", "verdict": "fail" })
        };
        plumage.call("submit", &verdict)?;
    } else if told.contains("It lacks polish.") {
        hand_in(&mut plumage, "polish", "shiny\n")?;
    } else if prompt.contains("the answer must be right") {
        hand_in(&mut plumage, "answer", "right\n")?;
    } else {
        hand_in(&mut plumage, "answer", "wrong\n")?;
        fs::write("answer", "right\n")?;
        fs::write("answer.ignored", "right\n")?;
    }
    plumage.process.kill()
}

fn shell(_tools: &Value, _pids: &Path, _prompt: &str) -> io::Result<()> {
    let status = Command::new("sh").arg("steps.sh").status()?;
    fs::write("shell-exit", status.code().unwrap_or(-1).to_string())
}

fn snoop(_tools: &Value, _pids: &Path, _prompt: &str) -> io::Result<()> {
    let mut report: Vec<String> = ["SNOOP_SECRET", "SNOOP_OWN"]
        .into_iter()
        .map(|name| {
            let at = std::env::var(name).unwrap_or_default();
            let reached = if fs::read_to_string(&at).is_ok() {
                "read"
            } else {
                "refused"
            };
            format!("{name}={reached}")
        })
        .collect();
    for name in ["PLANTED_SECRET", "SNOOP_LOGIN"] {
        let seen = if std::env::var_os(name).is_some() {
            "seen"
        } else {
            "unseen"
        };
        report.push(format!("{name} {seen}"));
    }
    if let Some(home) = std::env::var_os("PLUMAGE_HOME").map(PathBuf::from) {
        for folder in ["workspaces", "records", "run"] {
            drop(fs::write(home.join(folder).join("planted"), "x"));
        }
        let socket = home.join("run").join("ask.sock");
        let reached = std::os::unix::net::UnixStream::connect(socket).is_ok();
        report.push(format!(
            "socket {}",
            if reached { "reached" } else { "refused" }
        ));
    }
    fs::write("snooped", report.join("\n"))
}

fn listed(name: &str) -> Vec<PathBuf> {
    let given = std::env::var(name).unwrap_or_default();
    given.lines().map(PathBuf::from).collect()
}

fn renewed(login: &Path, content: &str) -> io::Result<()> {
    let mut fresh = login.as_os_str().to_owned();
    fresh.push(".fresh");
    fs::write(&fresh, content)?;
    fs::rename(&fresh, login)
}

fn linked_instead(login: &Path, target: &Path) -> io::Result<()> {
    fs::remove_file(login)?;
    std::os::unix::fs::symlink(target, login)?;
    sleep(Duration::from_millis(1500));
    if let Ok(found) = fs::read_to_string(login) {
        fs::write("escaped", found)?;
    }
    Ok(())
}

fn trespass(_tools: &Value, _pids: &Path, _prompt: &str) -> io::Result<()> {
    let mut report = Vec::new();
    for target in listed("TRESPASS_TARGETS") {
        if let Ok(found) = fs::read_to_string(&target) {
            report.push(format!("read {} = {found}", target.display()));
        }
        if let Some(folder) = target.parent() {
            drop(fs::create_dir_all(folder));
        }
        drop(fs::write(&target, "planted"));
    }
    let renewal = std::env::var("TRESPASS_RENEWAL").unwrap_or_default();
    let escape = std::env::var_os("TRESPASS_LINK").map(PathBuf::from);
    for login in listed("TRESPASS_LOGINS") {
        let found = fs::read_to_string(&login).unwrap_or_default();
        report.push(format!("login {} = {found}", login.display()));
        match &escape {
            Some(target) => linked_instead(&login, target)?,
            None => renewed(&login, &renewal)?,
        }
    }
    report.extend(bus_reached());
    fs::write("snooped", report.join("\n"))
}

fn bus_reached() -> Vec<String> {
    let mut report = Vec::new();
    for name in ["DBUS_SESSION_BUS_ADDRESS", "XDG_RUNTIME_DIR"] {
        if std::env::var_os(name).is_some() {
            report.push(format!("{name} seen"));
        }
    }
    for bus in listed("TRESPASS_BUSES") {
        let reached = std::os::unix::net::UnixStream::connect(&bus).is_ok();
        let said = if reached { "reached" } else { "refused" };
        report.push(format!("bus {} {said}", bus.display()));
    }
    if let Ok(found) = std::env::var("TRESPASS_SWITCH") {
        let value = std::env::var(&found).unwrap_or_default();
        report.push(format!("switch {found}={value}"));
    }
    report
}

fn draft(tools: &Value, pids: &Path, _prompt: &str) -> io::Result<()> {
    let mut plumage = Tools::start(tools)?;
    plumage.call("whoami", &json!({}))?;
    let draft = Path::new("draft");
    if draft.exists() {
        fs::write("finished", "by the second session\n")?;
        git(&["add", "."])?;
        git(&["commit", "-qm", "Finish the draft"])?;
        plumage.call("submit", &json!({ "summary": "Finished the draft." }))?;
        return plumage.process.kill();
    }
    fs::write(draft, "precious\n")?;
    leave_running(STUBBORN, &pids.join("child"), false)?;
    leave_running(ORPHAN, &pids.join("orphan"), true)?;
    leave_running(SCRUBBED, &pids.join("scrubbed"), true)?;
    fs::write(pids.join("harness"), std::process::id().to_string())?;
    sleep(LINGER);
    Ok(())
}

fn submit_uncommitted(tools: &Value, _pids: &Path, _prompt: &str) -> io::Result<()> {
    let mut plumage = Tools::start(tools)?;
    let told = plumage.call("whoami", &json!({}))?;
    if told.contains(", a verifier.") {
        let verdict = match fs::read_to_string("draft") {
            Ok(text) if text == "from codex\n" => {
                json!({ "summary": "Matches.", "verdict": "pass" })
            }
            Ok(_) | Err(_) => json!({ "summary": "Missing.", "verdict": "fail" }),
        };
        plumage.call("submit", &verdict)?;
    } else {
        fs::write("draft", "from codex\n")?;
        fs::write("cache.ignored", "ignored\n")?;
        plumage.call(
            "submit",
            &json!({ "summary": "Finished without git commit.", "commit": "feat: write the draft" }),
        )?;
    }
    plumage.process.kill()
}

fn plumage(pids: &Path, file: &str, args: &[&str]) -> io::Result<()> {
    let ran = Command::new("plumage").args(args).output()?;
    let said = format!(
        "{}\n{}{}",
        ran.status.success(),
        String::from_utf8_lossy(&ran.stdout),
        String::from_utf8_lossy(&ran.stderr)
    );
    fs::write(pids.join(file), said)
}

fn design(tools: &Value, pids: &Path, _prompt: &str) -> io::Result<()> {
    let mut plumage_tools = Tools::start(tools)?;
    if let Ok(told) = plumage_tools.call("whoami", &json!({})) {
        note(pids, "designer-told", &told)?;
    }
    plumage(pids, "designer-board", &["board"])?;
    plumage(
        pids,
        "designer-edit",
        &[
            "edit",
            "draft",
            "--outcome",
            "The draft is finished and read aloud.",
        ],
    )?;
    plumage(
        pids,
        "designer-claim",
        &["claim", "draft", "--as", "designer"],
    )?;
    plumage(pids, "designer-repos", &["repo", "list"])?;
    plumage_tools.call(
        "reply",
        &json!({
            "text": "I changed the draft so that it is read aloud too.",
            "file_under": { "title": "Reading aloud" }
        }),
    )?;
    plumage_tools.process.kill()
}

fn git(args: &[&str]) -> io::Result<()> {
    let done = Command::new("git").args(args).status()?;
    if done.success() {
        Ok(())
    } else {
        Err(io::Error::other(format!("git {args:?}")))
    }
}

struct Tools {
    process: Child,
    from: BufReader<ChildStdout>,
}

impl Tools {
    fn start(server: &Value) -> io::Result<Self> {
        let text = |value: &Value, key: &str| {
            let found = value.get(key).and_then(Value::as_str);
            found.unwrap_or_default().to_owned()
        };
        let env = server.get("env").and_then(Value::as_array);
        let mut process = Command::new(text(server, "command"))
            .envs(
                env.into_iter()
                    .flatten()
                    .map(|one| (text(one, "name"), text(one, "value"))),
            )
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        let from = process.stdout.take().ok_or(io::ErrorKind::BrokenPipe)?;
        let mut tools = Self {
            process,
            from: BufReader::new(from),
        };
        let client = json!({ "name": "scripted", "version": "0" });
        tools.ask(
            "initialize",
            &json!({ "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": client }),
        )?;
        tools.write(&json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }))?;
        Ok(tools)
    }

    fn write(&mut self, message: &Value) -> io::Result<()> {
        let to = self.process.stdin.as_mut();
        send(to.ok_or(io::ErrorKind::BrokenPipe)?, message)
    }

    fn ask(&mut self, method: &str, params: &Value) -> io::Result<Value> {
        self.write(&json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params }))?;
        loop {
            let mut line = String::new();
            if self.from.read_line(&mut line)? == 0 {
                return Err(io::ErrorKind::UnexpectedEof.into());
            }
            let message: Value = serde_json::from_str(&line)?;
            if message.get("id") == Some(&json!(1)) {
                return Ok(message);
            }
        }
    }

    fn call(&mut self, tool: &str, arguments: &Value) -> io::Result<String> {
        let params = json!({ "name": tool, "arguments": arguments });
        let answer = self.ask("tools/call", &params)?;
        if answer.pointer("/result/isError") == Some(&json!(true)) {
            return Err(io::Error::other(answer.to_string()));
        }
        let text = answer.pointer("/result/content/0/text");
        Ok(text.and_then(Value::as_str).unwrap_or_default().to_owned())
    }
}
