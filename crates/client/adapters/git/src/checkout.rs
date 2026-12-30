use std::collections::BTreeSet;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use plumage_client_app::Needed;
use plumage_kernel::{BranchName, CommitId, PlumeName};

use crate::command::{Call, Git};
use crate::disk::{self, Lock};
use crate::large::{
    GIT_LFS, LONGEST_POINTER, LargeFile, Pointer, STORE, Source, settings_for_a_workspace,
};
use crate::mirror::{Mirror, commit_in, format_of};
use crate::snapshot::paths;
use crate::trouble::{Trouble, at};

#[derive(Debug)]
pub struct Checkout<'a> {
    pub git: &'a Git,
    pub lock: &'a Lock,
    pub tree: &'a Path,
    pub scratch: &'a Path,
}

#[derive(Debug, Clone, Copy)]
pub enum Purpose<'a> {
    Build(&'a BranchName, &'a [Needed]),
    Review,
    Idle,
}

impl<'a> Checkout<'a> {
    fn folder(&self) -> PathBuf {
        self.scratch.join("next")
    }

    fn repo(&self) -> PathBuf {
        self.folder().join(".git")
    }

    fn call(&self, args: &[&str]) -> Call<'a> {
        Call::new(self.lock, args)
            .in_repo(&self.repo())
            .on_files(self.tree)
    }

    pub async fn create_repo(
        &self,
        mirror: &Mirror<'_>,
        plume: &PlumeName,
        commit: &CommitId,
        purpose: Purpose<'_>,
    ) -> Result<Option<Vec<LargeFile>>, Trouble> {
        let repo = self.repo();
        let branch = match purpose {
            Purpose::Build(branch, _) => branch.as_str(),
            Purpose::Review => "plumage-review",
            Purpose::Idle => "plumage-idle",
        };
        let init = Call::new(self.lock, ["init", "--quiet", "--template="])
            .arg(format!("--initial-branch={branch}"))
            .arg(format!("--object-format={}", format_of(commit)))
            .arg(self.folder());
        self.git.run(init).await?;
        self.git.write_identity(self.lock, &repo).await?;

        let offered = mirror.offer(plume, commit).await?;
        let fetch = Call::new(self.lock, ["fetch", "--quiet", "--no-tags"])
            .arg("--update-head-ok")
            .arg("--no-write-fetch-head")
            .arg(mirror.dir())
            .in_repo(&repo);
        let fetch = match purpose {
            Purpose::Build(branch, needs) => {
                let mut fetch = fetch
                    .arg(format!("{offered}:refs/heads/{branch}"))
                    .arg("+refs/remotes/origin/*:refs/remotes/origin/*")
                    .arg("+refs/tags/*:refs/tags/*");
                for need in needs {
                    let offered = mirror.offer(plume, &need.commit).await?;
                    fetch = fetch.arg(format!("+{offered}:{}", needed_ref(&need.commit)));
                }
                fetch
            }
            Purpose::Review => fetch
                .arg(format!("{offered}:refs/plumage/review"))
                .arg("+refs/plumage/default*:refs/remotes/origin/default*"),
            Purpose::Idle => fetch
                .arg(format!("{offered}:refs/plumage/idle"))
                .arg("+refs/remotes/origin/*:refs/remotes/origin/*")
                .arg("+refs/tags/*:refs/tags/*"),
        };
        self.git.run(fetch).await?;

        match purpose {
            Purpose::Build(..) => self.follow(mirror, &repo).await?,
            Purpose::Idle => {
                self.follow(mirror, &repo).await?;
                self.detach(commit, &repo).await?;
            }
            Purpose::Review => self.detach(commit, &repo).await?,
        }
        self.share_large_files(mirror, commit, purpose).await
    }

    async fn share_large_files(
        &self,
        mirror: &Mirror<'_>,
        commit: &CommitId,
        purpose: Purpose<'_>,
    ) -> Result<Option<Vec<LargeFile>>, Trouble> {
        let Some(files) = mirror.large_files(commit).await? else {
            return Ok(None);
        };
        let repo = self.repo();
        let default = mirror.default_tip().await?;
        let (others, source) = match purpose {
            Purpose::Build(_, needs) => (
                needs
                    .iter()
                    .map(|need| &need.commit)
                    .chain(&default)
                    .collect(),
                Source::Mirror(mirror.dir()),
            ),
            Purpose::Idle => (default.iter().collect(), Source::Mirror(mirror.dir())),
            Purpose::Review => (Vec::new(), Source::Nowhere),
        };
        mirror.share_large_files(&files, &others, &repo).await?;
        if let Some(program) = self.git.logins.programs.find(GIT_LFS) {
            let settings = settings_for_a_workspace(&program, source);
            disk::append(&repo.join("config"), settings.as_bytes())?;
        }
        Ok(Some(files))
    }

    async fn follow(&self, mirror: &Mirror<'_>, repo: &Path) -> Result<(), Trouble> {
        for (key, value) in [
            ("remote.origin.url", mirror.dir().as_os_str()),
            (
                "remote.origin.fetch",
                "+refs/remotes/origin/*:refs/remotes/origin/*".as_ref(),
            ),
        ] {
            let set = Call::new(self.lock, ["config", key])
                .arg(value)
                .in_repo(repo);
            self.git.run(set).await?;
        }
        Ok(())
    }

    async fn detach(&self, commit: &CommitId, repo: &Path) -> Result<(), Trouble> {
        let detach = Call::new(self.lock, ["update-ref", "--no-deref", "HEAD"])
            .arg(commit.as_str())
            .in_repo(repo);
        self.git.run(detach).await.map(|_detached| ())
    }

    pub async fn take_out_old_repo(&self) -> Result<(), Trouble> {
        at(self.tree, std::fs::create_dir_all(self.tree))?;
        let current = self.tree.join(".git");
        self.git.steps.next().await;
        if disk::exists(&current)? {
            disk::move_entry(&current, &self.scratch.join("old"))?;
        }
        Ok(())
    }

    pub async fn put_in_repo(&self) -> Result<(), Trouble> {
        self.git.steps.next().await;
        let known = disk::index_beside(self.tree);
        disk::remove(&known)?;
        if disk::exists(&self.repo().join(STORE))? {
            disk::copy_with_its_time(&self.repo().join("index"), &known)?;
        }
        let current = self.tree.join(".git");
        if disk::exists(&current)? {
            disk::move_entry(&current, &self.scratch.join("stray"))?;
        }
        disk::move_to(&self.repo(), &current)
    }

    pub async fn overwrites(&self) -> Result<Vec<PathBuf>, Trouble> {
        let listed = self.call(&["ls-tree", "-r", "--name-only", "-z", "HEAD"]);
        let mut present = Vec::new();
        for path in paths(&self.git.run(listed).await?.output) {
            if disk::exists(&self.tree.join(&path))? {
                present.push(path);
            }
        }
        Ok(present)
    }

    pub async fn match_files(&self, large: Option<Vec<LargeFile>>) -> Result<(), Trouble> {
        let index = self.repo().join("index");
        let is_known =
            large.is_some() && disk::copy_with_its_time(&disk::index_beside(self.tree), &index)?;
        let mut is_read = false;
        if is_known {
            let read = self.call(&["read-tree", "--reset", "HEAD"]);
            is_read = self.git.ask(read).await?.success;
        }
        if !is_read {
            disk::remove(&index)?;
            self.git.run(self.call(&["read-tree", "HEAD"])).await?;
        }
        let refresh = self.call(&["update-index", "-q", "--refresh"]);
        self.git.ask(refresh).await?;
        self.git
            .run(
                self.call(&["reset", "--quiet", "--hard"])
                    .leaving_pointers(),
            )
            .await?;
        match large {
            Some(large) if !large.is_empty() => self.put_large_files(large).await,
            Some(_) | None => Ok(()),
        }
    }

    async fn put_large_files(&self, large: Vec<LargeFile>) -> Result<(), Trouble> {
        let tree = self.tree.to_owned();
        let (large, unmeasured) = disk::aside(self.lock, move || {
            let mut unmeasured = Vec::new();
            for file in &large {
                let path = tree.join(&file.path);
                let text = disk::read_if_short(&path, LONGEST_POINTER)?;
                if text.and_then(|text| Pointer::parse(&text)).as_ref() == Some(&file.pointer) {
                    disk::remove(&path)?;
                    disk::copy_large(&file.kept, &path, file.executable)?;
                    unmeasured.extend(file.index_line());
                }
            }
            Ok((large, unmeasured))
        })
        .await?;
        let forget_sizes = self
            .call(&["update-index", "-z", "--index-info"])
            .fed(unmeasured);
        self.git.run(forget_sizes).await?;
        let refresh = self.call(&["update-index", "-q", "--refresh"]);
        self.git.ask(refresh).await?;
        let differing = self.call(&["diff-files", "--name-only", "--ignore-submodules", "-z"]);
        let differing: BTreeSet<PathBuf> = paths(&self.git.run(differing).await?.output)
            .into_iter()
            .collect();
        let differing: Vec<LargeFile> = large
            .into_iter()
            .filter(|file| differing.contains(&file.path))
            .collect();
        let broken = disk::aside(self.lock, move || {
            let mut broken = None;
            for file in differing {
                if !disk::holds(&file.kept, &file.pointer.object)? {
                    disk::remove(&file.kept)?;
                    broken = Some(file.path);
                }
            }
            Ok(broken)
        })
        .await?;
        let Some(broken) = broken else {
            return Ok(());
        };
        Err(Trouble::LargeFiles(format!(
            "this machine's copy of {} was not what was pushed, so it was thrown away; it is \
             fetched again on the next try",
            broken.display()
        )))
    }

    pub async fn strangers(&self) -> Result<Vec<PathBuf>, Trouble> {
        let rules = self.scratch.join("rules");
        at(&rules, std::fs::create_dir_all(&rules))?;
        let files = self
            .git
            .run(self.call(&["ls-files", "-z", "--", ":(glob)**/.gitignore"]))
            .await?;
        let mut prefix = rules.clone().into_os_string();
        prefix.push("/");
        let mut into = std::ffi::OsString::from("--prefix=");
        into.push(prefix);
        let copy = self
            .call(&["checkout-index", "--force", "-z", "--stdin"])
            .arg(into)
            .fed(files.output);
        self.git.run(copy).await?;

        let others = self.call(&["ls-files", "--others", "--directory", "-z"]);
        let mut level = paths(&self.git.run(others).await?.output);
        let mut seen = Vec::new();
        let mut kept = BTreeSet::new();
        while !level.is_empty() {
            let mut folders = BTreeSet::new();
            for path in &level {
                if disk::is_folder(&self.tree.join(path))? {
                    let twin = rules.join(path);
                    at(&twin, std::fs::create_dir_all(&twin))?;
                    folders.insert(path.clone());
                }
            }
            let ignored = self.ignored(&rules, &level).await?;
            let mut next = Vec::new();
            for path in level {
                if ignored.contains(&path) {
                    kept.insert(path);
                    continue;
                }
                if folders.contains(&path) {
                    for entry in disk::entries(&self.tree.join(&path))? {
                        next.push(path.join(entry.file_name()));
                    }
                }
                seen.push(path);
            }
            level = next;
        }
        let tree = self.tree.to_owned();
        let repos = disk::aside(self.lock, move || disk::folders_holding_repos(&tree)).await?;
        for repo in repos {
            if !repo.ancestors().any(|above| kept.contains(above)) {
                seen.push(repo.join(".git"));
            }
        }
        let holds_kept: BTreeSet<&Path> = kept.iter().flat_map(|path| path.ancestors()).collect();
        let mut doomed: BTreeSet<PathBuf> = BTreeSet::new();
        for path in seen {
            let covered = path.ancestors().any(|above| doomed.contains(above));
            if !covered && !holds_kept.contains(path.as_path()) {
                doomed.insert(path);
            }
        }
        Ok(doomed.into_iter().collect())
    }

    async fn ignored(
        &self,
        rules: &Path,
        candidates: &[PathBuf],
    ) -> Result<BTreeSet<PathBuf>, Trouble> {
        let mut input = Vec::new();
        for path in candidates {
            input.extend_from_slice(b"./");
            input.extend_from_slice(path.as_os_str().as_bytes());
            input.push(0);
        }
        let check = Call::new(self.lock, ["check-ignore", "--no-index", "-z", "--stdin"])
            .in_repo(&self.repo())
            .on_files(rules)
            .fed(input);
        let answer = self.git.ask(check).await?;
        if !answer.success && answer.code != Some(1) {
            return Err(answer.failure());
        }
        Ok(paths(&answer.output)
            .into_iter()
            .map(|path| path.components().skip(1).collect())
            .collect())
    }

    pub async fn has(&self, other: &CommitId) -> Result<bool, Trouble> {
        let ancestor = self.call(&["merge-base", "--is-ancestor", other.as_str(), "HEAD"]);
        let ancestor = self.git.ask(ancestor).await?;
        match ancestor.code {
            Some(0) => return Ok(true),
            Some(1) => {}
            Some(_) | None => return Err(ancestor.failure()),
        }
        let merged = self.call(&["merge-tree", "--write-tree", "--no-messages", "HEAD"]);
        let merged = self.git.ask(merged.arg(other.as_str())).await?;
        if !merged.success {
            return Ok(false);
        }
        let ours = self.call(&["rev-parse", "--verify", "HEAD^{tree}"]);
        let ours = self.git.run(ours).await?;
        Ok(merged.text().lines().next() == ours.text().lines().next())
    }

    pub async fn merge(&self, other: &CommitId, message: &str) -> Result<Vec<PathBuf>, Trouble> {
        let merge = self
            .call(&["merge", "--quiet", "--no-edit", "--no-stat", "-m"])
            .arg(message)
            .arg(other.as_str());
        let merged = self.git.ask(merge).await?;
        if merged.success {
            return Ok(Vec::new());
        }
        let unmerged = self.call(&[
            "diff",
            "--name-only",
            "--diff-filter=U",
            "--ignore-submodules=all",
            "-z",
        ]);
        let conflicts = paths(&self.git.run(unmerged).await?.output);
        if conflicts.is_empty() {
            Err(merged.failure())
        } else {
            Ok(conflicts)
        }
    }

    pub async fn head(&self) -> Result<CommitId, Trouble> {
        let head = self
            .git
            .run(self.call(&["rev-parse", "--verify", "HEAD"]))
            .await?;
        commit_in(head)
    }
}

fn needed_ref(commit: &CommitId) -> String {
    format!("refs/remotes/needed/{commit}")
}
