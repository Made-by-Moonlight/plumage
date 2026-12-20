use plumage_kernel::CommitId;

use super::keeper::{Keeper, Rest};
use super::trouble::Trouble;
use crate::agent::pull_request_blocked;
use crate::{
    CiState, Duty, Forge as _, ItemDetail, Mergeability, MergeabilityError, Offered,
    OpenPullRequestError, PublishError, ReadCiError, RoostPorts, Workspaces as _, full_reason,
};

/// Whether the pull request of submitted work can be verified.
pub(super) enum Ready {
    Yes,
    /// The checks have not finished. Look again soon.
    Waiting,
    /// It cannot be merged as it is, for these reasons, which the plume has to put right.
    Blocked(Vec<String>),
}

impl<P: RoostPorts> Keeper<P> {
    /// Puts the submitted commit on the remote, opens or finds its pull request, and says whether
    /// that exact commit merges and is green. Failed checks are run again once.
    pub(super) async fn pull_request_ready(
        &mut self,
        item: &ItemDetail,
        commit: &CommitId,
    ) -> Result<Ready, Trouble> {
        let repo = self.source(&self.repo_of(item).await?)?;
        let name = &item.card.name;
        let published = self
            .ports
            .workspaces()
            .publish_work(&repo, name, commit)
            .await
            .map_err(published)?;
        let title = item.card.title.as_str();
        let pull = self
            .ports
            .forge()
            .find_or_open(&repo, &published.branch, title)
            .await
            .map_err(opened)?;
        let mergeable = self
            .ports
            .workspaces()
            .mergeability(&repo, commit)
            .await
            .map_err(merging)?;
        if let Mergeability::Conflicts(files) = mergeable {
            let files: Vec<String> = files
                .iter()
                .map(|file| file.display().to_string())
                .collect();
            return Ok(Ready::Blocked(vec![format!(
                "Pull request #{} conflicts with the default branch in: {}",
                pull.number,
                files.join(", ")
            )]));
        }
        let state = self
            .ports
            .forge()
            .ci_at(&repo, commit)
            .await
            .map_err(read)?;
        match state {
            CiState::Passed => Ok(Ready::Yes),
            CiState::Pending => Ok(Ready::Waiting),
            CiState::Failed if self.rerun.as_ref() != Some(commit) => {
                self.rerun = Some(commit.clone());
                self.ports
                    .forge()
                    .rerun_failed(&repo, commit)
                    .await
                    .map_err(read)?;
                Ok(Ready::Waiting)
            }
            CiState::Failed => Ok(Ready::Blocked(vec![format!(
                "The checks of pull request #{} failed at commit {commit}, and failed again when \
                 they were run once more",
                pull.number
            )])),
        }
    }

    /// Hands the item back to the plume that submitted it, with the facts, without reporting
    /// anything. It counts as a failed try.
    pub(super) async fn send_back(
        &mut self,
        item: &ItemDetail,
        facts: &[String],
    ) -> Result<Rest, Trouble> {
        self.awaiting = None;
        let tries = self.ledger.record().tally.failed_checks + 1;
        let most = self.ports.pace().failed_checks;
        if tries >= most {
            let left = format!("Its pull request cannot be verified:\n{}", facts.join("\n"));
            return self.out_of_tries(item, tries, &left).await;
        }
        let (name, repo) = match self.ledger.record().duty.holding() {
            Some((name, repo)) => (name.clone(), repo.clone()),
            None => return Ok(Rest::No),
        };
        self.pull_news = Some(pull_request_blocked(facts, tries, most));
        let submitted_before = Offered::on(item);
        self.ledger.change(|record| {
            record.tally.failed_checks = tries;
            record.duty = Duty::Working {
                item: name,
                repo,
                submitted_before,
            };
        })?;
        Ok(Rest::No)
    }
}

fn published(error: PublishError) -> Trouble {
    match error {
        PublishError::RemoteUnreachable(why) => Trouble::Remote(why),
        PublishError::Damaged(why) => Trouble::Damaged(why),
        error @ (PublishError::NotHeld { .. }
        | PublishError::UnknownBranch(_)
        | PublishError::RemoteMoved
        | PublishError::Refused(_)
        | PublishError::Busy
        | PublishError::Unavailable(_)) => Trouble::Workspace(full_reason(&error)),
    }
}

fn opened(error: OpenPullRequestError) -> Trouble {
    match error {
        OpenPullRequestError::ForgeUnreachable(why) => Trouble::Remote(why),
        error @ (OpenPullRequestError::BranchNotPushed(_)
        | OpenPullRequestError::Unavailable(_)) => Trouble::Checks(full_reason(&error)),
    }
}

fn merging(error: MergeabilityError) -> Trouble {
    match error {
        MergeabilityError::RemoteUnreachable(why) => Trouble::Remote(why),
        error @ (MergeabilityError::UnknownCommit(_)
        | MergeabilityError::Busy
        | MergeabilityError::Unavailable(_)) => Trouble::Checks(full_reason(&error)),
    }
}

fn read(error: ReadCiError) -> Trouble {
    match error {
        ReadCiError::ForgeUnreachable(why) => Trouble::Remote(why),
        error @ (ReadCiError::UnknownCommit(_) | ReadCiError::Unavailable(_)) => {
            Trouble::Checks(full_reason(&error))
        }
    }
}
