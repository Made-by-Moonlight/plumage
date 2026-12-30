use std::io;
use std::path::PathBuf;

use plumage_kernel::{CommitIdError, TextError};

#[derive(Debug, thiserror::Error)]
pub enum GitlabFault {
    #[error("remote {remote:?} is not a GitLab repository")]
    BadRemote { remote: String },
    #[error(
        "{} is not installed, or not in a folder Plumage looks in; install it, or name its folder \
         with `plumage toolchain --path DIR`",
        program.display()
    )]
    Missing { program: PathBuf },
    #[error("could not run {}", program.display())]
    Launch {
        program: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("glab is not logged in to {host}; run `glab auth login --hostname {host}`: {reason}")]
    NotAuthenticated { host: String, reason: String },
    #[error("glab api {endpoint} failed: {reason}")]
    Command { endpoint: String, reason: String },
    #[error("GitLab returned HTTP {status} for {endpoint}: {message}")]
    Api {
        endpoint: String,
        status: u16,
        message: String,
    },
    #[error("GitLab returned invalid JSON for {endpoint}")]
    BadJson {
        endpoint: String,
        #[source]
        source: serde_json::Error,
    },
    #[error("GitLab returned an invalid commit id {raw:?}")]
    BadCommitId {
        raw: String,
        #[source]
        source: CommitIdError,
    },
    #[error("GitLab returned an invalid branch name {raw:?}")]
    BadBranchName {
        raw: String,
        #[source]
        source: TextError,
    },
    #[error("GitLab names no commit for merge request !{number}")]
    NoHead { number: u64 },
    #[error("GitLab names no default branch for {repo}")]
    NoDefaultBranch { repo: String },
    #[error("GitLab did not merge merge request !{number}: {message}")]
    MergeNotConfirmed { number: u64, message: String },
    #[error(
        "a pipeline goes on only once a person starts its manual jobs, and others wait behind \
         them: {url}"
    )]
    WaitsForManualJob { url: String },
}
