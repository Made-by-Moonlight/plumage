use std::fmt::Display;
use std::num::{NonZeroU32, NonZeroU64};
use std::path::PathBuf;
use std::str::FromStr;

use plumage_client_app::{
    Awaited, CheckRun, Conversation, Duty, GitIdentity, IdentityError, KnownProcess, Offered,
    PlumeRecord, PlumeSetup, PullState, RemoteAddress, Removal, RepoSource, ResourceLimit, Role,
    SessionId, SessionMarker, SessionTrace, SettledPull, Submission, Tally, Toolchain,
    ToolchainError, ToolchainVariable, UnsavedWork, Waiting,
};
use plumage_kernel::UnixMillis;
use serde::{Deserialize, Serialize};

const VERSION: u32 = 6;
const OLDEST: u32 = 1;

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum Nonsense {
    #[error("it was written by another version of Plumage ({0})")]
    Version(u32),
    #[error("its {field} {text:?} makes no sense: {why}")]
    Field {
        field: &'static str,
        text: String,
        why: String,
    },
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Stored {
    version: u32,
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
    #[serde(default)]
    designer: bool,
    session: Option<StoredSession>,
    duty: StoredDuty,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    waiting: Vec<StoredWaiting>,
    #[serde(default)]
    conversation: Option<StoredConversation>,
    tally: StoredTally,
    faulty: Option<String>,
    notices: Vec<String>,
    #[serde(default)]
    removal: Option<StoredRemoval>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    identity: Option<StoredIdentity>,
    #[serde(default)]
    paused: bool,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredIdentity {
    name: String,
    email: String,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StoredRoostIdentity {
    version: u32,
    name: String,
    email: String,
}

impl StoredIdentity {
    fn of(identity: &GitIdentity) -> Self {
        Self {
            name: identity.name.clone(),
            email: identity.email.clone(),
        }
    }

    fn parse(self) -> Result<GitIdentity, Nonsense> {
        GitIdentity::parse(&self.name, &self.email).map_err(|error: IdentityError| {
            Nonsense::Field {
                field: "identity",
                text: self.email,
                why: error.to_string(),
            }
        })
    }
}

impl StoredRoostIdentity {
    pub fn of(identity: &GitIdentity) -> Self {
        Self {
            version: VERSION,
            name: identity.name.clone(),
            email: identity.email.clone(),
        }
    }

    pub fn parse(self) -> Result<GitIdentity, Nonsense> {
        if !(OLDEST..=VERSION).contains(&self.version) {
            return Err(Nonsense::Version(self.version));
        }
        StoredIdentity {
            name: self.name,
            email: self.email,
        }
        .parse()
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredRemoval {
    delete_unsaved_work: bool,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredSession {
    marker: String,
    processes: Vec<StoredProcess>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredProcess {
    id: u32,
    started: u64,
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case", deny_unknown_fields)]
enum StoredDuty {
    Free {},
    Working {
        item: String,
        #[serde(default)]
        repo: Option<String>,
        submitted_before: Option<StoredSubmission>,
    },
    Submitted {
        item: String,
        #[serde(default)]
        repo: Option<String>,
    },
    Merging {
        item: String,
        repo: String,
    },
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredSubmission {
    summary: String,
    final_commit: Option<String>,
    #[serde(default)]
    checked: bool,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredConversation {
    session: String,
    item: String,
    #[serde(default)]
    submitted: bool,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StoredPause {
    version: u32,
    paused_since: i64,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredTally {
    never_asked: u32,
    unfinished: u32,
    #[serde(default)]
    failed_checks: u32,
    #[serde(default)]
    broken_off: u32,
    given_back: u32,
    lost: u32,
    no_files: u32,
}

fn parse<T>(field: &'static str, text: &str) -> Result<T, Nonsense>
where
    T: FromStr,
    T::Err: Display,
{
    text.parse().map_err(|error: T::Err| Nonsense::Field {
        field,
        text: text.to_owned(),
        why: error.to_string(),
    })
}

impl StoredDuty {
    fn of(duty: &Duty) -> Self {
        match duty {
            Duty::Free => Self::Free {},
            Duty::Working {
                item,
                repo,
                submitted_before,
            } => Self::Working {
                item: item.to_string(),
                repo: Some(repo.to_string()),
                submitted_before: submitted_before.as_ref().map(|before| StoredSubmission {
                    summary: before.work.summary.to_string(),
                    final_commit: before.work.final_commit.as_ref().map(ToString::to_string),
                    checked: before.checked,
                }),
            },
            Duty::Submitted { item, repo } => Self::Submitted {
                item: item.to_string(),
                repo: Some(repo.to_string()),
            },
            Duty::Merging { item, repo } => Self::Merging {
                item: item.to_string(),
                repo: repo.to_string(),
            },
        }
    }

    fn parse(self, legacy: Option<&RepoSource>) -> Result<Duty, Nonsense> {
        let repo_of = |repo: Option<String>| match (repo, legacy) {
            (Some(repo), _) => parse("duty.repo", &repo),
            (None, Some(legacy)) => Ok(legacy.name.clone()),
            (None, None) => Err(Nonsense::Field {
                field: "duty.repo",
                text: String::new(),
                why: "a held item needs its repo".to_owned(),
            }),
        };
        Ok(match self {
            Self::Free {} => Duty::Free,
            Self::Working {
                item,
                repo,
                submitted_before,
            } => Duty::Working {
                item: parse("item", &item)?,
                repo: repo_of(repo)?,
                submitted_before: match submitted_before {
                    None => None,
                    Some(before) => Some(Offered {
                        checked: before.checked,
                        work: Submission {
                            summary: parse("summary", &before.summary)?,
                            final_commit: match before.final_commit {
                                None => None,
                                Some(commit) => Some(parse("commit", &commit)?),
                            },
                        },
                    }),
                },
            },
            Self::Submitted { item, repo } => Duty::Submitted {
                item: parse("item", &item)?,
                repo: repo_of(repo)?,
            },
            Self::Merging { item, repo } => Duty::Merging {
                item: parse("item", &item)?,
                repo: parse("duty.repo", &repo)?,
            },
        })
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StoredToolchain {
    version: u32,
    folders: Vec<PathBuf>,
    #[serde(default)]
    variables: Vec<StoredVariable>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredVariable {
    name: String,
    value: String,
}

impl StoredToolchain {
    pub fn of(toolchain: &Toolchain) -> Self {
        Self {
            version: VERSION,
            folders: toolchain.folders().to_vec(),
            variables: toolchain
                .variables()
                .iter()
                .map(|one| StoredVariable {
                    name: one.name.clone(),
                    value: one.value.clone(),
                })
                .collect(),
        }
    }

    pub fn parse(self) -> Result<Toolchain, Nonsense> {
        if !(OLDEST..=VERSION).contains(&self.version) {
            return Err(Nonsense::Version(self.version));
        }
        let nonsense = |field| {
            move |error: ToolchainError| Nonsense::Field {
                field,
                text: String::new(),
                why: error.to_string(),
            }
        };
        let variables = self
            .variables
            .iter()
            .map(|one| ToolchainVariable::parse(&format!("{}={}", one.name, one.value)))
            .collect::<Result<Vec<_>, _>>()
            .map_err(nonsense("variables"))?;
        let toolchain = Toolchain::new(self.folders).map_err(nonsense("folders"))?;
        Ok(toolchain.with_variables(variables))
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StoredWorkLimit {
    version: u32,
    plumes_at_work: u32,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StoredResourceLimit {
    version: u32,
    #[serde(default)]
    unlimited: bool,
    #[serde(default)]
    cores: u32,
    #[serde(default)]
    memory_mib: u64,
}

impl StoredResourceLimit {
    pub fn of(limit: Option<ResourceLimit>) -> Self {
        match limit {
            Some(limit) => Self {
                version: VERSION,
                unlimited: false,
                cores: limit.cores.get(),
                memory_mib: limit.memory_mib.get(),
            },
            None => Self {
                version: VERSION,
                unlimited: true,
                cores: 0,
                memory_mib: 0,
            },
        }
    }

    pub fn parse(&self) -> Result<Option<ResourceLimit>, Nonsense> {
        if !(OLDEST..=VERSION).contains(&self.version) {
            return Err(Nonsense::Version(self.version));
        }
        if self.unlimited {
            return Ok(None);
        }
        let above_zero = |field: &'static str, text: String| Nonsense::Field {
            field,
            text,
            why: "it is not above zero".to_owned(),
        };
        Ok(Some(ResourceLimit {
            cores: NonZeroU32::new(self.cores)
                .ok_or_else(|| above_zero("cores", self.cores.to_string()))?,
            memory_mib: NonZeroU64::new(self.memory_mib)
                .ok_or_else(|| above_zero("memory_mib", self.memory_mib.to_string()))?,
        }))
    }
}

impl StoredWorkLimit {
    pub fn of(limit: NonZeroU32) -> Self {
        Self {
            version: VERSION,
            plumes_at_work: limit.get(),
        }
    }

    pub fn parse(&self) -> Result<NonZeroU32, Nonsense> {
        if !(OLDEST..=VERSION).contains(&self.version) {
            return Err(Nonsense::Version(self.version));
        }
        NonZeroU32::new(self.plumes_at_work).ok_or_else(|| Nonsense::Field {
            field: "plumes_at_work",
            text: self.plumes_at_work.to_string(),
            why: "it is not above zero".to_owned(),
        })
    }
}

impl StoredPause {
    pub fn of(since: UnixMillis) -> Self {
        Self {
            version: VERSION,
            paused_since: since.get(),
        }
    }

    pub fn parse(&self) -> Result<UnixMillis, Nonsense> {
        if (OLDEST..=VERSION).contains(&self.version) {
            Ok(UnixMillis::new(self.paused_since))
        } else {
            Err(Nonsense::Version(self.version))
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredWaiting {
    item: String,
    repo: String,
    since: i64,
    priority: bool,
    updates: u32,
    awaits: StoredAwaited,
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case", deny_unknown_fields)]
enum StoredAwaited {
    Checks {
        commit: String,
        runs: Vec<StoredRun>,
        failed_checks: u32,
        conversation: Option<StoredConversation>,
    },
    PutRight {
        facts: Vec<String>,
        failed_checks: u32,
        conversation: Option<StoredConversation>,
    },
    Merge {
        work: String,
    },
    Rework {},
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredRun {
    command: String,
    passed: bool,
    output: Option<String>,
}

impl StoredConversation {
    fn of(conversation: &Conversation) -> Self {
        Self {
            session: conversation.session.as_str().to_owned(),
            item: conversation.item.to_string(),
            submitted: conversation.submitted,
        }
    }

    fn parse(self) -> Result<Conversation, Nonsense> {
        Ok(Conversation {
            session: SessionId::new(self.session),
            item: parse("item", &self.item)?,
            submitted: self.submitted,
        })
    }
}

impl StoredRun {
    fn of(run: &CheckRun) -> Self {
        Self {
            command: run.command.to_string(),
            passed: run.passed,
            output: run.output.as_ref().map(|output| output.as_str().to_owned()),
        }
    }

    fn parse(self) -> Result<CheckRun, Nonsense> {
        Ok(CheckRun {
            command: parse("waiting.runs.command", &self.command)?,
            passed: self.passed,
            output: match self.output {
                None => None,
                Some(output) => Some(parse("waiting.runs.output", &output)?),
            },
        })
    }
}

impl StoredWaiting {
    fn of(waiting: &Waiting) -> Self {
        Self {
            item: waiting.item.to_string(),
            repo: waiting.repo.to_string(),
            since: waiting.since.get(),
            priority: waiting.priority,
            updates: waiting.updates,
            awaits: match &waiting.what {
                Awaited::Checks {
                    commit,
                    runs,
                    failed_checks,
                    conversation,
                } => StoredAwaited::Checks {
                    commit: commit.to_string(),
                    runs: runs.iter().map(StoredRun::of).collect(),
                    failed_checks: *failed_checks,
                    conversation: conversation.as_ref().map(StoredConversation::of),
                },
                Awaited::PutRight {
                    facts,
                    failed_checks,
                    conversation,
                } => StoredAwaited::PutRight {
                    facts: facts.clone(),
                    failed_checks: *failed_checks,
                    conversation: conversation.as_ref().map(StoredConversation::of),
                },
                Awaited::Merge { work } => StoredAwaited::Merge {
                    work: work.to_string(),
                },
                Awaited::Rework => StoredAwaited::Rework {},
            },
        }
    }

    fn parse(self) -> Result<Waiting, Nonsense> {
        Ok(Waiting {
            item: parse("waiting.item", &self.item)?,
            repo: parse("waiting.repo", &self.repo)?,
            since: UnixMillis::new(self.since),
            priority: self.priority,
            updates: self.updates,
            what: match self.awaits {
                StoredAwaited::Checks {
                    commit,
                    runs,
                    failed_checks,
                    conversation,
                } => Awaited::Checks {
                    commit: parse("waiting.commit", &commit)?,
                    runs: runs
                        .into_iter()
                        .map(StoredRun::parse)
                        .collect::<Result<_, _>>()?,
                    failed_checks,
                    conversation: conversation.map(StoredConversation::parse).transpose()?,
                },
                StoredAwaited::PutRight {
                    facts,
                    failed_checks,
                    conversation,
                } => Awaited::PutRight {
                    facts,
                    failed_checks,
                    conversation: conversation.map(StoredConversation::parse).transpose()?,
                },
                StoredAwaited::Merge { work } => Awaited::Merge {
                    work: parse("waiting.work", &work)?,
                },
                StoredAwaited::Rework {} => Awaited::Rework,
            },
        })
    }
}

impl Stored {
    pub fn of(record: &PlumeRecord) -> Self {
        let PlumeRecord {
            setup,
            session,
            duty,
            waiting,
            conversation,
            tally,
            faulty,
            notices,
            removal,
            identity,
            paused,
        } = record;
        Self {
            version: VERSION,
            plume: setup.plume.to_string(),
            harness: setup.harness.clone(),
            model: setup.model.clone(),
            effort: setup.effort.clone(),
            repo: None,
            remote: None,
            tags: setup.tags.iter().map(ToString::to_string).collect(),
            designer: setup.role == Role::Designer,
            session: session.as_ref().map(|session| StoredSession {
                marker: session.marker.as_str().to_owned(),
                processes: session
                    .processes
                    .iter()
                    .map(|process| StoredProcess {
                        id: process.id,
                        started: process.started,
                    })
                    .collect(),
            }),
            duty: StoredDuty::of(duty),
            waiting: waiting.iter().map(StoredWaiting::of).collect(),
            conversation: conversation.as_ref().map(StoredConversation::of),
            tally: StoredTally {
                never_asked: tally.never_asked,
                unfinished: tally.unfinished,
                failed_checks: tally.failed_checks,
                broken_off: tally.broken_off,
                given_back: tally.given_back,
                lost: tally.lost,
                no_files: tally.no_files,
            },
            faulty: faulty.clone(),
            notices: notices.clone(),
            removal: removal.map(|removal| StoredRemoval {
                delete_unsaved_work: removal.unsaved == UnsavedWork::Delete,
            }),
            identity: identity.as_ref().map(StoredIdentity::of),
            paused: *paused,
        }
    }

    pub fn parse(self) -> Result<Loaded, Nonsense> {
        if !(OLDEST..=VERSION).contains(&self.version) {
            return Err(Nonsense::Version(self.version));
        }
        let legacy = match (self.repo, self.remote) {
            (Some(repo), Some(remote)) => Some(RepoSource {
                name: parse("repo", &repo)?,
                remote: RemoteAddress::new(remote),
                checks: Vec::new(),
            }),
            (None, None) => None,
            (Some(repo), None) => {
                return Err(Nonsense::Field {
                    field: "remote",
                    text: repo,
                    why: "a repo needs its remote".to_owned(),
                });
            }
            (None, Some(remote)) => {
                return Err(Nonsense::Field {
                    field: "repo",
                    text: remote,
                    why: "a remote needs its repo".to_owned(),
                });
            }
        };
        if legacy.is_none() && self.version < VERSION {
            return Err(Nonsense::Field {
                field: "repo",
                text: String::new(),
                why: "a record this old names its repo".to_owned(),
            });
        }
        let record = PlumeRecord {
            setup: PlumeSetup {
                plume: parse("plume", &self.plume)?,
                harness: self.harness,
                model: self.model,
                effort: self.effort,
                tags: self
                    .tags
                    .iter()
                    .map(|tag| parse("tag", tag))
                    .collect::<Result<_, _>>()?,
                role: if self.designer {
                    Role::Designer
                } else {
                    Role::Builder
                },
            },
            session: self.session.map(|session| SessionTrace {
                marker: SessionMarker::new(session.marker),
                processes: session
                    .processes
                    .into_iter()
                    .map(|process| KnownProcess {
                        id: process.id,
                        started: process.started,
                    })
                    .collect(),
            }),
            duty: self.duty.parse(legacy.as_ref())?,
            waiting: self
                .waiting
                .into_iter()
                .map(StoredWaiting::parse)
                .collect::<Result<_, _>>()?,
            conversation: self
                .conversation
                .map(StoredConversation::parse)
                .transpose()?,
            tally: Tally {
                never_asked: self.tally.never_asked,
                unfinished: self.tally.unfinished,
                failed_checks: self.tally.failed_checks,
                broken_off: self.tally.broken_off,
                given_back: self.tally.given_back,
                lost: self.tally.lost,
                no_files: self.tally.no_files,
            },
            faulty: self.faulty,
            notices: self.notices,
            removal: self.removal.map(|removal| Removal {
                unsaved: if removal.delete_unsaved_work {
                    UnsavedWork::Delete
                } else {
                    UnsavedWork::Keep
                },
            }),
            identity: self.identity.map(StoredIdentity::parse).transpose()?,
            paused: self.paused,
        };
        Ok(Loaded { record, legacy })
    }
}

pub struct Loaded {
    pub record: PlumeRecord,
    pub legacy: Option<RepoSource>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StoredRepos {
    version: u32,
    repos: Vec<StoredRepo>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredRepo {
    name: String,
    remote: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    checks: Vec<String>,
}

impl StoredRepos {
    pub fn of(repos: &[RepoSource]) -> Self {
        Self {
            version: VERSION,
            repos: repos
                .iter()
                .map(|repo| StoredRepo {
                    name: repo.name.to_string(),
                    remote: repo.remote.as_str().to_owned(),
                    checks: repo.checks.iter().map(ToString::to_string).collect(),
                })
                .collect(),
        }
    }

    pub fn parse(self) -> Result<Vec<RepoSource>, Nonsense> {
        if self.version != VERSION {
            return Err(Nonsense::Version(self.version));
        }
        self.repos
            .into_iter()
            .map(|repo| {
                Ok(RepoSource {
                    name: parse("repos.name", &repo.name)?,
                    remote: RemoteAddress::new(repo.remote),
                    checks: repo
                        .checks
                        .iter()
                        .map(|check| parse("repos.checks", check))
                        .collect::<Result<_, _>>()?,
                })
            })
            .collect()
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StoredSettledPulls {
    version: u32,
    pulls: Vec<StoredSettledPull>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredSettledPull {
    repo: String,
    branch: String,
    state: StoredPullState,
}

#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum StoredPullState {
    Open,
    Merged,
    Closed,
    Missing,
}

impl StoredSettledPulls {
    pub fn of(settled: &[SettledPull]) -> Self {
        Self {
            version: VERSION,
            pulls: settled
                .iter()
                .map(|pull| StoredSettledPull {
                    repo: pull.repo.to_string(),
                    branch: pull.branch.to_string(),
                    state: match pull.state {
                        PullState::Open => StoredPullState::Open,
                        PullState::Merged => StoredPullState::Merged,
                        PullState::Closed => StoredPullState::Closed,
                        PullState::Missing => StoredPullState::Missing,
                    },
                })
                .collect(),
        }
    }

    pub fn parse(self) -> Result<Vec<SettledPull>, Nonsense> {
        if self.version != VERSION {
            return Err(Nonsense::Version(self.version));
        }
        self.pulls
            .into_iter()
            .map(|pull| {
                Ok(SettledPull {
                    repo: parse("pulls.repo", &pull.repo)?,
                    branch: parse("pulls.branch", &pull.branch)?,
                    state: match pull.state {
                        StoredPullState::Open => PullState::Open,
                        StoredPullState::Merged => PullState::Merged,
                        StoredPullState::Closed => PullState::Closed,
                        StoredPullState::Missing => PullState::Missing,
                    },
                })
            })
            .collect()
    }
}
