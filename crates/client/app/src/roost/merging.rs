use plumage_client_domain::Guarded;
use plumage_kernel::{BranchName, CommitId, ItemName, RepoName, Verdict};

use super::keeper::{Keeper, Rest};
use super::pulling::{merging, opened};
use super::trouble::Trouble;
use crate::{
    CiState, Duty, Forge as _, MergeError, MergeMethod, Mergeability, OpenPullRequestError,
    PullRequest, RepoSource, RoostPorts, Workspaces as _, full_reason,
};

/// How trying to land a verified pull request ended.
pub(super) enum Landing {
    /// It is on the default branch, at this commit if the forge named it.
    Merged(Option<CommitId>),
    /// Its checks have not finished. Look again soon.
    Waiting,
    /// It changes files its repo guards, so only a person merges it. Look again for their merge.
    Guarded(Vec<String>),
    /// It cannot be merged as it is.
    Blocked(String),
}

impl<P: RoostPorts> Keeper<P> {
    /// Merges the pull request of work that a verifier passed, if it is still green and merges
    /// into the default branch as it is now. Nothing is merged twice: a pull request that is
    /// already merged is found out from the forge.
    pub(super) async fn merge_verified(
        &mut self,
        verification: ItemName,
        repo: RepoName,
    ) -> Result<Rest, Trouble> {
        let verification = self.read(&verification).await?;
        let reviewed = verification
            .result
            .as_ref()
            .and_then(|result| result.final_commit.clone());
        let (Some(work), Some(commit)) = (verification.card.verifies.clone(), reviewed) else {
            self.finished()?;
            return Ok(Rest::No);
        };
        let built = self.read(&work).await?;
        if built.brief.verify.after_merge() {
            self.finished()?;
            return Ok(Rest::No);
        }
        let source = self.source(&repo)?;
        let branch = BranchName::for_item(&work);
        let title = self.pull_title(&source, &built, &commit).await?;
        let pull = match self
            .ports
            .forge()
            .find_or_open(&source, &branch, &title)
            .await
        {
            Ok(pull) => pull,
            Err(OpenPullRequestError::BranchNotPushed(_)) => {
                self.finished()?;
                return Ok(Rest::No);
            }
            Err(error) => return Err(opened(error)),
        };
        if pull.head != commit && !pull.merged && !self.brought_up_to_date(&commit) {
            let why = format!(
                "the branch of {work} is at {} and no longer at {commit}, which was verified",
                pull.head
            );
            return self.not_merged(&work, &why);
        }
        match self.land(&source, &commit, &pull).await? {
            Landing::Merged(_) => {
                self.finished()?;
                Ok(Rest::No)
            }
            Landing::Waiting => Ok(Rest::For(self.ports.pace().pull_poll)),
            Landing::Guarded(files) => {
                self.notice(format!(
                    "{work} is verified but changes guarded files, so it is not merged: {}",
                    files.join(", ")
                ))?;
                self.finished()?;
                Ok(Rest::No)
            }
            Landing::Blocked(why) => self.not_merged(&work, &why),
        }
    }

    pub(super) fn brought_up_to_date(&self, commit: &CommitId) -> bool {
        self.updated.as_ref() == Some(commit)
    }

    fn not_merged(&self, work: &ItemName, why: &str) -> Result<Rest, Trouble> {
        self.notice(format!("{work} is verified but was not merged: {why}"))?;
        self.finished()?;
        Ok(Rest::No)
    }

    pub(super) fn notice(&self, notice: String) -> Result<(), Trouble> {
        self.ledger.change(|record| {
            if !record.notices.contains(&notice) {
                record.notices.push(notice);
            }
        })?;
        Ok(())
    }

    /// Merges the pull request by rebase, or by squash where the repo refuses rebase, once its
    /// exact commit is green and merges cleanly into the default branch, and it changes nothing
    /// its repo guards.
    pub(super) async fn land(
        &mut self,
        repo: &RepoSource,
        verified: &CommitId,
        pull: &PullRequest,
    ) -> Result<Landing, Trouble> {
        if pull.merged {
            return Ok(Landing::Merged(pull.merge_commit.clone()));
        }
        let commit = if self.brought_up_to_date(verified) && pull.head != *verified {
            let only_updated = self
                .ports
                .workspaces()
                .only_brings_in_default(repo, verified, &pull.head)
                .await
                .map_err(merging)?;
            if !only_updated {
                return Ok(Landing::Blocked(format!(
                    "the branch of pull request #{} moved on to {} with more than the default \
                     branch since {verified} was verified",
                    pull.number, pull.head
                )));
            }
            &pull.head
        } else {
            verified
        };
        let changes = self
            .ports
            .workspaces()
            .changes(repo, commit)
            .await
            .map_err(merging)?;
        let rules = changes.rules.unwrap_or_default();
        let files: Vec<String> = changes
            .files
            .iter()
            .map(|file| file.display().to_string())
            .collect();
        let guarded: Vec<String> = Guarded::parse(&rules)
            .among(files.iter().map(String::as_str))
            .into_iter()
            .map(str::to_owned)
            .collect();
        if !guarded.is_empty() {
            return Ok(Landing::Guarded(guarded));
        }
        match self.checks_at(repo, commit).await? {
            CiState::Passed | CiState::Absent => {}
            CiState::Pending | CiState::Unreported => return Ok(Landing::Waiting),
            CiState::Failed => {
                return Ok(Landing::Blocked(format!(
                    "the checks of pull request #{} failed at commit {commit}",
                    pull.number
                )));
            }
        }
        let mergeable = self
            .ports
            .workspaces()
            .mergeability(repo, commit)
            .await
            .map_err(merging)?;
        if let Mergeability::Conflicts(files) = mergeable {
            let files: Vec<String> = files
                .iter()
                .map(|file| file.display().to_string())
                .collect();
            return Ok(Landing::Blocked(format!(
                "pull request #{} conflicts with the default branch in: {}",
                pull.number,
                files.join(", ")
            )));
        }
        self.merge_by_rebase_or_squash(repo, pull, verified, commit)
            .await
    }

    async fn merge_by_rebase_or_squash(
        &mut self,
        repo: &RepoSource,
        pull: &PullRequest,
        verified: &CommitId,
        commit: &CommitId,
    ) -> Result<Landing, Trouble> {
        let mut merged = self
            .ports
            .forge()
            .merge(repo, pull.number, commit, MergeMethod::Rebase)
            .await;
        if matches!(merged, Err(MergeError::MethodNotAllowed)) {
            merged = self
                .ports
                .forge()
                .merge(repo, pull.number, commit, MergeMethod::Squash)
                .await;
        }
        match merged {
            Ok(landed) => Ok(Landing::Merged(Some(landed))),
            Err(MergeError::AlreadyMerged) => {
                let landed = match self
                    .ports
                    .forge()
                    .find_or_open(repo, &pull.branch, "")
                    .await
                {
                    Ok(found) => found.merge_commit,
                    Err(error) => return Err(opened(error)),
                };
                Ok(Landing::Merged(landed))
            }
            Err(MergeError::HeadMoved { now_at }) => Ok(Landing::Blocked(format!(
                "the branch moved on to {now_at} while it was being merged"
            ))),
            Err(MergeError::Conflict) => Ok(Landing::Blocked(format!(
                "pull request #{} conflicts with the default branch",
                pull.number
            ))),
            Err(MergeError::MethodNotAllowed) => Ok(Landing::Blocked(
                "the repo allows neither rebase nor squash merges, or does not yet allow this \
                 merge"
                    .to_owned(),
            )),
            Err(MergeError::Behind) => {
                self.updated = Some(verified.clone());
                Ok(Landing::Waiting)
            }
            Err(MergeError::Computing) => Ok(Landing::Waiting),
            Err(MergeError::NotClean { state }) => Ok(Landing::Blocked(format!(
                "pull request #{} is not clean: {state}",
                pull.number
            ))),
            Err(MergeError::ForgeUnreachable(why)) => Err(Trouble::Remote(why)),
            Err(error @ MergeError::Unavailable(_)) => Err(Trouble::Checks(full_reason(&error))),
        }
    }

    /// Merges what a verifier passed, once, and forgets what it failed.
    pub(super) fn after_verdict(
        &self,
        verification: ItemName,
        verdict: Verdict,
    ) -> Result<(), Trouble> {
        if verdict == Verdict::Fail {
            return self.finished();
        }
        self.ledger.change(|record| {
            if let Some((_, repo)) = record.duty.holding() {
                let repo = repo.clone();
                record.duty = Duty::Merging {
                    item: verification,
                    repo,
                };
            }
        })?;
        Ok(())
    }
}
