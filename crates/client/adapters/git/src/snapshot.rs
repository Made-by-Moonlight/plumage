use std::collections::BTreeMap;
use std::ffi::OsString;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};

use plumage_client_app::{Leftovers, Reach, SavedKind, SavedWork, Submitted};
use plumage_kernel::{BranchName, CommitId, Line, PlumeName};

use crate::command::Git;
use crate::disk::{self, Lock};
use crate::mirror::{Mirror, commit_in};
use crate::record::Held;
use crate::trouble::{Broken, Trouble, at};
use crate::untrusted::{Found, View};

const LINK_TO_REPO: &str = "160000";
const SHORT_COMMIT: usize = 12;

#[derive(Debug)]
pub struct Snapshot<'a> {
    pub git: &'a Git,
    pub lock: &'a Lock,
    pub mirror: &'a Mirror<'a>,
    pub plume: &'a PlumeName,
    pub held: &'a Held,
    pub tree: &'a Path,
    pub scratch: &'a Path,
    pub keep_in: &'a Path,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaveMode {
    Unfinished,
    Vacate,
}

#[derive(Debug)]
struct Captured<'a> {
    view: View<'a>,
    found: Found,
    holds_repos: bool,
    hidden: Vec<PathBuf>,
    work: CommitId,
    merge_open: bool,
    matched: Option<CommitId>,
}

#[derive(Debug, Default)]
pub struct Taken {
    pub work: Option<CommitId>,
    pub leftovers: Option<Leftovers>,
    pub hidden: Vec<PathBuf>,
    pub merge_open: bool,
    pub matched_submitted: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Entry {
    mode: String,
    id: String,
}

type Entries = BTreeMap<Vec<u8>, Entry>;

#[derive(Debug)]
struct Files {
    tree: String,
    holds_repos: bool,
}

pub fn paths(raw: &[u8]) -> Vec<PathBuf> {
    raw.split(|byte| *byte == 0)
        .filter(|path| !path.is_empty())
        .map(|path| PathBuf::from(OsString::from_vec(path.to_vec())))
        .collect()
}

fn entries(raw: &[u8]) -> Option<Entries> {
    let mut chosen: BTreeMap<Vec<u8>, (u8, Entry)> = BTreeMap::new();
    for line in raw.split(|byte| *byte == 0).filter(|line| !line.is_empty()) {
        let tab = line.iter().position(|byte| *byte == b'\t')?;
        let (about, path) = line.split_at_checked(tab)?;
        let path = path.get(1..)?.to_vec();
        let about = String::from_utf8_lossy(about).into_owned();
        let mut words = about.split(' ');
        let (mode, id, stage) = (words.next()?, words.next()?, words.next()?);
        let rank = match stage {
            "0" => 0,
            "2" => 1,
            "3" => 2,
            _ => 3,
        };
        let entry = Entry {
            mode: mode.to_owned(),
            id: id.to_owned(),
        };
        match chosen.get(&path) {
            Some((best, _)) if *best <= rank => {}
            Some(_) | None => {
                chosen.insert(path, (rank, entry));
            }
        }
    }
    Some(
        chosen
            .into_iter()
            .map(|(path, (_rank, entry))| (path, entry))
            .collect(),
    )
}

fn index_lines<'e>(entries: impl Iterator<Item = (&'e Vec<u8>, &'e Entry)>) -> Vec<u8> {
    let mut lines = Vec::new();
    for (path, entry) in entries {
        lines.extend_from_slice(format!("{} {}\t", entry.mode, entry.id).as_bytes());
        lines.extend_from_slice(path);
        lines.push(0);
    }
    lines
}

impl<'a> Snapshot<'a> {
    pub async fn submit(&self, subject: Option<&Line>) -> Result<Submitted, Trouble> {
        let tree = self.tree.to_owned();
        let (found, repos) = disk::aside(self.lock, move || {
            Ok((
                Found::read(&tree.join(".git"))?,
                disk::folders_holding_repos(&tree)?,
            ))
        })
        .await?;
        let view = View::open(
            self.git,
            self.lock,
            self.tree,
            self.scratch,
            self.mirror,
            &self.held.start,
        )
        .await?;

        let head = found
            .head
            .clone()
            .unwrap_or_else(|| self.held.start.clone());
        if view.commit(&head).await?.is_none() {
            return Err(Trouble::Damaged(format!("{head} is not a commit")));
        }
        let indexed = self.indexed(&view, &head).await?;
        let merge_open = !found.unfinished.is_empty() || self.has_conflicts(&view).await?;
        if merge_open {
            return Ok(Submitted {
                merge_open: true,
                ..Submitted::default()
            });
        }
        let files = self.files(&view, &indexed, &repos).await?;
        let (tree, date) = self.about(&view, &head).await?;
        let commit = if files.tree == tree {
            head
        } else if let Some(subject) = subject {
            self.submitted_work(&view, &head, &files.tree, &date, subject)
                .await?
        } else {
            return Ok(Submitted {
                uncommitted: self.changed_between(&view, &tree, &files.tree).await?,
                ..Submitted::default()
            });
        };
        view.offer(&commit).await?;
        view.hand_over(self.mirror, self.plume).await?;
        if !self.mirror.is_on_remote(&commit).await? {
            self.mirror.keep_submitted(&commit).await?;
        }
        Ok(Submitted {
            commit: Some(commit),
            ..Submitted::default()
        })
    }

    async fn capture(&self) -> Result<Captured<'a>, Trouble> {
        let tree = self.tree.to_owned();
        let (found, repos) = disk::aside(self.lock, move || {
            Ok((
                Found::read(&tree.join(".git"))?,
                disk::folders_holding_repos(&tree)?,
            ))
        })
        .await?;
        let view = View::open(
            self.git,
            self.lock,
            self.tree,
            self.scratch,
            self.mirror,
            &self.held.start,
        )
        .await?;

        let head = found
            .head
            .clone()
            .unwrap_or_else(|| self.held.start.clone());
        if view.commit(&head).await?.is_none() {
            return Err(Trouble::Damaged(format!("{head} is not a commit")));
        }
        let indexed = self.indexed(&view, &head).await?;
        let merge_open = !found.unfinished.is_empty() || self.has_conflicts(&view).await?;
        let staged = self.staged(&view, &indexed).await?;
        let files = self.files(&view, &indexed, &repos).await?;
        let hidden = self.hidden(&view).await?;
        let matched = self
            .matches_submitted(&view, &head, &files.tree, merge_open)
            .await?;
        let work = match &matched {
            Some(commit) => commit.clone(),
            None => {
                self.work(&view, &head, &staged, &files.tree, merge_open)
                    .await?
            }
        };
        Ok(Captured {
            view,
            found,
            holds_repos: files.holds_repos,
            hidden,
            work,
            merge_open,
            matched,
        })
    }

    pub async fn reach(&self, default: Option<&CommitId>) -> Result<Reach, Trouble> {
        let captured = self.capture().await?;
        let Some(default) = default else {
            return Ok(Reach::default());
        };
        let tip = default.clone();
        let (view, work) = (&captured.view, &captured.work);
        let joint = view.call(&["merge-base", default.as_str(), work.as_str()]);
        let joint = self.git.ask(joint).await?;
        let base = if joint.success {
            commit_in(joint)?
        } else {
            self.held.start.clone()
        };
        let own = self
            .changed_between(view, base.as_str(), work.as_str())
            .await?;
        let main = self
            .changed_between(view, base.as_str(), default.as_str())
            .await?;
        Ok(Reach {
            own,
            main,
            default: Some(tip),
        })
    }

    async fn changed_between(
        &self,
        view: &View<'a>,
        from: &str,
        to: &str,
    ) -> Result<Vec<String>, Trouble> {
        let listed = view
            .call(&[
                "diff",
                "--name-only",
                "--no-renames",
                "--no-ext-diff",
                "--ignore-submodules=none",
                "-z",
            ])
            .arg(from)
            .arg(to);
        let listed = self.git.run(listed).await?;
        let mut files: Vec<String> = paths(&listed.output)
            .iter()
            .map(|path| path.to_string_lossy().into_owned())
            .collect();
        files.sort();
        Ok(files)
    }

    pub async fn take(&self, mode: SaveMode) -> Result<Taken, Trouble> {
        let Captured {
            view,
            found,
            holds_repos,
            hidden,
            work,
            merge_open,
            matched,
        } = self.capture().await?;
        let mut wanted = vec![(work.clone(), SavedKind::Work)];
        wanted.extend(self.others(&view, found).await?);
        for (commit, _kind) in &wanted {
            view.offer(commit).await?;
        }
        view.hand_over(self.mirror, self.plume).await?;

        let mut saved = Vec::new();
        for (commit, kind) in wanted {
            if let Some(branch) = self.keep(&commit, mode).await? {
                saved.push(SavedWork {
                    branch,
                    commit,
                    kind,
                });
            }
        }
        let kept = if holds_repos {
            Some(self.free_place()?)
        } else {
            None
        };
        let matched_submitted = matched.is_some() && saved.is_empty() && kept.is_none();
        let leftovers = (!saved.is_empty() || kept.is_some()).then(|| Leftovers {
            item: self.held.item.clone(),
            saved,
            kept,
            dropped: Vec::new(),
        });
        Ok(Taken {
            work: Some(work),
            leftovers,
            hidden,
            merge_open,
            matched_submitted,
        })
    }

    fn free_place(&self) -> Result<PathBuf, Trouble> {
        let mut number = 1_u32;
        loop {
            let place = self.keep_in.join(format!("{}-{number}", self.held.item));
            if !disk::exists(&place)? {
                return Ok(place);
            }
            number += 1;
        }
    }

    async fn indexed(&self, view: &View<'a>, head: &CommitId) -> Result<Entries, Trouble> {
        let index = view.dir.join("their.index");
        if let Some(content) = disk::read_plain(&self.tree.join(".git").join("index"))? {
            at(&index, std::fs::write(&index, content))?;
        } else {
            self.git
                .run(view.call(&["read-tree", head.as_str()]).with_index(&index))
                .await?;
        }
        let listed = self
            .git
            .ask(view.call(&["ls-files", "--stage", "-z"]).with_index(&index))
            .await?;
        if !listed.success {
            return Err(Trouble::Damaged(format!("its index: {}", listed.errors)));
        }
        match entries(&listed.output) {
            Some(entries) => Ok(entries),
            None => Err(listed.strange()),
        }
    }

    async fn known_index(&self, view: &View<'a>, index: &Path) -> Result<Option<Entries>, Trouble> {
        if !disk::copy_with_its_time(&disk::index_beside(self.tree), index)? {
            return Ok(None);
        }
        let listed = self
            .git
            .ask(view.call(&["ls-files", "--stage", "-z"]).with_index(index))
            .await?;
        let known = listed.success.then(|| entries(&listed.output)).flatten();
        if known.is_none() {
            disk::remove(index)?;
        }
        Ok(known)
    }

    async fn has_conflicts(&self, view: &View<'a>) -> Result<bool, Trouble> {
        let unmerged = view
            .call(&["ls-files", "--unmerged", "-z"])
            .with_index(&view.dir.join("their.index"));
        Ok(!self.git.run(unmerged).await?.output.is_empty())
    }

    async fn fill(&self, view: &View<'a>, index: &Path, lines: Vec<u8>) -> Result<(), Trouble> {
        let fill = view
            .call(&["update-index", "-z", "--index-info"])
            .with_index(index)
            .fed(lines);
        self.git.run(fill).await.map(|_filled| ())
    }

    async fn tree_of(&self, view: &View<'a>, index: &Path) -> Result<String, Trouble> {
        let written = self
            .git
            .run(view.call(&["write-tree"]).with_index(index))
            .await?;
        Ok(written.text())
    }

    async fn staged(&self, view: &View<'a>, indexed: &Entries) -> Result<String, Trouble> {
        let index = view.dir.join("staged.index");
        self.fill(view, &index, index_lines(indexed.iter())).await?;
        self.tree_of(view, &index).await
    }

    async fn files(
        &self,
        view: &View<'a>,
        indexed: &Entries,
        repos: &[PathBuf],
    ) -> Result<Files, Trouble> {
        let index = view.dir.join("files.index");
        let plain = indexed
            .iter()
            .filter(|(_, entry)| entry.mode != LINK_TO_REPO);
        let mut filling = index_lines(plain.clone());
        if let Some(known) = self.known_index(view, &index).await? {
            let gone = Entry {
                mode: "0".to_owned(),
                id: "0".repeat(self.held.start.as_str().len()),
            };
            let absent = known
                .keys()
                .filter(|path| !indexed.contains_key(*path))
                .map(|path| (path, &gone));
            filling = index_lines(
                absent.chain(plain.filter(|(path, entry)| known.get(*path) != Some(*entry))),
            );
        }
        self.fill(view, &index, filling).await?;

        let mut chosen = b".\0".to_vec();
        let mut holds_repos = false;
        for repo in repos {
            let mut inside = repo.as_os_str().as_bytes().to_vec();
            inside.push(b'/');
            let tracked = indexed
                .iter()
                .any(|(path, entry)| entry.mode != LINK_TO_REPO && path.starts_with(&inside));
            if !tracked && self.is_ignored(view, &index, repo).await? {
                continue;
            }
            holds_repos = true;
            if !tracked {
                chosen.extend_from_slice(b":(exclude,literal)");
                chosen.extend_from_slice(repo.as_os_str().as_bytes());
                chosen.push(0);
            }
        }
        let list = view.dir.join("chosen");
        at(&list, std::fs::write(&list, chosen))?;
        let mut from = OsString::from("--pathspec-from-file=");
        from.push(&list);
        let add = view
            .call(&["add", "--all", "--pathspec-file-nul"])
            .arg(from)
            .with_index(&index);
        self.git.run(add).await?;

        let mut links = Vec::new();
        for (path, entry) in indexed {
            let place = self
                .tree
                .join(PathBuf::from(OsString::from_vec(path.clone())));
            if entry.mode == LINK_TO_REPO && disk::is_folder(&place)? {
                links.push((path, entry));
            }
        }
        self.fill(view, &index, index_lines(links.into_iter()))
            .await?;
        Ok(Files {
            tree: self.tree_of(view, &index).await?,
            holds_repos,
        })
    }

    async fn is_ignored(
        &self,
        view: &View<'a>,
        index: &Path,
        path: &Path,
    ) -> Result<bool, Trouble> {
        let check = view
            .call(&["check-ignore", "--quiet", "--no-index", "--"])
            .arg(Path::new(".").join(path))
            .with_index(index);
        Ok(self.git.ask(check).await?.success)
    }

    async fn hidden(&self, view: &View<'a>) -> Result<Vec<PathBuf>, Trouble> {
        let list = view
            .call(&["ls-files", "--others", "--ignored", "--exclude-standard"])
            .arg("--directory")
            .arg("-z")
            .with_index(&view.dir.join("files.index"));
        Ok(paths(&self.git.run(list).await?.output))
    }

    async fn submitted_work(
        &self,
        view: &View<'a>,
        head: &CommitId,
        files: &str,
        date: &str,
        subject: &Line,
    ) -> Result<CommitId, Trouble> {
        let plume = self.plume;
        let message = format!("{subject}\n\nCommitted from the workspace of {plume}.");
        let commit = view
            .call(&["commit-tree", files, "-p", head.as_str(), "-m", &message])
            .dated(date);
        commit_in(self.git.run(commit).await?)
    }

    async fn about(&self, view: &View<'a>, commit: &CommitId) -> Result<(String, String), Trouble> {
        let about = view.call(&["show", "--no-patch", "--format=%T %ct", commit.as_str()]);
        let about = self.git.run(about).await?;
        match about.text().split_once(' ') {
            Some((tree, seconds)) => Ok((tree.to_owned(), format!("@{seconds} +0000"))),
            None => Err(about.strange()),
        }
    }

    async fn matches_submitted(
        &self,
        view: &View<'a>,
        head: &CommitId,
        files: &str,
        merge_open: bool,
    ) -> Result<Option<CommitId>, Trouble> {
        let Some(submitted) = &self.held.submitted else {
            return Ok(None);
        };
        if merge_open {
            return Ok(None);
        }
        let tree_spec = format!("{submitted}^{{tree}}");
        let tree = self
            .git
            .ask(view.call(&["rev-parse", "--verify", "--quiet", &tree_spec]))
            .await?;
        if !tree.success || tree.text() != files {
            return Ok(None);
        }
        let ancestor = self
            .git
            .ask(view.call(&[
                "merge-base",
                "--is-ancestor",
                head.as_str(),
                submitted.as_str(),
            ]))
            .await?;
        Ok(ancestor.success.then(|| submitted.clone()))
    }

    async fn work(
        &self,
        view: &View<'a>,
        head: &CommitId,
        staged: &str,
        files: &str,
        unfinished: bool,
    ) -> Result<CommitId, Trouble> {
        let (tree, date) = self.about(view, head).await?;
        let item = &self.held.item;
        let plume = self.plume;
        let middle = if unfinished {
            "\n\nA merge, rebase or pick was not finished, so files may hold conflict markers."
        } else {
            ""
        };
        let mut tip = head.clone();
        let mut last = tree.as_str();
        for (next, title) in [(staged, "Staged work on"), (files, "Unfinished work on")] {
            let worth_its_own = next == files || staged != files;
            if next == last || !worth_its_own {
                continue;
            }
            let message = format!("{title} {item}\n\nSaved from the workspace of {plume}.{middle}");
            let commit = view
                .call(&["commit-tree", next, "-p", tip.as_str(), "-m", &message])
                .dated(&date);
            tip = commit_in(self.git.run(commit).await?)?;
            last = next;
        }
        Ok(tip)
    }

    async fn others(
        &self,
        view: &View<'a>,
        found: Found,
    ) -> Result<Vec<(CommitId, SavedKind)>, Trouble> {
        let known = self.mirror.tips_from_the_remote().await?;
        let refs = found
            .refs
            .into_iter()
            .filter(|(name, _)| !name.starts_with("refs/remotes/"))
            .map(|(name, id)| (id, SavedKind::Ref(name)));
        let candidates = found
            .unfinished
            .into_iter()
            .map(|id| (id, SavedKind::Unfinished))
            .chain(found.stashes.into_iter().map(|id| (id, SavedKind::Stash)))
            .chain(refs);
        let mut others: Vec<(CommitId, SavedKind)> = Vec::new();
        for (id, kind) in candidates {
            if known.contains(id.as_str()) {
                continue;
            }
            if let Some(commit) = view.commit(&id).await?
                && others.iter().all(|(other, _)| *other != commit)
            {
                others.push((commit, kind));
            }
        }
        Ok(others)
    }

    async fn keep(&self, commit: &CommitId, mode: SaveMode) -> Result<Option<BranchName>, Trouble> {
        if *commit == self.held.start {
            return Ok(None);
        }
        let short: String = commit.as_str().chars().take(SHORT_COMMIT).collect();
        let name = format!("plumage-saved/{}/{}-{short}", self.held.item, self.plume);
        let branch = BranchName::parse(&name)
            .map_err(|_bad| Trouble::Broken(Broken::Unexpected(format!("bad branch {name}"))))?;
        let there = self.mirror.resolve(&format!("refs/heads/{branch}")).await?;
        if there.as_ref() == Some(commit) {
            return Ok(Some(branch));
        }
        let needs_branch = match mode {
            SaveMode::Unfinished => self.mirror.is_unsaved(commit).await?,
            SaveMode::Vacate => self.mirror.is_only_here(commit).await?,
        };
        if !needs_branch {
            return Ok(None);
        }
        self.mirror.keep(&branch, commit).await?;
        Ok(Some(branch))
    }
}

#[cfg(test)]
mod tests {
    use super::{entries, index_lines};

    #[test]
    fn a_conflicted_file_keeps_our_side() {
        let listed = [
            "100644 aa 1\tf",
            "100644 bb 2\tf",
            "100644 cc 3\tf",
            "100755 dd 0\tg\n",
            "",
        ];
        let entries = entries(listed.join("\0").as_bytes()).unwrap();
        let lines = ["100644 bb\tf", "100755 dd\tg\n", ""].join("\0");
        assert_eq!(index_lines(entries.iter()), lines.as_bytes());
    }
}
