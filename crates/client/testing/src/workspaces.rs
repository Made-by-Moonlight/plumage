use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::future::{Future, ready};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use plumage_client_app::{
    Changes, CheckoutError, CheckoutOrder, CleanError, DeleteBranchError, DesignOrder,
    DiscardError, DiskSpace, Freshness, GitIdentity, InspectError, Leftovers, Mergeability,
    MergeabilityError, Opening, Picture, Place, PrepareError, Prepared, PublishError, Published,
    Reach, ReachError, ReadOrder, Reading, ReadingOrder, RemoteAddress, ReplayError, ReplayOrder,
    Replayed, RepoProblem, RepoSource, ResumeError, Resumed, Review, ReviewError, ReviewOrder,
    SaveError, Saved, SavedKind, SavedWork, SharedCopy, StartFrom, Submitted, Toolchain, Trimmed,
    UnsavedWork, WorkOrder, Workspaces,
};
use plumage_kernel::{BranchName, CommitId, Craft, Fault, ItemName, Line, PlumeName, RepoName};

use crate::InjectedFault;
use crate::workspace_contract::{DEFAULT_BRANCH, Hands};

type Files = BTreeMap<String, String>;

#[derive(Debug, Clone, PartialEq, Eq)]
struct Commit {
    parents: Vec<CommitId>,
    files: Files,
    submitted: bool,
}

#[derive(Debug, Default)]
struct Repo {
    remote: BTreeMap<String, CommitId>,
    fetched: HashSet<CommitId>,
    copied_tip: Option<CommitId>,
    saved: BTreeMap<BranchName, CommitId>,
    submitted: HashSet<CommitId>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Use {
    Nothing,
    Work(ItemName),
    Review(ItemName),
}

impl Use {
    fn item(&self) -> Option<&ItemName> {
        match self {
            Use::Nothing => None,
            Use::Work(item) | Use::Review(item) => Some(item),
        }
    }
}

#[derive(Debug)]
struct Desk {
    used_for: Use,
    start: CommitId,
    head: CommitId,
    merging: Option<CommitId>,
    files: Files,
    leftovers: Vec<Leftovers>,
    submitted: Option<CommitId>,
}

#[derive(Debug)]
struct Merging {
    head: CommitId,
    files: Files,
    conflicts: Vec<PathBuf>,
    open: Option<CommitId>,
}

#[derive(Debug, Default)]
struct World {
    commits: Vec<(CommitId, Commit)>,
    repos: HashMap<RepoName, Repo>,
    desks: HashMap<PathBuf, Desk>,
    calls: Vec<&'static str>,
    open_failures: VecDeque<PrepareError>,
    prepare_failures: VecDeque<PrepareError>,
    resume_failures: VecDeque<ResumeError>,
    save_failures: VecDeque<SaveError>,
    submit_failures: VecDeque<SaveError>,
    reach_failures: VecDeque<ReachError>,
    publish_failures: VecDeque<PublishError>,
    conflicts_to_find: VecDeque<Vec<PathBuf>>,
    mergeability_failures: VecDeque<MergeabilityError>,
    changes_found: Changes,
    delete_failures: VecDeque<DeleteBranchError>,
    replay_failures: VecDeque<ReplayError>,
    review_failures: VecDeque<ReviewError>,
    checkouts: HashMap<PathBuf, Files>,
    pictures: HashMap<PathBuf, Vec<Picture>>,
    checkout_failures: VecDeque<CheckoutError>,
    refused_repos: BTreeSet<RepoName>,
    pack_failures: VecDeque<SaveError>,
    discard_failures: VecDeque<DiscardError>,
    copy_failures: VecDeque<DiscardError>,
    clean_failures: VecDeque<CleanError>,
    trim_failures: VecDeque<CleanError>,
    cleaned: Vec<Place>,
    trims: Vec<(u64, Vec<Place>)>,
    trimmed: VecDeque<Trimmed>,
    space: Option<DiskSpace>,
    space_after_trim: Option<DiskSpace>,
    machine: Option<GitIdentity>,
    identities: HashMap<PlumeName, GitIdentity>,
    crafts: HashMap<PlumeName, Craft>,
    toolchain: Toolchain,
    problems: Vec<RepoProblem>,
    inspections: Vec<(RepoName, Option<PathBuf>)>,
    inspect_failures: VecDeque<InspectError>,
}

#[derive(Debug, Clone, Default)]
pub struct FakeWorkspaces(Arc<Mutex<World>>);

fn checks_of(plume: &PlumeName, repo: &RepoName) -> PathBuf {
    PathBuf::from(format!("/checks/{plume}/{repo}"))
}

fn reads_of(plume: &PlumeName, beside: &RepoName) -> PathBuf {
    PathBuf::from(format!("/reads/{plume}/{beside}"))
}

fn path_of(plume: &PlumeName, repo: &RepoName) -> PathBuf {
    PathBuf::from(format!("/plumes/{plume}/{repo}"))
}

impl World {
    fn add(&mut self, commit: Commit) -> Option<CommitId> {
        if let Some((id, _)) = self.commits.iter().find(|(_, known)| *known == commit) {
            return Some(id.clone());
        }
        match CommitId::parse(&format!("{:040x}", self.commits.len() + 0xc0_0000)) {
            Ok(id) => {
                self.commits.push((id.clone(), commit));
                Some(id)
            }
            Err(_) => None,
        }
    }

    fn files(&self, id: &CommitId) -> Files {
        self.commit(id)
            .map_or_else(Default::default, |commit| commit.files.clone())
    }

    fn commit(&self, id: &CommitId) -> Option<&Commit> {
        self.commits
            .iter()
            .find(|(known, _)| known == id)
            .map(|(_, commit)| commit)
    }

    fn history(&self, id: &CommitId) -> Vec<CommitId> {
        let mut seen = vec![id.clone()];
        let mut waiting = VecDeque::from([id.clone()]);
        while let Some(next) = waiting.pop_front() {
            for parent in self.commit(&next).into_iter().flat_map(|c| &c.parents) {
                if !seen.contains(parent) {
                    seen.push(parent.clone());
                    waiting.push_back(parent.clone());
                }
            }
        }
        seen
    }

    fn fetch(&mut self, repo: &RepoName) {
        let tips: Vec<CommitId> = self
            .repos
            .get(repo)
            .into_iter()
            .flat_map(|repo| repo.remote.values().cloned())
            .collect();
        let all: Vec<CommitId> = tips.iter().flat_map(|tip| self.history(tip)).collect();
        let copied_tip = self
            .repos
            .get(repo)
            .and_then(|known| known.remote.get(DEFAULT_BRANCH))
            .cloned();
        let known = self.repos.entry(repo.clone()).or_default();
        known.fetched.extend(all);
        if copied_tip.is_some() {
            known.copied_tip = copied_tip;
        }
    }

    fn knows(&self, repo: &RepoName, commit: &CommitId) -> bool {
        self.repos.get(repo).is_some_and(|repo| {
            repo.fetched.contains(commit)
                || repo
                    .saved
                    .values()
                    .chain(repo.submitted.iter())
                    .any(|tip| self.history(tip).contains(commit))
        })
    }

    fn knows_for_save(&self, repo: &RepoName, commit: &CommitId) -> bool {
        self.repos.get(repo).is_some_and(|repo| {
            repo.fetched.contains(commit)
                || repo
                    .saved
                    .values()
                    .any(|tip| self.history(tip).contains(commit))
        })
    }

    fn matches_submitted(&self, desk: &Desk) -> Option<CommitId> {
        let submitted = desk.submitted.as_ref()?;
        if desk.merging.is_some() {
            return None;
        }
        if self.files(submitted) != desk.files {
            return None;
        }
        self.history(submitted)
            .contains(&desk.head)
            .then(|| submitted.clone())
    }

    fn save(&mut self, place: &Place, as_unfinished: bool) -> Saved {
        self.copy_work(place, as_unfinished).unwrap_or_default()
    }

    fn copy_work(&mut self, place: &Place, as_unfinished: bool) -> Option<Saved> {
        let desk = self.desks.get(&path_of(&place.plume, &place.repo))?;
        let Use::Work(item) = desk.used_for.clone() else {
            return None;
        };
        let matched = self.matches_submitted(desk);
        let (start, head, files) = (desk.start.clone(), desk.head.clone(), desk.files.clone());
        let merge_open = desk.merging.is_some();
        let tip = if let Some(submitted) = matched {
            submitted
        } else if files == self.files(&head) {
            head
        } else {
            self.add(Commit {
                parents: vec![head],
                files,
                submitted: false,
            })?
        };
        let short: String = tip.as_str().chars().skip(28).collect();
        let name = format!("plumage-saved/{item}/{}-{short}", place.plume);
        let Ok(branch) = BranchName::parse(&name) else {
            return None;
        };
        let known = if as_unfinished {
            self.knows_for_save(&place.repo, &tip)
        } else {
            self.knows(&place.repo, &tip)
        };
        let repo = self.repos.entry(place.repo.clone()).or_default();
        if tip == start || (known && !repo.saved.contains_key(&branch)) {
            return Some(Saved {
                commit: Some(tip),
                leftovers: None,
                merge_open,
            });
        }
        repo.saved.insert(branch.clone(), tip.clone());
        Some(Saved {
            commit: Some(tip.clone()),
            leftovers: Some(Leftovers {
                item,
                saved: vec![SavedWork {
                    branch,
                    commit: tip,
                    kind: SavedKind::Work,
                }],
                kept: None,
                dropped: Vec::new(),
            }),
            merge_open,
        })
    }

    fn submit_work(&mut self, place: &Place, subject: Option<&Line>) -> Option<Submitted> {
        let path = path_of(&place.plume, &place.repo);
        let desk = self.desks.get(&path)?;
        if !matches!(desk.used_for, Use::Work(_)) {
            return None;
        }
        if desk.merging.is_some() {
            return Some(Submitted {
                merge_open: true,
                ..Submitted::default()
            });
        }
        let (head, files) = (desk.head.clone(), desk.files.clone());
        let committed = self.files(&head);
        let tip = if files == committed {
            head
        } else if subject.is_none() {
            let names: BTreeSet<&String> = files.keys().chain(committed.keys()).collect();
            return Some(Submitted {
                uncommitted: names
                    .into_iter()
                    .filter(|name| files.get(*name) != committed.get(*name))
                    .cloned()
                    .collect(),
                ..Submitted::default()
            });
        } else {
            self.add(Commit {
                parents: vec![head],
                files,
                submitted: true,
            })?
        };
        let repo = self.repos.entry(place.repo.clone()).or_default();
        if !repo.fetched.contains(&tip) {
            repo.submitted.insert(tip.clone());
        }
        if let Some(desk) = self.desks.get_mut(&path) {
            desk.submitted = Some(tip.clone());
        }
        Some(Submitted {
            commit: Some(tip),
            ..Submitted::default()
        })
    }

    fn vacate(&mut self, place: &Place, next: Option<&ItemName>) -> Vec<Leftovers> {
        let saved = self.save(place, false).leftovers;
        let mut leftovers = match self.desks.remove(&path_of(&place.plume, &place.repo)) {
            Some(desk) if desk.used_for.item().is_none_or(|was| Some(was) == next) => {
                desk.leftovers
            }
            Some(_) | None => Vec::new(),
        };
        leftovers.extend(saved);
        leftovers
    }

    fn merge(&self, ours: &CommitId, theirs: &CommitId) -> (Files, Vec<PathBuf>) {
        let there = self.history(theirs);
        let base = self
            .history(ours)
            .into_iter()
            .find(|commit| there.contains(commit))
            .map_or_else(Default::default, |commit| self.files(&commit));
        let (mine, others) = (self.files(ours), self.files(theirs));
        let names: BTreeSet<&String> = mine.keys().chain(others.keys()).collect();
        let mut merged = Files::new();
        let mut conflicts = Vec::new();
        for name in names {
            let (was, here, there) = (base.get(name), mine.get(name), others.get(name));
            let result = if here == there || there == was {
                here.cloned()
            } else if here == was {
                there.cloned()
            } else {
                conflicts.push(PathBuf::from(name));
                Some(format!("<<<<<<<\n{here:?}\n=======\n{there:?}\n>>>>>>>"))
            };
            if let Some(text) = result {
                merged.insert(name.clone(), text);
            }
        }
        (merged, conflicts)
    }

    fn bring_in(
        &mut self,
        state: &mut Merging,
        theirs: &CommitId,
        unless_unchanged: bool,
    ) -> Result<(), PrepareError> {
        if self.history(&state.head).contains(theirs) {
            return Ok(());
        }
        if self.history(theirs).contains(&state.head) {
            state.head = theirs.clone();
            state.files = self.files(theirs);
            return Ok(());
        }
        let (files, conflicts) = self.merge(&state.head, theirs);
        if unless_unchanged && files == state.files {
            return Ok(());
        }
        state.files = files;
        if conflicts.is_empty() {
            state.head = self
                .add(Commit {
                    parents: vec![state.head.clone(), theirs.clone()],
                    files: state.files.clone(),
                    submitted: false,
                })
                .ok_or_else(|| PrepareError::Unavailable(Fault::new(InjectedFault)))?;
        } else {
            state.conflicts = conflicts;
            state.open = Some(theirs.clone());
        }
        Ok(())
    }

    fn push(
        &mut self,
        repo: &RepoName,
        branch: &BranchName,
        commit: &CommitId,
    ) -> Result<Published, PublishError> {
        let ours = self.history(commit);
        let known = self.repos.entry(repo.clone()).or_default();
        if known
            .remote
            .get(branch.as_str())
            .is_some_and(|there| !ours.contains(there))
        {
            return Err(PublishError::RemoteMoved);
        }
        known.remote.insert(branch.to_string(), commit.clone());
        known.fetched.extend(ours);
        Ok(Published {
            branch: branch.clone(),
            commit: commit.clone(),
        })
    }
}

impl FakeWorkspaces {
    pub fn new() -> Self {
        Self::default()
    }

    fn world(&self) -> MutexGuard<'_, World> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn set_machine_identity(&self, identity: Option<GitIdentity>) {
        self.world().machine = identity;
    }

    pub fn identity_of(&self, plume: &PlumeName) -> Option<GitIdentity> {
        self.world().identities.get(plume).cloned()
    }

    pub fn finds_in_repos(&self, problems: Vec<RepoProblem>) {
        self.world().problems = problems;
    }

    pub fn fail_inspecting(&self, error: InspectError) {
        self.world().inspect_failures.push_back(error);
    }

    pub fn inspections(&self) -> Vec<(RepoName, Option<PathBuf>)> {
        self.world().inspections.clone()
    }

    pub fn toolchain(&self) -> Toolchain {
        self.world().toolchain.clone()
    }

    pub fn craft_of(&self, plume: &PlumeName) -> Option<Craft> {
        self.world().crafts.get(plume).cloned()
    }

    pub fn calls(&self) -> Vec<&'static str> {
        self.world().calls.clone()
    }

    pub fn land_on_default(&self, repo: &RepoName, commit: &CommitId) -> Option<CommitId> {
        let mut world = self.world();
        let files = world
            .commits
            .iter()
            .find(|(id, _)| id == commit)
            .map(|(_, found)| found.files.clone())?;
        let tip = world
            .repos
            .get(repo)
            .and_then(|repo| repo.remote.get(DEFAULT_BRANCH))
            .cloned();
        let Ok(id) = CommitId::parse(&format!("{:040x}", world.commits.len() + 0xc0_0000)) else {
            return None;
        };
        world.commits.push((
            id.clone(),
            Commit {
                parents: tip.into_iter().collect(),
                files,
                submitted: false,
            },
        ));
        world
            .repos
            .entry(repo.clone())
            .or_default()
            .remote
            .insert(DEFAULT_BRANCH.to_owned(), id.clone());
        Some(id)
    }

    pub fn default_tip(&self, repo: &RepoName) -> Option<CommitId> {
        self.world()
            .repos
            .get(repo)
            .and_then(|repo| repo.remote.get(DEFAULT_BRANCH))
            .cloned()
    }

    pub fn push_beside_default(
        &self,
        repo: &RepoName,
        branch: &str,
        file: &str,
        text: &str,
    ) -> Option<CommitId> {
        let tip = self
            .world()
            .repos
            .get(repo)
            .and_then(|repo| repo.remote.get(DEFAULT_BRANCH))
            .cloned();
        self.push_onto(repo, branch, tip.as_slice(), file, text)
    }

    pub fn push_onto(
        &self,
        repo: &RepoName,
        branch: &str,
        parents: &[CommitId],
        file: &str,
        text: &str,
    ) -> Option<CommitId> {
        let mut world = self.world();
        let mut files = parents
            .first()
            .map_or_else(Default::default, |parent| world.files(parent));
        files.insert(file.to_owned(), text.to_owned());
        let commit = world.add(Commit {
            parents: parents.to_vec(),
            files,
            submitted: false,
        })?;
        world
            .repos
            .entry(repo.clone())
            .or_default()
            .remote
            .insert(branch.to_owned(), commit.clone());
        Some(commit)
    }

    pub fn fail_next_open(&self, error: PrepareError) {
        self.world().open_failures.push_back(error);
    }

    pub fn fail_next_prepare(&self, error: PrepareError) {
        self.world().prepare_failures.push_back(error);
    }

    pub fn fail_next_resume(&self, error: ResumeError) {
        self.world().resume_failures.push_back(error);
    }

    pub fn fail_next_save(&self, error: SaveError) {
        self.world().save_failures.push_back(error);
    }

    pub fn fail_next_save_submitted(&self, error: SaveError) {
        self.world().submit_failures.push_back(error);
    }

    pub fn merge_default(&self, workspace: &Path, repo: &RepoName) -> Option<CommitId> {
        let mut world = self.world();
        let default = world.repos.get(repo)?.remote.get(DEFAULT_BRANCH)?.clone();
        let desk = world.desks.get_mut(workspace)?;
        let (head, files) = (desk.head.clone(), desk.files.clone());
        let commit = world.add(Commit {
            parents: vec![head, default],
            files,
            submitted: false,
        })?;
        world.desks.get_mut(workspace)?.head = commit.clone();
        Some(commit)
    }

    pub fn fail_next_reach(&self, error: ReachError) {
        self.world().reach_failures.push_back(error);
    }

    pub fn conflict_next_merge(&self, files: &[&str]) {
        let files = files.iter().map(PathBuf::from).collect();
        self.world().conflicts_to_find.push_back(files);
    }

    pub fn change_in_every_commit(&self, files: &[&str], rules: Option<&str>) {
        let mut world = self.world();
        world.changes_found.files = files.iter().map(PathBuf::from).collect();
        world.changes_found.rules = rules.map(str::to_owned);
    }

    pub fn script_in_every_commit(&self, file: &str, text: &str) {
        let mut world = self.world();
        world.changes_found.files.push(PathBuf::from(file));
        world
            .changes_found
            .scripts
            .push((PathBuf::from(file), text.to_owned()));
    }

    pub fn commit_every_change_as(&self, subjects: &[&str]) {
        self.world().changes_found.subjects = subjects.iter().map(|&s| s.to_owned()).collect();
    }

    pub fn fail_next_mergeability(&self, error: MergeabilityError) {
        self.world().mergeability_failures.push_back(error);
    }

    pub fn remote_head(&self, branch: &BranchName) -> Option<CommitId> {
        let world = self.world();
        let mut heads = world.repos.values();
        heads.find_map(|known| known.remote.get(branch.as_str()).cloned())
    }

    pub fn fail_next_publish(&self, error: PublishError) {
        self.world().publish_failures.push_back(error);
    }

    pub fn fail_next_delete(&self, error: DeleteBranchError) {
        self.world().delete_failures.push_back(error);
    }

    pub fn fail_next_replay(&self, error: ReplayError) {
        self.world().replay_failures.push_back(error);
    }

    pub fn fail_next_review(&self, error: ReviewError) {
        self.world().review_failures.push_back(error);
    }

    pub fn take_copy_of(&self, repo: &RepoName) {
        self.world().fetch(repo);
    }

    pub fn refuse_the_login_of(&self, repo: &RepoName) {
        self.world().refused_repos.insert(repo.clone());
    }

    pub fn accept_the_login_of(&self, repo: &RepoName) {
        self.world().refused_repos.remove(repo);
    }

    pub fn fail_next_checkout(&self, error: CheckoutError) {
        self.world().checkout_failures.push_back(error);
    }

    pub fn fail_next_pack_up(&self, error: SaveError) {
        self.world().pack_failures.push_back(error);
    }

    pub fn fail_next_discard(&self, error: DiscardError) {
        self.world().discard_failures.push_back(error);
    }

    pub fn fail_next_discard_of_a_copy(&self, error: DiscardError) {
        self.world().copy_failures.push_back(error);
    }

    pub fn fail_next_clean(&self, error: CleanError) {
        self.world().clean_failures.push_back(error);
    }

    pub fn next_trim_leaves(&self, trimmed: Trimmed) {
        self.world().trimmed.push_back(trimmed);
    }

    pub fn set_space(&self, space: DiskSpace) {
        self.world().space = Some(space);
    }

    pub fn set_space_after_cleaning(&self, space: DiskSpace) {
        self.world().space_after_trim = Some(space);
    }

    pub fn fail_next_trim(&self, error: CleanError) {
        self.world().trim_failures.push_back(error);
    }

    pub fn cleaned(&self) -> Vec<Place> {
        self.world().cleaned.clone()
    }

    pub fn trims(&self) -> Vec<(u64, Vec<Place>)> {
        self.world().trims.clone()
    }

    pub fn write_in_every_desk(&self, file: &str, text: &str) {
        for desk in self.world().desks.values_mut() {
            desk.files.insert(file.to_owned(), text.to_owned());
        }
    }

    pub fn hold_work_in_every_desk(&self, item: Option<&ItemName>) {
        for desk in self.world().desks.values_mut() {
            desk.used_for = item.map_or(Use::Nothing, |item| Use::Work(item.clone()));
        }
    }

    pub fn desks(&self) -> usize {
        self.world().desks.len()
    }

    pub fn has_copy(&self, repo: &RepoName) -> bool {
        let world = self.world();
        let known = world.repos.get(repo);
        known.is_some_and(|repo| {
            !repo.fetched.is_empty() || !repo.saved.is_empty() || !repo.submitted.is_empty()
        })
    }

    pub fn saved_branches(&self, repo: &RepoName) -> Vec<BranchName> {
        self.world()
            .repos
            .get(repo)
            .map_or_else(Default::default, |known| {
                known.saved.keys().cloned().collect()
            })
    }

    pub fn saved_file(&self, repo: &RepoName, branch: &BranchName, file: &str) -> Option<String> {
        let world = self.world();
        let tip = world.repos.get(repo)?.saved.get(branch)?;
        world.files(tip).get(file).cloned()
    }

    pub fn published_file(
        &self,
        repo: &RepoName,
        branch: &BranchName,
        file: &str,
    ) -> Option<String> {
        let tip = self.remote_head(branch)?;
        let world = self.world();
        world.repos.get(repo)?;
        world.files(&tip).get(file).cloned()
    }

    pub fn pictures(&self, place: &Place) -> Vec<Picture> {
        self.world()
            .pictures
            .get(&checks_of(&place.plume, &place.repo))
            .cloned()
            .unwrap_or_default()
    }

    pub fn file_in(&self, folder: &Path, file: &str) -> Option<String> {
        self.world().checkouts.get(folder)?.get(file).cloned()
    }

    pub fn checkouts(&self) -> usize {
        self.world().checkouts.len()
    }
}

impl FakeWorkspaces {
    fn open_now(&self, opening: &Opening) -> Result<PathBuf, PrepareError> {
        let mut world = self.world();
        world.calls.push("open");
        if let Some(error) = world.open_failures.pop_front() {
            return Err(error);
        }
        let repo = &opening.repo.name;
        let path = path_of(&opening.plume, repo);
        let held = world.desks.get(&path).and_then(|desk| desk.used_for.item());
        if held.is_some() && held == opening.holding.as_ref() {
            return Ok(path);
        }
        world.fetch(repo);
        let default = world
            .repos
            .get(repo)
            .and_then(|known| known.remote.get(DEFAULT_BRANCH))
            .cloned()
            .ok_or(PrepareError::NoDefaultBranch)?;
        let place = Place {
            plume: opening.plume.clone(),
            repo: repo.clone(),
        };
        let leftovers = world.vacate(&place, None);
        let files = world.files(&default);
        world.desks.insert(
            path.clone(),
            Desk {
                used_for: Use::Nothing,
                start: default.clone(),
                head: default,
                merging: None,
                files,
                leftovers,
                submitted: None,
            },
        );
        Ok(path)
    }

    fn prepare_now(&self, order: &WorkOrder) -> Result<Prepared, PrepareError> {
        let mut world = self.world();
        world.calls.push("prepare");
        if let Some(error) = world.prepare_failures.pop_front() {
            return Err(error);
        }
        let repo = &order.repo.name;
        world.fetch(repo);
        let default = world
            .repos
            .entry(repo.clone())
            .or_default()
            .remote
            .get(DEFAULT_BRANCH)
            .cloned()
            .ok_or(PrepareError::NoDefaultBranch)?;
        let start = match &order.start {
            StartFrom::DefaultBranch => default.clone(),
            StartFrom::Commit(commit) if world.knows(repo, commit) => commit.clone(),
            StartFrom::Commit(commit) => return Err(PrepareError::UnknownCommit(commit.clone())),
            StartFrom::Saved(branch) => world
                .repos
                .get(repo)
                .and_then(|known| {
                    let published = known.remote.get(branch.as_str());
                    known.saved.get(branch).or(published).cloned()
                })
                .ok_or_else(|| PrepareError::UnknownBranch(branch.clone()))?,
        };
        if let Some(missing) = order
            .needs
            .iter()
            .find(|need| !world.knows(repo, &need.commit))
        {
            return Err(PrepareError::UnknownCommit(missing.commit.clone()));
        }
        let place = Place {
            plume: order.plume.clone(),
            repo: repo.clone(),
        };
        let path = path_of(&order.plume, repo);
        let leftovers = world.vacate(&place, Some(&order.item));

        let mut state = Merging {
            head: start.clone(),
            files: world.files(&start),
            conflicts: Vec::new(),
            open: None,
        };
        if matches!(order.start, StartFrom::Saved(_)) {
            world.bring_in(&mut state, &default, false)?;
        }
        let mut unmerged = Vec::new();
        for need in &order.needs {
            if state.open.is_some() {
                unmerged.push(need.clone());
            } else {
                world.bring_in(&mut state, &need.commit, true)?;
            }
        }
        let Merging {
            head,
            files,
            conflicts,
            open: merging,
        } = state;
        world.desks.insert(
            path.clone(),
            Desk {
                used_for: Use::Work(order.item.clone()),
                start: head.clone(),
                head: head.clone(),
                merging,
                files,
                leftovers: leftovers.clone(),
                submitted: None,
            },
        );
        Ok(Prepared {
            path,
            branch: BranchName::for_item(&order.item),
            commit: head,
            conflicts,
            unmerged,
            leftovers,
        })
    }

    fn resume_now(&self, place: &Place, item: &ItemName) -> Result<Resumed, ResumeError> {
        let mut world = self.world();
        world.calls.push("resume");
        if let Some(error) = world.resume_failures.pop_front() {
            return Err(error);
        }
        let path = path_of(&place.plume, &place.repo);
        match world.desks.get(&path) {
            Some(desk) if desk.used_for == Use::Work(item.clone()) => Ok(Resumed {
                path,
                branch: BranchName::for_item(item),
                leftovers: desk.leftovers.clone(),
                removed_locks: Vec::new(),
            }),
            other => Err(ResumeError::NotHeld {
                holds: other.and_then(|desk| desk.used_for.item().cloned()),
            }),
        }
    }

    fn save_now(&self, place: &Place) -> Result<Saved, SaveError> {
        let mut world = self.world();
        world.calls.push("save");
        match world.save_failures.pop_front() {
            Some(error) => Err(error),
            None => Ok(world.save(place, true)),
        }
    }

    fn save_submitted_now(
        &self,
        place: &Place,
        subject: Option<&Line>,
    ) -> Result<Submitted, SaveError> {
        let mut world = self.world();
        world.calls.push("save_submitted");
        match world.submit_failures.pop_front() {
            Some(error) => Err(error),
            None => Ok(world.submit_work(place, subject).unwrap_or_default()),
        }
    }

    fn reach_now(&self, place: &Place) -> Result<Reach, ReachError> {
        let mut world = self.world();
        world.calls.push("reach");
        if let Some(error) = world.reach_failures.pop_front() {
            return Err(error);
        }
        let held = world.desks.get(&path_of(&place.plume, &place.repo));
        let Some(desk) = held.filter(|desk| matches!(desk.used_for, Use::Work(_))) else {
            return Ok(Reach::default());
        };
        let default = world
            .repos
            .get(&place.repo)
            .and_then(|known| known.remote.get(DEFAULT_BRANCH))
            .cloned();
        let Some(default) = default else {
            return Ok(Reach::default());
        };
        let there = world.history(&default);
        let common: Vec<CommitId> = world
            .history(&desk.head)
            .into_iter()
            .filter(|commit| there.contains(commit))
            .collect();
        let base = common
            .iter()
            .find(|commit| {
                common
                    .iter()
                    .all(|other| other == *commit || !world.history(other).contains(commit))
            })
            .map_or_else(Default::default, |commit| world.files(commit));
        let differing = |now: &Files| -> Vec<String> {
            let names: BTreeSet<&String> = base.keys().chain(now.keys()).collect();
            names
                .into_iter()
                .filter(|name| base.get(*name) != now.get(*name))
                .cloned()
                .collect()
        };
        Ok(Reach {
            own: differing(&desk.files),
            main: differing(&world.files(&default)),
            default: Some(default),
        })
    }

    fn publish_now(
        &self,
        plume: &PlumeName,
        repo: &RepoSource,
        item: &ItemName,
    ) -> Result<Published, PublishError> {
        let mut world = self.world();
        if let Some(error) = world.publish_failures.pop_front() {
            return Err(error);
        }
        let head = match world.desks.get(&path_of(plume, &repo.name)) {
            Some(desk) if desk.used_for == Use::Work(item.clone()) => desk.head.clone(),
            other => {
                return Err(PublishError::NotHeld {
                    holds: other.and_then(|desk| desk.used_for.item().cloned()),
                });
            }
        };
        world.push(&repo.name, &BranchName::for_item(item), &head)
    }

    fn publish_work_now(
        &self,
        repo: &RepoSource,
        item: &ItemName,
        commit: &CommitId,
    ) -> Result<Published, PublishError> {
        let mut world = self.world();
        if let Some(error) = world.publish_failures.pop_front() {
            return Err(error);
        }
        if world.commit(commit).is_none() {
            return Err(PublishError::Unavailable(Fault::new(InjectedFault)));
        }
        let branch = BranchName::for_item(item);
        let ours = world.history(commit);
        let known = world.repos.entry(repo.name.clone()).or_default();
        known.remote.insert(branch.to_string(), commit.clone());
        known.fetched.extend(ours);
        Ok(Published {
            branch,
            commit: commit.clone(),
        })
    }

    fn mergeability_now(
        &self,
        repo: &RepoSource,
        commit: &CommitId,
    ) -> Result<Mergeability, MergeabilityError> {
        let mut world = self.world();
        world.calls.push("mergeability");
        if let Some(error) = world.mergeability_failures.pop_front() {
            return Err(error);
        }
        world.fetch(&repo.name);
        if !world.knows(&repo.name, commit) {
            return Err(MergeabilityError::UnknownCommit(commit.clone()));
        }
        Ok(match world.conflicts_to_find.pop_front() {
            Some(files) => Mergeability::Conflicts(files),
            None => Mergeability::Clean,
        })
    }

    fn changes_now(
        &self,
        repo: &RepoSource,
        commit: &CommitId,
    ) -> Result<Changes, MergeabilityError> {
        let mut world = self.world();
        world.calls.push("changes");
        if let Some(error) = world.mergeability_failures.pop_front() {
            return Err(error);
        }
        world.fetch(&repo.name);
        if !world.knows(&repo.name, commit) {
            return Err(MergeabilityError::UnknownCommit(commit.clone()));
        }
        let on_default = world
            .repos
            .get(&repo.name)
            .and_then(|known| known.remote.get(DEFAULT_BRANCH))
            .is_some_and(|tip| world.history(tip).contains(commit));
        Ok(Changes {
            on_default,
            ..world.changes_found.clone()
        })
    }

    fn only_brings_in_default_now(
        &self,
        repo: &RepoSource,
        verified: &CommitId,
        head: &CommitId,
    ) -> Result<bool, MergeabilityError> {
        let mut world = self.world();
        world.calls.push("only_brings_in_default");
        if let Some(error) = world.mergeability_failures.pop_front() {
            return Err(error);
        }
        world.fetch(&repo.name);
        for commit in [verified, head] {
            if !world.knows(&repo.name, commit) {
                return Err(MergeabilityError::UnknownCommit(commit.clone()));
            }
        }
        let theirs = world.history(head);
        if !theirs.contains(verified) {
            return Ok(false);
        }
        let ours = world.history(verified);
        let default = world
            .repos
            .get(&repo.name)
            .and_then(|known| known.remote.get(DEFAULT_BRANCH))
            .map_or_else(Default::default, |tip| world.history(tip));
        Ok(theirs
            .iter()
            .filter(|commit| !ours.contains(commit) && !default.contains(commit))
            .all(|commit| {
                world.commit(commit).is_some_and(|added| {
                    matches!(added.parents.as_slice(), [first, second]
                        if theirs.contains(first) && default.contains(second))
                })
            }))
    }

    fn publish_saved_now(
        &self,
        repo: &RepoSource,
        branch: &BranchName,
    ) -> Result<Published, PublishError> {
        let mut world = self.world();
        if let Some(error) = world.publish_failures.pop_front() {
            return Err(error);
        }
        let commit = world
            .repos
            .get(&repo.name)
            .and_then(|known| known.saved.get(branch))
            .cloned()
            .ok_or_else(|| PublishError::UnknownBranch(branch.clone()))?;
        world.push(&repo.name, branch, &commit)
    }

    fn delete_now(
        &self,
        repo: &RepoSource,
        item: &ItemName,
        merged: &CommitId,
    ) -> Result<(), DeleteBranchError> {
        let mut world = self.world();
        if let Some(error) = world.delete_failures.pop_front() {
            return Err(error);
        }
        let branch = BranchName::for_item(item);
        let known = world.repos.entry(repo.name.clone()).or_default();
        match known.remote.get(branch.as_str()) {
            Some(now_at) if now_at != merged => Err(DeleteBranchError::RemoteMoved {
                now_at: now_at.clone(),
            }),
            Some(_) | None => {
                known.remote.remove(branch.as_str());
                Ok(())
            }
        }
    }

    fn replay_now(&self, order: &ReplayOrder) -> Result<Replayed, ReplayError> {
        let mut world = self.world();
        world.calls.push("replay");
        if let Some(error) = world.replay_failures.pop_front() {
            return Err(error);
        }
        let repo = &order.repo.name;
        world.fetch(repo);
        for commit in [&order.needed, &order.tip] {
            if !world.knows(repo, commit) {
                return Err(ReplayError::UnknownCommit(commit.clone()));
            }
        }
        let default = world
            .repos
            .get(repo)
            .and_then(|known| known.remote.get(DEFAULT_BRANCH))
            .cloned()
            .ok_or(ReplayError::NoDefaultBranch)?;
        let (built_on, in_default) = (world.history(&order.needed), world.history(&default));
        if !world.history(&order.tip).contains(&order.needed) {
            return Err(ReplayError::Unrelated {
                needed: order.needed.clone(),
                tip: order.tip.clone(),
            });
        }
        let own: Vec<CommitId> = world
            .commits
            .iter()
            .map(|(id, _)| id.clone())
            .filter(|id| world.history(&order.tip).contains(id))
            .filter(|id| !built_on.contains(id) && !in_default.contains(id))
            .filter(|id| {
                world
                    .commit(id)
                    .is_some_and(|commit| commit.parents.len() == 1)
            })
            .collect();
        let mut head = default;
        for id in own {
            let Some(commit) = world.commit(&id).cloned() else {
                continue;
            };
            let before = commit
                .parents
                .first()
                .map_or_else(Default::default, |parent| world.files(parent));
            let mut files = world.files(&head);
            let mut clashes = Vec::new();
            let names: BTreeSet<&String> = before.keys().chain(commit.files.keys()).collect();
            for name in names {
                let (was, mine, there) =
                    (before.get(name), commit.files.get(name), files.get(name));
                if mine == was || mine == there {
                    continue;
                }
                if there != was {
                    clashes.push(PathBuf::from(name));
                } else if let Some(text) = mine {
                    files.insert(name.clone(), text.clone());
                } else {
                    files.remove(name);
                }
            }
            if !clashes.is_empty() {
                return Err(ReplayError::Conflict(clashes));
            }
            if files != world.files(&head) {
                head = world
                    .add(Commit {
                        parents: vec![head],
                        files,
                        submitted: false,
                    })
                    .ok_or_else(|| ReplayError::Unavailable(Fault::new(InjectedFault)))?;
            }
        }
        world
            .repos
            .entry(repo.clone())
            .or_default()
            .fetched
            .insert(head.clone());
        Ok(Replayed { commit: head })
    }

    fn open_review_now(&self, order: &ReviewOrder) -> Result<Review, ReviewError> {
        let mut world = self.world();
        world.calls.push("open_review");
        if let Some(error) = world.review_failures.pop_front() {
            return Err(error);
        }
        let (repo, commit) = (&order.repo.name, &order.commit);
        world.fetch(repo);
        if !world.knows(repo, commit) {
            return Err(ReviewError::UnknownCommit(commit.clone()));
        }
        let place = Place {
            plume: order.plume.clone(),
            repo: repo.clone(),
        };
        let leftovers = world.vacate(&place, Some(&order.item));
        let path = path_of(&order.plume, repo);
        let files = world.files(commit);
        world.desks.insert(
            path.clone(),
            Desk {
                used_for: Use::Review(order.item.clone()),
                start: commit.clone(),
                head: commit.clone(),
                merging: None,
                files,
                leftovers: leftovers.clone(),
                submitted: None,
            },
        );
        Ok(Review { path, leftovers })
    }

    fn open_checkout_now(&self, order: &CheckoutOrder) -> Result<PathBuf, CheckoutError> {
        let mut world = self.world();
        world.calls.push("open_checkout");
        if let Some(error) = world.checkout_failures.pop_front() {
            return Err(error);
        }
        let (repo, commit) = (&order.repo.name, &order.commit);
        world.fetch(repo);
        if !world.knows(repo, commit) {
            return Err(CheckoutError::UnknownCommit(commit.clone()));
        }
        let path = checks_of(&order.plume, repo);
        let files = world.files(commit);
        world.checkouts.insert(path.clone(), files);
        Ok(path)
    }

    fn open_reading_now(&self, order: &ReadingOrder) -> Result<Reading, CheckoutError> {
        let mut world = self.world();
        world.calls.push("open_reading");
        let repo = &order.repo.name;
        let path = checks_of(&order.plume, repo);
        let refused = world
            .refused_repos
            .contains(repo)
            .then(|| CheckoutError::RemoteUnreachable("Permission denied (publickey)".to_owned()));
        let freshness = match refused.or_else(|| world.checkout_failures.pop_front()) {
            None => {
                world.fetch(repo);
                Freshness::Latest
            }
            Some(CheckoutError::RemoteUnreachable(why)) => {
                let copy = world
                    .repos
                    .get(repo)
                    .and_then(|known| known.copied_tip.clone());
                let files = copy
                    .as_ref()
                    .map_or_else(Default::default, |tip| world.files(tip));
                world.checkouts.insert(path.clone(), files);
                world.pictures.insert(path.clone(), order.pictures.clone());
                let freshness = match copy {
                    Some(_) => Freshness::Behind { why },
                    None => Freshness::Missing { why },
                };
                return Ok(Reading { path, freshness });
            }
            Some(error) => return Err(error),
        };
        let tip = world
            .repos
            .get(repo)
            .and_then(|known| known.remote.get(DEFAULT_BRANCH))
            .cloned();
        let files = tip.map_or_else(Default::default, |tip| world.files(&tip));
        world.checkouts.insert(path.clone(), files);
        world.pictures.insert(path.clone(), order.pictures.clone());
        Ok(Reading { path, freshness })
    }

    fn open_read_now(&self, order: &ReadOrder) -> Result<PathBuf, CheckoutError> {
        self.read_beside_now(order, false)
            .map(|reading| reading.path)
    }

    fn read_beside_now(
        &self,
        order: &ReadOrder,
        from_copy: bool,
    ) -> Result<Reading, CheckoutError> {
        let mut world = self.world();
        world.calls.push("open_read");
        let repo = &order.repo.name;
        let path = reads_of(&order.plume, &order.beside).join(repo.as_str());
        let freshness = match world.checkout_failures.pop_front() {
            None => {
                world.fetch(repo);
                Freshness::Latest
            }
            Some(CheckoutError::RemoteUnreachable(why)) if from_copy => {
                let copy = world
                    .repos
                    .get(repo)
                    .and_then(|known| known.copied_tip.clone());
                let files = copy
                    .as_ref()
                    .map_or_else(Default::default, |tip| world.files(tip));
                world.checkouts.insert(path.clone(), files);
                let freshness = match copy {
                    Some(_) => Freshness::Behind { why },
                    None => Freshness::Missing { why },
                };
                return Ok(Reading { path, freshness });
            }
            Some(error) => return Err(error),
        };
        let tip = world
            .repos
            .get(repo)
            .and_then(|known| known.remote.get(DEFAULT_BRANCH))
            .cloned();
        let files = tip.map_or_else(Default::default, |tip| world.files(&tip));
        world.checkouts.insert(path.clone(), files);
        Ok(Reading { path, freshness })
    }

    fn put_design_now(&self, order: &DesignOrder) -> Result<PathBuf, CheckoutError> {
        let mut world = self.world();
        world.calls.push("put_design");
        if let Some(error) = world.checkout_failures.pop_front() {
            return Err(error);
        }
        let folder = reads_of(&order.plume, &order.beside).join(".plumage-design");
        world.checkouts.retain(|path, _| path != &folder);
        let file = format!("{}.html", order.design.version.name);
        let page = BTreeMap::from([(file.clone(), order.design.html.clone())]);
        world.checkouts.insert(folder.clone(), page);
        Ok(folder.join(file))
    }

    fn reads_folder_now(&self, place: &Place) -> PathBuf {
        let mut world = self.world();
        world.calls.push("reads_folder");
        reads_of(&place.plume, &place.repo)
    }

    fn close_reads_now(&self, place: &Place) -> Result<(), CheckoutError> {
        let mut world = self.world();
        world.calls.push("close_reads");
        if let Some(error) = world.checkout_failures.pop_front() {
            return Err(error);
        }
        let reads = reads_of(&place.plume, &place.repo);
        world.checkouts.retain(|path, _| !path.starts_with(&reads));
        Ok(())
    }

    fn close_checkout_now(&self, place: &Place) -> Result<(), CheckoutError> {
        let mut world = self.world();
        world.calls.push("close_checkout");
        if let Some(error) = world.checkout_failures.pop_front() {
            return Err(error);
        }
        world
            .checkouts
            .remove(&checks_of(&place.plume, &place.repo));
        Ok(())
    }
}

impl FakeWorkspaces {
    fn pack_up_now(
        &self,
        place: &Place,
        holding: Option<&ItemName>,
    ) -> Result<Vec<Leftovers>, SaveError> {
        let mut world = self.world();
        world.calls.push("pack_up");
        if let Some(error) = world.pack_failures.pop_front() {
            return Err(error);
        }
        let path = path_of(&place.plume, &place.repo);
        let as_unfinished = holding.is_some()
            && world.desks.get(&path).and_then(|desk| desk.used_for.item()) == holding;
        let saved = world.save(place, as_unfinished).leftovers;
        let Some(desk) = world.desks.get_mut(&path) else {
            return Ok(Vec::new());
        };
        desk.leftovers.extend(saved);
        if let Use::Work(_) = desk.used_for {
            desk.used_for = Use::Nothing;
        }
        Ok(desk.leftovers.clone())
    }

    fn discard_now(&self, place: &Place, unsaved: UnsavedWork) -> Result<(), DiscardError> {
        let mut world = self.world();
        world.calls.push("discard");
        if let Some(error) = world.discard_failures.pop_front() {
            return Err(error);
        }
        let path = path_of(&place.plume, &place.repo);
        let used_for = world.desks.get(&path).map(|desk| &desk.used_for);
        if unsaved == UnsavedWork::Keep && matches!(used_for, Some(Use::Work(_))) {
            return Err(DiscardError::NotPackedUp);
        }
        world.desks.remove(&path);
        world
            .checkouts
            .remove(&checks_of(&place.plume, &place.repo));
        let reads = reads_of(&place.plume, &place.repo);
        world.checkouts.retain(|path, _| !path.starts_with(&reads));
        Ok(())
    }

    fn discard_copy_now(&self, repo: &RepoName) -> Result<SharedCopy, DiscardError> {
        let mut world = self.world();
        world.calls.push("discard_copy");
        if let Some(error) = world.copy_failures.pop_front() {
            return Err(error);
        }
        let mut folders = world.desks.keys().chain(world.checkouts.keys());
        if folders.any(|path| path.ends_with(repo.as_str())) {
            return Ok(SharedCopy::InUse);
        }
        let Some(known) = world.repos.get_mut(repo) else {
            return Ok(SharedCopy::Deleted);
        };
        let has_unpushed_submitted = known
            .submitted
            .iter()
            .any(|commit| !known.fetched.contains(commit));
        if !known.saved.is_empty() || has_unpushed_submitted {
            let place = PathBuf::from(format!("/mirrors/{repo}"));
            return Ok(SharedCopy::HoldsSavedWork(place));
        }
        known.fetched.clear();
        known.submitted.clear();
        Ok(SharedCopy::Deleted)
    }
}

impl Workspaces for FakeWorkspaces {
    fn mirror_of(&self, repo: &RepoName) -> PathBuf {
        PathBuf::from(format!("/mirrors/{repo}"))
    }

    fn inspect(
        &self,
        repo: &RepoSource,
        near: Option<&Path>,
    ) -> impl Future<Output = Result<Vec<RepoProblem>, InspectError>> + Send {
        let mut world = self.world();
        world.calls.push("inspect");
        world
            .inspections
            .push((repo.name.clone(), near.map(Path::to_path_buf)));
        let answer = match world.inspect_failures.pop_front() {
            Some(error) => Err(error),
            None => Ok(world.problems.clone()),
        };
        ready(answer)
    }

    fn clear_build_output(
        &self,
        place: &Place,
    ) -> impl Future<Output = Result<(), CleanError>> + Send {
        let mut world = self.world();
        world.calls.push("clear_build_output");
        let answer = if let Some(error) = world.clean_failures.pop_front() {
            Err(error)
        } else {
            world.cleaned.push(place.clone());
            Ok(())
        };
        ready(answer)
    }

    fn trim(
        &self,
        limit: u64,
        busy: &[Place],
    ) -> impl Future<Output = Result<Trimmed, CleanError>> + Send {
        let mut world = self.world();
        world.calls.push("trim");
        world.trims.push((limit, busy.to_vec()));
        if let (0, Some(after)) = (limit, world.space_after_trim) {
            world.space = Some(after);
        }
        let next = world.trimmed.pop_front().unwrap_or(Trimmed {
            cleared: 0,
            size: 0,
            in_progress: 0,
            failed: Vec::new(),
            strangers: Vec::new(),
        });
        let answer = world.trim_failures.pop_front().map_or(Ok(next), Err);
        ready(answer)
    }

    fn disk_space(&self) -> impl Future<Output = Result<DiskSpace, CleanError>> + Send {
        let world = self.world();
        ready(Ok(world.space.unwrap_or(DiskSpace { free: 1, total: 1 })))
    }

    fn machine_identity(&self) -> impl Future<Output = Option<GitIdentity>> + Send {
        ready(self.world().machine.clone())
    }

    fn use_toolchain(&self, toolchain: &Toolchain) {
        self.world().toolchain = toolchain.clone();
    }

    fn use_craft(&self, plume: &PlumeName, craft: &Craft) {
        self.world().crafts.insert(plume.clone(), craft.clone());
    }

    fn use_identity(&self, plume: &PlumeName, identity: &GitIdentity) {
        self.world()
            .identities
            .insert(plume.clone(), identity.clone());
    }

    fn open(
        &self,
        opening: &Opening,
    ) -> impl Future<Output = Result<PathBuf, PrepareError>> + Send {
        ready(self.open_now(opening))
    }

    fn prepare(
        &self,
        order: &WorkOrder,
    ) -> impl Future<Output = Result<Prepared, PrepareError>> + Send {
        ready(self.prepare_now(order))
    }

    fn resume(
        &self,
        place: &Place,
        item: &ItemName,
    ) -> impl Future<Output = Result<Resumed, ResumeError>> + Send {
        ready(self.resume_now(place, item))
    }

    fn save(&self, place: &Place) -> impl Future<Output = Result<Saved, SaveError>> + Send {
        ready(self.save_now(place))
    }

    fn save_submitted(
        &self,
        place: &Place,
        subject: Option<&Line>,
    ) -> impl Future<Output = Result<Submitted, SaveError>> + Send {
        ready(self.save_submitted_now(place, subject))
    }

    fn reach(
        &self,
        place: &Place,
        _fresh: Option<&RemoteAddress>,
    ) -> impl Future<Output = Result<Reach, ReachError>> + Send {
        ready(self.reach_now(place))
    }

    fn publish(
        &self,
        plume: &PlumeName,
        repo: &RepoSource,
        item: &ItemName,
    ) -> impl Future<Output = Result<Published, PublishError>> + Send {
        ready(self.publish_now(plume, repo, item))
    }

    fn publish_work(
        &self,
        repo: &RepoSource,
        item: &ItemName,
        commit: &CommitId,
    ) -> impl Future<Output = Result<Published, PublishError>> + Send {
        ready(self.publish_work_now(repo, item, commit))
    }

    fn mergeability(
        &self,
        repo: &RepoSource,
        commit: &CommitId,
    ) -> impl Future<Output = Result<Mergeability, MergeabilityError>> + Send {
        ready(self.mergeability_now(repo, commit))
    }

    fn changes(
        &self,
        repo: &RepoSource,
        commit: &CommitId,
    ) -> impl Future<Output = Result<Changes, MergeabilityError>> + Send {
        ready(self.changes_now(repo, commit))
    }

    fn only_brings_in_default(
        &self,
        repo: &RepoSource,
        verified: &CommitId,
        head: &CommitId,
    ) -> impl Future<Output = Result<bool, MergeabilityError>> + Send {
        ready(self.only_brings_in_default_now(repo, verified, head))
    }

    fn publish_saved(
        &self,
        repo: &RepoSource,
        branch: &BranchName,
    ) -> impl Future<Output = Result<Published, PublishError>> + Send {
        ready(self.publish_saved_now(repo, branch))
    }

    fn delete_branch(
        &self,
        repo: &RepoSource,
        item: &ItemName,
        merged: &CommitId,
    ) -> impl Future<Output = Result<(), DeleteBranchError>> + Send {
        ready(self.delete_now(repo, item, merged))
    }

    fn replay_onto_default(
        &self,
        order: &ReplayOrder,
    ) -> impl Future<Output = Result<Replayed, ReplayError>> + Send {
        ready(self.replay_now(order))
    }

    fn open_review(
        &self,
        order: &ReviewOrder,
    ) -> impl Future<Output = Result<Review, ReviewError>> + Send {
        ready(self.open_review_now(order))
    }

    fn open_checkout(
        &self,
        order: &CheckoutOrder,
    ) -> impl Future<Output = Result<PathBuf, CheckoutError>> + Send {
        ready(self.open_checkout_now(order))
    }

    fn open_reading(
        &self,
        order: &ReadingOrder,
    ) -> impl Future<Output = Result<Reading, CheckoutError>> + Send {
        ready(self.open_reading_now(order))
    }

    fn open_read(
        &self,
        order: &ReadOrder,
    ) -> impl Future<Output = Result<PathBuf, CheckoutError>> + Send {
        ready(self.open_read_now(order))
    }

    fn open_reading_beside(
        &self,
        order: &ReadOrder,
    ) -> impl Future<Output = Result<Reading, CheckoutError>> + Send {
        ready(self.read_beside_now(order, true))
    }

    fn put_design(
        &self,
        order: &DesignOrder,
    ) -> impl Future<Output = Result<PathBuf, CheckoutError>> + Send {
        ready(self.put_design_now(order))
    }

    fn reads_folder(
        &self,
        place: &Place,
    ) -> impl Future<Output = Result<PathBuf, CheckoutError>> + Send {
        ready(Ok(self.reads_folder_now(place)))
    }

    fn close_reads(&self, place: &Place) -> impl Future<Output = Result<(), CheckoutError>> + Send {
        ready(self.close_reads_now(place))
    }

    fn close_checkout(
        &self,
        place: &Place,
    ) -> impl Future<Output = Result<(), CheckoutError>> + Send {
        ready(self.close_checkout_now(place))
    }

    fn pack_up(
        &self,
        place: &Place,
        holding: Option<&ItemName>,
    ) -> impl Future<Output = Result<Vec<Leftovers>, SaveError>> + Send {
        ready(self.pack_up_now(place, holding))
    }

    fn discard(
        &self,
        place: &Place,
        unsaved: UnsavedWork,
    ) -> impl Future<Output = Result<(), DiscardError>> + Send {
        ready(self.discard_now(place, unsaved))
    }

    fn discard_copy(
        &self,
        repo: &RepoName,
    ) -> impl Future<Output = Result<SharedCopy, DiscardError>> + Send {
        ready(self.discard_copy_now(repo))
    }
}

impl Hands for FakeWorkspaces {
    fn write(&self, workspace: &Path, file: &str, text: &str) {
        let mut world = self.world();
        let (file, text) = (file.to_owned(), text.to_owned());
        if let Some(desk) = world.desks.get_mut(workspace) {
            desk.files.insert(file, text);
        } else if let Some(files) = world.checkouts.get_mut(workspace) {
            files.insert(file, text);
        }
    }

    fn read(&self, workspace: &Path, file: &str) -> Option<String> {
        let world = self.world();
        let desk = world.desks.get(workspace).map(|desk| &desk.files);
        let files = desk.or_else(|| world.checkouts.get(workspace))?;
        files.get(file).cloned()
    }

    fn commit(&self, workspace: &Path) -> Option<CommitId> {
        let mut world = self.world();
        if let Some(files) = world.checkouts.get(workspace).cloned() {
            return world.add(Commit {
                parents: Vec::new(),
                files,
                submitted: false,
            });
        }
        let desk = world.desks.get_mut(workspace)?;
        let mut parents = vec![desk.head.clone()];
        parents.extend(desk.merging.take());
        let files = desk.files.clone();
        let commit = world.add(Commit {
            parents,
            files,
            submitted: false,
        })?;
        world.desks.get_mut(workspace)?.head = commit.clone();
        Some(commit)
    }

    fn push_from_elsewhere(
        &self,
        repo: &RepoName,
        branch: &str,
        file: &str,
        text: &str,
    ) -> Option<CommitId> {
        let mut world = self.world();
        let tip = world
            .repos
            .get(repo)
            .and_then(|repo| repo.remote.get(branch))
            .cloned();
        let mut files = tip
            .as_ref()
            .map_or_else(Default::default, |tip| world.files(tip));
        files.insert(file.to_owned(), text.to_owned());
        let commit = world.add(Commit {
            parents: tip.into_iter().collect(),
            files,
            submitted: false,
        })?;
        world
            .repos
            .entry(repo.clone())
            .or_default()
            .remote
            .insert(branch.to_owned(), commit.clone());
        Some(commit)
    }

    fn on_remote(&self, repo: &RepoName, branch: &str) -> Option<CommitId> {
        self.world().repos.get(repo)?.remote.get(branch).cloned()
    }
}
