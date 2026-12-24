use std::io;
use std::path::PathBuf;
use std::string::FromUtf8Error;

#[derive(Debug, thiserror::Error)]
pub enum RepoError {
    #[error("could not start `{command}`")]
    Spawn {
        command: String,
        #[source]
        source: io::Error,
    },
    #[error("`{command}` failed: {stderr}")]
    CommandFailed { command: String, stderr: String },
    #[error("output of `{command}` is not UTF-8")]
    NotUtf8 {
        command: String,
        #[source]
        source: FromUtf8Error,
    },
    #[error("could not read {path}")]
    Read {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("{path} is not valid TOML")]
    Toml {
        path: PathBuf,
        #[source]
        source: toml::de::Error,
    },
    #[error("{path} is not valid YAML")]
    Yaml {
        path: PathBuf,
        #[source]
        source: serde_norway::Error,
    },
    #[error("`cargo metadata` output was not understood")]
    Metadata {
        #[source]
        source: serde_json::Error,
    },
    #[error("could not write {path}")]
    Write {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("the last tag, {0}, is not a version such as v1.2.3")]
    NotAVersion(String),
    #[error("{path} already exists")]
    AlreadyExists { path: String },
    #[error("`{name}` is not a name; use lowercase words joined by `-`, like `redis-queue`")]
    BadName { name: String },
    #[error("`{side}` is not a side; use `backend` or `client`")]
    BadSide { side: String },
}
