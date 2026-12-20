use std::io;
use std::path::{Path, PathBuf};
use std::process::{Output, Stdio};

use plumage_backend_app::{Author, BrainStoreError};
use plumage_kernel::Fault;
use tokio::process::Command;

use crate::GitBrainPlace;

#[derive(Debug, thiserror::Error)]
pub enum Trouble {
    #[error("git could not be run")]
    Spawn(#[source] io::Error),
    #[error("git {args} failed: {stderr}")]
    Git { args: String, stderr: String },
    #[error("could not {action} {path}")]
    Io {
        action: &'static str,
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("the remote kept rejecting the push")]
    KeptBeingRejected,
}

impl Trouble {
    pub fn io(action: &'static str, path: &Path, source: io::Error) -> Self {
        Self::Io {
            action,
            path: path.to_owned(),
            source,
        }
    }

    pub fn unavailable(self) -> BrainStoreError {
        BrainStoreError::Unavailable(Fault::new(self))
    }

    pub fn unreachable(self) -> BrainStoreError {
        BrainStoreError::Unreachable(Fault::new(self))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Pushed,
    Rejected,
}

const FIXED_CONFIG: [&str; 6] = [
    "core.hooksPath=/dev/null",
    "core.autocrlf=false",
    "commit.gpgSign=false",
    "gc.auto=0",
    "advice.detachedHead=false",
    "credential.interactive=false",
];

#[derive(Debug)]
pub struct Git {
    dir: PathBuf,
}

impl Git {
    pub fn new(dir: PathBuf) -> Self {
        Self { dir }
    }

    async fn run(&self, args: &[&str], author: Option<&Author>) -> Result<Output, Trouble> {
        let mut command = Command::new("git");
        for setting in FIXED_CONFIG {
            command.args(["-c", setting]);
        }
        if let Some(author) = author {
            let email = format!("{}@plumage.invalid", author.plume);
            command
                .env("GIT_AUTHOR_NAME", author.plume.as_str())
                .env("GIT_COMMITTER_NAME", author.plume.as_str())
                .env("GIT_AUTHOR_EMAIL", &email)
                .env("GIT_COMMITTER_EMAIL", &email);
        }
        command
            .args(args)
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("LC_ALL", "C")
            .stdin(Stdio::null())
            .kill_on_drop(true);
        command.output().await.map_err(Trouble::Spawn)
    }

    fn failed(args: &[&str], output: &Output) -> Trouble {
        Trouble::Git {
            args: args.join(" "),
            stderr: String::from_utf8_lossy(&output.stderr).trim().to_owned(),
        }
    }

    async fn inside(&self, args: &[&str], author: Option<&Author>) -> Result<Output, Trouble> {
        let dir = self.dir.to_string_lossy();
        let mut full = vec!["-C", &dir];
        full.extend_from_slice(args);
        let output = self.run(&full, author).await?;
        if output.status.success() {
            Ok(output)
        } else {
            Err(Self::failed(args, &output))
        }
    }

    async fn text(&self, args: &[&str]) -> Result<String, BrainStoreError> {
        let output = self
            .inside(args, None)
            .await
            .map_err(Trouble::unavailable)?;
        Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
    }

    pub async fn clone_from(&self, place: &GitBrainPlace) -> Result<(), BrainStoreError> {
        if let Some(parent) = self.dir.parent() {
            tokio::fs::create_dir_all(parent)
                .await
                .map_err(|error| Trouble::io("create", parent, error).unavailable())?;
        }
        let dir = self.dir.to_string_lossy();
        let branch = format!("--branch={}", place.branch);
        let args = ["clone", &branch, "--", &place.remote, &dir];
        let output = self.run(&args, None).await.map_err(Trouble::unavailable)?;
        if output.status.success() {
            Ok(())
        } else {
            Err(Self::failed(&args, &output).unreachable())
        }
    }

    pub async fn fetch(&self, place: &GitBrainPlace) -> Result<(), BrainStoreError> {
        let branch = format!("refs/heads/{}", place.branch);
        self.inside(&["fetch", "origin", &branch], None)
            .await
            .map(|_| ())
            .map_err(Trouble::unreachable)
    }

    pub async fn head(&self) -> Result<String, BrainStoreError> {
        self.text(&["rev-parse", "HEAD"]).await
    }

    pub async fn fetched(&self) -> Result<String, BrainStoreError> {
        self.text(&["rev-parse", "FETCH_HEAD"]).await
    }

    pub async fn reset_to_fetched(&self) -> Result<(), BrainStoreError> {
        self.reset_to("FETCH_HEAD").await
    }

    pub async fn reset_to(&self, revision: &str) -> Result<(), BrainStoreError> {
        self.text(&["reset", "--hard", revision]).await.map(|_| ())
    }

    pub async fn add(&self, file: &Path) -> Result<(), BrainStoreError> {
        let file = file.to_string_lossy();
        self.text(&["add", "--", &file]).await.map(|_| ())
    }

    pub async fn has_staged_changes(&self) -> Result<bool, BrainStoreError> {
        let dir = self.dir.to_string_lossy();
        let output = self
            .run(&["-C", &dir, "diff", "--cached", "--quiet"], None)
            .await
            .map_err(Trouble::unavailable)?;
        match output.status.code() {
            Some(0) => Ok(false),
            Some(1) => Ok(true),
            Some(_) | None => {
                Err(Self::failed(&["diff", "--cached", "--quiet"], &output).unavailable())
            }
        }
    }

    pub async fn commit(&self, message: &str, author: &Author) -> Result<(), BrainStoreError> {
        self.inside(&["commit", "-m", message], Some(author))
            .await
            .map(|_| ())
            .map_err(Trouble::unavailable)
    }

    pub async fn push(&self, place: &GitBrainPlace) -> Result<Outcome, BrainStoreError> {
        let target = format!("HEAD:refs/heads/{}", place.branch);
        match self.inside(&["push", "origin", &target], None).await {
            Ok(_) => Ok(Outcome::Pushed),
            Err(pushing) => {
                self.fetch(place).await?;
                if self.head().await? == self.fetched().await? {
                    return Err(pushing.unavailable());
                }
                Ok(Outcome::Rejected)
            }
        }
    }
}
