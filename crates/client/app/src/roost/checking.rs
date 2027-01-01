use std::future::pending;
use std::sync::Arc;

use plumage_kernel::{BranchName, CommitId, ItemName, Prose, ReleaseReason};

use super::keeper::{Hold, Keeper, Rest};
use super::ledger::Scribe;
use super::pulling::Ready;
use super::signal::{First, Order, race};
use super::sweeping::{CHECKS_FOLDER_KEPT, not_removed, removed};
use super::trouble::Trouble;
use crate::{
    Awaited, CheckOrder, CheckReport, CheckRun, CheckRunner as _, CheckoutOrder, ClaimAction,
    Clock as _, Doing, Duty, ItemDetail, Place, ProgressNote, ReportChecksError, RoostPorts,
    SaveProgressError, Stage, Tally, Waiting, Workspaces as _, full_reason,
};

enum Said {
    Report(CheckReport),
    /// The submission is no longer the one that was checked, or not the plume's. Look again.
    Changed,
    Halted,
}

impl<P: RoostPorts> Keeper<P> {
    /// Runs the checks of submitted work and reports them. No session of the plume runs. What a
    /// failure means is decided from the item itself, so that it makes no difference whether
    /// this roost, one that was killed, or a person reported it.
    pub(super) async fn check(&mut self, item: &ItemDetail) -> Result<Rest, Trouble> {
        let ledger = Arc::clone(&self.ledger);
        let name = &item.card.name;
        let submitted = item
            .result
            .as_ref()
            .and_then(|result| result.final_commit.as_ref());
        if let Some((_, runs)) = self
            .awaiting
            .take_if(|(commit, _)| Some(&*commit) == submitted)
        {
            return self.report_or_wait(item, runs).await;
        }
        self.awaiting = None;
        ledger.show(Doing::AwaitingCheck { item: name.clone() });
        let checking = race(self.until_settled(name), self.run_checks(item));
        let ran = ledger.asks.unless_halted(checking).await;
        ledger.clear_away().await?;
        let runs = match ran {
            None => return Ok(Rest::No),
            Some(First::Left(hold)) => {
                self.clean_up().await?;
                return match hold {
                    Hold::Ours | Hold::OursToEnd | Hold::Done => Ok(Rest::No),
                    Hold::Lost => self.lost(self.ports.pace().unfinished),
                };
            }
            Some(First::Right(runs)) => runs?,
        };
        self.report_or_wait(item, runs).await
    }

    /// Reports the results of the checks, if the pull request of work that passed them can be
    /// verified. While it cannot yet, nothing is reported, so no verification opens, and the plume
    /// goes on with other work.
    pub(super) async fn report_or_wait(
        &mut self,
        item: &ItemDetail,
        runs: Vec<CheckRun>,
    ) -> Result<Rest, Trouble> {
        let ledger = Arc::clone(&self.ledger);
        let name = &item.card.name;
        ledger.show(Doing::AwaitingCheck { item: name.clone() });
        let mut merged_commit = None;
        let commit = item
            .result
            .as_ref()
            .and_then(|result| result.final_commit.clone());
        if let Some(commit) = commit
            && runs.iter().all(|run| run.passed)
        {
            self.awaiting = Some((commit.clone(), runs.clone()));
            match self.pull_request_ready(item, &commit).await? {
                Ready::Yes(landed) => merged_commit = landed,
                Ready::Waiting(stage) => {
                    self.clean_up().await?;
                    return self.set_down(item, commit, runs, stage).await;
                }
                Ready::Blocked(facts) => {
                    self.clean_up().await?;
                    return self.send_back(item, &facts).await;
                }
            }
        }
        self.awaiting = None;
        let passed = match self.report(item, &runs, merged_commit.as_ref()).await? {
            Said::Halted => return Ok(Rest::No),
            Said::Changed => false,
            Said::Report(report) => {
                self.retry.reset();
                report.passed
            }
        };
        if !runs.is_empty() {
            self.clean_up().await?;
        }
        if passed {
            self.finished()?;
        }
        Ok(Rest::No)
    }

    /// Leaves handed in work to the plume's tender, and frees the plume for other work. The item's
    /// log says where its work is, so that whoever takes it up again goes on from there.
    async fn set_down(
        &mut self,
        item: &ItemDetail,
        commit: CommitId,
        runs: Vec<CheckRun>,
        stage: Stage,
    ) -> Result<Rest, Trouble> {
        let ledger = Arc::clone(&self.ledger);
        let name = &item.card.name;
        let setting_down = async {
            self.log_handed_in(item, &commit).await?;
            self.pause_anew(name, ClaimAction::AwaitChecks).await
        };
        match ledger.asks.unless_halted(setting_down).await {
            None => return Ok(Rest::No),
            Some(kept) => {
                if kept?.is_none() {
                    return Ok(Rest::No);
                }
            }
        }
        let now = self.ports.clock().now();
        let updates = self.updates_of(name);
        ledger.show_stage(name, stage);
        ledger.change(|record| {
            let Some((_, repo)) = record.duty.holding() else {
                return;
            };
            let waiting = Waiting {
                item: name.clone(),
                repo: repo.clone(),
                since: now,
                priority: item.card.priority,
                updates,
                what: Awaited::Checks {
                    commit,
                    runs,
                    failed_checks: record.tally.failed_checks,
                    conversation: record.conversation.take(),
                },
            };
            record.waiting.retain(|one| one.item != *name);
            record.waiting.push(waiting);
            record.duty = Duty::Free;
            record.tally = Tally {
                given_back: record.tally.given_back,
                ..Tally::default()
            };
        })?;
        self.awaiting = None;
        self.retry.reset();
        self.signs().forge_asked_at = Some(now);
        ledger.tending.try_again();
        Ok(Rest::No)
    }

    async fn log_handed_in(&self, item: &ItemDetail, commit: &CommitId) -> Result<(), Trouble> {
        let latest = item
            .progress
            .iter()
            .rev()
            .find(|entry| entry.branch.is_some());
        let branch = BranchName::for_item(&item.card.name);
        if latest.is_some_and(|entry| {
            entry.commit.as_ref() == Some(commit) && entry.branch.as_ref() == Some(&branch)
        }) {
            return Ok(());
        }
        let Ok(done) = Prose::parse("Handed in. The checks of its pull request run.") else {
            return Ok(());
        };
        let note = ProgressNote {
            done,
            learned: None,
            left: None,
            branch: Some(branch),
            commit: Some(commit.clone()),
        };
        let plume = self.ledger.record().setup.plume;
        let logged = self
            .board()
            .save_progress(&item.card.name, &plume, &note)
            .await;
        match logged {
            Ok(())
            | Err(
                SaveProgressError::NotFound
                | SaveProgressError::NotClaimed
                | SaveProgressError::ClaimedByOther { .. }
                | SaveProgressError::LeaseExpired
                | SaveProgressError::AlreadyDone,
            ) => Ok(()),
            Err(
                error @ (SaveProgressError::Contended
                | SaveProgressError::InvalidFields(_)
                | SaveProgressError::ServerUnreachable(_)
                | SaveProgressError::BoardUnavailable
                | SaveProgressError::ServerMisbehaved(_)),
            ) => Err(Trouble::server(&error)),
        }
    }

    /// Renews the claim on work that waits, until it is lost, done, or somebody else reported on
    /// its checks.
    async fn until_settled(&self, item: &ItemName) -> Hold {
        loop {
            self.ports.clock().sleep(self.ports.pace().renew).await;
            match self.keep_hold(item).await {
                Ok(Hold::Ours | Hold::OursToEnd) => {}
                Ok(gone @ (Hold::Done | Hold::Lost)) => return gone,
                Err(_) => continue,
            }
            if let Ok(now) = self.read(item).await
                && now.result.is_some_and(|result| result.checked.is_some())
            {
                return Hold::Ours;
            }
        }
    }

    /// Looks after submitted work while its checks have to wait for something.
    pub(super) async fn news_of_work(&self, order: Order) {
        match self.ledger.record().duty {
            Duty::Submitted { item, .. } if order == Order::Run => {
                self.until_settled(&item).await;
            }
            Duty::Submitted { .. } | Duty::Working { .. } | Duty::Merging { .. } | Duty::Free => {
                pending::<()>().await;
            }
        }
    }

    async fn run_checks(&self, item: &ItemDetail) -> Result<Vec<CheckRun>, Trouble> {
        let setup = self.ledger.record().setup;
        let repo = match self.ledger.record().duty.holding() {
            Some((_, repo)) => self.source(repo)?,
            None => self.source(&self.repo_of(item).await?)?,
        };
        let checks = &item.brief.checks;
        let mut runs = Vec::new();
        for (before, command) in checks.iter().enumerate() {
            let submitted = item.result.as_ref();
            let Some(commit) = submitted.and_then(|result| result.final_commit.clone()) else {
                let why = "it was submitted without a commit";
                return Err(Trouble::Checks(why.to_owned()));
            };
            let order = CheckoutOrder {
                plume: setup.plume.clone(),
                repo: repo.clone(),
                commit,
                keep_ignored: before > 0,
            };
            let folder = self.ports.workspaces().open_checkout(&order).await?;
            if !self.ledger.asks.may_start() {
                return pending().await;
            }
            self.ledger.show(Doing::Checking {
                item: item.card.name.clone(),
                check: command.clone(),
                number: before + 1,
                of: checks.len(),
            });
            let order = CheckOrder {
                command: command.clone(),
                folder,
                limit: self.pace_now().check,
                toolchain: self.toolchain(),
            };
            let scribe = Arc::new(Scribe::new(Arc::clone(&self.ledger)));
            let outcome = self.ports.checks().run(&order, scribe).await?;
            self.ledger.clear_away().await?;
            runs.push(outcome.into_run(&order, checks.len()));
        }
        Ok(runs)
    }

    /// Reports the results, which are kept for as long as the server cannot be reached.
    async fn report(
        &mut self,
        item: &ItemDetail,
        runs: &[CheckRun],
        merged_commit: Option<&CommitId>,
    ) -> Result<Said, Trouble> {
        let ledger = Arc::clone(&self.ledger);
        let plume = ledger.record().setup.plume;
        let name = &item.card.name;
        let submitted = item.result.as_ref();
        let commit = submitted.and_then(|result| result.final_commit.as_ref());
        loop {
            let reporting = async {
                let reported = self
                    .board()
                    .report_checks(name, &plume, commit, runs, merged_commit)
                    .await;
                match reported {
                    Err(ReportChecksError::LeaseExpired) => match self.keep_hold(name).await? {
                        Hold::Ours | Hold::OursToEnd => {
                            let board = self.board();
                            Ok(board
                                .report_checks(name, &plume, commit, runs, merged_commit)
                                .await)
                        }
                        Hold::Done | Hold::Lost => Ok(reported),
                    },
                    Ok(_) | Err(_) => Ok(reported),
                }
            };
            let Some(reported) = ledger.asks.unless_halted(reporting).await else {
                return Ok(Said::Halted);
            };
            let trouble = match reported {
                Ok(Ok(report)) => return Ok(Said::Report(report)),
                Ok(Err(ReportChecksError::NotSubmitted)) => {
                    self.begin(name).await?;
                    return Ok(Said::Changed);
                }
                Ok(Err(
                    ReportChecksError::NotFound
                    | ReportChecksError::NotClaimed
                    | ReportChecksError::ClaimedByOther { .. }
                    | ReportChecksError::AlreadyDone
                    | ReportChecksError::OtherCommit
                    | ReportChecksError::LeaseExpired,
                )) => return Ok(Said::Changed),
                Ok(Err(
                    error @ (ReportChecksError::ChecksOnVerification
                    | ReportChecksError::ChecksDiffer
                    | ReportChecksError::InvalidFields(_)),
                )) => return Err(Trouble::server(&error)),
                Ok(Err(
                    error @ (ReportChecksError::Contended
                    | ReportChecksError::ServerUnreachable(_)
                    | ReportChecksError::BoardUnavailable
                    | ReportChecksError::ServerMisbehaved(_)),
                )) => Trouble::server(&error),
                Err(trouble) => trouble,
            };
            if let Rest::For(wait) = self.hold_off(&trouble) {
                let sleep = self.ports.clock().sleep(wait);
                race(sleep, ledger.asks.anything_asked(Order::Run)).await;
            }
        }
    }

    /// Frees the disk space the checks took. If that fails, the next checks try again.
    pub(super) async fn clean_up(&self) -> Result<(), Trouble> {
        let record = self.ledger.record();
        let Some((_, repo)) = record.duty.holding() else {
            return Ok(());
        };
        let place = Place {
            plume: record.setup.plume.clone(),
            repo: repo.clone(),
        };
        let closing = self.ports.workspaces().close_checkout(&place);
        match self.ledger.asks.unless_halted(closing).await {
            Some(Err(error)) => {
                let why = full_reason(&error);
                self.ledger.change(|record| {
                    let notice = not_removed(CHECKS_FOLDER_KEPT, &place.repo, &why);
                    if !record.notices.contains(&notice) {
                        record.notices.push(notice);
                    }
                })?;
            }
            Some(Ok(())) => {
                self.ledger
                    .change(|record| removed(record, CHECKS_FOLDER_KEPT, &place.repo))?;
            }
            None => {}
        }
        Ok(())
    }

    /// Gives back an item whose checks failed too often, so that no more is spent on it here.
    pub(super) async fn out_of_tries(
        &mut self,
        item: &ItemDetail,
        tries: u32,
        left: &str,
    ) -> Result<Rest, Trouble> {
        let ledger = Arc::clone(&self.ledger);
        let because = format!("its checks failed {tries} times");
        let parting = self.part_with(item, &because, Some(left), ReleaseReason::GaveUp);
        let Some(parted) = ledger.asks.unless_halted(parting).await else {
            return Ok(Rest::No);
        };
        let unsaved = parted?;
        self.ledger
            .change(|record| record.notices.extend(unsaved))?;
        self.retry.reset();
        self.count_given_back(&format!(
            "the checks of {} failed {tries} times",
            item.card.name
        ))
    }
}
