use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::Duration;

use plumage_client_app::{PlumeSetup, PlumeStatus, RoostControl, RoostControlError};
use plumage_kernel::{Fault, PlumeName};
use tokio::io::BufReader;
use tokio::net::UnixStream;
use tokio::time::{error::Elapsed, timeout};

use crate::wire::{self, Reply, Request, WireError};
use crate::{SOCKET, run_folder};

const TO_ANSWER: Duration = Duration::from_mins(1);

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
        let answered = timeout(TO_ANSWER, async {
            wire::send(&mut to, request).await?;
            wire::receive::<Reply>(&mut BufReader::new(from)).await
        });
        let reply: Result<Result<Reply, WireError>, Elapsed> = answered.await;
        match reply.map_err(failed)?.map_err(failed)? {
            Reply::Refused { refusal } => Err(refusal.into_error()),
            reply @ (Reply::Done | Reply::Plumes { .. }) => Ok(reply),
        }
    }

    async fn order(&self, request: &Request) -> Result<(), RoostControlError> {
        match self.ask(request).await? {
            Reply::Done => Ok(()),
            Reply::Plumes { .. } | Reply::Refused { .. } => Err(failed(WrongAnswer)),
        }
    }
}

impl RoostControl for RoostSocket {
    async fn spawn(&self, setup: &PlumeSetup) -> Result<(), RoostControlError> {
        self.order(&Request::spawn(setup)).await
    }

    async fn plumes(&self) -> Result<Vec<PlumeStatus>, RoostControlError> {
        match self.ask(&Request::Plumes).await? {
            Reply::Plumes { plumes } => plumes
                .into_iter()
                .map(|plume| plume.parse().map_err(failed))
                .collect(),
            Reply::Done | Reply::Refused { .. } => Err(failed(WrongAnswer)),
        }
    }

    async fn retry(&self, plume: &PlumeName) -> Result<(), RoostControlError> {
        let plume = plume.to_string();
        self.order(&Request::Retry { plume }).await
    }

    async fn remove(&self, plume: &PlumeName) -> Result<(), RoostControlError> {
        let plume = plume.to_string();
        self.order(&Request::Remove { plume }).await
    }
}
