use std::collections::BTreeMap;
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use serde_json::{Value, json};

#[derive(Debug, Clone, Default)]
pub struct Rules {
    pub root: PathBuf,
    pub accepts: Option<&'static str>,
    pub sends_on_to: Option<String>,
    pub takes_no_large_files: bool,
    pub slow_with_large_files: Duration,
}

#[derive(Debug, Clone)]
pub struct Server {
    pub host: String,
    logins_seen: Arc<Mutex<Vec<String>>>,
    asked_for: Arc<Mutex<Vec<String>>>,
}

struct Request {
    method: String,
    path: String,
    query: String,
    headers: BTreeMap<String, String>,
    body: Vec<u8>,
}

impl Server {
    pub fn start(rules: Rules) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let server = Self {
            host: listener.local_addr().unwrap().to_string(),
            logins_seen: Arc::default(),
            asked_for: Arc::default(),
        };
        let recorder = server.clone();
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let (rules, server) = (rules.clone(), recorder.clone());
                thread::spawn(move || server.answer(stream, &rules));
            }
        });
        server
    }

    pub fn address(&self) -> String {
        format!("http://{}/remote.git", self.host)
    }

    pub fn logins_seen(&self) -> Vec<String> {
        self.logins_seen.lock().unwrap().clone()
    }
}

fn read_request(reader: &mut BufReader<TcpStream>) -> Option<Request> {
    let mut line = String::new();
    reader.read_line(&mut line).unwrap_or(0);
    let mut words = line.split_whitespace();
    let (method, target) = (words.next()?.to_owned(), words.next()?.to_owned());
    let mut headers = BTreeMap::new();
    loop {
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        let Some((name, value)) = line.trim().split_once(':') else {
            break;
        };
        headers.insert(name.to_ascii_lowercase(), value.trim().to_owned());
    }
    if headers.contains_key("expect") {
        reader
            .get_mut()
            .write_all(b"HTTP/1.1 100 Continue\r\n\r\n")
            .unwrap();
    }
    let mut body = Vec::new();
    if headers.contains_key("transfer-encoding") {
        loop {
            let mut size = String::new();
            reader.read_line(&mut size).unwrap();
            let size = usize::from_str_radix(size.trim(), 16).unwrap();
            let mut piece = vec![0; size + 2];
            reader.read_exact(&mut piece).unwrap();
            if size == 0 {
                break;
            }
            body.extend_from_slice(&piece[..size]);
        }
    } else if let Some(length) = headers.get("content-length") {
        body = vec![0; length.parse().unwrap()];
        reader.read_exact(&mut body).unwrap();
    }
    let (path, query) = target.split_once('?').unwrap_or((&target, ""));
    Some(Request {
        method,
        path: path.to_owned(),
        query: query.to_owned(),
        headers,
        body,
    })
}

fn reply(stream: &mut TcpStream, status: &str, headers: &str, body: &[u8]) {
    let head = format!(
        "HTTP/1.1 {status}\r\nConnection: close\r\nContent-Length: {}\r\n{headers}\r\n",
        body.len()
    );
    drop(stream.write_all(head.as_bytes()));
    drop(stream.write_all(body));
}

impl Server {
    pub fn asked_for(&self, what: &str) -> usize {
        let asked = self.asked_for.lock().unwrap();
        asked.iter().filter(|one| one.starts_with(what)).count()
    }

    fn answer(&self, stream: TcpStream, rules: &Rules) {
        let mut reader = BufReader::new(stream);
        let Some(request) = read_request(&mut reader) else {
            return;
        };
        let mut stream = reader.into_inner();
        let asked = format!("{} {}", request.method, request.path);
        self.asked_for.lock().unwrap().push(asked);
        let login = request.headers.get("authorization");
        self.logins_seen.lock().unwrap().extend(login.cloned());
        if let Some(elsewhere) = &rules.sends_on_to {
            let to = format!(
                "Location: http://{elsewhere}{}?{}\r\n",
                request.path, request.query
            );
            reply(&mut stream, "302 Found", &to, b"");
        } else if let Some(object) = request.path.strip_prefix("/large/") {
            thread::sleep(rules.slow_with_large_files);
            serve_object(&mut stream, &request, &rules.root, object);
        } else if rules.accepts.is_some() && login.map(String::as_str) != rules.accepts {
            let ask = "WWW-Authenticate: Basic realm=\"test\"\r\n";
            reply(&mut stream, "401 Unauthorized", ask, b"");
        } else if request.path.ends_with("/info/lfs/objects/batch") {
            self.serve_batch(&mut stream, &request, rules);
        } else {
            serve_git(&mut stream, &request, &rules.root);
        }
    }

    fn serve_batch(&self, stream: &mut TcpStream, request: &Request, rules: &Rules) {
        let asked: Value = serde_json::from_slice(&request.body).unwrap();
        let operation = asked["operation"].as_str().unwrap();
        if operation == "upload" && rules.takes_no_large_files {
            reply(
                stream,
                "403 Forbidden",
                "",
                b"{\"message\":\"the store is full\"}",
            );
            return;
        }
        let objects: Vec<Value> = asked["objects"]
            .as_array()
            .unwrap()
            .iter()
            .map(|object| {
                let id = object["oid"].as_str().unwrap();
                let there = object_at(&rules.root, id).exists();
                let action =
                    json!({ operation: { "href": format!("http://{}/large/{id}", self.host) } });
                let mut answer =
                    json!({ "oid": id, "size": object["size"], "authenticated": true });
                if operation == "download" && !there {
                    answer["error"] = json!({ "code": 404, "message": "no such object" });
                } else if operation == "download" || !there {
                    answer["actions"] = action;
                }
                answer
            })
            .collect();
        let body = json!({ "transfer": "basic", "objects": objects }).to_string();
        let kind = "Content-Type: application/vnd.git-lfs+json\r\n";
        reply(stream, "200 OK", kind, body.as_bytes());
    }
}

pub fn object_at(root: &Path, id: &str) -> PathBuf {
    let store = root.join("remote.git/lfs/objects");
    store.join(&id[..2]).join(&id[2..4]).join(id)
}

fn serve_object(stream: &mut TcpStream, request: &Request, root: &Path, id: &str) {
    let path = object_at(root, id);
    if request.method == "PUT" {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, &request.body).unwrap();
        reply(stream, "200 OK", "", b"");
    } else {
        reply(stream, "200 OK", "", &fs::read(&path).unwrap());
    }
}

fn serve_git(stream: &mut TcpStream, request: &Request, root: &Path) {
    let header = |name: &str| request.headers.get(name).cloned().unwrap_or_default();
    let mut child = Command::new("git")
        .arg("http-backend")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_PROJECT_ROOT", root)
        .env("GIT_HTTP_EXPORT_ALL", "1")
        .env("REMOTE_USER", "someone")
        .env("REQUEST_METHOD", &request.method)
        .env("PATH_INFO", &request.path)
        .env("QUERY_STRING", &request.query)
        .env("CONTENT_TYPE", header("content-type"))
        .env("CONTENT_LENGTH", request.body.len().to_string())
        .env("HTTP_CONTENT_ENCODING", header("content-encoding"))
        .env("GIT_PROTOCOL", header("git-protocol"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    let body = request.body.clone();
    let feed = thread::spawn(move || drop(input.write_all(&body)));
    let output = child.wait_with_output().unwrap().stdout;
    feed.join().unwrap();
    let split = output
        .windows(4)
        .position(|four| four == b"\r\n\r\n")
        .unwrap_or(output.len().saturating_sub(4));
    let head = String::from_utf8_lossy(&output[..split]).into_owned();
    let mut status = "200 OK".to_owned();
    let mut headers = String::new();
    for line in head.lines() {
        if let Some(other) = line.strip_prefix("Status: ") {
            other.clone_into(&mut status);
        } else {
            headers.push_str(line);
            headers.push_str("\r\n");
        }
    }
    reply(stream, &status, &headers, &output[split + 4..]);
}
