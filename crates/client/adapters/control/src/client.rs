use std::io::ErrorKind;
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};
use std::time::Duration;

use plumage_client_app::{
    Enforcement, GitIdentity, PlumeSetup, Removed, RepoSource, ResourceLimit, RoostControl,
    RoostControlError, RoostStatus, Toolchain, Transcript, UnsavedWork,
};
use plumage_kernel::{CheckCommand, Fault, PlumeName, RepoName, UnixMillis};
use tokio::io::BufReader;
use tokio::net::UnixStream;
use tokio::time::{error::Elapsed, timeout};

use crate::wire::{self, Reply, Request, WireError};
use crate::{SOCKET, run_folder};

const TO_ANSWER: Duration = Duration::from_mins(1);
const TO_LOOK_AT_A_REPO: Duration = Duration::from_mins(10);

#[derive(Debug, Clone)]
pub struct RoostSocket {
    path: PathBuf,
}

#[derive(Debug, thiserror::Error)]
#[error("the roost gave an answer to another question")]
struct WrongAnswer;

fn failed(error: impl std::error::Error + Send + Sync + 'static) -> RoostControlError {
    RoostControlError::Unavailable(Fault::new(error))
}

impl RoostSocket {
    pub fn of(home: &Path) -> Self {
        Self {
            path: run_folder(home).join(SOCKET),
        }
    }

    async fn ask(&self, request: &Request) -> Result<Reply, RoostControlError> {
        self.ask_within(request, TO_ANSWER).await
    }

    async fn ask_within(
        &self,
        request: &Request,
        limit: Duration,
    ) -> Result<Reply, RoostControlError> {
        let stream = UnixStream::connect(&self.path).await.map_err(|error| {
            if matches!(
                error.kind(),
                ErrorKind::NotFound | ErrorKind::ConnectionRefused
            ) {
                RoostControlError::NotRunning
            } else {
                failed(error)
            }
        })?;
        let (from, mut to) = stream.into_split();
        let answered = timeout(limit, async {
            wire::send(&mut to, request).await?;
            wire::receive::<Reply>(&mut BufReader::new(from)).await
        });
        let reply: Result<Result<Reply, WireError>, Elapsed> = answered.await;
        match reply.map_err(failed)?.map_err(failed)? {
            Reply::Refused { refusal } => Err(refusal.into_error()),
            reply @ (Reply::Done
            | Reply::Plumes { .. }
            | Reply::Watching { .. }
            | Reply::Findings { .. }
            | Reply::Removed { .. }
            | Reply::StillRemoving { .. }
            | Reply::Enforcement(_)) => Ok(reply),
        }
    }

    async fn order(&self, request: &Request) -> Result<(), RoostControlError> {
        match self.ask(request).await? {
            Reply::Done => Ok(()),
            Reply::Plumes { .. }
            | Reply::Watching { .. }
            | Reply::Enforcement(_)
            | Reply::Findings { .. }
            | Reply::Removed { .. }
            | Reply::StillRemoving { .. }
            | Reply::Refused { .. } => Err(failed(WrongAnswer)),
        }
    }
}

impl RoostControl for RoostSocket {
    async fn spawn(
        &self,
        setup: &PlumeSetup,
        bringing: Option<&RepoSource>,
    ) -> Result<(), RoostControlError> {
        self.order(&Request::spawn(setup, bringing)).await
    }

    async fn add_repo(&self, repo: &RepoSource) -> Result<(), RoostControlError> {
        self.order(&Request::RepoAdd(wire::WireRepo::of(repo)))
            .await
    }

    async fn check_repo(
        &self,
        repo: &RepoSource,
        near: Option<&Path>,
    ) -> Result<Vec<String>, RoostControlError> {
        let request = Request::RepoCheck {
            repo: wire::WireRepo::of(repo),
            near: near.map(|folder| folder.to_string_lossy().into_owned()),
        };
        match self.ask_within(&request, TO_LOOK_AT_A_REPO).await? {
            Reply::Findings { lines } => Ok(lines),
            Reply::Done
            | Reply::Plumes { .. }
            | Reply::Watching { .. }
            | Reply::Enforcement(_)
            | Reply::Removed { .. }
            | Reply::StillRemoving { .. }
            | Reply::Refused { .. } => Err(failed(WrongAnswer)),
        }
    }

    async fn remove_repo(&self, name: &RepoName) -> Result<(), RoostControlError> {
        let name = name.to_string();
        self.order(&Request::RepoRemove { name }).await
    }

    async fn set_repo_checks(
        &self,
        name: &RepoName,
        checks: &[CheckCommand],
    ) -> Result<(), RoostControlError> {
        let (name, checks) = (
            name.to_string(),
            checks.iter().map(ToString::to_string).collect(),
        );
        self.order(&Request::RepoChecks { name, checks }).await
    }

    async fn status(&self) -> Result<RoostStatus, RoostControlError> {
        match self.ask(&Request::Plumes).await? {
            Reply::Plumes {
                paused,
                plumes,
                designer,
                advice,
                toolchain,
                identity,
                repos,
                work_limit,
                resource_limit,
                enforcement,
                disk,
            } => Ok(RoostStatus {
                paused: paused.map(UnixMillis::new),
                plumes: plumes
                    .into_iter()
                    .map(|plume| plume.parse().map_err(failed))
                    .collect::<Result<_, _>>()?,
                designer: designer
                    .map(|plume| plume.parse().map_err(failed))
                    .transpose()?,
                advice,
                toolchain: toolchain.parse().map_err(failed)?,
                identity: identity
                    .map(wire::WireIdentity::parse)
                    .transpose()
                    .map_err(failed)?,
                repos: repos
                    .into_iter()
                    .map(|repo| repo.parse().map_err(failed))
                    .collect::<Result<_, _>>()?,
                work_limit: wire::work_limit(work_limit).map_err(failed)?,
                resource_limit: resource_limit
                    .map(wire::WireResources::parse)
                    .transpose()
                    .map_err(failed)?,
                enforcement: enforcement.map(wire::WireEnforcement::parse),
                disk: disk.map(|disk| wire::WireDisk::parse(*disk)),
            }),
            Reply::Done
            | Reply::Watching { .. }
            | Reply::Enforcement(_)
            | Reply::Findings { .. }
            | Reply::Removed { .. }
            | Reply::StillRemoving { .. }
            | Reply::Refused { .. } => Err(failed(WrongAnswer)),
        }
    }

    async fn pause(&self) -> Result<(), RoostControlError> {
        self.order(&Request::Pause).await
    }

    async fn resume(&self) -> Result<(), RoostControlError> {
        self.order(&Request::Resume).await
    }

    async fn set_intake_closed(&self, closed: bool) -> Result<(), RoostControlError> {
        let request = if closed {
            Request::CloseIntake
        } else {
            Request::OpenIntake
        };
        self.order(&request).await
    }

    async fn set_design_closed(&self, closed: bool) -> Result<(), RoostControlError> {
        let request = if closed {
            Request::CloseDesign
        } else {
            Request::OpenDesign
        };
        self.order(&request).await
    }

    async fn set_toolchain(&self, toolchain: &Toolchain) -> Result<(), RoostControlError> {
        let stored = wire::StoredToolchain::of(toolchain);
        self.order(&Request::Toolchain(stored)).await
    }

    async fn set_work_limit(&self, limit: Option<NonZeroU32>) -> Result<(), RoostControlError> {
        let limit = limit.map(NonZeroU32::get);
        self.order(&Request::WorkLimit { limit }).await
    }

    async fn set_resource_limit(
        &self,
        limit: Option<ResourceLimit>,
    ) -> Result<Enforcement, RoostControlError> {
        let request = Request::ResourceLimit {
            limit: limit.map(wire::WireResources::of),
        };
        match self.ask(&request).await? {
            Reply::Enforcement(held) => Ok(held.parse()),
            Reply::Done
            | Reply::Plumes { .. }
            | Reply::Watching { .. }
            | Reply::Findings { .. }
            | Reply::Removed { .. }
            | Reply::StillRemoving { .. }
            | Reply::Refused { .. } => Err(failed(WrongAnswer)),
        }
    }

    async fn set_identity(
        &self,
        plume: Option<&PlumeName>,
        identity: Option<&GitIdentity>,
    ) -> Result<(), RoostControlError> {
        self.order(&Request::identity(plume, identity)).await
    }

    async fn read_session(
        &self,
        plume: &PlumeName,
        began: UnixMillis,
    ) -> Result<Transcript, RoostControlError> {
        let plume = plume.to_string();
        let began = began.get();
        match self.ask(&Request::ReadSession { plume, began }).await? {
            Reply::Watching { moments } => Ok(Reply::transcript(moments)),
            Reply::Done
            | Reply::Plumes { .. }
            | Reply::Enforcement(_)
            | Reply::Findings { .. }
            | Reply::Removed { .. }
            | Reply::StillRemoving { .. }
            | Reply::Refused { .. } => Err(failed(WrongAnswer)),
        }
    }

    async fn watch(&self, plume: &PlumeName) -> Result<Transcript, RoostControlError> {
        let plume = plume.to_string();
        match self.ask(&Request::Watch { plume }).await? {
            Reply::Watching { moments } => Ok(Reply::transcript(moments)),
            Reply::Done
            | Reply::Plumes { .. }
            | Reply::Enforcement(_)
            | Reply::Findings { .. }
            | Reply::Removed { .. }
            | Reply::StillRemoving { .. }
            | Reply::Refused { .. } => Err(failed(WrongAnswer)),
        }
    }

    async fn pause_plume(&self, plume: &PlumeName) -> Result<(), RoostControlError> {
        let plume = plume.to_string();
        self.order(&Request::PausePlume { plume }).await
    }

    async fn resume_plume(&self, plume: &PlumeName) -> Result<(), RoostControlError> {
        let plume = plume.to_string();
        self.order(&Request::ResumePlume { plume }).await
    }

    async fn retry(&self, plume: &PlumeName) -> Result<(), RoostControlError> {
        let plume = plume.to_string();
        self.order(&Request::Retry { plume }).await
    }

    async fn remove(
        &self,
        plume: &PlumeName,
        unsaved: UnsavedWork,
    ) -> Result<Removed, RoostControlError> {
        match self.ask(&Request::remove(plume, unsaved)).await? {
            Reply::Removed { notes } => Ok(Removed::Gone { notes }),
            Reply::StillRemoving { waiting, notes } => Ok(Removed::GoesOn { waiting, notes }),
            Reply::Done
            | Reply::Plumes { .. }
            | Reply::Watching { .. }
            | Reply::Enforcement(_)
            | Reply::Findings { .. }
            | Reply::Refused { .. } => Err(failed(WrongAnswer)),
        }
    }
}
