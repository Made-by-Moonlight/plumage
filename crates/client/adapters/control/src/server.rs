use std::num::NonZeroU32;
use std::sync::Arc;
use std::time::Duration;

use plumage_client_app::{Role, RoostControl, RoostControlError};
use plumage_kernel::{Fault, UnixMillis};
use tokio::io::BufReader;
use tokio::net::{UnixListener, UnixStream};
use tokio::time::{sleep, timeout};

use crate::wire::{self, Plume, Refusal, Reply, Request, WireError};

const TO_ASK: Duration = Duration::from_secs(5);
const AFTER_A_FAILED_ACCEPT: Duration = Duration::from_millis(100);

pub async fn serve(listener: UnixListener, roost: Arc<impl RoostControl + 'static>) {
    loop {
        match listener.accept().await {
            Ok((stream, _)) => {
                let roost = Arc::clone(&roost);
                tokio::spawn(async move { answer(stream, &*roost).await });
            }
            Err(_) => sleep(AFTER_A_FAILED_ACCEPT).await,
        }
    }
}

async fn answer(stream: UnixStream, roost: &impl RoostControl) {
    let (from, mut to) = stream.into_split();
    let asked = timeout(TO_ASK, wire::receive::<Request>(&mut BufReader::new(from))).await;
    let reply = match asked {
        Ok(Ok(request)) => act(request, roost).await,
        Ok(Err(error @ (WireError::Malformed(_) | WireError::Field { .. }))) => Err(misread(error)),
        Ok(Err(WireError::Closed | WireError::Broken(_))) | Err(_) => return,
    };
    let reply = reply.unwrap_or_else(|error| Reply::Refused {
        refusal: Refusal::of(error),
    });
    drop(timeout(TO_ASK, wire::send(&mut to, &reply)).await);
}

fn misread(error: WireError) -> RoostControlError {
    RoostControlError::Unavailable(Fault::new(error))
}

async fn read_session(
    roost: &impl RoostControl,
    plume: &str,
    began: i64,
) -> Result<Reply, RoostControlError> {
    let plume = wire::parse("plume", plume).map_err(misread)?;
    let kept = roost.read_session(&plume, UnixMillis::new(began)).await?;
    Ok(Reply::watching(&kept))
}

async fn check(
    roost: &impl RoostControl,
    repo: wire::WireRepo,
    near: Option<String>,
) -> Result<Reply, RoostControlError> {
    let repo = repo.parse().map_err(misread)?;
    let near = near.map(std::path::PathBuf::from);
    let lines = roost.check_repo(&repo, near.as_deref()).await?;
    Ok(Reply::Findings { lines })
}

async fn act(request: Request, roost: &impl RoostControl) -> Result<Reply, RoostControlError> {
    match request {
        Request::Spawn(spawning) => {
            let (setup, bringing) = wire::setup(spawning, Role::Builder).map_err(misread)?;
            roost.spawn(&setup, bringing.as_ref()).await?;
        }
        Request::RepoAdd(repo) => {
            let repo = repo.parse().map_err(misread)?;
            roost.add_repo(&repo).await?;
        }
        Request::RepoCheck { repo, near } => return check(roost, repo, near).await,
        Request::RepoRemove { name } => {
            let name = wire::repo_name(&name).map_err(misread)?;
            roost.remove_repo(&name).await?;
        }
        Request::RepoChecks { name, checks } => {
            let name = wire::repo_name(&name).map_err(misread)?;
            let checks = wire::checks(&checks).map_err(misread)?;
            roost.set_repo_checks(&name, &checks).await?;
        }
        Request::Plumes => {
            let status = roost.status().await?;
            return Ok(Reply::Plumes {
                paused: status.paused.map(UnixMillis::get),
                plumes: status.plumes.into_iter().map(Plume::of).collect(),
                designer: status.designer.map(|one| Box::new(Plume::of(one))),
                advice: status.advice,
                toolchain: Box::new(wire::StoredToolchain::of(&status.toolchain)),
                identity: status.identity.as_ref().map(wire::WireIdentity::of),
                repos: status.repos.iter().map(wire::WireRepo::of).collect(),
                work_limit: status.work_limit.map(NonZeroU32::get),
                resource_limit: status.resource_limit.map(wire::WireResources::of),
                enforcement: status.enforcement.as_ref().map(wire::WireEnforcement::of),
                disk: status.disk.as_ref().map(wire::WireDisk::of).map(Box::new),
            });
        }
        Request::Watch { plume } => {
            let plume = wire::parse("plume", &plume).map_err(misread)?;
            return Ok(Reply::watching(&roost.watch(&plume).await?));
        }
        Request::ReadSession { plume, began } => return read_session(roost, &plume, began).await,
        Request::Pause => roost.pause().await?,
        Request::Resume => roost.resume().await?,
        Request::PausePlume { plume } => {
            let plume = wire::parse("plume", &plume).map_err(misread)?;
            roost.pause_plume(&plume).await?;
        }
        Request::ResumePlume { plume } => {
            let plume = wire::parse("plume", &plume).map_err(misread)?;
            roost.resume_plume(&plume).await?;
        }
        Request::CloseIntake => roost.set_intake_closed(true).await?,
        Request::OpenIntake => roost.set_intake_closed(false).await?,
        Request::CloseDesign => roost.set_design_closed(true).await?,
        Request::OpenDesign => roost.set_design_closed(false).await?,
        Request::Retry { plume } => {
            let plume = wire::parse("plume", &plume).map_err(misread)?;
            roost.retry(&plume).await?;
        }
        Request::Remove {
            plume,
            delete_unsaved_work,
        } => {
            let plume = wire::parse("plume", &plume).map_err(misread)?;
            let unsaved = wire::unsaved_work(delete_unsaved_work);
            return Ok(Reply::removed(roost.remove(&plume, unsaved).await?));
        }
        Request::Identity { plume, identity } => {
            let plume = plume
                .map(|plume| wire::parse("plume", &plume))
                .transpose()
                .map_err(misread)?;
            let identity = identity
                .map(wire::WireIdentity::parse)
                .transpose()
                .map_err(misread)?;
            roost
                .set_identity(plume.as_ref(), identity.as_ref())
                .await?;
        }
        Request::WorkLimit { limit } => {
            let limit = wire::work_limit(limit).map_err(misread)?;
            roost.set_work_limit(limit).await?;
        }
        Request::ResourceLimit { limit } => {
            let limit = limit
                .map(wire::WireResources::parse)
                .transpose()
                .map_err(misread)?;
            let held = roost.set_resource_limit(limit).await?;
            return Ok(Reply::Enforcement(wire::WireEnforcement::of(&held)));
        }
        Request::Toolchain(stored) => {
            let toolchain = stored.parse().map_err(misread)?;
            roost.set_toolchain(&toolchain).await?;
        }
    }
    Ok(Reply::Done)
}
