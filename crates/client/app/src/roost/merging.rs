use plumage_client_domain::Guarded;
use plumage_kernel::{BranchName, CommitId, ItemName, RepoName, Verdict, VerifyAgainReason};

use super::keeper::{Keeper, Rest};
use super::pulling::{merging, opened};
use super::trouble::Trouble;
use crate::{
    CiState, Clock as _, Duty, Forge as _, MergeError, MergeMethod, Mergeability,
    MergeabilityError, OpenPullRequestError, PullRequest, RepoSource, RoostPorts, VerifyAgainError,
    Workspaces as _, full_reason,
};

/// How trying to land a verified pull request ended.
pub(super) enum Landing {
    /// It is on the default branch, at this commit if the forge named it.
    Merged(Option<CommitId>),
    /// Its checks have not finished. Look again soon.
    Waiting,
    /// It changes files its repo guards, so only a person merges it. Look again for their merge.
    Guarded(Vec<String>),
    /// Its branch moved on to this commit, which changes more than the default branch brought in
    /// since the verified one, for the reason given.
    Changed(CommitId, String),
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
        if self.is_on_default(&source, &commit).await? {
            self.finished()?;
            return Ok(Rest::No);
        }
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
        let landing = self.land(&source, &commit, &pull).await?;
        self.reached(&source.remote);
        match landing {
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
            Landing::Changed(head, why) => self.verify_again(&work, &head, &why).await,
            Landing::Blocked(why) => self.not_merged(&work, &why),
        }
    }

    /// Has work whose diff changed after it was verified verified again at its new head, which
    /// merges it once that passes. Work is verified again only a few times, so a branch that keeps
    /// changing is left for a person.
    async fn verify_again(
        &self,
        work: &ItemName,
        head: &CommitId,
        why: &str,
    ) -> Result<Rest, Trouble> {
        let by = self.ledger.record().setup.plume;
        let asked = self
            .board()
            .verify_again(work, head, VerifyAgainReason::DiffChanged, &by)
            .await;
        match asked {
            Ok(verification) => {
                self.notice(format!(
                    "{work} changed after it was verified: {why}. {verification} verifies it \
                     again at {head}, and it is merged once that passes"
                ))?;
                self.finished()?;
                Ok(Rest::No)
            }
            Err(VerifyAgainError::TooOften) => self.not_merged(
                work,
                &format!("{why}, and it was verified again as often as it may be"),
            ),
            Err(VerifyAgainError::NotFound | VerifyAgainError::NotVerified) => {
                self.not_merged(work, why)
            }
            Err(
                error @ (VerifyAgainError::Contended
                | VerifyAgainError::InvalidFields(_)
                | VerifyAgainError::ServerUnreachable(_)
                | VerifyAgainError::BoardUnavailable
                | VerifyAgainError::ServerMisbehaved(_)),
            ) => Err(Trouble::server(&error)),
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
        let commit = if pull.head == *verified {
            verified
        } else {
            let moved = format!(
                "the branch of pull request #{} moved on to {} with more than the default branch \
                 since {verified} was verified",
                pull.number, pull.head
            );
            match self
                .ports
                .workspaces()
                .only_brings_in_default(repo, verified, &pull.head)
                .await
            {
                Ok(true) => {}
                Ok(false) => return Ok(Landing::Changed(pull.head.clone(), moved)),
                Err(MergeabilityError::UnknownCommit(_)) => return Ok(Landing::Blocked(moved)),
                Err(error) => return Err(merging(error)),
            }
            &pull.head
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
        if !matches!(merged, Err(MergeError::MethodNotAllowed)) {
            self.refused_since = None;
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
            Err(MergeError::Conflict) => Ok(Landing::Blocked(format!(
                "pull request #{} conflicts with the default branch",
                pull.number
            ))),
            Err(MergeError::MethodNotAllowed) => {
                let now = self.ports.clock().now();
                let since = match &self.refused_since {
                    Some((refused, since)) if refused == commit => *since,
                    Some(_) | None => now,
                };
                self.refused_since = Some((commit.clone(), since));
                if now < since.plus(self.ports.pace().merge_allowed) {
                    return Ok(Landing::Waiting);
                }
                self.refused_since = None;
                Ok(Landing::Blocked(
                    "the repo allows neither rebase nor squash merges, or does not yet allow \
                     this merge"
                        .to_owned(),
                ))
            }
            Err(MergeError::Behind) => {
                self.updated = Some(verified.clone());
                Ok(Landing::Waiting)
            }
            Err(MergeError::HeadMoved { .. } | MergeError::Computing) => Ok(Landing::Waiting),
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
