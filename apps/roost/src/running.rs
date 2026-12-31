use std::future::ready;
use std::num::NonZeroU32;
use std::path::Path;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use plumage_client_app::{
    Clock, Enforcement, Forge, GitIdentity, Keeper, PlumeSetup, PlumeStatus, Removed, RepoSource,
    ResourceGovernor, ResourceLimit, Roost, RoostControl, RoostControlError, RoostStatus,
    Toolchain, Transcript, UnsavedWork, full_reason,
};
use plumage_kernel::{CheckCommand, PlumeName, RepoName, UnixMillis};
use tokio::task::JoinSet;

use crate::ports::{Outside, SystemClock};
use crate::surroundings::Surroundings;

pub struct Running<F: Forge + 'static, G: ResourceGovernor + 'static> {
    roost: Roost<Outside<F, G>>,
    keepers: Mutex<Option<JoinSet<()>>>,
    surroundings: Surroundings,
}

impl<F: Forge + 'static, G: ResourceGovernor + 'static> Running<F, G> {
    pub fn start(
        roost: Roost<Outside<F, G>>,
        keepers: Vec<Keeper<Outside<F, G>>>,
        surroundings: Surroundings,
    ) -> Self {
        let mut running = JoinSet::new();
        for keeper in keepers {
            running.spawn(keeper.run());
        }
        running.spawn(roost.watcher().run());
        Self {
            roost,
            keepers: Mutex::new(Some(running)),
            surroundings,
        }
    }

    fn say_held(limit: Option<ResourceLimit>, held: &Enforcement) {
        match limit {
            Some(limit) => eprintln!(
                "plumage-roost: at most {limit} for all plumes, {}",
                held.words()
            ),
            None => eprintln!(
                "plumage-roost: no limit on the machine for all plumes, {}",
                held.words()
            ),
        }
    }

    pub async fn hold_to_its_limit(&self) {
        match self.roost.hold_to_its_limit().await {
            Ok(Some(held)) => Self::say_held(self.roost.status().resource_limit, &held),
            Ok(None) => {
                eprintln!(
                    "plumage-roost: the size of this machine is unknown, so plumes use it all"
                );
            }
            Err(error) => eprintln!(
                "plumage-roost: the limit on the machine could not be kept: {}",
                full_reason(&error)
            ),
        }
    }

    fn status_here(&self) -> RoostStatus {
        self.surroundings.explain(self.roost.status())
    }

    fn keepers(&self) -> MutexGuard<'_, Option<JoinSet<()>>> {
        self.keepers.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn add(
        &self,
        setup: &PlumeSetup,
        bringing: Option<&RepoSource>,
    ) -> Result<(), RoostControlError> {
        let mut keepers = self.keepers();
        let running = keepers.as_mut().ok_or(RoostControlError::Stopping)?;
        running.spawn(self.roost.add(setup, bringing)?.run());
        Ok(())
    }

    pub fn ensure_designer(&self) -> Result<(), RoostControlError> {
        let mut keepers = self.keepers();
        let running = keepers.as_mut().ok_or(RoostControlError::Stopping)?;
        if let Some(keeper) = self.roost.ensure_designer()? {
            running.spawn(keeper.run());
        }
        Ok(())
    }

    pub async fn stop(&self) {
        let keepers = self.keepers().take();
        self.roost.stop();
        if let Some(mut keepers) = keepers {
            while let Some(ended) = keepers.join_next().await {
                if let Err(error) = ended {
                    eprintln!("plumage-roost: a plume's keeper failed: {error}");
                }
            }
        }
    }

    pub async fn report_changes(&self, every: Duration) {
        let mut last: Vec<PlumeStatus> = Vec::new();
        let mut was_paused = false;
        let mut harnesses = Vec::new();
        loop {
            let RoostStatus {
                paused,
                plumes: now,
                designer: _,
                advice: _,
                toolchain,
                identity: _,
                repos: _,
                work_limit: _,
                resource_limit: _,
                enforcement: _,
                disk: _,
            } = self.status_here();
            let harnesses_now = self.surroundings.harnesses(&toolchain);
            if harnesses != harnesses_now {
                for line in &harnesses_now {
                    eprintln!("plumage-roost: {line}");
                }
                harnesses = harnesses_now;
            }
            if paused.is_some() != was_paused {
                was_paused = paused.is_some();
                let what = if was_paused { "paused" } else { "resumed" };
                eprintln!("plumage-roost: {what}");
            }
            for status in now.iter().filter(|status| !last.contains(status)) {
                let doing = status.doing.words(SystemClock.now());
                eprintln!("plumage-roost: {}: {doing}", status.plume);
                let known = last.iter().find(|before| before.plume == status.plume);
                for notice in &status.notices {
                    if known.is_none_or(|before| !before.notices.contains(notice)) {
                        eprintln!("plumage-roost: {}: {notice}", status.plume);
                    }
                }
            }
            for gone in last
                .iter()
                .filter(|before| !now.iter().any(|one| one.plume == before.plume))
            {
                eprintln!("plumage-roost: {}: removed", gone.plume);
            }
            last = now;
            SystemClock.sleep(every).await;
        }
    }
}

impl<F: Forge + 'static, G: ResourceGovernor + 'static> RoostControl for Running<F, G> {
    fn spawn(
        &self,
        setup: &PlumeSetup,
        bringing: Option<&RepoSource>,
    ) -> impl Future<Output = Result<(), RoostControlError>> {
        ready(self.add(setup, bringing))
    }

    fn add_repo(&self, repo: &RepoSource) -> impl Future<Output = Result<(), RoostControlError>> {
        ready(self.roost.add_repo(repo))
    }

    fn check_repo(
        &self,
        repo: &RepoSource,
        near: Option<&Path>,
    ) -> impl Future<Output = Result<Vec<String>, RoostControlError>> {
        self.roost.check_repo(repo, near)
    }

    async fn remove_repo(&self, name: &RepoName) -> Result<(), RoostControlError> {
        self.roost.remove_repo(name)?;
        self.roost.forget_files_of(name).await;
        Ok(())
    }

    fn set_repo_checks(
        &self,
        name: &RepoName,
        checks: &[CheckCommand],
    ) -> impl Future<Output = Result<(), RoostControlError>> {
        ready(self.roost.set_repo_checks(name, checks))
    }

    fn status(&self) -> impl Future<Output = Result<RoostStatus, RoostControlError>> {
        ready(Ok(self.status_here()))
    }

    async fn pause(&self) -> Result<(), RoostControlError> {
        self.roost.pause().await
    }

    fn set_intake_closed(
        &self,
        closed: bool,
    ) -> impl Future<Output = Result<(), RoostControlError>> {
        self.roost.set_intake_closed(closed);
        ready(Ok(()))
    }

    fn set_design_closed(
        &self,
        closed: bool,
    ) -> impl Future<Output = Result<(), RoostControlError>> {
        self.roost.set_design_closed(closed);
        ready(Ok(()))
    }

    fn resume(&self) -> impl Future<Output = Result<(), RoostControlError>> {
        ready(self.roost.resume())
    }

    fn set_identity(
        &self,
        plume: Option<&PlumeName>,
        identity: Option<&GitIdentity>,
    ) -> impl Future<Output = Result<(), RoostControlError>> {
        let set = self.roost.set_identity(plume, identity);
        if set.is_ok() {
            let who = identity.map_or_else(|| "the machine's".to_owned(), GitIdentity::words);
            let whose = plume.map_or_else(|| "the roost".to_owned(), ToString::to_string);
            eprintln!("plumage-roost: commits for {whose} carry {who}");
        }
        ready(set)
    }

    fn watch(
        &self,
        plume: &PlumeName,
    ) -> impl Future<Output = Result<Transcript, RoostControlError>> {
        ready(self.roost.watch(plume))
    }

    fn read_session(
        &self,
        plume: &PlumeName,
        began: UnixMillis,
    ) -> impl Future<Output = Result<Transcript, RoostControlError>> {
        ready(self.roost.read_session(plume, began))
    }

    async fn pause_plume(&self, plume: &PlumeName) -> Result<(), RoostControlError> {
        self.roost.pause_plume(plume).await
    }

    fn resume_plume(
        &self,
        plume: &PlumeName,
    ) -> impl Future<Output = Result<(), RoostControlError>> {
        ready(self.roost.resume_plume(plume))
    }

    fn retry(&self, plume: &PlumeName) -> impl Future<Output = Result<(), RoostControlError>> {
        ready(self.roost.retry(plume))
    }

    fn set_work_limit(
        &self,
        limit: Option<NonZeroU32>,
    ) -> impl Future<Output = Result<(), RoostControlError>> {
        let set = self.roost.set_work_limit(limit);
        if set.is_ok() {
            match limit {
                Some(limit) => eprintln!("plumage-roost: at most {limit} plumes at work at once"),
                None => eprintln!("plumage-roost: no limit on plumes at work"),
            }
        }
        ready(set)
    }

    async fn set_resource_limit(
        &self,
        limit: Option<ResourceLimit>,
    ) -> Result<Enforcement, RoostControlError> {
        let held = self.roost.set_resource_limit(limit).await?;
        Self::say_held(limit, &held);
        Ok(held)
    }

    fn set_toolchain(
        &self,
        toolchain: &Toolchain,
    ) -> impl Future<Output = Result<(), RoostControlError>> {
        let set = self.roost.set_toolchain(toolchain);
        if set.is_ok() {
            eprintln!("plumage-roost: {}", toolchain.words());
        }
        ready(set)
    }

    async fn remove(
        &self,
        plume: &PlumeName,
        unsaved: UnsavedWork,
    ) -> Result<Removed, RoostControlError> {
        self.roost.remove(plume, unsaved).await
    }
}
