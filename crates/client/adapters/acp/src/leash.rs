use std::collections::{BTreeSet, VecDeque};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use plumage_client_app::{
    KnownProcess, SaveRecordError, SessionWitness, StopSessionError, Toolchain,
};
use plumage_kernel::Fault;
use tokio::io::{AsyncRead, AsyncReadExt};
use tokio::process::{Child, Command};
use tokio::sync::Notify;
use tokio::time::{interval, timeout};

use crate::process::{Marker, ProcessTree, Survivors};

const PATH: &str = "PATH";

pub fn with_toolchain(command: &mut Command, toolchain: &Toolchain) {
    if !toolchain.folders().is_empty() {
        let inherited = std::env::var_os(PATH).unwrap_or_default();
        command.env(PATH, toolchain.path_before(&inherited));
    }
    for variable in toolchain.variables() {
        command.env(&variable.name, &variable.value);
    }
}

pub const TIME_TO_DRAIN: Duration = Duration::from_millis(500);
const LOOK_EVERY: Duration = Duration::from_secs(1);

#[derive(Debug)]
pub struct Leash(Arc<ProcessTree>);

impl Drop for Leash {
    fn drop(&mut self) {
        drop(self.0.kill());
    }
}

pub enum LaunchError {
    Cannot(Fault),
    NotRecorded(SaveRecordError),
}

#[derive(Debug, thiserror::Error)]
#[error("it started without its input, output or process number")]
pub struct IncompleteChild;

pub struct Lookout {
    tree: Arc<ProcessTree>,
    witness: Arc<dyn SessionWitness>,
    written: BTreeSet<KnownProcess>,
}

impl Leash {
    pub fn launch(
        command: &mut Command,
        witness: Arc<dyn SessionWitness>,
    ) -> Result<(Self, Child, Lookout), LaunchError> {
        let marker = Marker::unique();
        witness
            .starting(marker.recorded())
            .map_err(LaunchError::NotRecorded)?;
        let child = command
            .env(marker.name(), Marker::VALUE)
            .process_group(0)
            .kill_on_drop(true)
            .spawn()
            .map_err(|error| LaunchError::Cannot(Fault::new(error)))?;
        let root = child
            .id()
            .ok_or_else(|| LaunchError::Cannot(Fault::new(IncompleteChild)))?;
        let leash = Self(Arc::new(ProcessTree::new(root, marker)));
        leash
            .0
            .look()
            .map_err(|error| LaunchError::Cannot(Fault::new(error)))?;
        let written = leash.0.known();
        witness
            .running(&Vec::from_iter(written.iter().copied()))
            .map_err(LaunchError::NotRecorded)?;
        let lookout = Lookout {
            tree: Arc::clone(&leash.0),
            witness,
            written,
        };
        Ok((leash, child, lookout))
    }

    pub async fn end(&self, grace: Duration) -> Result<(), StopSessionError> {
        let tree = Arc::clone(&self.0);
        let ended = match tokio::task::spawn_blocking(move || tree.end(grace)).await {
            Ok(ended) => ended,
            Err(_) => self.0.kill(),
        };
        ended.map_err(|Survivors(pids)| StopSessionError::StillRunning(pids))
    }
}

impl Lookout {
    pub async fn keep_looking(self) -> Option<SaveRecordError> {
        let Self {
            tree,
            witness,
            mut written,
        } = self;
        let mut ticks = interval(LOOK_EVERY);
        loop {
            ticks.tick().await;
            let (tree, witness) = (Arc::clone(&tree), Arc::clone(&witness));
            let before = std::mem::take(&mut written);
            let looked = tokio::task::spawn_blocking(move || {
                drop(tree.look_without_marks());
                let known = tree.known();
                if known != before
                    && let Err(error) = witness.running(&Vec::from_iter(known.iter().copied()))
                {
                    drop(tree.kill());
                    return Err(error);
                }
                Ok(known)
            });
            match looked.await {
                Ok(Ok(known)) => written = known,
                Ok(Err(error)) => return Some(error),
                Err(_) => return None,
            }
        }
    }
}

#[derive(Debug)]
pub struct Tail {
    most: usize,
    bytes: Mutex<VecDeque<u8>>,
    ended: Notify,
}

impl Tail {
    pub fn of(most: usize) -> Self {
        Self {
            most,
            bytes: Mutex::default(),
            ended: Notify::new(),
        }
    }

    pub async fn keep(&self, mut output: impl AsyncRead + Unpin) {
        let mut chunk = vec![0; 16 * 1024];
        while let Ok(read @ 1..) = output.read(&mut chunk).await {
            let mut bytes = self.bytes.lock().unwrap_or_else(PoisonError::into_inner);
            bytes.extend(chunk.iter().take(read));
            let excess = bytes.len().saturating_sub(self.most);
            bytes.drain(..excess);
        }
        self.ended.notify_one();
    }

    pub async fn read(&self) -> Vec<u8> {
        drop(timeout(TIME_TO_DRAIN, self.ended.notified()).await);
        let mut bytes = self.bytes.lock().unwrap_or_else(PoisonError::into_inner);
        bytes.make_contiguous().to_vec()
    }
}
