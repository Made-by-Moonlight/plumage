use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use plumage_client_app::RemoteAddress;
use plumage_kernel::{BranchName, CommitId, PlumeName, RepoName};

use crate::command::{Answer, Call, Git, REMOTE};
use crate::disk::{self, Lock};
use crate::large::STORE;
use crate::trouble::{Trouble, at};

const REMOTE_BRANCHES: &str = "refs/remotes/origin";
pub const DEFAULT_BRANCH: &str = "refs/plumage/default";
const INCOMING: &str = "refs/plumage/incoming";
const PUBLISHED: &str = "refs/plumage/published";
const SUBMITTED: &str = "refs/plumage/submitted";
const PUSHED: &str = "refs/plumage/pushed";
const SHA1_LENGTH: usize = 40;

#[derive(Debug)]
pub struct Mirror<'a> {
    pub git: &'a Git,
    dir: PathBuf,
    doomed: PathBuf,
    pub lock: Lock,
}

#[derive(Debug)]
enum Push {
    Create(CommitId),
    Replace(CommitId, Option<CommitId>),
    Delete(CommitId),
}

pub fn format_of(commit: &CommitId) -> &'static str {
    if commit.as_str().len() == SHA1_LENGTH {
        "sha1"
    } else {
        "sha256"
    }
}

impl<'a> Mirror<'a> {
    pub async fn open(git: &'a Git, root: &Path, repo: &RepoName) -> Result<Self, Trouble> {
        let folder = root.join("mirrors");
        let name = disk::folder_name(repo.as_str());
        let lock = Lock::take(&folder, &format!("{name}.lock"), git.limits.lock).await?;
        let dir = folder.join(format!("{name}.git"));
        let doomed = folder.join(format!("{name}.doomed"));
        let (stale, leavings) = (dir.clone(), doomed.clone());
        disk::aside(&lock, move || {
            disk::remove(&leavings)?;
            disk::remove_locks(&stale)?;
            disk::remove_unfinished_packs(&stale)
        })
        .await?;
        Ok(Self {
            git,
            dir,
            doomed,
            lock,
        })
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn call<'c>(&'c self, args: &[&str]) -> Call<'c> {
        Call::new(&self.lock, args)
            .in_repo(&self.dir)
            .configured("core.fsync", "all")
    }

    pub async fn holds_saved_work(&self) -> Result<bool, Trouble> {
        if !disk::exists(&self.dir.join("plumage-ready"))? {
            return Ok(false);
        }
        let saved = self.call(&["for-each-ref", "--count=1", "refs/heads"]);
        if !self.git.run(saved).await?.output.is_empty() {
            return Ok(true);
        }
        let submitted = self.call(&[
            "rev-list",
            "--max-count=1",
            &format!("--glob={SUBMITTED}/*"),
            "--not",
            "--remotes",
            "--tags",
        ]);
        Ok(!self.git.run(submitted).await?.output.is_empty())
    }

    pub async fn discard(self) -> Result<(), Trouble> {
        if !disk::exists(&self.dir)? {
            return Ok(());
        }
        self.git.steps.next().await;
        disk::move_to(&self.dir, &self.doomed)?;
        self.git.steps.next().await;
        disk::aside(&self.lock, move || disk::remove(&self.doomed)).await
    }

    pub async fn create(&self, format: &str) -> Result<(), Trouble> {
        let finished = self.dir.join("plumage-ready");
        if disk::exists(&finished)? {
            return Ok(());
        }
        at(&self.dir, std::fs::create_dir_all(&self.dir))?;
        let init = Call::new(&self.lock, ["init", "--quiet", "--bare", "--template="])
            .arg("--initial-branch=plumage-mirror")
            .arg(format!("--object-format={format}"))
            .arg(&self.dir);
        self.git.run(init).await?;
        self.git
            .run(self.call(&["config", "receive.hideRefs", "refs/"]))
            .await?;
        self.git.steps.next().await;
        disk::write_safely(&finished, b"")
    }

    pub async fn refresh(&self, remote: &RemoteAddress) -> Result<Option<CommitId>, Trouble> {
        let nowhere = Path::new("/dev/null");
        let heads = Call::new(&self.lock, ["ls-remote", "--symref", REMOTE, "HEAD"])
            .in_repo(nowhere)
            .reaching(remote)
            .briefly();
        let heads = self.git.ask(heads).await?;
        if !heads.success {
            return Err(Trouble::Remote(heads.errors));
        }
        let (branch, tip) = default_branch(&heads)?;
        self.create(tip.as_ref().map_or("sha1", format_of)).await?;
        let known = if disk::exists(&self.dir.join(STORE))? {
            self.default_tip().await?
        } else {
            tip
        };

        let fetch = self
            .call(&["fetch", "--quiet", "--prune", "--no-tags"])
            .arg("--no-write-fetch-head")
            .arg("--no-recurse-submodules")
            .arg(REMOTE)
            .arg(format!("+refs/heads/*:{REMOTE_BRANCHES}/*"))
            .arg("+refs/tags/*:refs/tags/*")
            .reaching(remote);
        let fetched = self.git.ask(fetch).await?;
        if !fetched.success {
            return Err(Trouble::Remote(fetched.errors));
        }
        let Some(branch) = branch else {
            return Ok(None);
        };
        let target = format!("{REMOTE_BRANCHES}/{branch}");
        let tip = self.resolve(&target).await?;
        if tip.is_some() {
            self.git
                .run(self.call(&["symbolic-ref", DEFAULT_BRANCH, &target]))
                .await?;
        }
        if let Some(tip) = tip.as_ref().filter(|tip| known.as_ref() != Some(*tip)) {
            match self.bring_large_files(remote, &[tip]).await {
                Ok(()) | Err(_) => {}
            }
        }
        Ok(tip)
    }

    pub async fn default_tip(&self) -> Result<Option<CommitId>, Trouble> {
        self.resolve(DEFAULT_BRANCH).await
    }

    pub async fn conflicts_with(
        &self,
        tip: &CommitId,
        commit: &CommitId,
    ) -> Result<Option<Vec<PathBuf>>, Trouble> {
        let tried = self
            .git
            .ask(self.call(&[
                "merge-tree",
                "--write-tree",
                "--name-only",
                "--no-messages",
                "--end-of-options",
                tip.as_str(),
                commit.as_str(),
            ]))
            .await?;
        match tried.code {
            Some(0) => Ok(None),
            Some(1) => Ok(Some(
                tried.text().lines().skip(1).map(PathBuf::from).collect(),
            )),
            Some(_) | None => Err(tried.failure()),
        }
    }

    pub async fn only_merges_in(
        &self,
        tip: &CommitId,
        verified: &CommitId,
        head: &CommitId,
    ) -> Result<bool, Trouble> {
        let range = format!("{verified}..{head}");
        let listed = self
            .git
            .ask(self.call(&[
                "rev-list",
                "--first-parent",
                "--parents",
                "--end-of-options",
                &range,
            ]))
            .await?;
        if !listed.success {
            return Err(listed.failure());
        }
        let text = listed.text();
        let mut merges = Vec::new();
        for line in text.lines() {
            let ids: Vec<&str> = line.split_whitespace().collect();
            let [merge, first, second] = ids.as_slice() else {
                return Ok(false);
            };
            let (Ok(merge), Ok(first), Ok(second)) = (
                CommitId::parse(merge),
                CommitId::parse(first),
                CommitId::parse(second),
            ) else {
                return Ok(false);
            };
            merges.push((merge, first, second));
        }
        let Some((_, oldest, _)) = merges.last() else {
            return Ok(false);
        };
        if oldest != verified {
            return Ok(false);
        }
        for (merge, first, second) in &merges {
            if !self.is_ancestor(second, tip).await?
                || !self.is_merge_of(merge, first, second).await?
            {
                return Ok(false);
            }
        }
        Ok(true)
    }

    pub async fn has_same_own_changes(
        &self,
        tip: &CommitId,
        verified: &CommitId,
        head: &CommitId,
    ) -> Result<bool, Trouble> {
        let before = self.own_changes(tip, verified).await?;
        let after = self.own_changes(tip, head).await?;
        Ok(!before.is_empty() && before == after)
    }

    async fn own_changes(&self, tip: &CommitId, commit: &CommitId) -> Result<Vec<String>, Trouble> {
        let range = format!("{tip}...{commit}");
        let diffed = self
            .git
            .ask(self.call(&[
                "diff",
                "--binary",
                "--no-ext-diff",
                "--no-renames",
                "--unified=0",
                "--end-of-options",
                &range,
            ]))
            .await?;
        if !diffed.success {
            return Err(diffed.failure());
        }
        Ok(diffed
            .text()
            .lines()
            .filter(|line| !line.starts_with("index "))
            .map(|line| {
                if line.starts_with("@@") {
                    "@@".to_owned()
                } else {
                    line.to_owned()
                }
            })
            .collect())
    }

    async fn is_merge_of(
        &self,
        merge: &CommitId,
        first: &CommitId,
        second: &CommitId,
    ) -> Result<bool, Trouble> {
        let merged = self
            .git
            .ask(self.call(&[
                "merge-tree",
                "--write-tree",
                "--no-messages",
                "--end-of-options",
                first.as_str(),
                second.as_str(),
            ]))
            .await?;
        if !merged.success {
            return Ok(false);
        }
        let tree = self
            .git
            .ask(self.call(&[
                "rev-parse",
                "--verify",
                "--end-of-options",
                &format!("{merge}^{{tree}}"),
            ]))
            .await?;
        if !tree.success {
            return Err(tree.failure());
        }
        Ok(merged.text().lines().next().map(str::trim) == Some(tree.text().trim()))
    }

    pub async fn changed_files(
        &self,
        tip: &CommitId,
        commit: &CommitId,
    ) -> Result<Vec<PathBuf>, Trouble> {
        let range = format!("{tip}...{commit}");
        let listed = self
            .git
            .ask(self.call(&["diff", "--name-only", "--end-of-options", &range]))
            .await?;
        if !listed.success {
            return Err(listed.failure());
        }
        Ok(listed.text().lines().map(PathBuf::from).collect())
    }

    pub async fn subjects(
        &self,
        tip: &CommitId,
        commit: &CommitId,
    ) -> Result<Vec<String>, Trouble> {
        let range = format!("{tip}..{commit}");
        let listed = self
            .git
            .ask(self.call(&[
                "log",
                "--no-merges",
                "--format=%s",
                "--end-of-options",
                &range,
            ]))
            .await?;
        if !listed.success {
            return Err(listed.failure());
        }
        Ok(listed.text().lines().map(str::to_owned).collect())
    }

    pub async fn text_at(&self, commit: &CommitId, path: &str) -> Result<Option<String>, Trouble> {
        let object = format!("{commit}:{path}");
        let shown = self
            .git
            .ask(self.call(&["cat-file", "blob", "--end-of-options", &object]))
            .await?;
        Ok(shown.success.then(|| shown.text()))
    }

    pub async fn resolve(&self, name: &str) -> Result<Option<CommitId>, Trouble> {
        if !disk::exists(&self.dir.join("plumage-ready"))? {
            return Ok(None);
        }
        let wanted = format!("{name}^{{commit}}");
        let answer = self
            .git
            .ask(self.call(&[
                "rev-parse",
                "--verify",
                "--quiet",
                "--end-of-options",
                &wanted,
            ]))
            .await?;
        if answer.success {
            commit_in(answer).map(Some)
        } else {
            Ok(None)
        }
    }

    pub async fn saved_or_published(
        &self,
        branch: &BranchName,
    ) -> Result<Option<CommitId>, Trouble> {
        let saved = self.resolve(&format!("refs/heads/{branch}")).await?;
        let published = self.resolve(&format!("{REMOTE_BRANCHES}/{branch}")).await?;
        let (Some(here), Some(there)) = (&saved, &published) else {
            return Ok(saved.or(published));
        };
        Ok(if self.is_ancestor(here, there).await? {
            published
        } else {
            saved
        })
    }

    pub async fn is_ancestor(&self, older: &CommitId, newer: &CommitId) -> Result<bool, Trouble> {
        let asked = self
            .git
            .ask(self.call(&[
                "merge-base",
                "--is-ancestor",
                older.as_str(),
                newer.as_str(),
            ]))
            .await?;
        match asked.code {
            Some(0) => Ok(true),
            Some(1) => Ok(false),
            Some(_) | None => Err(asked.failure()),
        }
    }

    pub async fn fork_point(
        &self,
        one: &CommitId,
        other: &CommitId,
    ) -> Result<Option<CommitId>, Trouble> {
        let asked = self
            .git
            .ask(self.call(&["merge-base", one.as_str(), other.as_str()]))
            .await?;
        match asked.code {
            Some(0) => commit_in(asked).map(Some),
            Some(1) => Ok(None),
            Some(_) | None => Err(asked.failure()),
        }
    }

    pub async fn already_has_the_changes_of(
        &self,
        base: &CommitId,
        work: &CommitId,
    ) -> Result<bool, Trouble> {
        let merged = self
            .git
            .ask(
                self.call(&["merge-tree", "--write-tree", "--no-messages"])
                    .arg(base.as_str())
                    .arg(work.as_str()),
            )
            .await?;
        if !merged.success {
            return Ok(false);
        }
        let wanted = format!("{base}^{{tree}}");
        let tree = self
            .git
            .run(self.call(&["rev-parse", "--verify", &wanted]))
            .await?;
        Ok(merged.text().lines().next() == tree.text().lines().next())
    }

    pub async fn on_remote(&self, branch: &BranchName) -> Result<Option<CommitId>, Trouble> {
        self.resolve(&format!("{REMOTE_BRANCHES}/{branch}")).await
    }

    pub async fn tips_from_the_remote(&self) -> Result<BTreeSet<String>, Trouble> {
        let listed = self
            .git
            .run(self.call(&[
                "for-each-ref",
                "--format=%(objectname)",
                "refs/remotes",
                "refs/tags",
                PUBLISHED,
            ]))
            .await?;
        Ok(listed.text().lines().map(str::to_owned).collect())
    }

    pub async fn receive(&self, from: &Path, plume: &PlumeName) -> Result<(), Trouble> {
        let fetch = self
            .call(&["fetch", "--quiet", "--prune", "--no-tags"])
            .arg("--no-write-fetch-head")
            .arg("--no-recurse-submodules")
            .arg(from)
            .arg(format!("+refs/save/*:{INCOMING}/{plume}/*"))
            .configured("fetch.fsckObjects", "true");
        self.git.run(fetch).await.map(|_fetched| ())
    }

    pub async fn offer(&self, plume: &PlumeName, commit: &CommitId) -> Result<String, Trouble> {
        let name = format!("{INCOMING}/{plume}/{commit}");
        self.git
            .run(self.call(&["update-ref", &name, commit.as_str()]))
            .await?;
        Ok(name)
    }

    pub async fn forget(&self, plume: &PlumeName) -> Result<(), Trouble> {
        if !disk::exists(&self.dir.join("plumage-ready"))? {
            return Ok(());
        }
        let offered = format!("{INCOMING}/{plume}");
        let listed = self
            .git
            .run(self.call(&["for-each-ref", "--format=delete %(refname)", &offered]))
            .await?;
        if !listed.output.is_empty() {
            self.git.steps.next().await;
            let deletions = self.call(&["update-ref", "--stdin"]).fed(listed.output);
            self.git.run(deletions).await?;
        }
        for folder in [&self.dir, &self.dir.join("logs")] {
            let named = folder.join(&offered);
            if disk::exists(&named)? {
                self.git.steps.next().await;
                disk::remove(&named)?;
            }
        }
        Ok(())
    }

    pub async fn is_only_here(&self, commit: &CommitId) -> Result<bool, Trouble> {
        let exclude = format!("--exclude={INCOMING}/*");
        let missing = self
            .git
            .run(self.call(&[
                "rev-list",
                "--max-count=1",
                commit.as_str(),
                "--not",
                &exclude,
                "--all",
            ]))
            .await?;
        Ok(!missing.output.is_empty())
    }

    pub async fn is_unsaved(&self, commit: &CommitId) -> Result<bool, Trouble> {
        let incoming = format!("--exclude={INCOMING}/*");
        let submitted = format!("--exclude={SUBMITTED}/*");
        let missing = self
            .git
            .run(self.call(&[
                "rev-list",
                "--max-count=1",
                commit.as_str(),
                "--not",
                &incoming,
                &submitted,
                "--all",
            ]))
            .await?;
        Ok(!missing.output.is_empty())
    }

    pub async fn is_on_remote(&self, commit: &CommitId) -> Result<bool, Trouble> {
        let published = format!("--glob={PUBLISHED}/*");
        let missing = self
            .git
            .run(self.call(&[
                "rev-list",
                "--max-count=1",
                commit.as_str(),
                "--not",
                "--remotes",
                "--tags",
                &published,
            ]))
            .await?;
        Ok(missing.output.is_empty())
    }

    pub async fn keep(&self, branch: &BranchName, commit: &CommitId) -> Result<(), Trouble> {
        let name = format!("refs/heads/{branch}");
        self.git
            .run(self.call(&["update-ref", "--create-reflog", &name, commit.as_str(), ""]))
            .await
            .map(|_updated| ())
    }

    pub async fn keep_submitted(&self, commit: &CommitId) -> Result<(), Trouble> {
        let name = format!("{SUBMITTED}/{commit}");
        self.git
            .run(self.call(&["update-ref", &name, commit.as_str()]))
            .await
            .map(|_updated| ())
    }

    pub async fn publish(
        &self,
        remote: &RemoteAddress,
        branch: &BranchName,
        commit: &CommitId,
    ) -> Result<(), Trouble> {
        self.push(
            remote,
            branch,
            &format!("{commit}:refs/heads/{branch}"),
            &Push::Create(commit.clone()),
        )
        .await?;
        for name in [
            format!("{PUBLISHED}/{commit}"),
            format!("{REMOTE_BRANCHES}/{branch}"),
        ] {
            self.git
                .run(self.call(&["update-ref", &name, commit.as_str()]))
                .await?;
        }
        Ok(())
    }

    pub async fn publish_over(
        &self,
        remote: &RemoteAddress,
        branch: &BranchName,
        commit: &CommitId,
    ) -> Result<(), Trouble> {
        let pushed = format!("{PUSHED}/{branch}");
        let there = self.resolve(&pushed).await?;
        self.push(
            remote,
            branch,
            &format!("{commit}:refs/heads/{branch}"),
            &Push::Replace(commit.clone(), there),
        )
        .await?;
        for name in [
            format!("{PUBLISHED}/{commit}"),
            format!("{REMOTE_BRANCHES}/{branch}"),
            pushed,
        ] {
            self.git
                .run(self.call(&["update-ref", &name, commit.as_str()]))
                .await?;
        }
        Ok(())
    }

    pub async fn delete(
        &self,
        remote: &RemoteAddress,
        branch: &BranchName,
        at: &CommitId,
    ) -> Result<(), Trouble> {
        self.push(
            remote,
            branch,
            &format!(":refs/heads/{branch}"),
            &Push::Delete(at.clone()),
        )
        .await?;
        let name = format!("{REMOTE_BRANCHES}/{branch}");
        self.git
            .run(self.call(&["update-ref", "-d", &name]))
            .await
            .map(|_deleted| ())
    }

    async fn push(
        &self,
        remote: &RemoteAddress,
        branch: &BranchName,
        change: &str,
        push: &Push,
    ) -> Result<(), Trouble> {
        match push {
            Push::Create(commit) | Push::Replace(commit, _) => {
                let known = format!("--glob={PUBLISHED}/*");
                self.push_large_files(remote, commit, &known).await?;
            }
            Push::Delete(_) => {}
        }
        let mut call = self.call(&["push", "--porcelain", "--no-verify", "--no-follow-tags"]);
        match push {
            Push::Delete(at) => {
                call = call.arg(format!("--force-with-lease=refs/heads/{branch}:{at}"));
            }
            Push::Replace(_, there) => {
                let at = there.as_ref().map_or("", CommitId::as_str);
                call = call.arg(format!("--force-with-lease=refs/heads/{branch}:{at}"));
            }
            Push::Create(_) => {}
        }
        let call = call
            .arg("--recurse-submodules=no")
            .arg(REMOTE)
            .arg(change)
            .reaching(remote);
        let answer = self.git.ask(call).await?;
        if answer.success {
            return Ok(());
        }
        Err(refusal(&answer.text(), &answer.errors))
    }
}

pub fn commit_in(answer: Answer) -> Result<CommitId, Trouble> {
    CommitId::parse(&answer.text()).map_err(|_not_a_commit| answer.strange())
}

fn default_branch(heads: &Answer) -> Result<(Option<String>, Option<CommitId>), Trouble> {
    let mut branch = None;
    let mut tip = None;
    for line in heads.text().lines() {
        let Some((value, "HEAD")) = line.split_once('\t') else {
            continue;
        };
        if let Some(name) = value.strip_prefix("ref: refs/heads/") {
            branch = Some(name.to_owned());
        } else if let Ok(commit) = CommitId::parse(value) {
            tip = Some(commit);
        } else {
            return Err(Trouble::Remote(format!("it answered {line:?}")));
        }
    }
    Ok((branch, tip))
}

fn refusal(report: &str, errors: &str) -> Trouble {
    let Some(line) = report.lines().find(|line| line.starts_with('!')) else {
        return Trouble::Remote(errors.to_owned());
    };
    let summary = line.rsplit('\t').next().unwrap_or(line);
    if summary.starts_with("[rejected]") {
        Trouble::RemoteMoved(None)
    } else {
        Trouble::Refused(format!("{summary}\n{errors}").trim().to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::refusal;
    use crate::trouble::Trouble;

    #[test]
    fn tells_a_moved_branch_from_a_refusal_and_a_lost_connection() {
        for moved in ["fetch first", "non-fast-forward", "stale info"] {
            let report = format!("To x\n!\tabc:refs/heads/x\t[rejected] ({moved})\nDone");
            assert!(matches!(refusal(&report, ""), Trouble::RemoteMoved(None)));
        }
        let report = "To x\n!\tabc:refs/heads/x\t[remote rejected] (protected)";
        assert!(matches!(
            refusal(report, "hook said no"),
            Trouble::Refused(why) if why == "[remote rejected] (protected)\nhook said no"
        ));
        assert!(matches!(
            refusal("", "no route"),
            Trouble::Remote(why) if why == "no route"
        ));
    }
}
