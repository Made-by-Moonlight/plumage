use std::env::var_os;
use std::ffi::OsStr;
use std::io::ErrorKind;
use std::path::PathBuf;
use std::process::{Output, Stdio};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use plumage_client_app::{HostLogin, Toolchain, full_reason, tokens_withheld_from};
use serde::Deserialize;
use serde_json::Value;
use tokio::process::Command;
use tokio::time::timeout;

use crate::fault::GitlabFault;

const UNAUTHORIZED: u16 = 401;
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(30);

const MOST_REASON_CHARS: usize = 300;

const NOT_LOGGED_IN: &str = "has not been authenticated";

const NETWORK_SIGNALS: [&str; 17] = [
    "error connecting to",
    "dial tcp",
    "no such host",
    "connection refused",
    "connection reset",
    "network is unreachable",
    "host is unreachable",
    "i/o timeout",
    "timeout",
    "context deadline exceeded",
    "tls handshake",
    "eof",
    "temporary failure in name resolution",
    "could not resolve",
    "bad gateway",
    "service unavailable",
    "gateway timeout",
];

#[derive(Debug, Clone)]
pub struct GlabCli {
    program: PathBuf,
    timeout: Duration,
    toolchain: Arc<Mutex<Toolchain>>,
}

#[derive(Debug)]
pub enum GlabFailure {
    Unreachable(String),
    Api {
        host: String,
        endpoint: String,
        status: u16,
        message: String,
    },
    Fault(GitlabFault),
}

pub enum Unmet {
    Unreachable(String),
    Fault(GitlabFault),
}

impl GlabFailure {
    pub fn into_unmet(self) -> Unmet {
        match self {
            Self::Unreachable(reason) => Unmet::Unreachable(reason),
            Self::Api {
                host,
                status: UNAUTHORIZED,
                message,
                ..
            } => Unmet::Fault(GitlabFault::NotAuthenticated {
                host,
                reason: message,
            }),
            Self::Api {
                endpoint,
                status,
                message,
                ..
            } => Unmet::Fault(GitlabFault::Api {
                endpoint,
                status,
                message,
            }),
            Self::Fault(fault) => Unmet::Fault(fault),
        }
    }

    pub fn is_unknown_commit(&self) -> bool {
        match self {
            Self::Api {
                status: 404,
                message,
                ..
            } => message.contains("Commit Not Found"),
            Self::Api { .. } | Self::Unreachable(_) | Self::Fault(_) => false,
        }
    }

    pub fn has_status(&self, wanted: u16) -> bool {
        match self {
            Self::Api { status, .. } => *status == wanted,
            Self::Unreachable(_) | Self::Fault(_) => false,
        }
    }
}

impl GlabCli {
    pub fn new(program: PathBuf) -> Self {
        Self {
            program,
            timeout: DEFAULT_TIMEOUT,
            toolchain: Arc::default(),
        }
    }

    pub fn use_toolchain(&self, toolchain: &Toolchain) {
        *self.known_toolchain() = toolchain.clone();
    }

    fn known_toolchain(&self) -> MutexGuard<'_, Toolchain> {
        self.toolchain
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    pub fn with_timeout(mut self, limit: Duration) -> Self {
        self.timeout = limit;
        self
    }

    pub async fn api<I>(
        &self,
        host: &str,
        method: &str,
        endpoint: &str,
        fields: I,
    ) -> Result<Vec<u8>, GlabFailure>
    where
        I: IntoIterator,
        I::Item: AsRef<OsStr>,
    {
        let mut args: Vec<std::ffi::OsString> = ["api", "--hostname", host, "-X", method, endpoint]
            .into_iter()
            .map(Into::into)
            .collect();
        for field in fields {
            args.push("-f".into());
            args.push(field.as_ref().to_owned());
        }
        let output = self.run(host, endpoint, &args).await?;
        if output.status.success() {
            Ok(output.stdout)
        } else {
            Err(classify_failure(host, endpoint, &output))
        }
    }

    pub async fn login_to(&self, host: &str) -> HostLogin {
        match self.ask_login(host).await {
            Ok(login) => login,
            Err(GlabFailure::Fault(GitlabFault::Missing { .. })) => HostLogin::NoProgram,
            Err(GlabFailure::Unreachable(why)) => HostLogin::Unreachable(why),
            Err(GlabFailure::Api { message, .. }) => HostLogin::Failed(message),
            Err(GlabFailure::Fault(fault)) => HostLogin::Failed(full_reason(&fault)),
        }
    }

    async fn ask_login(&self, host: &str) -> Result<HostLogin, GlabFailure> {
        let user = self
            .run(
                host,
                "config get",
                &["config", "get", "user", "--host", host],
            )
            .await?;
        if user.status.success() && !user.stdout.trim_ascii().is_empty() {
            return Ok(HostLogin::LoggedIn);
        }
        let status = self
            .run(host, "auth status", &["auth", "status", "--hostname", host])
            .await?;
        if status.status.success() {
            return Ok(HostLogin::LoggedIn);
        }
        let said = flat(&String::from_utf8_lossy(&status.stderr));
        Ok(if said.contains(NOT_LOGGED_IN) {
            HostLogin::NotLoggedIn
        } else if looks_unreachable(&said) {
            HostLogin::Unreachable(said)
        } else if said.is_empty() {
            HostLogin::Failed("it gave no reason".to_owned())
        } else {
            HostLogin::Failed(said)
        })
    }

    async fn run(
        &self,
        host: &str,
        what: &str,
        args: &[impl AsRef<OsStr> + Sync],
    ) -> Result<Output, GlabFailure> {
        let path = self
            .known_toolchain()
            .path_before(&var_os("PATH").unwrap_or_default());
        let mut command = Command::new(&self.program);
        for name in tokens_withheld_from(host) {
            command.env_remove(name);
        }
        command
            .args(args)
            .current_dir("/")
            .env("PATH", path)
            .env("NO_PROMPT", "1")
            .env("NO_COLOR", "1")
            .env("GLAB_CHECK_UPDATE", "false")
            .env_remove("GLAB_USER")
            .env_remove("GITLAB_USER")
            .stdin(Stdio::null())
            .kill_on_drop(true);
        match timeout(self.timeout, command.output()).await {
            Ok(Ok(output)) => Ok(output),
            Ok(Err(source)) if source.kind() == ErrorKind::NotFound => {
                Err(GlabFailure::Fault(GitlabFault::Missing {
                    program: self.program.clone(),
                }))
            }
            Ok(Err(source)) => Err(GlabFailure::Fault(GitlabFault::Launch {
                program: self.program.clone(),
                source,
            })),
            Err(_elapsed) => Err(GlabFailure::Unreachable(format!(
                "glab {what} timed out after {:?}",
                self.timeout
            ))),
        }
    }
}

#[derive(Debug, Deserialize)]
struct ErrorBody {
    #[serde(default)]
    message: Value,
    #[serde(default)]
    error: Value,
}

fn classify_failure(host: &str, endpoint: &str, output: &Output) -> GlabFailure {
    let stderr = flat(&String::from_utf8_lossy(&output.stderr));
    let said = match serde_json::from_slice::<ErrorBody>(&output.stdout) {
        Ok(body) if !body.message.is_null() => words_of(&body.message),
        Ok(body) => words_of(&body.error),
        Err(_not_json) => String::new(),
    };
    let reason: String = if !said.is_empty() {
        said
    } else if !stderr.is_empty() {
        stderr.clone()
    } else {
        "glab gave no reason".to_owned()
    }
    .chars()
    .take(MOST_REASON_CHARS)
    .collect();

    match http_status(&stderr) {
        Some(status) if status == 429 || (500..=599).contains(&status) => {
            GlabFailure::Unreachable(reason)
        }
        Some(status) => GlabFailure::Api {
            host: host.to_owned(),
            endpoint: endpoint.to_owned(),
            status,
            message: reason,
        },
        None if looks_unreachable(&stderr) => GlabFailure::Unreachable(reason),
        None if stderr.contains("glab auth login") => {
            GlabFailure::Fault(GitlabFault::NotAuthenticated {
                host: host.to_owned(),
                reason,
            })
        }
        None => GlabFailure::Fault(GitlabFault::Command {
            endpoint: endpoint.to_owned(),
            reason,
        }),
    }
}

fn words_of(value: &Value) -> String {
    match value {
        Value::Null => String::new(),
        Value::String(text) => text.trim().to_owned(),
        Value::Bool(_) | Value::Number(_) => value.to_string(),
        Value::Array(items) => items.iter().map(words_of).collect::<Vec<_>>().join("; "),
        Value::Object(fields) => fields
            .iter()
            .map(|(field, value)| format!("{field}: {}", words_of(value)))
            .collect::<Vec<_>>()
            .join("; "),
    }
}

fn flat(stderr: &str) -> String {
    let joined = stderr.split_whitespace().collect::<Vec<_>>().join(" ");
    let bare = joined.strip_prefix("ERROR ").unwrap_or(&joined);
    bare.strip_prefix("glab: ").unwrap_or(bare).to_owned()
}

fn http_status(stderr: &str) -> Option<u16> {
    let mut rest = stderr;
    while let Some((_before, after)) = rest.split_once("HTTP ") {
        let digits: String = after.chars().take_while(char::is_ascii_digit).collect();
        if let (3, Ok(status)) = (digits.len(), digits.parse()) {
            return Some(status);
        }
        rest = after;
    }
    None
}

fn looks_unreachable(stderr: &str) -> bool {
    let lower = stderr.to_ascii_lowercase();
    NETWORK_SIGNALS.iter().any(|signal| lower.contains(signal))
}
