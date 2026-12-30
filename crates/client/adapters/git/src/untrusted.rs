use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use plumage_kernel::{CommitId, PlumeName};

use crate::command::{Call, Git, join};
use crate::disk::{self, Lock};
use crate::large::STORE;
use crate::mirror::{Mirror, commit_in, format_of};
use crate::trouble::{Trouble, at};

#[derive(Debug, Default)]
pub struct Found {
    pub head: Option<CommitId>,
    pub refs: BTreeMap<String, CommitId>,
    pub stashes: Vec<CommitId>,
    pub unfinished: Vec<CommitId>,
}

enum Pointer {
    To(CommitId),
    Named(String),
}

const UNFINISHED: [&[&str]; 6] = [
    &["MERGE_HEAD"],
    &["CHERRY_PICK_HEAD"],
    &["REVERT_HEAD"],
    &["REBASE_HEAD"],
    &["rebase-merge", "orig-head"],
    &["rebase-apply", "orig-head"],
];

const PUT_ASIDE: [&[&str]; 4] = [
    &["logs", "refs", "stash"],
    &["MERGE_AUTOSTASH"],
    &["rebase-merge", "autostash"],
    &["rebase-apply", "autostash"],
];

const STASH: &str = "refs/stash";

fn damaged(path: &Path) -> Trouble {
    Trouble::Damaged(format!("{} makes no sense to git", path.display()))
}

fn read_text(path: &Path) -> Result<Option<String>, Trouble> {
    Ok(disk::read_plain(path)?.map(|raw| String::from_utf8_lossy(&raw).into_owned()))
}

fn read_pointer(path: &Path) -> Result<Option<Pointer>, Trouble> {
    let Some(text) = read_text(path)? else {
        return Ok(None);
    };
    let text = text.trim();
    if let Some(name) = text.strip_prefix("ref:") {
        return Ok(Some(Pointer::Named(name.trim().to_owned())));
    }
    match CommitId::parse(text) {
        Ok(commit) => Ok(Some(Pointer::To(commit))),
        Err(_) => Err(damaged(path)),
    }
}

impl Found {
    pub fn read(git_dir: &Path) -> Result<Self, Trouble> {
        if !disk::exists(git_dir)? {
            return Ok(Self::default());
        }
        if !disk::is_folder(git_dir)? {
            return Err(Trouble::Damaged(format!(
                "{} is not a folder",
                git_dir.display()
            )));
        }
        if disk::exists(&git_dir.join("reftable"))? {
            return Err(Trouble::Damaged(
                "its branches are stored in a format this version cannot read".to_owned(),
            ));
        }
        let mut found = Self {
            refs: packed_refs(&git_dir.join("packed-refs"))?,
            ..Self::default()
        };
        found.read_refs(&git_dir.join("refs"), "refs")?;
        found.head = match read_pointer(&git_dir.join("HEAD"))? {
            Some(Pointer::To(commit)) => Some(commit),
            Some(Pointer::Named(name)) => found.refs.get(&name).cloned(),
            None => None,
        };
        for other in disk::entries(&git_dir.join("worktrees"))? {
            if let Some(Pointer::To(commit)) = read_pointer(&other.path().join("HEAD"))? {
                let name = other.file_name().to_string_lossy().into_owned();
                found.refs.insert(format!("worktrees/{name}/HEAD"), commit);
            }
        }
        found.stashes.extend(found.refs.remove(STASH));
        for parts in PUT_ASIDE {
            let path = join(git_dir, parts);
            for line in read_text(&path)?.unwrap_or_default().lines() {
                found
                    .stashes
                    .push(put_aside(line).ok_or_else(|| damaged(&path))?);
            }
        }
        for parts in UNFINISHED {
            let path = join(git_dir, parts);
            for line in read_text(&path)?.unwrap_or_default().lines() {
                let commit = CommitId::parse(line.trim()).map_err(|_bad| damaged(&path))?;
                found.unfinished.push(commit);
            }
        }
        Ok(found)
    }

    fn read_refs(&mut self, folder: &Path, name: &str) -> Result<(), Trouble> {
        if disk::exists(folder)? && !disk::is_folder(folder)? {
            return Err(damaged(folder));
        }
        for entry in disk::entries(folder)? {
            let path = entry.path();
            let Ok(part) = entry.file_name().into_string() else {
                return Err(damaged(&path));
            };
            let name = format!("{name}/{part}");
            if at(&path, entry.file_type())?.is_dir() {
                self.read_refs(&path, &name)?;
            } else if path.extension().is_none_or(|end| end != "lock")
                && let Some(Pointer::To(commit)) = read_pointer(&path)?
            {
                self.refs.insert(name, commit);
            }
        }
        Ok(())
    }
}

fn put_aside(line: &str) -> Option<CommitId> {
    let mut ids = line.split_whitespace().map(CommitId::parse);
    match (ids.next()?, ids.next()) {
        (_, Some(Ok(new))) | (Ok(new), None) => Some(new),
        (Ok(_) | Err(_), _) => None,
    }
}

fn packed_refs(path: &Path) -> Result<BTreeMap<String, CommitId>, Trouble> {
    let mut refs = BTreeMap::new();
    for line in read_text(path)?.unwrap_or_default().lines() {
        if line.starts_with(['#', '^']) {
            continue;
        }
        let (id, name) = line.split_once(' ').ok_or_else(|| damaged(path))?;
        let commit = CommitId::parse(id).map_err(|_bad| damaged(path))?;
        refs.insert(name.to_owned(), commit);
    }
    Ok(refs)
}

#[derive(Debug)]
pub struct View<'a> {
    pub git: &'a Git,
    pub lock: &'a Lock,
    pub tree: &'a Path,
    pub dir: PathBuf,
}

impl<'a> View<'a> {
    pub async fn open(
        git: &'a Git,
        lock: &'a Lock,
        tree: &'a Path,
        scratch: &Path,
        mirror: &Mirror<'_>,
        start: &CommitId,
    ) -> Result<Self, Trouble> {
        let folder = scratch.join("view");
        let init = Call::new(lock, ["init", "--quiet", "--template="])
            .arg("--initial-branch=plumage-view")
            .arg(format!("--object-format={}", format_of(start)))
            .arg(&folder);
        git.run(init).await?;
        let dir = folder.join(".git");
        git.steps.next().await;

        let theirs = tree.join(".git");
        let ours = dir.clone();
        let mut alternates = mirror.dir().join("objects").into_os_string();
        alternates.push("\n");
        disk::aside(lock, move || {
            disk::link_objects(&theirs.join("objects"), &ours.join("objects"))?;
            let info = ours.join("objects").join("info");
            at(&info, std::fs::create_dir_all(&info))?;
            let path = info.join("alternates");
            at(&path, std::fs::write(&path, alternates.as_encoded_bytes()))?;
            for entry in disk::entries(&theirs)? {
                let name = entry.file_name();
                if name.to_string_lossy().starts_with("sharedindex.")
                    && let Some(content) = disk::read_plain(&entry.path())?
                {
                    let path = ours.join(&name);
                    at(&path, std::fs::write(&path, content))?;
                }
            }
            Ok(())
        })
        .await?;
        Ok(Self {
            git,
            lock,
            tree,
            dir,
        })
    }

    pub fn call(&self, args: &[&str]) -> Call<'a> {
        Call::new(self.lock, args)
            .in_repo(&self.dir)
            .on_files(self.tree)
    }

    pub async fn commit(&self, id: &CommitId) -> Result<Option<CommitId>, Trouble> {
        let wanted = format!("{id}^{{commit}}");
        let answer = self
            .git
            .ask(self.call(&["rev-parse", "--verify", "--quiet", &wanted]))
            .await?;
        if answer.success {
            return commit_in(answer).map(Some);
        }
        let exists = self
            .git
            .ask(self.call(&["cat-file", "-e", id.as_str()]))
            .await?;
        if exists.success {
            Ok(None)
        } else {
            Err(Trouble::Damaged(format!("commit {id} is missing")))
        }
    }

    pub async fn hand_over(&self, mirror: &Mirror<'_>, plume: &PlumeName) -> Result<(), Trouble> {
        let stores = [&self.dir, &self.tree.join(".git")].map(|repo| repo.join(STORE));
        mirror.take_in_large_files(stores.to_vec()).await?;
        mirror.receive(&self.dir, plume).await
    }

    pub async fn offer(&self, commit: &CommitId) -> Result<(), Trouble> {
        let name = format!("refs/save/{commit}");
        self.git
            .run(self.call(&["update-ref", &name, commit.as_str()]))
            .await
            .map(|_updated| ())
    }
}

#[cfg(test)]
mod tests {
    use super::Found;
    use crate::trouble::Trouble;
    use plumage_kernel::CommitId;
    use std::fs;
    use tempfile::TempDir;

    fn id(digit: &str) -> CommitId {
        CommitId::parse(&digit.repeat(40)).unwrap()
    }

    #[test]
    fn loose_refs_win_over_packed_ones() {
        let dir = TempDir::new().unwrap();
        let git = dir.path();
        fs::create_dir_all(git.join("refs/heads")).unwrap();
        let packed = format!(
            "# pack-refs with: peeled\n{} refs/heads/a\n{} refs/tags/v1\n^{}\n",
            id("1"),
            id("2"),
            id("3")
        );
        fs::write(git.join("packed-refs"), packed).unwrap();
        fs::write(git.join("refs/heads/a"), format!("{}\n", id("4"))).unwrap();
        fs::write(git.join("refs/heads/a.lock"), "").unwrap();
        fs::write(git.join("HEAD"), "ref: refs/heads/a\n").unwrap();
        let found = Found::read(git).unwrap();
        assert_eq!(found.head, Some(id("4")));
        assert_eq!(found.refs["refs/tags/v1"], id("2"));
        assert_eq!(found.refs.len(), 2);
    }

    #[test]
    fn nothing_is_read_through_a_link_or_guessed() {
        let dir = TempDir::new().unwrap();
        let git = dir.path().join("git");
        fs::create_dir(&git).unwrap();
        fs::write(dir.path().join("outside"), id("1").as_str()).unwrap();
        std::os::unix::fs::symlink(dir.path().join("outside"), git.join("HEAD")).unwrap();
        assert!(matches!(Found::read(&git), Err(Trouble::Damaged(_))));
        fs::remove_file(git.join("HEAD")).unwrap();
        fs::write(git.join("HEAD"), "").unwrap();
        assert!(matches!(Found::read(&git), Err(Trouble::Damaged(_))));
    }
}
