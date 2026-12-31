use std::path::Path;

use plumage_kernel::{CommitId, PlumeName};

use crate::command::{Call, Git};
use crate::disk::Lock;
use crate::mirror::{Mirror, commit_in, format_of};
use crate::snapshot::paths;
use crate::trouble::{Trouble, at};

#[derive(Debug)]
pub struct Replay<'a> {
    pub git: &'a Git,
    pub lock: &'a Lock,
    pub scratch: &'a Path,
}

impl Replay<'_> {
    pub async fn onto(
        &self,
        mirror: &Mirror<'_>,
        plume: &PlumeName,
        default: &CommitId,
        needed: &CommitId,
        tip: &CommitId,
    ) -> Result<CommitId, Trouble> {
        let Some(fork) = mirror.fork_point(needed, tip).await? else {
            return Err(Trouble::Unrelated(needed.clone(), tip.clone()));
        };
        let folder = self.scratch.join("replay");
        let repo = folder.join(".git");
        at(&folder, std::fs::create_dir_all(&folder))?;
        let init = Call::new(self.lock, ["init", "--quiet", "--template="])
            .arg(format!("--object-format={}", format_of(tip)))
            .arg(&folder);
        self.git.run(init).await?;
        self.git.write_identity(self.lock, &repo).await?;

        let offered_tip = mirror.offer(plume, tip).await?;
        let offered_default = mirror.offer(plume, default).await?;
        let fetch = Call::new(self.lock, ["fetch", "--quiet", "--no-tags"])
            .arg("--no-write-fetch-head")
            .arg(mirror.dir())
            .arg(format!("+{offered_tip}:refs/plumage/tip"))
            .arg(format!("+{offered_default}:refs/plumage/default"))
            .in_repo(&repo);
        self.git.run(fetch).await?;
        self.git
            .run(self.call(
                &repo,
                &folder,
                &["checkout", "--quiet", "--detach", "refs/plumage/tip"],
            ))
            .await?;

        let rebase = self
            .call(
                &repo,
                &folder,
                &["rebase", "--quiet", "--onto", "refs/plumage/default"],
            )
            .arg(fork.as_str());
        let rebased = self.git.ask(rebase).await?;
        if !rebased.success {
            return Err(self.abort(&repo, &folder, rebased.failure()).await?);
        }
        let head = self
            .git
            .run(self.call(&repo, &folder, &["rev-parse", "--verify", "HEAD"]))
            .await?;
        let head = commit_in(head)?;
        let keep = Call::new(self.lock, ["update-ref", "refs/save/replay"])
            .arg(head.as_str())
            .in_repo(&repo);
        self.git.run(keep).await?;
        mirror.receive(&repo, plume).await?;
        Ok(head)
    }

    fn call<'c>(&'c self, repo: &Path, folder: &Path, args: &[&str]) -> Call<'c> {
        Call::new(self.lock, args)
            .in_repo(repo)
            .on_files(folder)
            .leaving_pointers()
    }

    async fn abort(
        &self,
        repo: &Path,
        folder: &Path,
        failure: Trouble,
    ) -> Result<Trouble, Trouble> {
        let unmerged = self.call(
            repo,
            folder,
            &[
                "diff",
                "--name-only",
                "--diff-filter=U",
                "--ignore-submodules=all",
                "-z",
            ],
        );
        let conflicts = paths(&self.git.run(unmerged).await?.output);
        self.git
            .run(self.call(repo, folder, &["rebase", "--abort"]))
            .await?;
        Ok(if conflicts.is_empty() {
            failure
        } else {
            Trouble::Conflicted(conflicts)
        })
    }
}
