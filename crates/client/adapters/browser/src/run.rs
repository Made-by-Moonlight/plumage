use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use tokio::process::Command;

use crate::crop::{CropError, without_empty_foot};
use crate::find::Browser;

const WAIT: Duration = Duration::from_secs(60);
const WIDTH: u32 = 1280;
const HEIGHT: u32 = 8000;
const KEPT_OF_COMPLAINT: usize = 400;
const POLICY: &str = "default-src 'none'; img-src data:; style-src 'unsafe-inline'; \
                      font-src data:; media-src data:; script-src 'none'";

#[derive(Debug, thiserror::Error)]
pub enum RenderError {
    #[error("{0}")]
    Setup(String),
    #[error("it did not finish in {} seconds", WAIT.as_secs())]
    TooSlow,
    #[error("{0}")]
    Failed(String),
    #[error("it made no picture{0}")]
    NoPicture(String),
    #[error("{0}")]
    Crop(#[source] CropError),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Isolation {
    None,
    Bubblewrap(PathBuf),
    SandboxExec(PathBuf),
}

impl Isolation {
    pub fn of_this_machine(path: Option<&std::ffi::OsStr>) -> Self {
        let find = |name: &str| {
            path.map(std::env::split_paths)
                .into_iter()
                .flatten()
                .map(|folder| folder.join(name))
                .find(|candidate| candidate.is_file())
        };
        match std::env::consts::OS {
            "linux" => find("bwrap").map_or(Self::None, Self::Bubblewrap),
            "macos" => find("sandbox-exec")
                .or_else(|| Some(PathBuf::from("/usr/bin/sandbox-exec")).filter(|at| at.is_file()))
                .map_or(Self::None, Self::SandboxExec),
            _ => Self::None,
        }
    }

    fn sandboxed(&self) -> bool {
        *self != Self::None
    }

    fn command(&self, browser: &Path, folder: &Path) -> Command {
        match self {
            Self::None => Command::new(browser),
            Self::Bubblewrap(program) => {
                let mut command = Command::new(program);
                command
                    .args(["--die-with-parent", "--unshare-all", "--ro-bind", "/", "/"])
                    .args(["--dev", "/dev", "--proc", "/proc", "--tmpfs", "/tmp"])
                    .arg("--bind")
                    .arg(folder)
                    .arg(folder);
                if let Some(home) = browser.parent() {
                    command.arg("--ro-bind").arg(home).arg(home);
                }
                command.arg("--").arg(browser);
                command
            }
            Self::SandboxExec(program) => {
                let mut command = Command::new(program);
                command
                    .arg("-p")
                    .arg("(version 1)(allow default)(deny network*)")
                    .arg(browser);
                command
            }
        }
    }
}

fn after_open(lower: &str, tag: &str) -> Option<usize> {
    let mut at = 0;
    while let Some(found) = lower.get(at..)?.find('<') {
        let start = at + found;
        let rest = lower.get(start..)?;
        if rest.starts_with("<!--") {
            at = start + rest.find("-->").map_or(rest.len(), |end| end + 3);
            continue;
        }
        let named = rest.strip_prefix(tag).is_some_and(|after| {
            after
                .chars()
                .next()
                .is_some_and(|next| next.is_ascii_whitespace() || next == '>' || next == '/')
        });
        if named {
            return rest.find('>').map(|end| start + end + 1);
        }
        at = start + 1;
    }
    None
}

fn with_policy(html: &str) -> String {
    let meta = format!("<meta http-equiv=\"Content-Security-Policy\" content=\"{POLICY}\">");
    let lower = html.to_ascii_lowercase();
    let at = after_open(&lower, "<head")
        .or_else(|| after_open(&lower, "<!doctype"))
        .unwrap_or(0);
    let (before, after) = html.split_at_checked(at).unwrap_or(("", html));
    format!("{before}{meta}{after}")
}

fn arguments(page: &Path, picture: &Path, profile: &Path, isolated: bool) -> Vec<OsString> {
    let mut args: Vec<OsString> = [
        "--headless",
        "--disable-gpu",
        "--hide-scrollbars",
        "--no-first-run",
        "--disable-extensions",
        "--disable-crash-reporter",
        "--disable-breakpad",
        "--disable-dev-shm-usage",
        "--force-device-scale-factor=1",
        "--host-resolver-rules=MAP * ~NOTFOUND",
        "--proxy-server=socks5://127.0.0.1:1",
    ]
    .map(OsString::from)
    .to_vec();
    if isolated {
        args.push("--no-sandbox".into());
    }
    let mut value = |flag: &str, path: &Path| {
        let mut joined = OsString::from(flag);
        joined.push(path);
        args.push(joined);
    };
    value("--user-data-dir=", profile);
    value("--screenshot=", picture);
    args.push(format!("--window-size={WIDTH},{HEIGHT}").into());
    let mut address = OsString::from("file://");
    address.push(page);
    args.push(address);
    args
}

fn complaint(stderr: &[u8]) -> String {
    let said = String::from_utf8_lossy(stderr);
    let lines: Vec<&str> = said
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect();
    let tail: Vec<&str> = lines.iter().rev().take(3).rev().copied().collect();
    let joined = tail.join(" / ");
    joined.chars().take(KEPT_OF_COMPLAINT).collect()
}

pub async fn render(
    browser: &Browser,
    isolation: &Isolation,
    html: &str,
) -> Result<Vec<u8>, RenderError> {
    let setup = |error: std::io::Error| RenderError::Setup(error.to_string());
    let folder = tempfile::tempdir().map_err(setup)?;
    let page = folder.path().join("page.html");
    let picture = folder.path().join("page.png");
    let profile = folder.path().join("profile");
    tokio::fs::write(&page, with_policy(html))
        .await
        .map_err(setup)?;
    let mut command = isolation.command(&browser.program, folder.path());
    command
        .args(arguments(&page, &picture, &profile, isolation.sandboxed()))
        .env("HOME", folder.path())
        .env("TMPDIR", folder.path())
        .env("XDG_CONFIG_HOME", folder.path().join("config"))
        .env("XDG_CACHE_HOME", folder.path().join("cache"))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    let output = tokio::time::timeout(WAIT, command.output())
        .await
        .map_err(|_elapsed| RenderError::TooSlow)?
        .map_err(|error| RenderError::Failed(format!("it could not start: {error}")))?;
    let said = complaint(&output.stderr);
    let found = tokio::fs::read(&picture).await;
    match found {
        Ok(bytes) if !bytes.is_empty() => without_empty_foot(&bytes).map_err(RenderError::Crop),
        Ok(_) | Err(_) if !output.status.success() => Err(RenderError::Failed(format!(
            "it stopped with {}: {said}",
            output.status
        ))),
        Ok(_) | Err(_) => Err(RenderError::NoPicture(if said.is_empty() {
            String::new()
        } else {
            format!(": {said}")
        })),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_policy_allows_no_script_and_no_load_from_outside() {
        assert!(POLICY.contains("script-src 'none'"));
        assert!(POLICY.contains("default-src 'none'"));
    }

    #[test]
    fn puts_the_policy_inside_the_head_of_a_page() {
        let made =
            with_policy("<!doctype html><html><head><title>a</title></head><body>x</body></html>");
        assert!(made.starts_with("<!doctype html><html><head><meta http-equiv="));
        assert!(made.ends_with("<title>a</title></head><body>x</body></html>"));
    }

    #[test]
    fn puts_the_policy_after_the_doctype_of_a_page_without_a_head() {
        let made = with_policy("<!DOCTYPE html><p>x</p>");
        assert!(made.starts_with("<!DOCTYPE html><meta"));
        assert!(made.ends_with("<p>x</p>"));
    }

    #[test]
    fn does_not_take_a_header_for_the_head() {
        let made = with_policy("<!doctype html><body><header><h1>t</h1></header></body>");
        assert!(made.starts_with("<!doctype html><meta"));
    }

    #[test]
    fn does_not_take_a_head_in_a_comment_for_the_head() {
        let made = with_policy("<!doctype html><!-- <head> --><p>x</p>");
        assert!(made.starts_with("<!doctype html><meta"));
    }

    #[test]
    fn puts_the_policy_first_in_a_fragment() {
        assert!(with_policy("<p>x</p>").starts_with("<meta"));
    }

    #[test]
    fn keeps_the_network_off_whatever_the_machine_offers() {
        let args = arguments(
            Path::new("/p/page.html"),
            Path::new("/p/page.png"),
            Path::new("/p/profile"),
            false,
        );
        let text: Vec<String> = args
            .iter()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect();
        assert!(text.contains(&"--host-resolver-rules=MAP * ~NOTFOUND".to_owned()));
        assert!(text.contains(&"--screenshot=/p/page.png".to_owned()));
        assert_eq!(text.last().map(String::as_str), Some("file:///p/page.html"));
        assert!(!text.contains(&"--no-sandbox".to_owned()));
    }

    #[test]
    fn runs_the_browser_without_its_own_sandbox_only_inside_another() {
        let args = arguments(Path::new("/a"), Path::new("/b"), Path::new("/c"), true);
        assert!(args.iter().any(|arg| arg == "--no-sandbox"));
    }

    #[test]
    fn keeps_the_end_of_what_the_browser_complained_of() {
        let said = complaint(b"one\n\ntwo\nthree\nfour\n");
        assert_eq!(said, "two / three / four");
    }
}
