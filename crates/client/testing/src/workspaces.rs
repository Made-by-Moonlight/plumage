use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::future::{Future, ready};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use plumage_client_app::{
    DeleteBranchError, Leftovers, Place, PrepareError, Prepared, PublishError, Published,
    RepoSource, ResumeError, Resumed, ReviewError, SaveError, SavedKind, SavedWork, StartFrom,
    WorkOrder, Workspaces,
};
use plumage_kernel::{BranchName, CommitId, Fault, ItemName, PlumeName, RepoName};

use crate::InjectedFault;
use crate::workspace_contract::{DEFAULT_BRANCH, Hands};

type Files = BTreeMap<String, String>;

#[derive(Debug, Clone, PartialEq, Eq)]
struct Commit {
    parents: Vec<CommitId>,
    files: Files,
}

#[derive(Debug, Default)]
struct Repo {
    remote: BTreeMap<String, CommitId>,
    fetched: HashSet<CommitId>,
    saved: BTreeMap<BranchName, CommitId>,
}

#[derive(Debug)]
struct Desk {
    item: ItemName,
    start: CommitId,
    head: CommitId,
    merging: Option<CommitId>,
    files: Files,
    leftovers: Vec<Leftovers>,
}

#[derive(Debug, Default)]
struct World {
    commits: Vec<(CommitId, Commit)>,
    repos: HashMap<RepoName, Repo>,
    desks: HashMap<PathBuf, Desk>,
    reviews: HashMap<PathBuf, Files>,
    prepare_failures: VecDeque<PrepareError>,
    resume_failures: VecDeque<ResumeError>,
    save_failures: VecDeque<SaveError>,
    publish_failures: VecDeque<PublishError>,
    delete_failures: VecDeque<DeleteBranchError>,
    review_failures: VecDeque<ReviewError>,
}

#[derive(Debug, Clone, Default)]
pub struct FakeWorkspaces(Arc<Mutex<World>>);

fn path_of(area: &str, plume: &PlumeName, repo: &RepoName) -> PathBuf {
    PathBuf::from(format!("/{area}/{plume}/{repo}"))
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
            .map(|commit| commit.files.clone())
            .unwrap_or_default()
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
        self.repos
            .entry(repo.clone())
            .or_default()
            .fetched
            .extend(all);
    }

    fn knows(&self, repo: &RepoName, commit: &CommitId) -> bool {
        self.repos.get(repo).is_some_and(|repo| {
            repo.fetched.contains(commit)
                || repo
                    .saved
                    .values()
                    .any(|tip| self.history(tip).contains(commit))
        })
    }

    fn save(&mut self, place: &Place) -> Option<Leftovers> {
        let desk = self
            .desks
            .get(&path_of("plumes", &place.plume, &place.repo))?;
        let item = desk.item.clone();
        let (start, head, files) = (desk.start.clone(), desk.head.clone(), desk.files.clone());
        let tip = if files == self.files(&head) {
            head
        } else {
            self.add(Commit {
                parents: vec![head],
                files,
            })?
        };
        let short: String = tip.as_str().chars().skip(28).collect();
        let name = format!("plumage-saved/{item}/{}-{short}", place.plume);
        let Ok(branch) = BranchName::parse(&name) else {
            return None;
        };
        let known = self.knows(&place.repo, &tip);
        let repo = self.repos.entry(place.repo.clone()).or_default();
        if tip == start || (known && !repo.saved.contains_key(&branch)) {
            return None;
        }
        repo.saved.insert(branch.clone(), tip.clone());
        Some(Leftovers {
            item,
            saved: vec![SavedWork {
                branch,
                commit: tip,
                kind: SavedKind::Work,
            }],
            kept: None,
            dropped: Vec::new(),
        })
    }

    fn merge(&self, ours: &CommitId, theirs: &CommitId) -> (Files, Vec<PathBuf>) {
        let there = self.history(theirs);
        let base = self
            .history(ours)
            .into_iter()
            .find(|commit| there.contains(commit))
            .map(|commit| self.files(&commit))
            .unwrap_or_default();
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

    pub fn fail_next_prepare(&self, error: PrepareError) {
        self.world().prepare_failures.push_back(error);
    }

    pub fn fail_next_resume(&self, error: ResumeError) {
        self.world().resume_failures.push_back(error);
    }

    pub fn fail_next_save(&self, error: SaveError) {
        self.world().save_failures.push_back(error);
    }

    pub fn fail_next_publish(&self, error: PublishError) {
        self.world().publish_failures.push_back(error);
    }

    pub fn fail_next_delete(&self, error: DeleteBranchError) {
        self.world().delete_failures.push_back(error);
    }

    pub fn fail_next_review(&self, error: ReviewError) {
        self.world().review_failures.push_back(error);
    }
}

impl FakeWorkspaces {
    fn prepare_now(&self, order: &WorkOrder) -> Result<Prepared, PrepareError> {
        let mut world = self.world();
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
        let saved = world.save(&Place {
            plume: order.plume.clone(),
            repo: repo.clone(),
        });
        let path = path_of("plumes", &order.plume, repo);
        let mut leftovers = match world.desks.remove(&path) {
            Some(desk) if desk.item == order.item => desk.leftovers,
            Some(_) | None => Vec::new(),
        };
        leftovers.extend(saved);

        let mut head = start.clone();
        let mut files = world.files(&start);
        let mut conflicts = Vec::new();
        let mut merging = None;
        if matches!(order.start, StartFrom::Saved(_)) && !world.history(&start).contains(&default) {
            if world.history(&default).contains(&start) {
                head = default.clone();
                files = world.files(&default);
            } else {
                (files, conflicts) = world.merge(&start, &default);
                if conflicts.is_empty() {
                    head = world
                        .add(Commit {
                            parents: vec![start, default],
                            files: files.clone(),
                        })
                        .ok_or_else(|| PrepareError::Unavailable(Fault::new(InjectedFault)))?;
                } else {
                    merging = Some(default);
                }
            }
        }
        world.desks.insert(
            path.clone(),
            Desk {
                item: order.item.clone(),
                start: head.clone(),
                head: head.clone(),
                merging,
                files,
                leftovers: leftovers.clone(),
            },
        );
        Ok(Prepared {
            path,
            branch: BranchName::for_item(&order.item),
            commit: head,
            conflicts,
            leftovers,
        })
    }

    fn resume_now(&self, place: &Place, item: &ItemName) -> Result<Resumed, ResumeError> {
        let mut world = self.world();
        if let Some(error) = world.resume_failures.pop_front() {
            return Err(error);
        }
        let path = path_of("plumes", &place.plume, &place.repo);
        match world.desks.get(&path) {
            Some(desk) if desk.item == *item => Ok(Resumed {
                path,
                branch: BranchName::for_item(item),
                leftovers: desk.leftovers.clone(),
                removed_locks: Vec::new(),
            }),
            other => Err(ResumeError::NotHeld {
                holds: other.map(|desk| desk.item.clone()),
            }),
        }
    }

    fn save_now(&self, place: &Place) -> Result<Option<Leftovers>, SaveError> {
        let mut world = self.world();
        match world.save_failures.pop_front() {
            Some(error) => Err(error),
            None => Ok(world.save(place)),
        }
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
        let head = match world.desks.get(&path_of("plumes", plume, &repo.name)) {
            Some(desk) if desk.item == *item => desk.head.clone(),
            other => {
                return Err(PublishError::NotHeld {
                    holds: other.map(|desk| desk.item.clone()),
                });
            }
        };
        world.push(&repo.name, &BranchName::for_item(item), &head)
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

    fn open_review_now(
        &self,
        plume: &PlumeName,
        repo: &RepoSource,
        commit: &CommitId,
    ) -> Result<PathBuf, ReviewError> {
        let mut world = self.world();
        if let Some(error) = world.review_failures.pop_front() {
            return Err(error);
        }
        world.fetch(&repo.name);
        if !world.knows(&repo.name, commit) {
            return Err(ReviewError::UnknownCommit(commit.clone()));
        }
        let path = path_of("reviews", plume, &repo.name);
        let files = world.files(commit);
        world.reviews.insert(path.clone(), files);
        Ok(path)
    }

    fn close_review_now(&self, place: &Place) -> Result<(), ReviewError> {
        let mut world = self.world();
        if let Some(error) = world.review_failures.pop_front() {
            return Err(error);
        }
        world
            .reviews
            .remove(&path_of("reviews", &place.plume, &place.repo));
        Ok(())
    }
}

impl Workspaces for FakeWorkspaces {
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

    fn save(
        &self,
        place: &Place,
    ) -> impl Future<Output = Result<Option<Leftovers>, SaveError>> + Send {
        ready(self.save_now(place))
    }

    fn publish(
        &self,
        plume: &PlumeName,
        repo: &RepoSource,
        item: &ItemName,
    ) -> impl Future<Output = Result<Published, PublishError>> + Send {
        ready(self.publish_now(plume, repo, item))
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

    fn open_review(
        &self,
        plume: &PlumeName,
        repo: &RepoSource,
        commit: &CommitId,
    ) -> impl Future<Output = Result<PathBuf, ReviewError>> + Send {
        ready(self.open_review_now(plume, repo, commit))
    }

    fn close_review(&self, place: &Place) -> impl Future<Output = Result<(), ReviewError>> + Send {
        ready(self.close_review_now(place))
    }
}

impl Hands for FakeWorkspaces {
    fn write(&self, workspace: &Path, file: &str, text: &str) {
        let mut world = self.world();
        let (file, text) = (file.to_owned(), text.to_owned());
        if let Some(desk) = world.desks.get_mut(workspace) {
            desk.files.insert(file, text);
        } else if let Some(files) = world.reviews.get_mut(workspace) {
            files.insert(file, text);
        }
    }

    fn read(&self, workspace: &Path, file: &str) -> Option<String> {
        let world = self.world();
        let files = world
            .desks
            .get(workspace)
            .map(|desk| &desk.files)
            .or_else(|| world.reviews.get(workspace))?;
        files.get(file).cloned()
    }

    fn commit(&self, workspace: &Path) -> Option<CommitId> {
        let mut world = self.world();
        let desk = world.desks.get_mut(workspace)?;
        let mut parents = vec![desk.head.clone()];
        parents.extend(desk.merging.take());
        let files = desk.files.clone();
        let commit = world.add(Commit { parents, files })?;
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
        let mut files = tip.as_ref().map(|tip| world.files(tip)).unwrap_or_default();
        files.insert(file.to_owned(), text.to_owned());
        let commit = world.add(Commit {
            parents: tip.into_iter().collect(),
            files,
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
