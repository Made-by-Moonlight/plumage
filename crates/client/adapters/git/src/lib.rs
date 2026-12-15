mod checkout;
mod command;
mod disk;
mod mirror;
mod record;
mod snapshot;
mod steps;
#[cfg(test)]
mod tests;
mod trouble;
mod untrusted;

use std::io;
use std::path::{Path, PathBuf, absolute};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use plumage_client_app::{
    DeleteBranchError, Leftovers, Place, PrepareError, Prepared, PublishError, Published,
    RepoSource, ResumeError, Resumed, ReviewError, SaveError, StartFrom, WorkOrder, Workspaces,
};
use plumage_kernel::{BranchName, CommitId, ItemName, PlumeName, RepoName};

use checkout::{Checkout, Purpose};
use command::Git;
use disk::Lock;
use mirror::{Mirror, format_of};
use record::{Held, Record};
use snapshot::{Snapshot, Taken};
use steps::Steps;
use trouble::{Trouble, at};
use untrusted::{Found, View};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Identity {
    pub name: String,
    pub email: String,
}

impl Default for Identity {
    fn default() -> Self {
        Self {
            name: "Plumage".to_owned(),
            email: "plumage@localhost".to_owned(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    pub network: Duration,
    pub local: Duration,
    pub lock: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            network: Duration::from_mins(5),
            local: Duration::from_mins(10),
            lock: Duration::from_mins(15),
        }
    }
}

#[derive(Debug, Clone)]
pub struct GitWorkspaces {
    root: PathBuf,
    git: Git,
}

#[derive(Debug)]
struct Desk {
    lock: Lock,
    tree: PathBuf,
    record: PathBuf,
    scratch: PathBuf,
    kept: PathBuf,
}

const SCRATCH: &str = "scratch-";

impl GitWorkspaces {
    pub fn new(root: &Path, identity: Identity, limits: Limits) -> io::Result<Self> {
        Ok(Self {
            root: absolute(root)?,
            git: Git {
                identity,
                limits,
                steps: Steps::default(),
            },
        })
    }

    async fn desk(&self, area: &str, plume: &PlumeName, repo: &RepoName) -> Result<Desk, Trouble> {
        static COUNT: AtomicU64 = AtomicU64::new(0);
        let folder = self
            .root
            .join(area)
            .join(plume.as_str())
            .join(disk::folder_name(repo.as_str()));
        let lock = Lock::take(&folder, "lock", self.git.limits.lock).await?;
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
            tree: folder.join("tree"),
            record: folder.join("record.json"),
            kept: folder.join("kept"),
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
        .take()
        .await
    }

    async fn set_aside(&self, desk: &Desk, leftovers: &[Leftovers]) -> Result<(), Trouble> {
        let Some(place) = leftovers.last().and_then(|last| last.kept.as_ref()) else {
            return Ok(());
        };
        if disk::exists(place)? || !disk::exists(&desk.tree)? {
            return Ok(());
        }
        at(&desk.kept, std::fs::create_dir_all(&desk.kept))?;
        self.git.steps.next().await;
        disk::move_to(&desk.tree, place)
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

    async fn prepare(&self, order: &WorkOrder) -> Result<Prepared, Trouble> {
        let desk = self.desk("plumes", &order.plume, &order.repo.name).await?;
        disk::no_git_running_in(&desk.tree)?;
        let mut record = match Record::load(&desk.record)? {
            Some(record) => record,
            None if disk::exists(&desk.tree)? => {
                return Err(Trouble::Damaged("nothing says whose work it is".to_owned()));
            }
            None => Record::default(),
        };
        let mirror = self.mirror(&order.repo.name).await?;
        let default = mirror
            .refresh(&order.repo.remote)
            .await?
            .ok_or(Trouble::NoDefaultBranch)?;
        let start = self.start_of(&mirror, &order.start, &default).await?;

        if let Some(held) = record.held.take() {
            let taken = self
                .gather(&desk, &mirror, &order.plume, &held)
                .await
                .map_err(|why| Trouble::NotSaved(Box::new(why)))?;
            if held.item != order.item {
                record.leftovers.clear();
            }
            record.leftovers.push(taken.leftovers.unwrap_or(Leftovers {
                item: held.item,
                saved: Vec::new(),
                kept: None,
                dropped: Vec::new(),
            }));
            record.hidden = taken.hidden;
        }
        self.git.steps.next().await;
        record.store(&desk.record)?;
        self.set_aside(&desk, &record.leftovers).await?;

        let branch = BranchName::for_item(&order.item);
        let checkout = Checkout {
            git: &self.git,
            lock: &desk.lock,
            tree: &desk.tree,
            scratch: &desk.scratch,
        };
        checkout
            .renew_repo(&mirror, &order.plume, &start, Purpose::Build(&branch))
            .await?;
        drop(mirror);
        if !record.hidden.is_empty() {
            let overwritten = checkout.overwrites().await?;
            self.note_dropped(&desk, &mut record, &overwritten).await?;
        }
        checkout.match_files().await?;
        let strangers = checkout.strangers().await?;
        self.note_dropped(&desk, &mut record, &strangers).await?;
        self.remove_strangers(&desk, strangers).await?;
        let conflicts = match order.start {
            StartFrom::Saved(_) => checkout.merge(&default).await?,
            StartFrom::DefaultBranch | StartFrom::Commit(_) => Vec::new(),
        };
        let commit = checkout.head().await?;

        record.leftovers.retain(|leftovers| {
            !leftovers.saved.is_empty() || leftovers.kept.is_some() || !leftovers.dropped.is_empty()
        });
        record.hidden.clear();
        record.held = Some(Held {
            item: order.item.clone(),
            start: commit.clone(),
        });
        self.git.steps.next().await;
        record.store(&desk.record)?;
        self.tidy(&desk).await?;
        Ok(Prepared {
            path: desk.tree.clone(),
            branch,
            commit,
            conflicts,
            leftovers: record.leftovers,
        })
    }

    async fn tidy(&self, desk: &Desk) -> Result<(), Trouble> {
        self.git.steps.next().await;
        let scratch = desk.scratch.clone();
        disk::aside(&desk.lock, move || disk::remove(&scratch)).await
    }

    async fn resume(&self, place: &Place, item: &ItemName) -> Result<Resumed, Trouble> {
        let desk = self.desk("plumes", &place.plume, &place.repo).await?;
        let record = Record::load(&desk.record)?.unwrap_or_default();
        if record.held.as_ref().is_none_or(|held| held.item != *item) {
            return Err(Trouble::NotHeld(record.held.map(|held| held.item)));
        }
        let repo = desk.tree.join(".git");
        if !disk::is_folder(&desk.tree)? || !disk::is_folder(&repo)? {
            return Err(Trouble::Damaged("its git folder is gone".to_owned()));
        }
        disk::no_git_running_in(&desk.tree)?;
        self.git.steps.next().await;
        let removed = disk::aside(&desk.lock, move || disk::remove_locks(&repo)).await?;
        self.tidy(&desk).await?;
        Ok(Resumed {
            path: desk.tree.clone(),
            branch: BranchName::for_item(item),
            leftovers: record.leftovers,
            removed_locks: removed,
        })
    }

    async fn save(&self, place: &Place) -> Result<Option<Leftovers>, Trouble> {
        let desk = self.desk("plumes", &place.plume, &place.repo).await?;
        let Some(held) = Record::load(&desk.record)?.and_then(|record| record.held) else {
            self.tidy(&desk).await?;
            return Ok(None);
        };
        disk::no_git_running_in(&desk.tree)?;
        let mirror = self.mirror(&place.repo).await?;
        let taken = self.gather(&desk, &mirror, &place.plume, &held).await?;
        self.tidy(&desk).await?;
        Ok(taken.leftovers.map(|leftovers| Leftovers {
            kept: leftovers.kept.map(|_planned| desk.tree.clone()),
            ..leftovers
        }))
    }

    async fn publish(
        &self,
        plume: &PlumeName,
        repo: &RepoSource,
        item: &ItemName,
    ) -> Result<Published, Trouble> {
        let desk = self.desk("plumes", plume, &repo.name).await?;
        let held = match Record::load(&desk.record)?.and_then(|record| record.held) {
            Some(held) if held.item == *item => held,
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
        mirror.receive(&view.dir, plume).await?;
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

    async fn open_review(
        &self,
        plume: &PlumeName,
        repo: &RepoSource,
        commit: &CommitId,
    ) -> Result<PathBuf, Trouble> {
        let desk = self.desk("reviews", plume, &repo.name).await?;
        self.discard_review(&desk).await?;
        let mirror = self.mirror(&repo.name).await?;
        if mirror.resolve(commit.as_str()).await?.is_none() {
            mirror.refresh(&repo.remote).await?;
        }
        if mirror.resolve(commit.as_str()).await?.as_ref() != Some(commit) {
            return Err(Trouble::UnknownCommit(commit.clone()));
        }
        let checkout = Checkout {
            git: &self.git,
            lock: &desk.lock,
            tree: &desk.tree,
            scratch: &desk.scratch,
        };
        checkout
            .renew_repo(&mirror, plume, commit, Purpose::Review)
            .await?;
        drop(mirror);
        checkout.match_files().await?;
        self.tidy(&desk).await?;
        Ok(desk.tree)
    }

    async fn discard_review(&self, desk: &Desk) -> Result<(), Trouble> {
        disk::no_git_running_in(&desk.tree)?;
        self.git.steps.next().await;
        if disk::exists(&desk.tree)? {
            disk::move_to(&desk.tree, &desk.scratch.join("thrown-away"))?;
        }
        Ok(())
    }

    async fn close_review(&self, place: &Place) -> Result<(), Trouble> {
        let desk = self.desk("reviews", &place.plume, &place.repo).await?;
        self.discard_review(&desk).await?;
        self.tidy(&desk).await
    }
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
    async fn prepare(&self, order: &WorkOrder) -> Result<Prepared, PrepareError> {
        self.prepare(order).await.map_err(trouble::preparing)
    }

    async fn resume(&self, place: &Place, item: &ItemName) -> Result<Resumed, ResumeError> {
        self.resume(place, item).await.map_err(trouble::resuming)
    }

    async fn save(&self, place: &Place) -> Result<Option<Leftovers>, SaveError> {
        self.save(place).await.map_err(trouble::saving)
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

    async fn open_review(
        &self,
        plume: &PlumeName,
        repo: &RepoSource,
        commit: &CommitId,
    ) -> Result<PathBuf, ReviewError> {
        self.open_review(plume, repo, commit)
            .await
            .map_err(trouble::reviewing)
    }

    async fn close_review(&self, place: &Place) -> Result<(), ReviewError> {
        self.close_review(place).await.map_err(trouble::reviewing)
    }
}
