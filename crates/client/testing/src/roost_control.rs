use std::collections::VecDeque;
use std::future::{Ready, ready};
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use plumage_client_app::{
    Doing, Enforcement, GitIdentity, PlumeSetup, PlumeStatus, Removed, RepoSource, ResourceLimit,
    RoostControl, RoostControlError, RoostStatus, Toolchain, Transcript, UnsavedWork,
};
use plumage_kernel::{CheckCommand, Fault, PlumeName, RepoName, UnixMillis};

use crate::InjectedFault;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Presence {
    #[default]
    Here,
    NotRunning,
    Silent,
}

impl Presence {
    fn check(self) -> Result<(), RoostControlError> {
        match self {
            Self::Here => Ok(()),
            Self::NotRunning => Err(RoostControlError::NotRunning),
            Self::Silent => Err(RoostControlError::Unavailable(Fault::new(InjectedFault))),
        }
    }
}

#[derive(Debug, Default)]
struct State {
    presence: Presence,
    paused: Option<UnixMillis>,
    intake_closed: bool,
    design_closed: bool,
    looks_until_idle: Option<usize>,
    cut_off: bool,
    plumes: Vec<PlumeStatus>,
    advice: Vec<String>,
    toolchain: Toolchain,
    identity: Option<GitIdentity>,
    repos: Vec<RepoSource>,
    work_limit: Option<NonZeroU32>,
    resource_limit: Option<ResourceLimit>,
    enforcement: Option<Enforcement>,
    refusals: VecDeque<RoostControlError>,
    orders: Vec<&'static str>,
    missing: Vec<String>,
    looked_near: Vec<Option<PathBuf>>,
    transcripts: Vec<(PlumeName, Transcript)>,
    kept_sessions: Vec<(PlumeName, UnixMillis, Transcript)>,
}

#[derive(Debug, Clone, Default)]
pub struct FakeRoostControl(Arc<Mutex<State>>);

impl FakeRoostControl {
    pub fn with(plumes: Vec<PlumeStatus>) -> Self {
        let state = State {
            plumes,
            ..State::default()
        };
        Self(Arc::new(Mutex::new(state)))
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn advise(&self, advice: &str) {
        self.state().advice.push(advice.to_owned());
    }

    pub fn leave(&self) {
        let mut state = self.state();
        state.cut_off |= state.plumes.iter().any(|plume| plume.doing.is_at_work());
        state.presence = Presence::NotRunning;
    }

    pub fn fall_silent(&self) {
        self.state().presence = Presence::Silent;
    }

    pub fn come_back(&self) {
        self.state().presence = Presence::Here;
    }

    pub fn refuse_next(&self, error: RoostControlError) {
        self.state().refusals.push_back(error);
    }

    pub fn show(&self, plume: &PlumeName, transcript: Transcript) {
        let mut state = self.state();
        state.transcripts.retain(|(known, _)| known != plume);
        state.transcripts.push((plume.clone(), transcript));
    }

    pub fn keep(&self, plume: &PlumeName, began: UnixMillis, transcript: Transcript) {
        self.state()
            .kept_sessions
            .push((plume.clone(), began, transcript));
    }

    pub fn finish_after_looks(&self, looks: usize) {
        self.state().looks_until_idle = Some(looks);
    }

    pub fn was_cut_off(&self) -> bool {
        self.state().cut_off
    }

    pub fn is_intake_closed(&self) -> bool {
        self.state().intake_closed
    }

    pub fn is_design_closed(&self) -> bool {
        self.state().design_closed
    }

    pub fn lacks(&self, lines: &[&str]) {
        self.state().missing = lines.iter().map(|line| (*line).to_owned()).collect();
    }

    pub fn looked_near(&self) -> Vec<Option<PathBuf>> {
        self.state().looked_near.clone()
    }

    pub fn orders(&self) -> Vec<&'static str> {
        self.state().orders.clone()
    }

    fn status_now(&self) -> Result<RoostStatus, RoostControlError> {
        let mut state = self.state();
        state.presence.check()?;
        match state.looks_until_idle {
            Some(0) => {
                let doing = if state.intake_closed {
                    Doing::WaitingForUpdate
                } else {
                    Doing::LookingForWork
                };
                for plume in &mut state.plumes {
                    plume.doing = doing.clone();
                }
                state.looks_until_idle = None;
            }
            Some(looks) => state.looks_until_idle = Some(looks - 1),
            None => {}
        }
        Ok(RoostStatus {
            designer: None,
            paused: state.paused,
            plumes: state.plumes.clone(),
            advice: state.advice.clone(),
            toolchain: state.toolchain.clone(),
            identity: state.identity.clone(),
            repos: state.repos.clone(),
            work_limit: state.work_limit,
            resource_limit: state.resource_limit,
            enforcement: state.enforcement.clone(),
            disk: None,
        })
    }

    fn order<T>(
        &self,
        order: &'static str,
        change: impl FnOnce(&mut State) -> Result<T, RoostControlError>,
    ) -> Ready<Result<T, RoostControlError>> {
        let mut state = self.state();
        state.orders.push(order);
        let refusal = state.refusals.pop_front();
        let allowed = state.presence.check().and(refusal.map_or(Ok(()), Err));
        ready(allowed.and_then(|()| change(&mut state)))
    }
}

fn known<'a>(
    state: &'a mut State,
    name: &PlumeName,
) -> Result<&'a mut PlumeStatus, RoostControlError> {
    let mut plumes = state.plumes.iter_mut();
    plumes
        .find(|plume| plume.plume == *name)
        .ok_or(RoostControlError::UnknownPlume)
}

fn add_repo(state: &mut State, repo: &RepoSource) -> Result<(), RoostControlError> {
    match state.repos.iter().find(|known| known.name == repo.name) {
        Some(known) if known.remote == repo.remote => Ok(()),
        Some(_) => Err(RoostControlError::OtherAddress),
        None => {
            state.repos.push(repo.clone());
            Ok(())
        }
    }
}

fn move_repo(state: &mut State, repo: &RepoSource) -> Result<(), RoostControlError> {
    match state.repos.iter_mut().find(|known| known.name == repo.name) {
        Some(known) => {
            known.remote = repo.remote.clone();
            Ok(())
        }
        None => add_repo(state, repo),
    }
}

impl RoostControl for FakeRoostControl {
    fn spawn(
        &self,
        setup: &PlumeSetup,
        bringing: Option<&RepoSource>,
    ) -> impl Future<Output = Result<(), RoostControlError>> {
        self.order("spawn", |state| {
            if known(state, &setup.plume).is_ok() {
                return Err(RoostControlError::AlreadyHere);
            }
            if let Some(repo) = bringing {
                add_repo(state, repo)?;
            }
            state.plumes.push(PlumeStatus {
                waiting: Vec::new(),
                plume: setup.plume.clone(),
                harness: setup.harness.clone(),
                repo: None,
                doing: Doing::LookingForWork,
                identity: None,
                notices: Vec::new(),
            });
            Ok(())
        })
    }

    fn add_repo(&self, repo: &RepoSource) -> impl Future<Output = Result<(), RoostControlError>> {
        self.order("add_repo", |state| move_repo(state, repo))
    }

    fn check_repo(
        &self,
        _repo: &RepoSource,
        near: Option<&Path>,
    ) -> impl Future<Output = Result<Vec<String>, RoostControlError>> {
        self.order("check_repo", |state| {
            state.looked_near.push(near.map(Path::to_path_buf));
            Ok(state.missing.clone())
        })
    }

    fn remove_repo(&self, name: &RepoName) -> impl Future<Output = Result<(), RoostControlError>> {
        self.order("remove_repo", |state| {
            let before = state.repos.len();
            state.repos.retain(|known| known.name != *name);
            if state.repos.len() == before {
                return Err(RoostControlError::UnknownRepo);
            }
            Ok(())
        })
    }

    fn set_repo_checks(
        &self,
        name: &RepoName,
        checks: &[CheckCommand],
    ) -> impl Future<Output = Result<(), RoostControlError>> {
        self.order("set_repo_checks", |state| {
            let mut repos = state.repos.iter_mut();
            let repo = repos
                .find(|known| known.name == *name)
                .ok_or(RoostControlError::UnknownRepo)?;
            repo.checks = checks.to_vec();
            Ok(())
        })
    }

    fn status(&self) -> impl Future<Output = Result<RoostStatus, RoostControlError>> {
        ready(self.status_now())
    }

    fn pause(&self) -> impl Future<Output = Result<(), RoostControlError>> {
        self.order("pause", |state| {
            state.paused = state.paused.or(Some(UnixMillis::new(0)));
            for plume in &mut state.plumes {
                plume.doing = Doing::Paused {
                    item: None,
                    untold: None,
                };
            }
            Ok(())
        })
    }

    fn resume(&self) -> impl Future<Output = Result<(), RoostControlError>> {
        self.order("resume", |state| {
            state.paused = None;
            for plume in &mut state.plumes {
                plume.doing = Doing::LookingForWork;
            }
            Ok(())
        })
    }

    fn set_intake_closed(
        &self,
        closed: bool,
    ) -> impl Future<Output = Result<(), RoostControlError>> {
        self.order(
            if closed {
                "close_intake"
            } else {
                "open_intake"
            },
            |state| {
                state.intake_closed = closed;
                Ok(())
            },
        )
    }

    fn set_design_closed(
        &self,
        closed: bool,
    ) -> impl Future<Output = Result<(), RoostControlError>> {
        self.order(
            if closed {
                "close_design"
            } else {
                "open_design"
            },
            |state| {
                state.design_closed = closed;
                Ok(())
            },
        )
    }

    fn set_identity(
        &self,
        plume: Option<&PlumeName>,
        identity: Option<&GitIdentity>,
    ) -> impl Future<Output = Result<(), RoostControlError>> {
        self.order("identity", |state| {
            match plume {
                Some(plume) => known(state, plume).map(|_| ())?,
                None => state.identity = identity.cloned(),
            }
            Ok(())
        })
    }

    fn set_work_limit(
        &self,
        limit: Option<NonZeroU32>,
    ) -> impl Future<Output = Result<(), RoostControlError>> {
        self.order("work_limit", |state| {
            state.work_limit = limit;
            Ok(())
        })
    }

    fn set_resource_limit(
        &self,
        limit: Option<ResourceLimit>,
    ) -> impl Future<Output = Result<Enforcement, RoostControlError>> {
        self.order("resource_limit", |state| {
            state.resource_limit = limit;
            let enforcement = limit.map_or(Enforcement::Unlimited, |_| Enforcement::Enforced);
            state.enforcement = Some(enforcement.clone());
            Ok(enforcement)
        })
    }

    fn set_toolchain(
        &self,
        toolchain: &Toolchain,
    ) -> impl Future<Output = Result<(), RoostControlError>> {
        self.order("toolchain", |state| {
            state.toolchain = toolchain.clone();
            Ok(())
        })
    }

    fn watch(
        &self,
        plume: &PlumeName,
    ) -> impl Future<Output = Result<Transcript, RoostControlError>> {
        let mut state = self.state();
        let seen = state
            .presence
            .check()
            .and_then(|()| known(&mut state, plume).map(|_| ()));
        let shown = state.transcripts.iter().find(|(known, _)| known == plume);
        ready(
            seen.map(|()| {
                shown.map_or_else(Default::default, |(_, transcript)| transcript.clone())
            }),
        )
    }

    fn read_session(
        &self,
        plume: &PlumeName,
        began: UnixMillis,
    ) -> impl Future<Output = Result<Transcript, RoostControlError>> {
        let mut state = self.state();
        let seen = state
            .presence
            .check()
            .and_then(|()| known(&mut state, plume).map(|_| ()));
        let shown = state
            .kept_sessions
            .iter()
            .find(|(known, at, _)| known == plume && *at == began);
        ready(
            seen.map(|()| {
                shown.map_or_else(Default::default, |(_, _, transcript)| transcript.clone())
            }),
        )
    }

    fn pause_plume(
        &self,
        plume: &PlumeName,
    ) -> impl Future<Output = Result<(), RoostControlError>> {
        self.order("pause_plume", |state| {
            let plume = known(state, plume)?;
            plume.doing = Doing::Paused {
                item: None,
                untold: None,
            };
            Ok(())
        })
    }

    fn resume_plume(
        &self,
        plume: &PlumeName,
    ) -> impl Future<Output = Result<(), RoostControlError>> {
        self.order("resume_plume", |state| {
            let plume = known(state, plume)?;
            plume.doing = Doing::LookingForWork;
            Ok(())
        })
    }

    fn retry(&self, plume: &PlumeName) -> impl Future<Output = Result<(), RoostControlError>> {
        self.order("retry", |state| {
            let plume = known(state, plume)?;
            plume.doing = Doing::LookingForWork;
            plume.notices.clear();
            Ok(())
        })
    }

    fn remove(
        &self,
        plume: &PlumeName,
        _unsaved: UnsavedWork,
    ) -> impl Future<Output = Result<Removed, RoostControlError>> {
        self.order("remove", |state| {
            known(state, plume)?;
            state.plumes.retain(|known| known.plume != *plume);
            Ok(Removed::Gone { notes: Vec::new() })
        })
    }
}
