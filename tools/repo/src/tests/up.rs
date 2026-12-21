use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant};

fn script() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../dev/up.sh")
}

fn fake(dir: &Path, name: &str, body: &str) -> PathBuf {
    let path = dir.join(name);
    let pid_file = dir.join(format!("{name}.pid"));
    fs::write(
        &path,
        format!(
            "#!/usr/bin/env bash\necho $$ > \"{0}.tmp\"\nmv \"{0}.tmp\" \"{0}\"\n{body}\n",
            pid_file.display()
        ),
    )
    .expect("write");
    Command::new("chmod")
        .arg("+x")
        .arg(&path)
        .status()
        .expect("chmod");
    path
}

fn start(dir: &Path, server_body: &str, worker_body: &str) -> Child {
    let server = fake(dir, "server", server_body);
    let worker = fake(dir, "worker", worker_body);
    Command::new(script())
        .arg(&server)
        .arg(&worker)
        .stdout(Stdio::null())
        .spawn()
        .expect("up starts")
}

fn pid_of(dir: &Path, name: &str) -> String {
    let file = dir.join(format!("{name}.pid"));
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        if let Ok(pid) = fs::read_to_string(&file) {
            return pid.trim().to_owned();
        }
        sleep(Duration::from_millis(20));
    }
    panic!("{name} never started");
}

fn alive(pid: &str) -> bool {
    Command::new("kill")
        .args(["-0", pid])
        .stderr(Stdio::null())
        .status()
        .expect("kill runs")
        .success()
}

fn gone_soon(pid: &str) -> bool {
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        if !alive(pid) {
            return true;
        }
        sleep(Duration::from_millis(20));
    }
    false
}

fn terminate(up: &mut Child) {
    Command::new("kill")
        .args(["-TERM", &up.id().to_string()])
        .status()
        .expect("kill runs");
    up.wait().expect("up exits");
}

fn scratch(label: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("plumage-up-{}-{label}", std::process::id()));
    fs::create_dir_all(&dir).expect("mkdir");
    dir
}

#[test]
fn stopping_up_leaves_neither_process_behind() {
    let dir = scratch("stop");
    let mut up = start(&dir, "exec sleep 300", "exec sleep 300");
    let server = pid_of(&dir, "server");
    let worker = pid_of(&dir, "worker");
    terminate(&mut up);
    assert!(gone_soon(&server));
    assert!(gone_soon(&worker));
    fs::remove_dir_all(&dir).expect("cleanup");
}

#[test]
fn the_server_stays_up_when_the_worker_exits() {
    let dir = scratch("worker-exit");
    let mut up = start(&dir, "exec sleep 300", "exit 0");
    let server = pid_of(&dir, "server");
    sleep(Duration::from_millis(500));
    assert!(alive(&server));
    assert!(up.try_wait().expect("poll").is_none());
    terminate(&mut up);
    assert!(gone_soon(&server));
    fs::remove_dir_all(&dir).expect("cleanup");
}

#[test]
fn up_says_it_starts_no_dependencies() {
    let dir = scratch("says");
    let server = fake(&dir, "server", "exit 0");
    let worker = fake(&dir, "worker", "exit 0");
    let out = Command::new(script())
        .arg(&server)
        .arg(&worker)
        .output()
        .expect("up runs");
    assert!(String::from_utf8_lossy(&out.stdout).contains("no dependencies"));
    fs::remove_dir_all(&dir).expect("cleanup");
}
