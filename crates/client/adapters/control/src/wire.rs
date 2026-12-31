use std::fmt::Display;
use std::io;
use std::num::{NonZeroU32, NonZeroU64};
use std::path::PathBuf;
use std::str::FromStr;

use plumage_client_app::{
    ChosenIdentity, DiskUse, Doing, Enforcement, GitIdentity, HarnessMissing, IdentityError,
    IdentitySource, PlumeSetup, PlumeStatus, RemoteAddress, Removed, RepoSource, ResourceLimit,
    Role, RoostControlError, ToolCall, ToolKind, ToolStatus, Toolchain, ToolchainError,
    ToolchainVariable, Transcript, UnsavedWork, WaitingWork, full_reason,
};
use plumage_client_app::{Heard, Moment};
use plumage_kernel::{CheckCommand, PlumeName, RepoName, UnixMillis};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncReadExt, AsyncWrite, AsyncWriteExt};

pub const LONGEST: u64 = 4 * 1024 * 1024;

#[derive(Debug, thiserror::Error)]
pub enum WireError {
    #[error("the connection closed early")]
    Closed,
    #[error("the connection failed")]
    Broken(#[source] io::Error),
    #[error("the message makes no sense")]
    Malformed(#[source] serde_json::Error),
    #[error("its {field} makes no sense: {why}")]
    Field { field: &'static str, why: String },
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "ask", rename_all = "snake_case")]
pub enum Request {
    Spawn(Spawning),
    RepoCheck {
        repo: WireRepo,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        near: Option<String>,
    },
    Plumes,
    Watch {
        plume: String,
    },
    ReadSession {
        plume: String,
        began: i64,
    },
    Pause,
    Resume,
    PausePlume {
        plume: String,
    },
    ResumePlume {
        plume: String,
    },
    CloseIntake,
    OpenIntake,
    CloseDesign,
    OpenDesign,
    Retry {
        plume: String,
    },
    Remove {
        plume: String,
        #[serde(default)]
        delete_unsaved_work: bool,
    },
    Toolchain(StoredToolchain),
    Identity {
        #[serde(default)]
        plume: Option<String>,
        #[serde(default)]
        identity: Option<WireIdentity>,
    },
    RepoAdd(WireRepo),
    RepoRemove {
        name: String,
    },
    RepoChecks {
        name: String,
        checks: Vec<String>,
    },
    WorkLimit {
        #[serde(default)]
        limit: Option<u32>,
    },
    ResourceLimit {
        #[serde(default)]
        limit: Option<WireResources>,
    },
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct WireResources {
    cores: u32,
    memory_mib: u64,
}

impl WireResources {
    pub fn of(limit: ResourceLimit) -> Self {
        Self {
            cores: limit.cores.get(),
            memory_mib: limit.memory_mib.get(),
        }
    }

    pub fn parse(self) -> Result<ResourceLimit, WireError> {
        let above_zero = |field: &'static str| WireError::Field {
            field,
            why: "it is not above zero".to_owned(),
        };
        Ok(ResourceLimit {
            cores: NonZeroU32::new(self.cores).ok_or_else(|| above_zero("cores"))?,
            memory_mib: NonZeroU64::new(self.memory_mib).ok_or_else(|| above_zero("memory_mib"))?,
        })
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct WireDisk {
    used: u64,
    #[serde(default)]
    in_progress: u64,
    limit: u64,
    #[serde(default)]
    cleaned_at: Option<i64>,
}

impl WireDisk {
    pub fn of(disk: &DiskUse) -> Self {
        Self {
            used: disk.used,
            in_progress: disk.in_progress,
            limit: disk.limit,
            cleaned_at: disk.cleaned_at.map(UnixMillis::get),
        }
    }

    pub fn parse(self) -> DiskUse {
        DiskUse {
            used: self.used,
            in_progress: self.in_progress,
            limit: self.limit,
            cleaned_at: self.cleaned_at.map(UnixMillis::new),
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "held", rename_all = "snake_case")]
pub enum WireEnforcement {
    Enforced,
    Soft { why: String },
    Unlimited,
    NotEnforced { why: String },
}

impl WireEnforcement {
    pub fn of(enforcement: &Enforcement) -> Self {
        match enforcement {
            Enforcement::Enforced => Self::Enforced,
            Enforcement::Soft(why) => Self::Soft { why: why.clone() },
            Enforcement::Unlimited => Self::Unlimited,
            Enforcement::NotEnforced(why) => Self::NotEnforced { why: why.clone() },
        }
    }

    pub fn parse(self) -> Enforcement {
        match self {
            Self::Enforced => Enforcement::Enforced,
            Self::Soft { why } => Enforcement::Soft(why),
            Self::Unlimited => Enforcement::Unlimited,
            Self::NotEnforced { why } => Enforcement::NotEnforced(why),
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Spawning {
    plume: String,
    harness: String,
    model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    effort: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    repo: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    remote: Option<String>,
    tags: Vec<String>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct WireRepo {
    name: String,
    remote: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    checks: Vec<String>,
}

impl WireRepo {
    pub fn of(repo: &RepoSource) -> Self {
        Self {
            name: repo.name.to_string(),
            remote: repo.remote.as_str().to_owned(),
            checks: repo.checks.iter().map(ToString::to_string).collect(),
        }
    }

    pub fn parse(self) -> Result<RepoSource, WireError> {
        Ok(RepoSource {
            name: parse("repo", &self.name)?,
            remote: RemoteAddress::new(self.remote),
            checks: checks(&self.checks)?,
        })
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "answer", rename_all = "snake_case")]
pub enum Reply {
    Done,
    Plumes {
        #[serde(default)]
        paused: Option<i64>,
        plumes: Vec<Plume>,
        #[serde(default)]
        designer: Option<Box<Plume>>,
        #[serde(default)]
        advice: Vec<String>,
        #[serde(default)]
        toolchain: Box<StoredToolchain>,
        #[serde(default)]
        identity: Option<WireIdentity>,
        #[serde(default)]
        repos: Vec<WireRepo>,
        #[serde(default)]
        work_limit: Option<u32>,
        #[serde(default)]
        resource_limit: Option<WireResources>,
        #[serde(default)]
        enforcement: Option<WireEnforcement>,
        #[serde(default)]
        disk: Option<Box<WireDisk>>,
    },
    Enforcement(WireEnforcement),
    Findings {
        lines: Vec<String>,
    },
    Watching {
        moments: Vec<WireMoment>,
    },
    Removed {
        notes: Vec<String>,
    },
    StillRemoving {
        waiting: Option<String>,
        notes: Vec<String>,
    },
    Refused {
        refusal: Refusal,
    },
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Plume {
    name: String,
    harness: String,
    #[serde(default)]
    repo: Option<String>,
    doing: State,
    #[serde(default)]
    identity: Option<WireChosen>,
    notices: Vec<String>,
    #[serde(default)]
    waiting: Vec<WireWaiting>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct WireWaiting {
    work: String,
    words: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WireIdentity {
    name: String,
    email: String,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum WireSource {
    Plume,
    Roost,
    Machine,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct WireChosen {
    name: String,
    email: String,
    source: WireSource,
}

impl WireIdentity {
    pub fn of(identity: &GitIdentity) -> Self {
        Self {
            name: identity.name.clone(),
            email: identity.email.clone(),
        }
    }

    pub fn parse(self) -> Result<GitIdentity, WireError> {
        GitIdentity::parse(&self.name, &self.email).map_err(|error| identity_nonsense(&error))
    }
}

fn identity_nonsense(error: &IdentityError) -> WireError {
    WireError::Field {
        field: "identity",
        why: error.to_string(),
    }
}

impl WireChosen {
    fn of(chosen: &ChosenIdentity) -> Self {
        Self {
            name: chosen.identity.name.clone(),
            email: chosen.identity.email.clone(),
            source: match chosen.source {
                IdentitySource::Plume => WireSource::Plume,
                IdentitySource::Roost => WireSource::Roost,
                IdentitySource::Machine => WireSource::Machine,
            },
        }
    }

    fn parse(self) -> Result<ChosenIdentity, WireError> {
        let identity = GitIdentity::parse(&self.name, &self.email)
            .map_err(|error| identity_nonsense(&error))?;
        let source = match self.source {
            WireSource::Plume => IdentitySource::Plume,
            WireSource::Roost => IdentitySource::Roost,
            WireSource::Machine => IdentitySource::Machine,
        };
        Ok(ChosenIdentity { identity, source })
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum State {
    ClearingUp,
    LookingForWork,
    Idle,
    Starting(String),
    Working(String),
    Answering(String),
    AwaitingCheck(String),
    Merging(String),
    Checking {
        item: String,
        check: String,
        number: usize,
        of: usize,
    },
    Paused {
        item: Option<String>,
        untold: Option<String>,
    },
    Held {
        why: String,
        until: i64,
    },
    WaitingForUpdate,
    WaitingForPlace(u32),
    Faulty(String),
    Removing {
        waiting: Option<String>,
    },
    Stopped,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Refusal {
    AlreadyHere,
    BeingRemoved,
    UnknownPlume,
    UnknownHarness(Vec<String>),
    HarnessMissing { harness: String, install: String },
    OtherAddress,
    UnknownRepo,
    RepoInUse(Vec<(String, String)>),
    NotRecorded(String),
    NotEnded(String),
    NotSaved(String),
    StillRunning(String),
    RoostPaused,
    ResumedMeanwhile,
    Stopping,
    Failed(String),
}

#[derive(Debug, thiserror::Error)]
#[error("{0}")]
struct Said(String);

pub fn work_limit(limit: Option<u32>) -> Result<Option<NonZeroU32>, WireError> {
    limit
        .map(|count| {
            NonZeroU32::new(count).ok_or_else(|| WireError::Field {
                field: "work_limit",
                why: "it is not above zero".to_owned(),
            })
        })
        .transpose()
}

pub fn parse<T>(field: &'static str, text: &str) -> Result<T, WireError>
where
    T: FromStr,
    T::Err: Display,
{
    text.parse().map_err(|error: T::Err| WireError::Field {
        field,
        why: error.to_string(),
    })
}

impl Request {
    pub fn spawn(setup: &PlumeSetup, bringing: Option<&RepoSource>) -> Self {
        let spawning = Spawning {
            plume: setup.plume.to_string(),
            harness: setup.harness.clone(),
            model: setup.model.clone(),
            effort: setup.effort.clone(),
            repo: bringing.map(|repo| repo.name.to_string()),
            remote: bringing.map(|repo| repo.remote.as_str().to_owned()),
            tags: setup.tags.iter().map(ToString::to_string).collect(),
        };
        Self::Spawn(spawning)
    }

    pub fn remove(plume: &PlumeName, unsaved: UnsavedWork) -> Self {
        Self::Remove {
            plume: plume.to_string(),
            delete_unsaved_work: unsaved == UnsavedWork::Delete,
        }
    }
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct StoredToolchain {
    folders: Vec<PathBuf>,
    #[serde(default)]
    variables: Vec<(String, String)>,
}

impl StoredToolchain {
    pub fn of(toolchain: &Toolchain) -> Self {
        Self {
            folders: toolchain.folders().to_vec(),
            variables: toolchain
                .variables()
                .iter()
                .map(|one| (one.name.clone(), one.value.clone()))
                .collect(),
        }
    }

    pub fn parse(self) -> Result<Toolchain, WireError> {
        let nonsense = |error: ToolchainError| WireError::Field {
            field: "toolchain",
            why: error.to_string(),
        };
        let variables = self
            .variables
            .iter()
            .map(|(name, value)| ToolchainVariable::parse(&format!("{name}={value}")))
            .collect::<Result<Vec<_>, _>>()
            .map_err(nonsense)?;
        let toolchain = Toolchain::new(self.folders).map_err(nonsense)?;
        Ok(toolchain.with_variables(variables))
    }
}

impl Request {
    pub fn identity(plume: Option<&PlumeName>, identity: Option<&GitIdentity>) -> Self {
        Self::Identity {
            plume: plume.map(ToString::to_string),
            identity: identity.map(WireIdentity::of),
        }
    }
}

pub fn unsaved_work(delete: bool) -> UnsavedWork {
    if delete {
        UnsavedWork::Delete
    } else {
        UnsavedWork::Keep
    }
}

#[derive(Debug, Serialize, Deserialize)]
pub struct WireMoment {
    serial: u64,
    heard: WireHeard,
    at: i64,
    until: i64,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum WireHeard {
    Said(String),
    Thought(String),
    Tool {
        id: String,
        title: String,
        kind: WireKind,
        status: WireStatus,
        output: String,
    },
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum WireKind {
    Read,
    Edit,
    Delete,
    Move,
    Search,
    Execute,
    Think,
    Fetch,
    SwitchMode,
    Other,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum WireStatus {
    Pending,
    Running,
    Succeeded,
    Failed,
}

impl WireMoment {
    fn of(moment: &Moment) -> Self {
        let heard = match &moment.heard {
            Heard::Said(said) => WireHeard::Said(said.clone()),
            Heard::Thought(thought) => WireHeard::Thought(thought.clone()),
            Heard::Tool(call) => WireHeard::Tool {
                id: call.id.clone(),
                title: call.title.clone(),
                kind: match call.kind {
                    ToolKind::Read => WireKind::Read,
                    ToolKind::Edit => WireKind::Edit,
                    ToolKind::Delete => WireKind::Delete,
                    ToolKind::Move => WireKind::Move,
                    ToolKind::Search => WireKind::Search,
                    ToolKind::Execute => WireKind::Execute,
                    ToolKind::Think => WireKind::Think,
                    ToolKind::Fetch => WireKind::Fetch,
                    ToolKind::SwitchMode => WireKind::SwitchMode,
                    ToolKind::Other => WireKind::Other,
                },
                status: match call.status {
                    ToolStatus::Pending => WireStatus::Pending,
                    ToolStatus::Running => WireStatus::Running,
                    ToolStatus::Succeeded => WireStatus::Succeeded,
                    ToolStatus::Failed => WireStatus::Failed,
                },
                output: call.output.clone(),
            },
        };
        Self {
            serial: moment.serial,
            heard,
            at: moment.at.get(),
            until: moment.until.get(),
        }
    }

    fn parse(self) -> Moment {
        let heard = match self.heard {
            WireHeard::Said(said) => Heard::Said(said),
            WireHeard::Thought(thought) => Heard::Thought(thought),
            WireHeard::Tool {
                id,
                title,
                kind,
                status,
                output,
            } => Heard::Tool(ToolCall {
                id,
                title,
                kind: match kind {
                    WireKind::Read => ToolKind::Read,
                    WireKind::Edit => ToolKind::Edit,
                    WireKind::Delete => ToolKind::Delete,
                    WireKind::Move => ToolKind::Move,
                    WireKind::Search => ToolKind::Search,
                    WireKind::Execute => ToolKind::Execute,
                    WireKind::Think => ToolKind::Think,
                    WireKind::Fetch => ToolKind::Fetch,
                    WireKind::SwitchMode => ToolKind::SwitchMode,
                    WireKind::Other => ToolKind::Other,
                },
                status: match status {
                    WireStatus::Pending => ToolStatus::Pending,
                    WireStatus::Running => ToolStatus::Running,
                    WireStatus::Succeeded => ToolStatus::Succeeded,
                    WireStatus::Failed => ToolStatus::Failed,
                },
                output,
            }),
        };
        Moment {
            serial: self.serial,
            heard,
            at: UnixMillis::new(self.at),
            until: UnixMillis::new(self.until),
        }
    }
}

impl Reply {
    pub fn watching(transcript: &Transcript) -> Self {
        Self::Watching {
            moments: transcript.moments.iter().map(WireMoment::of).collect(),
        }
    }

    pub fn transcript(moments: Vec<WireMoment>) -> Transcript {
        Transcript::of(moments.into_iter().map(WireMoment::parse))
    }

    pub fn removed(removed: Removed) -> Self {
        match removed {
            Removed::Gone { notes } => Self::Removed { notes },
            Removed::GoesOn { waiting, notes } => Self::StillRemoving { waiting, notes },
        }
    }
}

pub fn setup(
    spawning: Spawning,
    role: Role,
) -> Result<(PlumeSetup, Option<RepoSource>), WireError> {
    let bringing = match (spawning.repo, spawning.remote) {
        (None, None) => None,
        (Some(name), Some(remote)) => Some(
            WireRepo {
                name,
                remote,
                checks: Vec::new(),
            }
            .parse()?,
        ),
        (Some(_), None) | (None, Some(_)) => {
            return Err(WireError::Field {
                field: "repo",
                why: "a repo and its remote come together".to_owned(),
            });
        }
    };
    let setup = PlumeSetup {
        plume: parse("plume", &spawning.plume)?,
        harness: spawning.harness,
        model: spawning.model,
        effort: spawning.effort,
        tags: spawning
            .tags
            .iter()
            .map(|tag| parse("tag", tag))
            .collect::<Result<_, _>>()?,
        role,
    };
    Ok((setup, bringing))
}

pub fn repo_name(name: &str) -> Result<RepoName, WireError> {
    parse("repo", name)
}

pub fn checks(texts: &[String]) -> Result<Vec<CheckCommand>, WireError> {
    texts.iter().map(|check| parse("checks", check)).collect()
}

impl Plume {
    pub fn of(status: PlumeStatus) -> Self {
        Self {
            name: status.plume.to_string(),
            harness: status.harness,
            repo: status.repo.as_ref().map(ToString::to_string),
            doing: match status.doing {
                Doing::ClearingUp => State::ClearingUp,
                Doing::LookingForWork => State::LookingForWork,
                Doing::Idle => State::Idle,
                Doing::Starting { item } => State::Starting(item.to_string()),
                Doing::Working { item } => State::Working(item.to_string()),
                Doing::Answering { work } => State::Answering(work.to_string()),
                Doing::AwaitingCheck { item } => State::AwaitingCheck(item.to_string()),
                Doing::Merging { work } => State::Merging(work.to_string()),
                Doing::Checking {
                    item,
                    check,
                    number,
                    of,
                } => State::Checking {
                    item: item.to_string(),
                    check: check.to_string(),
                    number,
                    of,
                },
                Doing::Paused { item, untold } => State::Paused {
                    item: item.map(|item| item.to_string()),
                    untold,
                },
                Doing::WaitingForUpdate => State::WaitingForUpdate,
                Doing::WaitingForPlace { limit } => State::WaitingForPlace(limit.get()),
                Doing::Held { why, until } => State::Held {
                    why,
                    until: until.get(),
                },
                Doing::Faulty { why } => State::Faulty(why),
                Doing::Removing { waiting } => State::Removing { waiting },
                Doing::Stopped => State::Stopped,
            },
            identity: status.identity.as_ref().map(WireChosen::of),
            notices: status.notices,
            waiting: status
                .waiting
                .into_iter()
                .map(|one| WireWaiting {
                    work: one.work.to_string(),
                    words: one.words,
                })
                .collect(),
        }
    }

    pub fn parse(self) -> Result<PlumeStatus, WireError> {
        Ok(PlumeStatus {
            plume: parse("plume", &self.name)?,
            waiting: self
                .waiting
                .into_iter()
                .map(|one| {
                    Ok(WaitingWork {
                        work: parse("work", &one.work)?,
                        words: one.words,
                    })
                })
                .collect::<Result<_, WireError>>()?,
            harness: self.harness,
            repo: match self.repo.as_deref() {
                None | Some("") => None,
                Some(repo) => Some(parse("repo", repo)?),
            },
            doing: match self.doing {
                State::ClearingUp => Doing::ClearingUp,
                State::LookingForWork => Doing::LookingForWork,
                State::Idle => Doing::Idle,
                State::Starting(item) => Doing::Starting {
                    item: parse("item", &item)?,
                },
                State::Working(item) => Doing::Working {
                    item: parse("item", &item)?,
                },
                State::Answering(work) => Doing::Answering {
                    work: parse("work", &work)?,
                },
                State::AwaitingCheck(item) => Doing::AwaitingCheck {
                    item: parse("item", &item)?,
                },
                State::Merging(work) => Doing::Merging {
                    work: parse("work", &work)?,
                },
                State::Checking {
                    item,
                    check,
                    number,
                    of,
                } => Doing::Checking {
                    item: parse("item", &item)?,
                    check: parse("check", &check)?,
                    number,
                    of,
                },
                State::Paused { item, untold } => Doing::Paused {
                    item: match item {
                        None => None,
                        Some(item) => Some(parse("item", &item)?),
                    },
                    untold,
                },
                State::WaitingForUpdate => Doing::WaitingForUpdate,
                State::WaitingForPlace(count) => Doing::WaitingForPlace {
                    limit: NonZeroU32::new(count).ok_or_else(|| WireError::Field {
                        field: "work_limit",
                        why: "it is not above zero".to_owned(),
                    })?,
                },
                State::Held { why, until } => Doing::Held {
                    why,
                    until: UnixMillis::new(until),
                },
                State::Faulty(why) => Doing::Faulty { why },
                State::Removing { waiting } => Doing::Removing { waiting },
                State::Stopped => Doing::Stopped,
            },
            identity: self.identity.map(WireChosen::parse).transpose()?,
            notices: self.notices,
        })
    }
}

impl Refusal {
    pub fn of(error: RoostControlError) -> Self {
        match error {
            RoostControlError::AlreadyHere => Self::AlreadyHere,
            RoostControlError::BeingRemoved => Self::BeingRemoved,
            RoostControlError::UnknownPlume => Self::UnknownPlume,
            RoostControlError::UnknownHarness { known } => Self::UnknownHarness(known),
            RoostControlError::HarnessMissing(HarnessMissing { harness, install }) => {
                Self::HarnessMissing { harness, install }
            }
            RoostControlError::OtherAddress => Self::OtherAddress,
            RoostControlError::UnknownRepo => Self::UnknownRepo,
            RoostControlError::RepoInUse { holding } => Self::RepoInUse(
                holding
                    .iter()
                    .map(|(plume, item)| (plume.to_string(), item.to_string()))
                    .collect(),
            ),
            RoostControlError::NotRecorded(why) => Self::NotRecorded(why),
            RoostControlError::NotEnded(why) => Self::NotEnded(why),
            RoostControlError::NotSaved(why) => Self::NotSaved(why),
            RoostControlError::StillRunning(why) => Self::StillRunning(why),
            RoostControlError::RoostPaused => Self::RoostPaused,
            RoostControlError::ResumedMeanwhile => Self::ResumedMeanwhile,
            RoostControlError::Stopping => Self::Stopping,
            error @ (RoostControlError::NotRunning | RoostControlError::Unavailable(_)) => {
                Self::Failed(full_reason(&error))
            }
        }
    }

    pub fn into_error(self) -> RoostControlError {
        match self {
            Self::AlreadyHere => RoostControlError::AlreadyHere,
            Self::BeingRemoved => RoostControlError::BeingRemoved,
            Self::UnknownPlume => RoostControlError::UnknownPlume,
            Self::UnknownHarness(known) => RoostControlError::UnknownHarness { known },
            Self::HarnessMissing { harness, install } => {
                RoostControlError::HarnessMissing(HarnessMissing { harness, install })
            }
            Self::OtherAddress => RoostControlError::OtherAddress,
            Self::UnknownRepo => RoostControlError::UnknownRepo,
            Self::RepoInUse(holding) => {
                let read = holding
                    .iter()
                    .map(|(plume, item)| Ok((parse("plume", plume)?, parse("item", item)?)))
                    .collect::<Result<_, WireError>>();
                match read {
                    Ok(holding) => RoostControlError::RepoInUse { holding },
                    Err(error) => RoostControlError::Unavailable(plumage_kernel::Fault::new(error)),
                }
            }
            Self::NotRecorded(why) => RoostControlError::NotRecorded(why),
            Self::NotEnded(why) => RoostControlError::NotEnded(why),
            Self::NotSaved(why) => RoostControlError::NotSaved(why),
            Self::StillRunning(why) => RoostControlError::StillRunning(why),
            Self::RoostPaused => RoostControlError::RoostPaused,
            Self::ResumedMeanwhile => RoostControlError::ResumedMeanwhile,
            Self::Stopping => RoostControlError::Stopping,
            Self::Failed(why) => {
                RoostControlError::Unavailable(plumage_kernel::Fault::new(Said(why)))
            }
        }
    }
}

pub async fn send(
    to: &mut (impl AsyncWrite + Unpin),
    message: &impl Serialize,
) -> Result<(), WireError> {
    let mut line = serde_json::to_vec(message).map_err(WireError::Malformed)?;
    line.push(b'\n');
    to.write_all(&line).await.map_err(WireError::Broken)?;
    to.flush().await.map_err(WireError::Broken)
}

pub async fn receive<T: DeserializeOwned>(
    from: &mut (impl AsyncBufRead + Unpin),
) -> Result<T, WireError> {
    let mut line = Vec::new();
    from.take(LONGEST)
        .read_until(b'\n', &mut line)
        .await
        .map_err(WireError::Broken)?;
    if line.pop() != Some(b'\n') {
        return Err(WireError::Closed);
    }
    serde_json::from_slice(&line).map_err(WireError::Malformed)
}
