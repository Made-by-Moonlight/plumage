use std::collections::BTreeSet;
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use nix::sys::signal::{Signal, killpg};
use nix::unistd::Pid;
use plumage_client_app::RemoteAddress;
use plumage_kernel::Craft;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};
use tokio::process::{Child, Command};
use tokio::time::timeout;

use crate::disk::{self, Lock};
use crate::large::filter_settings;
use crate::logins::{GITHUB_TOKENS, Host, Logins, TOKENS_OF_ANY_HOST, wants_a_login};
use crate::programs::{Program, shell_quoted};
use crate::steps::Steps;
use crate::trouble::{Broken, Trouble};
use crate::{Identity, Limits};

pub const REMOTE: &str = "plumage-upstream";

const TRAILER_HOOKS: &str = "plumage-hooks";
const TRAILER_HOOK: &str = "prepare-commit-msg";

fn trailer_hook(craft: &Craft) -> String {
    let trailers: Vec<String> = craft
        .trailers()
        .iter()
        .map(|(token, value)| format!("--trailer {}", shell_quoted(&format!("{token}: {value}"))))
        .collect();
    format!(
        "#!/bin/sh\nexec git interpret-trailers --in-place --if-exists replace {} \"$1\"\n",
        trailers.join(" ")
    )
}

const FIXED_CONFIG: [(&str, &str); 21] = [
    ("core.hooksPath", "/dev/null"),
    ("core.fsmonitor", "false"),
    ("core.untrackedCache", "false"),
    ("core.autocrlf", "false"),
    ("core.safecrlf", "false"),
    ("core.logAllRefUpdates", "always"),
    ("commit.gpgSign", "false"),
    ("tag.gpgSign", "false"),
    ("push.gpgSign", "false"),
    ("push.followTags", "false"),
    ("push.pushOption", ""),
    ("gc.auto", "0"),
    ("maintenance.auto", "false"),
    ("submodule.recurse", "false"),
    ("fetch.recurseSubmodules", "false"),
    ("fetch.writeCommitGraph", "false"),
    ("rerere.enabled", "false"),
    ("merge.autoStash", "false"),
    ("merge.conflictStyle", "merge"),
    ("credential.interactive", "false"),
    ("advice.detachedHead", "false"),
];

const REACHES_THE_REMOTE: [&str; 10] = [
    "GIT_CONFIG_GLOBAL",
    "GIT_CONFIG_SYSTEM",
    "GIT_SSH",
    "GIT_SSH_COMMAND",
    "GIT_SSH_VARIANT",
    "GIT_PROXY_COMMAND",
    "GIT_SSL_CAINFO",
    "GIT_SSL_CAPATH",
    "GIT_SSL_CERT",
    "GIT_SSL_KEY",
];

const FILTER_FAILED: [&str; 2] = ["filter lfs failed", "filter 'lfs' failed"];

const ERROR_OUTPUT_GRACE: Duration = Duration::from_millis(300);
const LONGEST_REASON: usize = 2_000;

#[derive(Debug, Clone)]
pub struct Git {
    pub identity: Identity,
    pub limits: Limits,
    pub steps: Steps,
    pub logins: Logins,
}

#[derive(Debug, Clone)]
pub struct Call<'a> {
    lock: &'a Lock,
    args: Vec<OsString>,
    env: Vec<(&'static str, OsString)>,
    config: Vec<(String, OsString)>,
    input: Option<Vec<u8>>,
    remote: Option<&'a RemoteAddress>,
    login_for: Option<Host>,
    program: Option<Program>,
    files: Option<PathBuf>,
    leaves_pointers: bool,
    carries_large_files: bool,
    brief: bool,
}

#[derive(Debug)]
pub struct Answer {
    pub command: String,
    pub success: bool,
    pub code: Option<i32>,
    pub output: Vec<u8>,
    pub errors: String,
}

impl Answer {
    pub fn failure(self) -> Trouble {
        if FILTER_FAILED.iter().any(|sign| self.errors.contains(sign)) {
            return Trouble::LargeFiles(format!(
                "git-lfs could not turn a pointer into its large file, or a large file into its \
                 pointer; it has to be on this machine (`brew install git-lfs`, or name its \
                 folder with `plumage toolchain --path DIR`): {}",
                self.errors
            ));
        }
        Trouble::Broken(Broken::Git {
            command: self.command,
            reason: self.errors,
        })
    }

    pub fn strange(self) -> Trouble {
        Trouble::Broken(Broken::Answer {
            answer: String::from_utf8_lossy(&self.output).into_owned(),
            command: self.command,
        })
    }

    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.output).trim().to_owned()
    }
}

impl<'a> Call<'a> {
    pub fn new<I>(lock: &'a Lock, args: I) -> Self
    where
        I: IntoIterator,
        I::Item: AsRef<OsStr>,
    {
        Self {
            lock,
            args: args
                .into_iter()
                .map(|arg| arg.as_ref().to_owned())
                .collect(),
            env: Vec::new(),
            config: Vec::new(),
            input: None,
            remote: None,
            login_for: None,
            program: None,
            files: None,
            leaves_pointers: false,
            carries_large_files: false,
            brief: false,
        }
    }

    pub fn arg(mut self, arg: impl AsRef<OsStr>) -> Self {
        self.args.push(arg.as_ref().to_owned());
        self
    }

    pub fn args<const N: usize>(self, args: [&str; N]) -> Self {
        args.into_iter().fold(self, Self::arg)
    }

    pub fn in_repo(mut self, git_dir: &Path) -> Self {
        self.env.push(("GIT_DIR", git_dir.into()));
        self
    }

    pub fn on_files(mut self, work_tree: &Path) -> Self {
        self.env.push(("GIT_WORK_TREE", work_tree.into()));
        self.files = Some(work_tree.to_owned());
        self
    }

    pub fn leaving_pointers(mut self) -> Self {
        self.leaves_pointers = true;
        self
    }

    pub fn by(mut self, program: Program) -> Self {
        self.program = Some(program);
        self
    }

    pub fn carrying_large_files(mut self) -> Self {
        self.carries_large_files = true;
        self
    }

    pub fn with_index(mut self, index: &Path) -> Self {
        self.env.push(("GIT_INDEX_FILE", index.into()));
        self
    }

    pub fn dated(mut self, date: &str) -> Self {
        self.env.push(("GIT_AUTHOR_DATE", date.into()));
        self.env.push(("GIT_COMMITTER_DATE", date.into()));
        self
    }

    pub fn configured(mut self, key: &str, value: impl Into<OsString>) -> Self {
        self.config.push((key.to_owned(), value.into()));
        self
    }

    pub fn fed(mut self, input: Vec<u8>) -> Self {
        self.input = Some(input);
        self
    }

    pub fn reaching(mut self, remote: &'a RemoteAddress) -> Self {
        self.config
            .push((format!("remote.{REMOTE}.url"), remote.as_str().into()));
        self.remote = Some(remote);
        self
    }

    fn with_login(mut self, host: Host, settings: Vec<(String, String)>) -> Self {
        self.login_for = Some(host);
        self.config.extend(
            settings
                .into_iter()
                .map(|(key, value)| (key, OsString::from(value))),
        );
        self
    }

    pub fn briefly(mut self) -> Self {
        self.brief = true;
        self
    }

    fn name(&self) -> String {
        let first = self
            .args
            .first()
            .map_or_else(Default::default, |arg| arg.to_string_lossy().into_owned());
        if self.program.is_some() {
            format!("lfs {first}")
        } else {
            first
        }
    }
}

struct Group(Option<Pid>);

impl Group {
    fn of(child: &Child) -> Self {
        Self(child.id().and_then(|id| match i32::try_from(id) {
            Ok(id @ 2..) => Some(Pid::from_raw(id)),
            Ok(_) | Err(_) => None,
        }))
    }

    fn finished(mut self) {
        self.0 = None;
    }
}

impl Drop for Group {
    fn drop(&mut self) {
        if let Some(group) = self.0 {
            match killpg(group, Signal::SIGKILL) {
                Ok(()) | Err(_) => {}
            }
        }
    }
}

impl Git {
    fn identity_in<'a>(&'a self, lock: &'a Lock) -> &'a Identity {
        lock.identity().unwrap_or(&self.identity)
    }

    pub async fn machine_identity(&self) -> Option<Identity> {
        self.identity_from_git(&[]).await
    }

    pub async fn identity_from_git(&self, env: &[(&str, &Path)]) -> Option<Identity> {
        let value = |key: &'static str| async move {
            let mut command = Command::new("git");
            command
                .args(["config", "--get", key])
                .envs(env.iter().copied())
                .current_dir("/")
                .stdin(Stdio::null())
                .stderr(Stdio::null())
                .kill_on_drop(true);
            let asked = timeout(self.limits.first_answer, command.output()).await;
            let Ok(Ok(answer)) = asked else {
                return None;
            };
            let text = String::from_utf8_lossy(&answer.stdout).trim().to_owned();
            (answer.status.success() && !text.is_empty()).then_some(text)
        };
        let (name, email) = tokio::join!(value("user.name"), value("user.email"));
        Some(Identity {
            name: name?,
            email: email?,
        })
    }

    pub async fn write_identity(&self, lock: &Lock, repo: &Path) -> Result<(), Trouble> {
        let config = repo.join("config");
        disk::ensure_plain_or_absent(&config)?;
        disk::remove(&repo.join("config.lock"))?;
        let identity = self.identity_in(lock);
        for (key, value) in [
            ("user.name", identity.name.as_str()),
            ("user.email", identity.email.as_str()),
        ] {
            let set = Call::new(lock, ["config", "--no-includes", "--file"])
                .arg(&config)
                .arg("--replace-all")
                .arg("--")
                .arg(key)
                .arg(value);
            self.run(set).await?;
        }
        self.write_trailers(lock, repo, &config).await
    }

    async fn write_trailers(&self, lock: &Lock, repo: &Path, config: &Path) -> Result<(), Trouble> {
        let Some(craft) = lock.craft() else {
            return Ok(());
        };
        let hooks = repo.join(TRAILER_HOOKS);
        let script = trailer_hook(craft);
        let folder = hooks.clone();
        disk::aside(lock, move || {
            disk::ensure_folder(&folder)?;
            disk::write_executable(&folder.join(TRAILER_HOOK), script.as_bytes())
        })
        .await?;
        let point = Call::new(lock, ["config", "--no-includes", "--file"])
            .arg(config)
            .arg("--replace-all")
            .arg("--")
            .arg("core.hooksPath")
            .arg(format!(".git/{TRAILER_HOOKS}"));
        self.run(point).await?;
        Ok(())
    }

    pub async fn run(&self, call: Call<'_>) -> Result<Answer, Trouble> {
        let answer = self.ask(call).await?;
        if answer.success {
            Ok(answer)
        } else {
            Err(answer.failure())
        }
    }

    pub async fn ask(&self, call: Call<'_>) -> Result<Answer, Trouble> {
        self.steps.next().await;
        let answer = Box::pin(self.attempt(&call)).await?;
        if answer.success || !wants_a_login(&answer.errors) {
            return Ok(answer);
        }
        let Some((remote, host)) = call
            .remote
            .and_then(|remote| Some((remote, self.logins.host_of(remote)?)))
        else {
            return Ok(answer);
        };
        let settings = self.logins.settings_for(&host);
        let answer = if settings.is_empty() {
            answer
        } else {
            let call = call.with_login(host.clone(), settings);
            Box::pin(self.attempt(&call)).await?
        };
        if answer.success || !wants_a_login(&answer.errors) {
            return Ok(answer);
        }
        let advice = self.logins.advice(&host, remote);
        Ok(Answer {
            errors: format!("{advice}\n{}", answer.errors),
            ..answer
        })
    }

    async fn attempt(&self, call: &Call<'_>) -> Result<Answer, Trouble> {
        let command = call.name();
        let limit = if call.brief {
            self.limits.first_answer
        } else if call.carries_large_files {
            self.limits.large_files
        } else if call.remote.is_some() {
            self.limits.network
        } else {
            self.limits.local
        };
        match timeout(limit, self.launch(call, &command)).await {
            Ok(answer) => answer,
            Err(_elapsed) if call.remote.is_some() => Err(Trouble::Remote(format!(
                "git {command} had no answer within {limit:?}; the server may be down, or the login may be \
                 waiting to be unlocked"
            ))),
            Err(_elapsed) => Err(Trouble::Broken(Broken::TimedOut { command, limit })),
        }
    }

    async fn launch(&self, call: &Call<'_>, name: &str) -> Result<Answer, Trouble> {
        let broken = |source| {
            Trouble::Broken(Broken::Launch {
                command: name.to_owned(),
                source,
            })
        };
        let mut command = match &call.program {
            Some(program) => {
                let mut command = Command::new(program.file());
                command.env("PATH", program.path());
                command
            }
            None => Command::new("git"),
        };
        command
            .args(&call.args)
            .current_dir(if call.program.is_some() {
                Path::new("/")
            } else {
                call.lock.folder()
            })
            .stdin(if call.input.is_some() {
                Stdio::piped()
            } else {
                call.lock.held_by_child()?
            })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .process_group(0)
            .kill_on_drop(true);
        self.surround(&mut command, call);

        let mut child = command.spawn().map_err(broken)?;
        let group = Group::of(&child);
        let errors = Arc::new(Mutex::new(Vec::new()));
        let complaints = child
            .stderr
            .take()
            .map(|pipe| tokio::spawn(gather(pipe, Arc::clone(&errors))));
        let writer = child.stdin.take().zip(call.input.clone());
        let feed = async {
            if let Some((mut pipe, input)) = writer {
                match pipe.write_all(&input).await {
                    Ok(()) | Err(_) => {}
                }
            }
        };
        let mut output = Vec::new();
        let stdout = child.stdout.take();
        let read = async {
            match stdout {
                Some(mut pipe) => pipe.read_to_end(&mut output).await.map(|_bytes| ()),
                None => Ok(()),
            }
        };
        let ((), read) = tokio::join!(feed, read);
        read.map_err(broken)?;
        let status = child.wait().await.map_err(broken)?;
        group.finished();
        if let Some(complaints) = complaints {
            match timeout(ERROR_OUTPUT_GRACE, complaints).await {
                Ok(_) | Err(_) => {}
            }
        }
        let mut errors = errors.lock().unwrap_or_else(PoisonError::into_inner);
        if call.program.is_some() {
            errors.extend_from_slice(&output);
        }
        Ok(Answer {
            command: name.to_owned(),
            success: status.success(),
            code: status.code(),
            output,
            errors: reason(&errors, call.remote),
        })
    }

    fn surround(&self, command: &mut Command, call: &Call<'_>) {
        let remote = call.remote.is_some();
        let identity = self.identity_in(call.lock);
        for (name, _value) in std::env::vars_os() {
            let Some(text) = name.to_str() else { continue };
            if text.starts_with("GIT_") && !(remote && REACHES_THE_REMOTE.contains(&text)) {
                command.env_remove(&name);
            }
        }
        command
            .env("LC_ALL", "C")
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_ASKPASS", "")
            .env("SSH_ASKPASS", "false")
            .env("SSH_ASKPASS_REQUIRE", "force")
            .env("GCM_INTERACTIVE", "never")
            .env("GIT_EDITOR", "true")
            .env("GIT_SEQUENCE_EDITOR", "true")
            .env("GIT_PAGER", "cat")
            .env("GIT_NO_REPLACE_OBJECTS", "1")
            .env("GIT_NO_LAZY_FETCH", "1")
            .env("GIT_ATTR_NOSYSTEM", "1")
            .env("GIT_DEFAULT_REF_FORMAT", "files")
            .env("GIT_ALLOW_PROTOCOL", "file:git:http:https:ssh")
            .env("GIT_AUTHOR_NAME", &identity.name)
            .env("GIT_AUTHOR_EMAIL", &identity.email)
            .env("GIT_COMMITTER_NAME", &identity.name)
            .env("GIT_COMMITTER_EMAIL", &identity.email);
        if !remote {
            command
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .env("GIT_CONFIG_GLOBAL", "/dev/null");
        }
        if let Some(host) = &call.login_for {
            keep_tokens_to_their_host(command, host);
        }
        for (name, value) in &call.env {
            command.env(name, value);
        }
        let large = call.files.as_ref().map_or_else(Vec::new, |tree| {
            filter_settings(&self.logins.programs, tree, call.leaves_pointers)
        });
        let nowhere = [
            ("core.attributesFile", "/dev/null"),
            ("core.excludesFile", "/dev/null"),
        ];
        let settings = FIXED_CONFIG
            .iter()
            .chain(&nowhere)
            .map(|(key, value)| ((*key).to_owned(), OsString::from(value)))
            .chain(large.into_iter().map(|(key, value)| (key, value.into())))
            .chain(call.config.iter().cloned());
        let mut count = 0_usize;
        for (key, value) in settings {
            command
                .env(format!("GIT_CONFIG_KEY_{count}"), key)
                .env(format!("GIT_CONFIG_VALUE_{count}"), value);
            count += 1;
        }
        command.env("GIT_CONFIG_COUNT", count.to_string());
    }
}

fn keep_tokens_to_their_host(command: &mut Command, host: &Host) {
    for name in TOKENS_OF_ANY_HOST {
        command.env_remove(name);
    }
    if !host.is_github() {
        for name in GITHUB_TOKENS {
            command.env_remove(name);
        }
    }
    command
        .env("GH_PROMPT_DISABLED", "1")
        .env("GH_NO_UPDATE_NOTIFIER", "1")
        .env("NO_PROMPT", "1")
        .env("GLAB_CHECK_UPDATE", "false");
}

async fn gather(mut pipe: impl AsyncRead + Unpin, into: Arc<Mutex<Vec<u8>>>) {
    let mut piece = [0; 4096];
    while let Ok(count @ 1..) = pipe.read(&mut piece).await {
        if let Some(new) = piece.get(..count) {
            into.lock()
                .unwrap_or_else(PoisonError::into_inner)
                .extend_from_slice(new);
        }
    }
}

fn reason(errors: &[u8], remote: Option<&RemoteAddress>) -> String {
    let text = String::from_utf8_lossy(errors);
    let text = match remote {
        Some(remote) if !remote.as_str().is_empty() => text.replace(remote.as_str(), "the remote"),
        Some(_) | None => text.into_owned(),
    };
    let mut said = BTreeSet::new();
    let text: Vec<&str> = text
        .trim()
        .lines()
        .filter(|line| said.insert(*line))
        .collect();
    let text = text.join("\n");
    let skipped = text.chars().count().saturating_sub(LONGEST_REASON);
    text.chars().skip(skipped).collect()
}

pub fn join(folder: &Path, parts: &[&str]) -> PathBuf {
    parts
        .iter()
        .fold(folder.to_owned(), |path, part| path.join(part))
}

#[cfg(test)]
mod tests {
    use plumage_client_app::RemoteAddress;

    use super::{LONGEST_REASON, reason};
    use crate::logins::wants_a_login;

    const REMOTE: &str = "https://git.test/x.git";
    const ASKED: &str = "fatal: could not read Username for 'https://git.test'";

    #[test]
    fn a_complaint_made_for_every_batch_of_large_files_is_told_once() {
        let refused = format!("batch response: Git credentials for {REMOTE} not found.\n");
        let errors = format!("{ASKED}\n{}", refused.repeat(100));
        let remote = RemoteAddress::new(REMOTE);
        let told = reason(errors.as_bytes(), Some(&remote));
        assert_eq!(
            told,
            format!("{ASKED}\nbatch response: Git credentials for the remote not found.")
        );
    }

    #[test]
    fn a_login_is_wanted_even_if_only_the_end_of_the_complaints_is_left() {
        let others: Vec<String> = (0..LONGEST_REASON).map(|one| one.to_string()).collect();
        let errors = format!(
            "{ASKED}\n{}\nbatch response: Git credentials for {REMOTE} not found.",
            others.join("\n")
        );
        let told = reason(errors.as_bytes(), Some(&RemoteAddress::new(REMOTE)));
        assert!(!told.contains(ASKED));
        assert!(wants_a_login(&told), "{told}");
    }
}
