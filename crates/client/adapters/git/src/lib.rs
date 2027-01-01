mod checkout;
mod cleaning;
mod command;
mod disk;
mod inspect;
mod large;
mod logins;
mod mirror;
mod programs;
mod record;
mod replay;
mod snapshot;
mod steps;
#[cfg(test)]
mod tests;
mod trouble;
mod untrusted;

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf, absolute};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use plumage_client_app::{
    Changes, CheckoutError, CheckoutOrder, CleanError, DeleteBranchError, DesignOrder,
    DiscardError, DiskSpace, Freshness, GitIdentity, InspectError, Leftovers, Mergeability,
    MergeabilityError, Opening, PICTURES_FOLDER, Picture, Place, PrepareError, Prepared,
    PublishError, Published, Reach, ReachError, ReadOrder, Reading, ReadingOrder, RemoteAddress,
    ReplayError, ReplayOrder, Replayed, RepoProblem, RepoSource, ResumeError, Resumed, Review,
    ReviewError, ReviewOrder, SaveError, Saved, SharedCopy, StartFrom, Submitted, Toolchain,
    Trimmed, UnsavedWork, WorkOrder, Workspaces,
};
use plumage_kernel::{BranchName, CommitId, Craft, ItemName, Line, PlumeName, RepoName};

use checkout::{Checkout, Purpose};
use command::Git;
use disk::Lock;
use logins::Logins;
use mirror::{Mirror, format_of};
use record::{Held, Record};
use replay::Replay;
use snapshot::{SaveMode, Snapshot, Taken};
use steps::Steps;
use trouble::{Trouble, at};
use untrusted::{Found, View};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Identity {
    pub name: String,
    pub email: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    pub first_answer: Duration,
    pub network: Duration,
    pub large_files: Duration,
    pub local: Duration,
    pub lock: Duration,
    pub running_git: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            first_answer: Duration::from_secs(30),
            network: Duration::from_mins(5),
            large_files: Duration::from_hours(4),
            local: Duration::from_mins(10),
            lock: Duration::from_mins(15),
            running_git: Duration::from_secs(10),
        }
    }
}

#[derive(Debug, Clone)]
pub struct GitWorkspaces {
    root: PathBuf,
    git: Git,
    identities: Arc<Mutex<BTreeMap<PlumeName, Identity>>>,
    crafts: Arc<Mutex<BTreeMap<PlumeName, Craft>>>,
}

#[derive(Debug)]
struct Desk {
    lock: Lock,
    tree: PathBuf,
    record: PathBuf,
    scratch: PathBuf,
    kept: PathBuf,
}

const TREE: &str = "tree";
const RECORD: &str = "record.json";
const SCRATCH: &str = "scratch-";
const CHECKS: &str = "checks";
const KEPT: &str = "kept";
const READS: &str = "reads";
const DESIGN: &str = ".plumage-design";

impl GitWorkspaces {
    pub fn new(root: &Path, identity: Identity, limits: Limits) -> io::Result<Self> {
        Ok(Self {
            root: absolute(root)?,
            git: Git {
                identity,
                limits,
                steps: Steps::default(),
                logins: Logins::default(),
            },
            identities: Arc::default(),
            crafts: Arc::default(),
        })
    }

    fn identity_of(&self, plume: &PlumeName) -> Identity {
        let identities = self
            .identities
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let known = identities.get(plume);
        known.unwrap_or(&self.git.identity).clone()
    }

    fn craft_of(&self, plume: &PlumeName) -> Option<Craft> {
        let crafts = self.crafts.lock().unwrap_or_else(PoisonError::into_inner);
        crafts.get(plume).cloned()
    }

    fn folder_of(&self, plume: &PlumeName, repo: &RepoName) -> PathBuf {
        self.root
            .join("plumes")
            .join(plume.as_str())
            .join(disk::folder_name(repo.as_str()))
    }

    async fn desk(&self, plume: &PlumeName, repo: &RepoName) -> Result<Desk, Trouble> {
        static COUNT: AtomicU64 = AtomicU64::new(0);
        let folder = self.folder_of(plume, repo);
        let identity = self.identity_of(plume);
        let lock = Lock::take(&folder, "lock", self.git.limits.lock)
            .await?
            .committing_as(identity)
            .crafted_with(self.craft_of(plume));
        let sweep = folder.clone();
        disk::aside(&lock, move || {
            for entry in disk::entries(&sweep)? {
                if entry.file_name().to_string_lossy().starts_with(SCRATCH) {
                    disk::remove(&entry.path())?;
                }
            }
            Ok(())
        })
        .await?;
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let count = COUNT.fetch_add(1, Ordering::Relaxed);
        let scratch = folder.join(format!("{SCRATCH}{}-{count}-{now}", std::process::id()));
        at(&scratch, std::fs::create_dir(&scratch))?;
        Ok(Desk {
            tree: folder.join(TREE),
            record: folder.join(RECORD),
            kept: folder.join(KEPT),
            scratch,
            lock,
        })
    }

    async fn mirror(&self, repo: &RepoName) -> Result<Mirror<'_>, Trouble> {
        Mirror::open(&self.git, &self.root, repo).await
    }

    async fn start_of(
        &self,
        mirror: &Mirror<'_>,
        start: &StartFrom,
        default: &CommitId,
    ) -> Result<CommitId, Trouble> {
        match start {
            StartFrom::DefaultBranch => Ok(default.clone()),
            StartFrom::Commit(commit) => mirror
                .resolve(commit.as_str())
                .await?
                .filter(|found| found == commit)
                .ok_or_else(|| Trouble::UnknownCommit(commit.clone())),
            StartFrom::Saved(branch) => mirror
                .saved_or_published(branch)
                .await?
                .ok_or_else(|| Trouble::UnknownBranch(branch.clone())),
        }
    }

    async fn gather(
        &self,
        desk: &Desk,
        mirror: &Mirror<'_>,
        plume: &PlumeName,
        held: &Held,
        mode: SaveMode,
    ) -> Result<Taken, Trouble> {
        if !disk::exists(&desk.tree)? {
            return Ok(Taken::default());
        }
        if !disk::is_folder(&desk.tree)? {
            return Err(Trouble::Damaged("the workspace is not a folder".to_owned()));
        }
        mirror.create(format_of(&held.start)).await?;
        Snapshot {
            git: &self.git,
            lock: &desk.lock,
            mirror,
            plume,
            held,
            tree: &desk.tree,
            scratch: &desk.scratch,
            keep_in: &desk.kept,
        }
        .take(mode)
        .await
    }

    async fn finish_moving_out(&self, desk: &Desk, record: &mut Record) -> Result<(), Trouble> {
        let Some(place) = record.moving_to.clone() else {
            return Ok(());
        };
        if !disk::exists(&place)? {
            let half = place.with_extension("moving");
            at(&half, std::fs::create_dir_all(&half))?;
            self.move_contents(desk, &half).await?;
            self.git.steps.next().await;
            disk::move_to(&half, &place)?;
        }
        record.moving_to = None;
        self.git.steps.next().await;
        record.store(&desk.record)
    }

    async fn move_contents(&self, desk: &Desk, into: &Path) -> Result<(), Trouble> {
        for entry in disk::entries(&desk.tree)? {
            self.git.steps.next().await;
            disk::move_entry(&entry.path(), &into.join(entry.file_name()))?;
        }
        Ok(())
    }

    async fn throw_away(&self, desk: &Desk) -> Result<(), Trouble> {
        let bin = desk.scratch.join("thrown-away");
        at(&bin, std::fs::create_dir_all(&bin))?;
        self.move_contents(desk, &bin).await
    }

    fn load(desk: &Desk) -> Result<Record, Trouble> {
        match Record::load(&desk.record)? {
            Some(record) => Ok(record),
            None if disk::exists(&desk.tree)? => {
                Err(Trouble::Damaged("nothing says whose work it is".to_owned()))
            }
            None => Ok(Record::default()),
        }
    }

    async fn keep_work(
        &self,
        desk: &Desk,
        mirror: &Mirror<'_>,
        plume: &PlumeName,
        next: Option<&ItemName>,
        mode: SaveMode,
    ) -> Result<Record, Trouble> {
        let mut record = Self::load(desk)?;
        if let Some(held) = record.held.take() {
            let taken = if record.disposable {
                Taken::default()
            } else {
                self.gather(desk, mirror, plume, &held, mode)
                    .await
                    .map_err(|why| Trouble::NotSaved(Box::new(why)))?
            };
            if next != Some(&held.item) {
                record.leftovers.clear();
            }
            let left = taken.leftovers.unwrap_or(Leftovers {
                item: held.item,
                saved: Vec::new(),
                kept: None,
                dropped: Vec::new(),
            });
            record.moving_to.clone_from(&left.kept);
            record.leftovers.push(left);
            record.hidden = if mode == SaveMode::Vacate && taken.matched_submitted {
                Vec::new()
            } else {
                taken.hidden
            };
        }
        self.git.steps.next().await;
        record.store(&desk.record)?;
        self.finish_moving_out(desk, &mut record).await?;
        Ok(record)
    }

    async fn note_dropped(
        &self,
        desk: &Desk,
        record: &mut Record,
        doomed: &[PathBuf],
    ) -> Result<(), Trouble> {
        let hidden = dropped(doomed, &record.hidden);
        if let Some(last) = record.leftovers.last_mut()
            && !hidden.is_empty()
        {
            for path in hidden {
                if !last.dropped.contains(&path) {
                    last.dropped.push(path);
                }
            }
            self.git.steps.next().await;
            record.store(&desk.record)?;
        }
        Ok(())
    }

    async fn remove_strangers(&self, desk: &Desk, strangers: Vec<PathBuf>) -> Result<(), Trouble> {
        for path in strangers {
            self.git.steps.next().await;
            let doomed = desk.tree.join(path);
            disk::aside(&desk.lock, move || disk::remove(&doomed)).await?;
        }
        Ok(())
    }

    async fn check_out(
        &self,
        desk: &Desk,
        mirror: Mirror<'_>,
        plume: &PlumeName,
        start: &CommitId,
        purpose: Purpose<'_>,
        record: &mut Record,
    ) -> Result<(), Trouble> {
        if record.disposable {
            self.throw_away(desk).await?;
            record.disposable = matches!(purpose, Purpose::Review);
            self.git.steps.next().await;
            record.store(&desk.record)?;
        }
        let checkout = self.checkout(desk);
        let large = checkout.create_repo(&mirror, plume, start, purpose).await?;
        drop(mirror);
        checkout.take_out_old_repo().await?;
        if !record.hidden.is_empty() {
            let overwritten = checkout.overwrites().await?;
            self.note_dropped(desk, record, &overwritten).await?;
        }
        checkout.match_files(large).await?;
        let strangers = checkout.strangers().await?;
        self.note_dropped(desk, record, &strangers).await?;
        self.remove_strangers(desk, strangers).await
    }

    fn checkout<'d>(&'d self, desk: &'d Desk) -> Checkout<'d> {
        Checkout {
            git: &self.git,
            lock: &desk.lock,
            tree: &desk.tree,
            scratch: &desk.scratch,
        }
    }

    async fn finish(
        &self,
        desk: &Desk,
        mut record: Record,
        held: Option<Held>,
    ) -> Result<Vec<Leftovers>, Trouble> {
        self.checkout(desk).put_in_repo().await?;
        record.leftovers.retain(holds_anything);
        record.hidden.clear();
        record.held = held;
        self.git.steps.next().await;
        record.store(&desk.record)?;
        self.tidy(desk).await?;
        Ok(record.leftovers)
    }

    async fn ready_desk(&self, plume: &PlumeName, repo: &RepoName) -> Result<Desk, Trouble> {
        let desk = self.desk(plume, repo).await?;
        disk::wait_for_git_in(&desk.tree, self.git.limits.running_git).await?;
        Ok(desk)
    }

    async fn open(&self, opening: &Opening) -> Result<PathBuf, Trouble> {
        let desk = self.ready_desk(&opening.plume, &opening.repo.name).await?;
        let held = Self::load(&desk)?.held;
        if let Some(held) = held
            && opening.holding.as_ref() == Some(&held.item)
        {
            at(&desk.tree, std::fs::create_dir_all(&desk.tree))?;
            let repo = desk.tree.join(".git");
            if disk::is_folder(&desk.tree)? && disk::is_folder(&repo)? {
                self.git.write_identity(&desk.lock, &repo).await?;
            }
            self.tidy(&desk).await?;
            return Ok(desk.tree);
        }
        let mirror = self.mirror(&opening.repo.name).await?;
        let default = mirror
            .refresh(&opening.repo.remote)
            .await?
            .ok_or(Trouble::NoDefaultBranch)?;
        mirror
            .bring_large_files(&opening.repo.remote, &[&default])
            .await?;
        let plume = &opening.plume;
        let mut record = self
            .keep_work(&desk, &mirror, plume, None, SaveMode::Vacate)
            .await?;
        self.check_out(&desk, mirror, plume, &default, Purpose::Idle, &mut record)
            .await?;
        self.finish(&desk, record, None).await?;
        Ok(desk.tree)
    }

    async fn prepare(&self, order: &WorkOrder) -> Result<Prepared, Trouble> {
        let desk = self.ready_desk(&order.plume, &order.repo.name).await?;
        Self::load(&desk)?;
        let mirror = self.mirror(&order.repo.name).await?;
        let default = mirror
            .refresh(&order.repo.remote)
            .await?
            .ok_or(Trouble::NoDefaultBranch)?;
        let start = self.start_of(&mirror, &order.start, &default).await?;
        for need in &order.needs {
            let commit = StartFrom::Commit(need.commit.clone());
            self.start_of(&mirror, &commit, &default).await?;
        }
        let start = match order.start {
            StartFrom::Saved(_) => {
                self.after_squashed_needs(&desk, &mirror, order, &default, start)
                    .await?
            }
            StartFrom::DefaultBranch | StartFrom::Commit(_) => start,
        };
        let mut wanted = vec![&start, &default];
        wanted.extend(order.needs.iter().map(|need| &need.commit));
        mirror
            .bring_large_files(&order.repo.remote, &wanted)
            .await?;
        let mut record = self
            .keep_work(
                &desk,
                &mirror,
                &order.plume,
                Some(&order.item),
                SaveMode::Vacate,
            )
            .await?;

        let branch = BranchName::for_item(&order.item);
        let purpose = Purpose::Build(&branch, &order.needs);
        self.check_out(&desk, mirror, &order.plume, &start, purpose, &mut record)
            .await?;
        let checkout = self.checkout(&desk);
        let mut conflicts = match order.start {
            StartFrom::Saved(_) => {
                let message = "Bring in the latest default branch";
                checkout.merge(&default, message).await?
            }
            StartFrom::DefaultBranch | StartFrom::Commit(_) => Vec::new(),
        };
        let mut unmerged = Vec::new();
        for need in &order.needs {
            if !conflicts.is_empty() {
                unmerged.push(need.clone());
            } else if !checkout.has(&need.commit).await? {
                let message = format!("Bring in the finished work of {}", need.item);
                conflicts = checkout.merge(&need.commit, &message).await?;
            }
        }
        let commit = checkout.head().await?;
        let held = Held {
            item: order.item.clone(),
            start: commit.clone(),
            submitted: None,
        };
        let leftovers = self.finish(&desk, record, Some(held)).await?;
        Ok(Prepared {
            path: desk.tree,
            branch,
            commit,
            conflicts,
            unmerged,
            leftovers,
        })
    }

    async fn tidy(&self, desk: &Desk) -> Result<(), Trouble> {
        self.git.steps.next().await;
        let scratch = desk.scratch.clone();
        disk::aside(&desk.lock, move || disk::remove(&scratch)).await
    }

    async fn resume(&self, place: &Place, item: &ItemName) -> Result<Resumed, Trouble> {
        let desk = self.desk(&place.plume, &place.repo).await?;
        let record = Record::load(&desk.record)?.unwrap_or_default();
        if record.disposable || record.held.as_ref().is_none_or(|held| held.item != *item) {
            return Err(Trouble::NotHeld(record.held.map(|held| held.item)));
        }
        let repo = desk.tree.join(".git");
        if !disk::is_folder(&desk.tree)? || !disk::is_folder(&repo)? {
            return Err(Trouble::Damaged("its git folder is gone".to_owned()));
        }
        disk::wait_for_git_in(&desk.tree, self.git.limits.running_git).await?;
        self.git.steps.next().await;
        let locks_repo = repo.clone();
        let removed = disk::aside(&desk.lock, move || disk::remove_locks(&locks_repo)).await?;
        self.git.write_identity(&desk.lock, &repo).await?;
        self.tidy(&desk).await?;
        Ok(Resumed {
            path: desk.tree.clone(),
            branch: BranchName::for_item(item),
            leftovers: record.leftovers,
            removed_locks: removed,
        })
    }

    async fn save(&self, place: &Place) -> Result<Saved, Trouble> {
        let desk = self.desk(&place.plume, &place.repo).await?;
        let record = Record::load(&desk.record)?.unwrap_or_default();
        let Some(held) = record.held.filter(|_| !record.disposable) else {
            self.tidy(&desk).await?;
            return Ok(Saved::default());
        };
        disk::wait_for_git_in(&desk.tree, self.git.limits.running_git).await?;
        let mirror = self.mirror(&place.repo).await?;
        let taken = self
            .gather(&desk, &mirror, &place.plume, &held, SaveMode::Unfinished)
            .await?;
        self.tidy(&desk).await?;
        Ok(Saved {
            commit: taken.work,
            merge_open: taken.merge_open,
            leftovers: taken.leftovers.map(|leftovers| Leftovers {
                kept: leftovers.kept.map(|_planned| desk.tree.clone()),
                ..leftovers
            }),
        })
    }

    async fn save_submitted(
        &self,
        place: &Place,
        subject: Option<&Line>,
    ) -> Result<Submitted, Trouble> {
        let desk = self.desk(&place.plume, &place.repo).await?;
        let mut record = Record::load(&desk.record)?.unwrap_or_default();
        let Some(held) = record.held.clone().filter(|_| !record.disposable) else {
            self.tidy(&desk).await?;
            return Ok(Submitted::default());
        };
        disk::wait_for_git_in(&desk.tree, self.git.limits.running_git).await?;
        if !disk::exists(&desk.tree)? {
            self.tidy(&desk).await?;
            return Ok(Submitted::default());
        }
        if !disk::is_folder(&desk.tree)? {
            return Err(Trouble::Damaged("the workspace is not a folder".to_owned()));
        }
        let mirror = self.mirror(&place.repo).await?;
        mirror.create(format_of(&held.start)).await?;
        let submitted = Snapshot {
            git: &self.git,
            lock: &desk.lock,
            mirror: &mirror,
            plume: &place.plume,
            held: &held,
            tree: &desk.tree,
            scratch: &desk.scratch,
            keep_in: &desk.kept,
        }
        .submit(subject)
        .await?;
        if let Some(commit) = &submitted.commit
            && let Some(held) = record.held.as_mut()
        {
            held.submitted = Some(commit.clone());
            record.store(&desk.record)?;
        }
        self.tidy(&desk).await?;
        Ok(submitted)
    }

    async fn reach(&self, place: &Place, fresh: Option<&RemoteAddress>) -> Result<Reach, Trouble> {
        if !disk::exists(&self.folder_of(&place.plume, &place.repo))? {
            return Ok(Reach::default());
        }
        let desk = self.desk(&place.plume, &place.repo).await?;
        let record = Record::load(&desk.record)?.unwrap_or_default();
        let Some(held) = record.held.filter(|_| !record.disposable) else {
            self.tidy(&desk).await?;
            return Ok(Reach::default());
        };
        disk::wait_for_git_in(&desk.tree, self.git.limits.running_git).await?;
        let mirror = self.mirror(&place.repo).await?;
        mirror.create(format_of(&held.start)).await?;
        if let Some(remote) = fresh {
            mirror.refresh(remote).await?;
        }
        let default = mirror.default_tip().await?;
        let reach = Snapshot {
            git: &self.git,
            lock: &desk.lock,
            mirror: &mirror,
            plume: &place.plume,
            held: &held,
            tree: &desk.tree,
            scratch: &desk.scratch,
            keep_in: &desk.kept,
        }
        .reach(default.as_ref())
        .await;
        self.tidy(&desk).await?;
        reach
    }

    async fn publish(
        &self,
        plume: &PlumeName,
        repo: &RepoSource,
        item: &ItemName,
    ) -> Result<Published, Trouble> {
        let desk = self.desk(plume, &repo.name).await?;
        let record = Record::load(&desk.record)?.unwrap_or_default();
        let held = match record.held {
            Some(held) if held.item == *item && !record.disposable => held,
            other => return Err(Trouble::NotHeld(other.map(|held| held.item))),
        };
        let branch = BranchName::for_item(item);
        let found = Found::read(&desk.tree.join(".git"))?;
        let Some(commit) = found.refs.get(&format!("refs/heads/{branch}")).cloned() else {
            return Err(Trouble::UnknownBranch(branch));
        };
        let mirror = self.mirror(&repo.name).await?;
        mirror.create(format_of(&commit)).await?;
        let view = View::open(
            &self.git,
            &desk.lock,
            &desk.tree,
            &desk.scratch,
            &mirror,
            &held.start,
        )
        .await?;
        if view.commit(&commit).await?.as_ref() != Some(&commit) {
            return Err(Trouble::Damaged(format!("{commit} is not a commit")));
        }
        view.offer(&commit).await?;
        view.hand_over(&mirror, plume).await?;
        mirror.publish(&repo.remote, &branch, &commit).await?;
        self.tidy(&desk).await?;
        Ok(Published { branch, commit })
    }

    async fn publish_saved(
        &self,
        repo: &RepoSource,
        branch: &BranchName,
    ) -> Result<Published, Trouble> {
        let mirror = self.mirror(&repo.name).await?;
        let Some(commit) = mirror.resolve(&format!("refs/heads/{branch}")).await? else {
            return Err(Trouble::UnknownBranch(branch.clone()));
        };
        mirror.publish(&repo.remote, branch, &commit).await?;
        Ok(Published {
            branch: branch.clone(),
            commit,
        })
    }

    async fn delete_branch(
        &self,
        repo: &RepoSource,
        item: &ItemName,
        merged: &CommitId,
    ) -> Result<(), Trouble> {
        let branch = BranchName::for_item(item);
        let mirror = self.mirror(&repo.name).await?;
        mirror.refresh(&repo.remote).await?;
        match mirror.on_remote(&branch).await? {
            None => Ok(()),
            Some(now) if now == *merged => mirror.delete(&repo.remote, &branch, merged).await,
            Some(now) => Err(Trouble::RemoteMoved(Some(now))),
        }
    }

    async fn publish_work(
        &self,
        repo: &RepoSource,
        item: &ItemName,
        commit: &CommitId,
    ) -> Result<Published, Trouble> {
        let mirror = self.mirror(&repo.name).await?;
        if mirror.resolve(commit.as_str()).await?.as_ref() != Some(commit) {
            return Err(Trouble::UnknownCommit(commit.clone()));
        }
        let branch = BranchName::for_item(item);
        mirror.publish_over(&repo.remote, &branch, commit).await?;
        Ok(Published {
            branch,
            commit: commit.clone(),
        })
    }

    async fn mergeability(
        &self,
        repo: &RepoSource,
        commit: &CommitId,
    ) -> Result<Mergeability, Trouble> {
        let mirror = self.mirror(&repo.name).await?;
        let tip = mirror
            .refresh(&repo.remote)
            .await?
            .ok_or(Trouble::NoDefaultBranch)?;
        if mirror.resolve(commit.as_str()).await?.as_ref() != Some(commit) {
            return Err(Trouble::UnknownCommit(commit.clone()));
        }
        let conflicts = mirror.conflicts_with(&tip, commit).await?;
        Ok(conflicts.map_or(Mergeability::Clean, Mergeability::Conflicts))
    }

    async fn only_brings_in_default(
        &self,
        repo: &RepoSource,
        verified: &CommitId,
        head: &CommitId,
    ) -> Result<bool, Trouble> {
        let mirror = self.mirror(&repo.name).await?;
        let tip = mirror
            .refresh(&repo.remote)
            .await?
            .ok_or(Trouble::NoDefaultBranch)?;
        for commit in [verified, head] {
            if mirror.resolve(commit.as_str()).await?.as_ref() != Some(commit) {
                return Err(Trouble::UnknownCommit(commit.clone()));
            }
        }
        if mirror.only_merges_in(&tip, verified, head).await? {
            return Ok(true);
        }
        mirror.has_same_own_changes(&tip, verified, head).await
    }

    async fn changes(&self, repo: &RepoSource, commit: &CommitId) -> Result<Changes, Trouble> {
        let mirror = self.mirror(&repo.name).await?;
        let tip = mirror
            .refresh(&repo.remote)
            .await?
            .ok_or(Trouble::NoDefaultBranch)?;
        if mirror.resolve(commit.as_str()).await?.as_ref() != Some(commit) {
            return Err(Trouble::UnknownCommit(commit.clone()));
        }
        let files = mirror.changed_files(&tip, commit).await?;
        let mut scripts = Vec::new();
        for file in files.iter().filter(|file| {
            file.extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("sql"))
        }) {
            if let Some(text) = mirror.text_at(commit, &file.display().to_string()).await? {
                scripts.push((file.clone(), text));
            }
        }
        Ok(Changes {
            files,
            rules: mirror.text_at(&tip, "tools/rules.toml").await?,
            subjects: mirror.subjects(&tip, commit).await?,
            on_default: mirror.is_ancestor(commit, &tip).await?,
            scripts,
        })
    }

    async fn replay(&self, order: &ReplayOrder) -> Result<Replayed, Trouble> {
        let desk = self.desk(&order.plume, &order.repo.name).await?;
        let mirror = self.mirror(&order.repo.name).await?;
        let default = mirror
            .refresh(&order.repo.remote)
            .await?
            .ok_or(Trouble::NoDefaultBranch)?;
        for commit in [&order.needed, &order.tip] {
            if mirror.resolve(commit.as_str()).await?.as_ref() != Some(commit) {
                return Err(Trouble::UnknownCommit(commit.clone()));
            }
        }
        let commit = self
            .replaying(
                &desk,
                &mirror,
                &order.plume,
                &default,
                &order.needed,
                &order.tip,
            )
            .await?;
        self.tidy(&desk).await?;
        Ok(Replayed { commit })
    }

    async fn replaying(
        &self,
        desk: &Desk,
        mirror: &Mirror<'_>,
        plume: &PlumeName,
        default: &CommitId,
        needed: &CommitId,
        tip: &CommitId,
    ) -> Result<CommitId, Trouble> {
        Replay {
            git: &self.git,
            lock: &desk.lock,
            scratch: &desk.scratch,
        }
        .onto(mirror, plume, default, needed, tip)
        .await
    }

    async fn after_squashed_needs(
        &self,
        desk: &Desk,
        mirror: &Mirror<'_>,
        order: &WorkOrder,
        default: &CommitId,
        start: CommitId,
    ) -> Result<CommitId, Trouble> {
        let mut start = start;
        for need in &order.needs {
            let built_on = mirror.is_ancestor(&need.commit, &start).await?;
            if !built_on
                || mirror.is_ancestor(&need.commit, default).await?
                || !mirror
                    .already_has_the_changes_of(default, &need.commit)
                    .await?
            {
                continue;
            }
            let replayed = self
                .replaying(desk, mirror, &order.plume, default, &need.commit, &start)
                .await;
            match replayed {
                Ok(commit) => start = commit,
                Err(Trouble::Conflicted(_)) => {}
                Err(other) => return Err(other),
            }
        }
        Ok(start)
    }

    async fn open_review(&self, order: &ReviewOrder) -> Result<Review, Trouble> {
        let desk = self.ready_desk(&order.plume, &order.repo.name).await?;
        Self::load(&desk)?;
        let mirror = self.mirror(&order.repo.name).await?;
        let commit = &order.commit;
        if mirror.resolve(commit.as_str()).await?.is_none() {
            mirror.refresh(&order.repo.remote).await?;
        }
        if mirror.resolve(commit.as_str()).await?.as_ref() != Some(commit) {
            return Err(Trouble::UnknownCommit(commit.clone()));
        }
        mirror
            .bring_large_files(&order.repo.remote, &[commit])
            .await?;
        let mut record = self
            .keep_work(
                &desk,
                &mirror,
                &order.plume,
                Some(&order.item),
                SaveMode::Vacate,
            )
            .await?;
        let hidden = record.hidden.clone();
        self.note_dropped(&desk, &mut record, &hidden).await?;
        record.hidden.clear();
        record.disposable = true;
        self.git.steps.next().await;
        record.store(&desk.record)?;
        let purpose = Purpose::Review;
        self.check_out(&desk, mirror, &order.plume, commit, purpose, &mut record)
            .await?;
        let held = Held {
            item: order.item.clone(),
            start: commit.clone(),
            submitted: None,
        };
        let leftovers = self.finish(&desk, record, Some(held)).await?;
        Ok(Review {
            path: desk.tree,
            leftovers,
        })
    }

    async fn checks_desk(&self, plume: &PlumeName, repo: &RepoName) -> Result<Desk, Trouble> {
        let desk = self.desk(plume, repo).await?;
        let tree = desk.lock.folder().join(CHECKS);
        disk::wait_for_git_in(&tree, self.git.limits.running_git).await?;
        Ok(Desk { tree, ..desk })
    }

    fn has_folder(&self, place: &Place) -> Result<bool, Trouble> {
        let folder = self.folder_of(&place.plume, &place.repo);
        let mut above: Vec<&Path> = folder.ancestors().take(3).collect();
        above.reverse();
        for path in above {
            if !disk::exists(path)? {
                return Ok(false);
            }
            if !disk::is_folder(path)? {
                return Err(not_ours(path));
            }
        }
        Ok(true)
    }

    async fn pack_up(
        &self,
        place: &Place,
        holding: Option<&ItemName>,
    ) -> Result<Vec<Leftovers>, Trouble> {
        if !self.has_folder(place)? {
            return Ok(Vec::new());
        }
        let desk = self.ready_desk(&place.plume, &place.repo).await?;
        let item = Self::load(&desk)?.held.map(|held| held.item);
        let mode = if holding.is_some() && holding == item.as_ref() {
            SaveMode::Unfinished
        } else {
            SaveMode::Vacate
        };
        let mirror = self.mirror(&place.repo).await?;
        let mut record = self
            .keep_work(&desk, &mirror, &place.plume, item.as_ref(), mode)
            .await?;
        drop(mirror);
        if record
            .leftovers
            .last()
            .is_some_and(|left| left.kept.is_none())
        {
            let hidden = record.hidden.clone();
            self.note_dropped(&desk, &mut record, &hidden).await?;
        }
        self.tidy(&desk).await?;
        record.leftovers.retain(holds_anything);
        Ok(record.leftovers)
    }

    async fn discard(&self, place: &Place, unsaved: UnsavedWork) -> Result<(), Trouble> {
        if self.has_folder(place)? {
            self.discard_desk(place, unsaved).await?;
        }
        let mirrors = self.root.join("mirrors");
        if !disk::exists(&mirrors)? {
            return Ok(());
        }
        if !disk::is_folder(&mirrors)? {
            return Err(not_ours(&mirrors));
        }
        self.mirror(&place.repo).await?.forget(&place.plume).await
    }

    async fn discard_desk(&self, place: &Place, unsaved: UnsavedWork) -> Result<(), Trouble> {
        let desk = self.ready_desk(&place.plume, &place.repo).await?;
        let checks = desk.lock.folder().join(CHECKS);
        disk::wait_for_git_in(&checks, self.git.limits.running_git).await?;
        if unsaved == UnsavedWork::Keep {
            let record = Self::load(&desk)?;
            let holds_work = record.held.is_some() && !record.disposable;
            if holds_work || record.moving_to.is_some() {
                return Err(Trouble::NotPackedUp);
            }
        }
        let reads = desk.lock.folder().join(READS);
        for (doomed, name) in [
            (&desk.tree, "last-tree"),
            (&checks, "last-checks"),
            (&reads, "last-reads"),
        ] {
            if disk::exists(doomed)? {
                self.git.steps.next().await;
                disk::move_entry(doomed, &desk.scratch.join(name))?;
            }
        }
        self.git.steps.next().await;
        for tree in [&desk.tree, &checks] {
            disk::remove(&disk::index_beside(tree))?;
        }
        disk::remove(&desk.record.with_extension("new"))?;
        disk::remove(&desk.record)?;
        self.tidy(&desk).await?;
        self.git.steps.next().await;
        desk.lock.give_up_folder()?;
        disk::remove_if_empty(&self.root.join("plumes").join(place.plume.as_str()))
    }

    fn is_used(&self, repo: &RepoName) -> Result<bool, Trouble> {
        let name = disk::folder_name(repo.as_str());
        for plume in disk::entries(&self.root.join("plumes"))? {
            let folder = plume.path().join(&name);
            let entries = disk::entries(&folder)?;
            if entries.iter().any(|entry| entry.file_name() != KEPT) {
                return Ok(true);
            }
            for beside in disk::entries(&plume.path())? {
                if disk::exists(&beside.path().join(READS).join(&name))? {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }

    async fn discard_copy(&self, repo: &RepoName) -> Result<SharedCopy, Trouble> {
        let mirrors = self.root.join("mirrors");
        if !disk::exists(&mirrors)? {
            return Ok(SharedCopy::Deleted);
        }
        if !disk::is_folder(&mirrors)? {
            return Err(not_ours(&mirrors));
        }
        let mirror = self.mirror(repo).await?;
        if self.is_used(repo)? {
            return Ok(SharedCopy::InUse);
        }
        if mirror.holds_saved_work().await? {
            return Ok(SharedCopy::HoldsSavedWork(mirror.dir().to_owned()));
        }
        mirror.discard().await?;
        Ok(SharedCopy::Deleted)
    }

    async fn remove_tree(&self, desk: &Desk) -> Result<(), Trouble> {
        if disk::exists(&desk.tree)? {
            self.git.steps.next().await;
            disk::move_entry(&desk.tree, &desk.scratch.join("last-checks"))?;
        }
        disk::remove(&disk::index_beside(&desk.tree))?;
        Ok(())
    }

    async fn open_checkout(&self, order: &CheckoutOrder) -> Result<PathBuf, Trouble> {
        let desk = self.checks_desk(&order.plume, &order.repo.name).await?;
        let mirror = self.mirror(&order.repo.name).await?;
        let commit = &order.commit;
        if mirror.resolve(commit.as_str()).await?.is_none() {
            mirror.refresh(&order.repo.remote).await?;
        }
        if mirror.resolve(commit.as_str()).await?.as_ref() != Some(commit) {
            return Err(Trouble::UnknownCommit(commit.clone()));
        }
        mirror
            .bring_large_files(&order.repo.remote, &[commit])
            .await?;
        if !order.keep_ignored || !disk::is_folder(&desk.tree)? {
            self.remove_tree(&desk).await?;
        }
        let checkout = self.checkout(&desk);
        let large = checkout
            .create_repo(&mirror, &order.plume, commit, Purpose::Idle)
            .await?;
        drop(mirror);
        checkout.take_out_old_repo().await?;
        checkout.match_files(large).await?;
        let strangers = checkout.strangers().await?;
        self.remove_strangers(&desk, strangers).await?;
        checkout.put_in_repo().await?;
        self.tidy(&desk).await?;
        Ok(desk.tree)
    }

    async fn open_reading(&self, order: &ReadingOrder) -> Result<Reading, Trouble> {
        let mirror = self.mirror(&order.repo.name).await?;
        let (commit, freshness) = match mirror.refresh(&order.repo.remote).await {
            Ok(commit) => (commit.ok_or(Trouble::NoDefaultBranch)?, Freshness::Latest),
            Err(Trouble::Remote(why)) => {
                let Some(copy) = mirror.default_tip().await? else {
                    drop(mirror);
                    let path = self.open_empty_reading(order).await?;
                    let freshness = Freshness::Missing { why };
                    return Ok(Reading { path, freshness });
                };
                (copy, Freshness::Behind { why })
            }
            Err(other) => return Err(other),
        };
        drop(mirror);
        let checkout = CheckoutOrder {
            plume: order.plume.clone(),
            repo: order.repo.clone(),
            commit,
            keep_ignored: false,
        };
        let path = self.open_checkout(&checkout).await?;
        Self::put_pictures(&path, &order.pictures)?;
        Ok(Reading { path, freshness })
    }

    fn put_pictures(tree: &Path, pictures: &[Picture]) -> Result<(), Trouble> {
        if pictures.is_empty() {
            return Ok(());
        }
        let folder = tree.join(PICTURES_FOLDER);
        at(&folder, std::fs::create_dir_all(&folder))?;
        for picture in pictures {
            let file = folder.join(&picture.file);
            at(&file, std::fs::write(&file, &picture.bytes))?;
        }
        Ok(())
    }

    async fn open_empty_reading(&self, order: &ReadingOrder) -> Result<PathBuf, Trouble> {
        let desk = self.checks_desk(&order.plume, &order.repo.name).await?;
        self.remove_tree(&desk).await?;
        at(&desk.tree, std::fs::create_dir_all(&desk.tree))?;
        self.tidy(&desk).await?;
        Self::put_pictures(&desk.tree, &order.pictures)?;
        Ok(desk.tree)
    }

    async fn close_checkout(&self, place: &Place) -> Result<(), Trouble> {
        let desk = self.checks_desk(&place.plume, &place.repo).await?;
        self.remove_tree(&desk).await?;
        self.tidy(&desk).await
    }

    async fn open_read(&self, order: &ReadOrder) -> Result<PathBuf, Trouble> {
        let reading = self.read_beside(order, false).await?;
        Ok(reading.path)
    }

    async fn open_reading_beside(&self, order: &ReadOrder) -> Result<Reading, Trouble> {
        self.read_beside(order, true).await
    }

    async fn read_beside(&self, order: &ReadOrder, from_copy: bool) -> Result<Reading, Trouble> {
        let desk = self.desk(&order.plume, &order.beside).await?;
        let reads = desk.lock.folder().join(READS);
        let tree = reads.join(disk::folder_name(order.repo.name.as_str()));
        disk::wait_for_git_in(&tree, self.git.limits.running_git).await?;
        let desk = Desk { tree, ..desk };
        let mirror = self.mirror(&order.repo.name).await?;
        let (commit, freshness) = match mirror.refresh(&order.repo.remote).await {
            Ok(commit) => (commit.ok_or(Trouble::NoDefaultBranch)?, Freshness::Latest),
            Err(Trouble::Remote(why)) if from_copy => {
                let Some(copy) = mirror.default_tip().await? else {
                    drop(mirror);
                    self.remove_tree(&desk).await?;
                    at(&desk.tree, std::fs::create_dir_all(&desk.tree))?;
                    self.tidy(&desk).await?;
                    let freshness = Freshness::Missing { why };
                    return Ok(Reading {
                        path: desk.tree,
                        freshness,
                    });
                };
                (copy, Freshness::Behind { why })
            }
            Err(other) => return Err(other),
        };
        mirror
            .bring_large_files(&order.repo.remote, &[&commit])
            .await?;
        self.remove_tree(&desk).await?;
        at(&reads, std::fs::create_dir_all(&reads))?;
        let checkout = self.checkout(&desk);
        let large = checkout
            .create_repo(&mirror, &order.plume, &commit, Purpose::Review)
            .await?;
        drop(mirror);
        checkout.take_out_old_repo().await?;
        checkout.match_files(large).await?;
        let strangers = checkout.strangers().await?;
        self.remove_strangers(&desk, strangers).await?;
        checkout.put_in_repo().await?;
        self.tidy(&desk).await?;
        Ok(Reading {
            path: desk.tree,
            freshness,
        })
    }

    async fn put_design(&self, order: &DesignOrder) -> Result<PathBuf, Trouble> {
        let desk = self.desk(&order.plume, &order.beside).await?;
        let folder = desk.lock.folder().join(READS).join(DESIGN);
        if disk::exists(&folder)? {
            at(&folder, std::fs::remove_dir_all(&folder))?;
        }
        at(&folder, std::fs::create_dir_all(&folder))?;
        let file = folder.join(format!(
            "{}.html",
            disk::folder_name(order.design.version.name.as_str())
        ));
        at(&file, std::fs::write(&file, order.design.html.as_bytes()))?;
        self.tidy(&desk).await?;
        Ok(file)
    }

    async fn reads_folder(&self, place: &Place) -> Result<PathBuf, Trouble> {
        let desk = self.desk(&place.plume, &place.repo).await?;
        let reads = desk.lock.folder().join(READS);
        at(&reads, std::fs::create_dir_all(&reads))?;
        self.tidy(&desk).await?;
        Ok(reads)
    }

    async fn close_reads(&self, place: &Place) -> Result<(), Trouble> {
        if !self.has_folder(place)? {
            return Ok(());
        }
        let desk = self.desk(&place.plume, &place.repo).await?;
        let reads = desk.lock.folder().join(READS);
        if disk::exists(&reads)? {
            self.git.steps.next().await;
            disk::move_entry(&reads, &desk.scratch.join("last-reads"))?;
        }
        self.tidy(&desk).await
    }
}

fn not_ours(path: &Path) -> Trouble {
    Trouble::Damaged(format!(
        "{} is not a folder that the roost made",
        path.display()
    ))
}

fn holds_anything(leftovers: &Leftovers) -> bool {
    !leftovers.saved.is_empty() || leftovers.kept.is_some() || !leftovers.dropped.is_empty()
}

fn dropped(strangers: &[PathBuf], hidden: &[PathBuf]) -> Vec<PathBuf> {
    strangers
        .iter()
        .flat_map(|stranger| {
            if hidden.iter().any(|path| stranger.starts_with(path)) {
                vec![stranger.clone()]
            } else {
                hidden
                    .iter()
                    .filter(|path| path.starts_with(stranger))
                    .cloned()
                    .collect()
            }
        })
        .collect()
}

impl Workspaces for GitWorkspaces {
    fn mirror_of(&self, repo: &RepoName) -> PathBuf {
        Mirror::folder_of(&self.root, repo)
    }

    async fn inspect(
        &self,
        repo: &RepoSource,
        near: Option<&Path>,
    ) -> Result<Vec<RepoProblem>, InspectError> {
        let mirror = Mirror::open(&self.git, &self.root.join(inspect::CHECKING), &repo.name)
            .await
            .map_err(trouble::inspecting)?;
        inspect::problems_of(&mirror, &self.git.logins.programs, repo, near)
            .await
            .map_err(trouble::inspecting)
    }

    async fn clear_build_output(&self, place: &Place) -> Result<(), CleanError> {
        self.clear_build_output(place)
            .await
            .map_err(trouble::cleaning)
    }

    async fn trim(&self, limit: u64, busy: &[Place]) -> Result<Trimmed, CleanError> {
        let cleared = self.trim(limit, busy).await.map_err(trouble::cleaning)?;
        Ok(cleared)
    }

    fn disk_space(&self) -> impl Future<Output = Result<DiskSpace, CleanError>> + Send {
        std::future::ready(self.disk_space().map_err(trouble::cleaning))
    }

    async fn machine_identity(&self) -> Option<GitIdentity> {
        let found = self.git.machine_identity().await?;
        GitIdentity::parse(&found.name, &found.email)
            .into_iter()
            .next()
    }

    fn use_toolchain(&self, toolchain: &Toolchain) {
        self.git.logins.programs.look_in(toolchain);
    }

    fn use_craft(&self, plume: &PlumeName, craft: &Craft) {
        let mut crafts = self.crafts.lock().unwrap_or_else(PoisonError::into_inner);
        crafts.insert(plume.clone(), craft.clone());
    }

    fn use_identity(&self, plume: &PlumeName, identity: &GitIdentity) {
        let mut identities = self
            .identities
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        identities.insert(
            plume.clone(),
            Identity {
                name: identity.name.clone(),
                email: identity.email.clone(),
            },
        );
    }

    async fn open(&self, opening: &Opening) -> Result<PathBuf, PrepareError> {
        self.open(opening).await.map_err(trouble::preparing)
    }

    async fn prepare(&self, order: &WorkOrder) -> Result<Prepared, PrepareError> {
        self.prepare(order).await.map_err(trouble::preparing)
    }

    async fn resume(&self, place: &Place, item: &ItemName) -> Result<Resumed, ResumeError> {
        self.resume(place, item).await.map_err(trouble::resuming)
    }

    async fn save(&self, place: &Place) -> Result<Saved, SaveError> {
        self.save(place).await.map_err(trouble::saving)
    }

    async fn save_submitted(
        &self,
        place: &Place,
        subject: Option<&Line>,
    ) -> Result<Submitted, SaveError> {
        self.save_submitted(place, subject)
            .await
            .map_err(trouble::saving)
    }

    async fn reach(
        &self,
        place: &Place,
        fresh: Option<&RemoteAddress>,
    ) -> Result<Reach, ReachError> {
        self.reach(place, fresh).await.map_err(trouble::reaching)
    }

    async fn publish(
        &self,
        plume: &PlumeName,
        repo: &RepoSource,
        item: &ItemName,
    ) -> Result<Published, PublishError> {
        self.publish(plume, repo, item)
            .await
            .map_err(trouble::publishing)
    }

    async fn publish_work(
        &self,
        repo: &RepoSource,
        item: &ItemName,
        commit: &CommitId,
    ) -> Result<Published, PublishError> {
        self.publish_work(repo, item, commit)
            .await
            .map_err(trouble::publishing)
    }

    async fn mergeability(
        &self,
        repo: &RepoSource,
        commit: &CommitId,
    ) -> Result<Mergeability, MergeabilityError> {
        self.mergeability(repo, commit)
            .await
            .map_err(trouble::merging)
    }

    async fn only_brings_in_default(
        &self,
        repo: &RepoSource,
        verified: &CommitId,
        head: &CommitId,
    ) -> Result<bool, MergeabilityError> {
        self.only_brings_in_default(repo, verified, head)
            .await
            .map_err(trouble::merging)
    }

    async fn changes(
        &self,
        repo: &RepoSource,
        commit: &CommitId,
    ) -> Result<Changes, MergeabilityError> {
        self.changes(repo, commit).await.map_err(trouble::merging)
    }

    async fn publish_saved(
        &self,
        repo: &RepoSource,
        branch: &BranchName,
    ) -> Result<Published, PublishError> {
        self.publish_saved(repo, branch)
            .await
            .map_err(trouble::publishing)
    }

    async fn delete_branch(
        &self,
        repo: &RepoSource,
        item: &ItemName,
        merged: &CommitId,
    ) -> Result<(), DeleteBranchError> {
        self.delete_branch(repo, item, merged)
            .await
            .map_err(trouble::deleting)
    }

    async fn replay_onto_default(&self, order: &ReplayOrder) -> Result<Replayed, ReplayError> {
        self.replay(order).await.map_err(trouble::replaying)
    }

    async fn open_review(&self, order: &ReviewOrder) -> Result<Review, ReviewError> {
        self.open_review(order).await.map_err(trouble::reviewing)
    }

    async fn open_checkout(&self, order: &CheckoutOrder) -> Result<PathBuf, CheckoutError> {
        self.open_checkout(order)
            .await
            .map_err(trouble::checking_out)
    }

    async fn open_reading(&self, order: &ReadingOrder) -> Result<Reading, CheckoutError> {
        self.open_reading(order)
            .await
            .map_err(trouble::checking_out)
    }

    async fn close_checkout(&self, place: &Place) -> Result<(), CheckoutError> {
        self.close_checkout(place)
            .await
            .map_err(trouble::checking_out)
    }

    async fn open_read(&self, order: &ReadOrder) -> Result<PathBuf, CheckoutError> {
        self.open_read(order).await.map_err(trouble::checking_out)
    }

    async fn open_reading_beside(&self, order: &ReadOrder) -> Result<Reading, CheckoutError> {
        self.open_reading_beside(order)
            .await
            .map_err(trouble::checking_out)
    }

    async fn put_design(&self, order: &DesignOrder) -> Result<PathBuf, CheckoutError> {
        self.put_design(order).await.map_err(trouble::checking_out)
    }

    async fn reads_folder(&self, place: &Place) -> Result<PathBuf, CheckoutError> {
        self.reads_folder(place)
            .await
            .map_err(trouble::checking_out)
    }

    async fn close_reads(&self, place: &Place) -> Result<(), CheckoutError> {
        self.close_reads(place).await.map_err(trouble::checking_out)
    }

    async fn pack_up(
        &self,
        place: &Place,
        holding: Option<&ItemName>,
    ) -> Result<Vec<Leftovers>, SaveError> {
        self.pack_up(place, holding).await.map_err(trouble::saving)
    }

    async fn discard(&self, place: &Place, unsaved: UnsavedWork) -> Result<(), DiscardError> {
        self.discard(place, unsaved)
            .await
            .map_err(trouble::discarding)
    }

    async fn discard_copy(&self, repo: &RepoName) -> Result<SharedCopy, DiscardError> {
        self.discard_copy(repo).await.map_err(trouble::discarding)
    }
}
