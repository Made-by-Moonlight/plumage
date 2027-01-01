use std::io;
use std::path::PathBuf;

use plumage_kernel::{CommitIdError, TextError};

#[derive(Debug, thiserror::Error)]
pub enum GithubFault {
    #[error("remote {remote:?} is not a GitHub repository")]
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
    #[error("gh is not authenticated: {reason}")]
    NotAuthenticated { reason: String },
    #[error("gh api {endpoint} failed: {reason}")]
    Command { endpoint: String, reason: String },
    #[error("GitHub returned HTTP {status} for {endpoint}: {message}")]
    Api {
        endpoint: String,
        status: u16,
        message: String,
    },
    #[error("GitHub returned invalid JSON for {endpoint}")]
    BadJson {
        endpoint: String,
        #[source]
        source: serde_json::Error,
    },
    #[error("GitHub returned an invalid commit id {raw:?}")]
    BadCommitId {
        raw: String,
        #[source]
        source: CommitIdError,
    },
    #[error("GitHub returned an invalid branch name {raw:?}")]
    BadBranchName {
        raw: String,
        #[source]
        source: TextError,
    },
    #[error("GitHub returned an empty default branch for {repo}")]
    EmptyDefaultBranch { repo: String },
    #[error(
        "GitHub does not say which checks {branch} requires to this login, so none can be told \
         apart from the ones that are optional"
    )]
    RequiredChecksUnreadable { branch: String },
    #[error("GitHub reported merge not completed: {message}")]
    MergeNotConfirmed { message: String },
}
