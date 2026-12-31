use std::collections::VecDeque;
use std::future::{Future, ready};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use plumage_client_app::{
    Backup, BoardBackup, BoardBackupError, NewestRelease, NewestReleaseError, Packages,
    PackagesError, Program, Release, Releases, UpdateNotes, UpdateNotesError, UpdateOutcome,
};
use plumage_kernel::UnixMillis;

use crate::FakeServices;

#[derive(Debug)]
struct Installed {
    version: String,
    offered: Option<String>,
    breaks: Vec<Program>,
    refusals: VecDeque<PackagesError>,
    orders: Vec<String>,
    clean_up_refusal: Option<PackagesError>,
    migrates: Option<FakeBoardBackup>,
}

#[derive(Debug, Clone)]
pub struct FakePackages {
    state: Arc<Mutex<Installed>>,
    services: FakeServices,
}

impl FakePackages {
    pub fn at(version: &str, services: &FakeServices) -> Self {
        Self {
            state: Arc::new(Mutex::new(Installed {
                version: version.to_owned(),
                offered: None,
                breaks: Vec::new(),
                refusals: VecDeque::new(),
                orders: Vec::new(),
                clean_up_refusal: None,
                migrates: None,
            })),
            services: services.clone(),
        }
    }

    fn lock(&self) -> MutexGuard<'_, Installed> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn offer(&self, version: &str) {
        self.lock().offered = Some(version.to_owned());
    }

    pub fn breaking(&self, program: Program) {
        self.lock().breaks.push(program);
    }

    pub fn migrating(&self, board: &FakeBoardBackup) {
        self.lock().migrates = Some(board.clone());
    }

    pub fn refuse_next(&self, error: PackagesError) {
        self.lock().refusals.push_back(error);
    }

    pub fn refuse_clean_up(&self, error: PackagesError) {
        self.lock().clean_up_refusal = Some(error);
    }

    pub fn version(&self) -> String {
        self.lock().version.clone()
    }

    pub fn orders(&self) -> Vec<String> {
        self.lock().orders.clone()
    }

    fn order(&self, order: String) -> Result<(), PackagesError> {
        let mut state = self.lock();
        state.orders.push(order);
        state.refusals.pop_front().map_or(Ok(()), Err)
    }

    fn put(&self, version: &str, broken: bool) {
        let breaks = self.lock().breaks.clone();
        for program in breaks {
            self.services.break_down(program, broken);
        }
        version.clone_into(&mut self.lock().version);
    }
}

impl Packages for FakePackages {
    type Before = String;

    fn newer(&self) -> impl Future<Output = Result<Option<Release>, PackagesError>> {
        let state = self.lock();
        let newer = state
            .offered
            .clone()
            .filter(|offered| *offered != state.version);
        drop(state);
        ready(
            self.order("newer".to_owned())
                .map(|()| newer.map(|version| Release { version })),
        )
    }

    fn offered(&self) -> impl Future<Output = Result<Option<String>, PackagesError>> {
        let state = self.lock();
        let offered = state
            .offered
            .clone()
            .unwrap_or_else(|| state.version.clone());
        drop(state);
        ready(Ok(Some(offered)))
    }

    fn before(&self) -> impl Future<Output = Result<String, PackagesError>> {
        ready(Ok(self.version()))
    }

    fn install(&self, release: &Release) -> impl Future<Output = Result<(), PackagesError>> {
        let installed = self.order(format!("install {}", release.version));
        if installed.is_ok() {
            self.put(&release.version, true);
            let migrates = self.lock().migrates.clone();
            if let Some(board) = migrates {
                board.write(&format!("changed by {}", release.version));
            }
        }
        ready(installed)
    }

    fn clean_up(&self, before: &String) -> impl Future<Output = Result<(), PackagesError>> {
        let installed = self.version();
        let ordered = self.order(format!("clean up, keeping {installed} and {before}"));
        let refusal = self.lock().clean_up_refusal.take();
        ready(refusal.map_or(ordered, Err))
    }

    fn roll_back(&self, before: &String) -> impl Future<Output = Result<(), PackagesError>> {
        let rolled = self.order(format!("roll back to {before}"));
        if rolled.is_ok() {
            self.put(before, false);
        }
        ready(rolled)
    }
}

#[derive(Debug, Default)]
struct Releasing {
    newest: Option<NewestRelease>,
    down: bool,
}

#[derive(Debug, Clone, Default)]
pub struct FakeReleases(Arc<Mutex<Releasing>>);

impl FakeReleases {
    fn lock(&self) -> MutexGuard<'_, Releasing> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn publish(&self, version: &str, at: UnixMillis) {
        self.lock().newest = Some(NewestRelease {
            version: version.to_owned(),
            at,
        });
    }

    pub fn unreachable(&self) {
        self.lock().down = true;
    }

    pub fn reachable(&self) {
        self.lock().down = false;
    }
}

impl Releases for FakeReleases {
    fn newest(&self) -> impl Future<Output = Result<Option<NewestRelease>, NewestReleaseError>> {
        let state = self.lock();
        let answer = if state.down {
            Err(NewestReleaseError::Unavailable(
                "GitHub can't be reached".to_owned(),
            ))
        } else {
            Ok(state.newest.clone())
        };
        drop(state);
        ready(answer)
    }
}

#[derive(Debug, Default)]
struct Board {
    data: Vec<String>,
    copies: Vec<(PathBuf, Vec<String>)>,
    refusals: VecDeque<BoardBackupError>,
    restore_refusals: VecDeque<BoardBackupError>,
}

#[derive(Debug, Clone, Default)]
pub struct FakeBoardBackup(Arc<Mutex<Board>>);

impl FakeBoardBackup {
    pub fn with(data: &[&str]) -> Self {
        let board = Board {
            data: data.iter().map(ToString::to_string).collect(),
            ..Board::default()
        };
        Self(Arc::new(Mutex::new(board)))
    }

    fn lock(&self) -> MutexGuard<'_, Board> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn write(&self, line: &str) {
        self.lock().data.push(line.to_owned());
    }

    pub fn data(&self) -> Vec<String> {
        self.lock().data.clone()
    }

    pub fn refuse_next(&self, error: BoardBackupError) {
        self.lock().refusals.push_back(error);
    }

    pub fn refuse_to_restore(&self, error: BoardBackupError) {
        self.lock().restore_refusals.push_back(error);
    }
}

impl BoardBackup for FakeBoardBackup {
    fn back_up(
        &self,
        version: &str,
    ) -> impl Future<Output = Result<Option<Backup>, BoardBackupError>> {
        let mut board = self.lock();
        if let Some(refusal) = board.refusals.pop_front() {
            return ready(Err(refusal));
        }
        let place = PathBuf::from(format!("before-{version}"));
        let data = board.data.clone();
        board.copies.push((place.clone(), data));
        ready(Ok(Some(Backup { place })))
    }

    fn restore(&self, backup: &Backup) -> impl Future<Output = Result<(), BoardBackupError>> {
        let mut board = self.lock();
        if let Some(refusal) = board.restore_refusals.pop_front() {
            return ready(Err(refusal));
        }
        let copy = board
            .copies
            .iter()
            .find(|(place, _)| *place == backup.place);
        let Some((_, data)) = copy.cloned() else {
            return ready(Ok(()));
        };
        board.data = data;
        ready(Ok(()))
    }
}

#[derive(Debug)]
struct Notes {
    is_on: bool,
    last: Option<UpdateOutcome>,
    refusals: VecDeque<UpdateNotesError>,
}

#[derive(Debug, Clone)]
pub struct FakeUpdateNotes(Arc<Mutex<Notes>>);

impl Default for FakeUpdateNotes {
    fn default() -> Self {
        Self(Arc::new(Mutex::new(Notes {
            is_on: true,
            last: None,
            refusals: VecDeque::new(),
        })))
    }
}

impl FakeUpdateNotes {
    fn lock(&self) -> MutexGuard<'_, Notes> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn last_outcome(&self) -> Option<UpdateOutcome> {
        self.lock().last.clone()
    }

    pub fn refuse_next(&self, error: UpdateNotesError) {
        self.lock().refusals.push_back(error);
    }

    fn refusal(&self) -> Result<(), UpdateNotesError> {
        self.lock().refusals.pop_front().map_or(Ok(()), Err)
    }
}

impl UpdateNotes for FakeUpdateNotes {
    fn is_on(&self) -> impl Future<Output = Result<bool, UpdateNotesError>> {
        ready(self.refusal().map(|()| self.lock().is_on))
    }

    fn turn(&self, on: bool) -> impl Future<Output = Result<(), UpdateNotesError>> {
        let turned = self.refusal();
        if turned.is_ok() {
            self.lock().is_on = on;
        }
        ready(turned)
    }

    fn last(&self) -> impl Future<Output = Result<Option<UpdateOutcome>, UpdateNotesError>> {
        ready(self.refusal().map(|()| self.lock().last.clone()))
    }

    fn write(&self, outcome: &UpdateOutcome) -> impl Future<Output = Result<(), UpdateNotesError>> {
        let written = self.refusal();
        if written.is_ok() {
            self.lock().last = Some(outcome.clone());
        }
        ready(written)
    }
}
