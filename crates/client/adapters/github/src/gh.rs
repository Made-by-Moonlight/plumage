use std::env::var_os;
use std::ffi::{OsStr, OsString};
use std::io::ErrorKind;
use std::path::PathBuf;
use std::process::{Output, Stdio};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use plumage_client_app::{HostLogin, Toolchain, full_reason, tokens_withheld_from};
use serde::Deserialize;
use tokio::process::Command;
use tokio::time::timeout;

use crate::fault::GithubFault;

pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(30);

const AUTH_REQUIRED_EXIT_CODE: i32 = 4;

const NOT_LOGGED_IN: &str = "not logged into any";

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
pub struct GhCli {
    program: PathBuf,
    timeout: Duration,
    toolchain: Arc<Mutex<Toolchain>>,
}

impl GhCli {
    pub fn new() -> Self {
        Self {
            program: PathBuf::from("gh"),
            timeout: DEFAULT_TIMEOUT,
            toolchain: Arc::default(),
        }
    }

    pub fn with_program(program: PathBuf) -> Self {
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

    pub async fn api<I>(&self, host: &str, endpoint: &str, args: I) -> Result<Vec<u8>, GhFailure>
    where
        I: IntoIterator,
        I::Item: AsRef<OsStr>,
    {
        let mut all: Vec<OsString> = ["api", "--hostname", host].map(Into::into).into();
        all.extend(args.into_iter().map(|arg| arg.as_ref().to_owned()));
        let output = self.run(host, &format!("api {endpoint}"), &all).await?;

        let gh_output = GhOutput {
            code: output.status.code(),
            success: output.status.success(),
            stdout: output.stdout,
            stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
        };

        if gh_output.success {
            Ok(gh_output.stdout)
        } else {
            Err(classify_failure(endpoint, &gh_output))
        }
    }

    pub async fn login_to(&self, host: &str) -> HostLogin {
        match self.ask_login(host).await {
            Ok(login) => login,
            Err(GhFailure::Fault(GithubFault::Missing { .. })) => HostLogin::NoProgram,
            Err(GhFailure::Unreachable(why) | GhFailure::RateLimited(why)) => {
                HostLogin::Unreachable(why)
            }
            Err(GhFailure::Api { message, .. }) => HostLogin::Failed(message),
            Err(GhFailure::Fault(fault)) => HostLogin::Failed(full_reason(&fault)),
        }
    }

    async fn ask_login(&self, host: &str) -> Result<HostLogin, GhFailure> {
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
        let said = String::from_utf8_lossy(&status.stderr)
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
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
        args: &[impl AsRef<OsStr>],
    ) -> Result<Output, GhFailure> {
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
            .env("GH_PROMPT_DISABLED", "1")
            .env("NO_COLOR", "1")
            .stdin(Stdio::null())
            .kill_on_drop(true);
        let waited = timeout(self.timeout, command.output()).await;
        match waited {
            Ok(Ok(output)) => Ok(output),
            Ok(Err(source)) if source.kind() == ErrorKind::NotFound => {
                Err(GhFailure::Fault(GithubFault::Missing {
                    program: self.program.clone(),
                }))
            }
            Ok(Err(source)) => Err(GhFailure::Fault(GithubFault::Launch {
                program: self.program.clone(),
                source,
            })),
            Err(_elapsed) => Err(GhFailure::Unreachable(format!(
                "gh {what} timed out after {:?}",
                self.timeout
            ))),
        }
    }
}

#[derive(Debug)]
pub struct GhOutput {
    pub code: Option<i32>,
    pub success: bool,
    pub stdout: Vec<u8>,
    pub stderr: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApiErrorDetail {
    pub field: Option<String>,
    pub code: Option<String>,
    pub message: Option<String>,
}

#[derive(Debug)]
pub enum GhFailure {
    Unreachable(String),
    RateLimited(String),
    Api {
        endpoint: String,
        status: u16,
        message: String,
        errors: Vec<ApiErrorDetail>,
    },
    Fault(GithubFault),
}

#[derive(Debug, Deserialize)]
struct ApiErrorBody {
    #[serde(default)]
    message: String,
    #[serde(default)]
    errors: Vec<ApiErrorItem>,
    #[serde(default)]
    status: Option<StatusCode>,
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum StatusCode {
    Text(String),
    Number(u16),
}

impl StatusCode {
    fn as_u16(&self) -> Option<u16> {
        match self {
            Self::Text(text) => parse_three_digits(text.trim()),
            Self::Number(code) => Some(*code),
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum ApiErrorItem {
    Object {
        #[serde(default)]
        field: Option<String>,
        #[serde(default)]
        code: Option<String>,
        #[serde(default)]
        message: Option<String>,
    },
    Text(String),
}

impl ApiErrorItem {
    fn into_detail(self) -> ApiErrorDetail {
        match self {
            Self::Object {
                field,
                code,
                message,
            } => ApiErrorDetail {
                field,
                code,
                message,
            },
            Self::Text(message) => ApiErrorDetail {
                field: None,
                code: None,
                message: Some(message),
            },
        }
    }
}

pub fn classify_failure(endpoint: &str, output: &GhOutput) -> GhFailure {
    let (body_status, body_message, errors) =
        match serde_json::from_slice::<ApiErrorBody>(&output.stdout) {
            Ok(parsed) => (
                parsed.status.as_ref().and_then(StatusCode::as_u16),
                parsed.message,
                parsed
                    .errors
                    .into_iter()
                    .map(ApiErrorItem::into_detail)
                    .collect(),
            ),
            Err(_not_json) => (None, String::new(), Vec::new()),
        };

    let status = body_status.or_else(|| parse_http_status(&output.stderr));

    let stderr_summary = first_meaningful_line(&output.stderr);
    let reason = if !body_message.trim().is_empty() {
        body_message.trim().to_owned()
    } else if !stderr_summary.is_empty() {
        stderr_summary
    } else {
        match output.code {
            Some(code) => format!("gh exited with status {code}"),
            None => "gh terminated by signal".to_owned(),
        }
    };

    if output.code == Some(AUTH_REQUIRED_EXIT_CODE) || status == Some(401) {
        return GhFailure::Fault(GithubFault::NotAuthenticated { reason });
    }

    let limited = is_rate_limited(&reason, &output.stderr)
        || String::from_utf8_lossy(&output.stdout).contains("RATE_LIMITED");
    if status == Some(429) || (limited && matches!(status, Some(403 | 200) | None)) {
        return GhFailure::RateLimited(reason);
    }
    if let Some(code) = status {
        if (500..=599).contains(&code) {
            return GhFailure::Unreachable(reason);
        }
        return GhFailure::Api {
            endpoint: endpoint.to_owned(),
            status: code,
            message: reason,
            errors,
        };
    }

    if looks_unreachable(&output.stderr) {
        return GhFailure::Unreachable(reason);
    }

    GhFailure::Fault(GithubFault::Command {
        endpoint: endpoint.to_owned(),
        reason,
    })
}

fn parse_three_digits(raw: &str) -> Option<u16> {
    let mut value: u16 = 0;
    let mut count = 0_u8;
    for byte in raw.bytes() {
        if !byte.is_ascii_digit() || count >= 3 {
            return None;
        }
        value = value * 10 + u16::from(byte - b'0');
        count += 1;
    }
    (count == 3).then_some(value)
}

fn parse_http_status(stderr: &str) -> Option<u16> {
    let mut rest = stderr;
    while let Some((_before, after)) = rest.split_once("HTTP ") {
        let digits: String = after.chars().take_while(char::is_ascii_digit).collect();
        if let Some(code) = parse_three_digits(&digits) {
            return Some(code);
        }
        rest = after;
    }
    None
}

fn first_meaningful_line(stderr: &str) -> String {
    let Some(line) = stderr.lines().map(str::trim).find(|line| !line.is_empty()) else {
        return String::new();
    };
    line.strip_prefix("gh: ").unwrap_or(line).to_owned()
}

fn is_rate_limited(message: &str, stderr: &str) -> bool {
    let message_lower = message.to_ascii_lowercase();
    let stderr_lower = stderr.to_ascii_lowercase();
    message_lower.contains("rate limit") || stderr_lower.contains("rate limit")
}

fn looks_unreachable(stderr: &str) -> bool {
    let lower = stderr.to_ascii_lowercase();
    NETWORK_SIGNALS.iter().any(|signal| lower.contains(signal))
}
