use std::sync::Arc;

use plumage_client_domain::{BoardView, Card, CardState, Guarded, StoredData};
use plumage_kernel::{
    Approval, BranchName, CheckCommand, CommitId, Gate, GateKind, ItemName, Line,
    MOST_REWORKS_TO_LAND, MergeGates, MergeWait, Micros, PlumeName, Prose, Remark, RepoName,
    ReworkReason, Verdict, VerifyAgainReason, screen_of,
};

use super::keeper::Desk;
use super::ledger::Scribe;
use super::line::Queued;
use super::pulling::{merging, opened, read};
use super::trouble::Trouble;
use crate::{
    CheckOrder, CheckRunner as _, CheckoutOrder, CiState, Clock as _, Duty, Forge as _, Loaded,
    MergeError, MergeMethod, Mergeability, MergeabilityError, OpenPullRequestError,
    OpenReworkError, Place, ProjectApi as _, PullLook, PullRequest, PullState, RepoSource,
    ReportMergeError, RoostPorts, Stage, VerifyAgainError, WithdrawItemError, Workspaces as _,
    full_reason,
};

const MOST_LINE: usize = 500;

const TURNS_OF_WAITING_WORK: u32 = 5;

const ABOUT_A_PIECE: [&str; 3] = [
    " is verified but ",
    " changed after it was verified: ",
    " is ready to merge before its verification, but ",
];

fn piece_of(notice: &str) -> Option<ItemName> {
    let (name, _) = ABOUT_A_PIECE
        .iter()
        .find_map(|marker| notice.split_once(marker))?;
    ItemName::parse(name).into_iter().next()
}

fn money(amount: Micros) -> String {
    let cents = amount.0.div_ceil(10_000);
    format!("{}.{:02}", cents / 100, cents % 100)
}

/// How trying to land a verified pull request ended.
pub(super) enum Landing {
    /// It is on the default branch, at this commit if the forge named it.
    Merged(Option<CommitId>),
    /// It cannot be merged yet, for this reason. Look again soon.
    Waiting(Stage),
    /// It changes files its repo guards, so only a person merges it. Look again for their merge.
    Guarded(Vec<String>),
    /// Its project, or the person who put it on the board, holds all work for a person's approval,
    /// so only a person merges it. Look again for their merge.
    HeldForApproval,
    /// It deletes or converts stored data in these files, so only a person merges it.
    StoredData(Vec<String>),
    /// What the work cost is more than the project's cost limit, so only a person merges it.
    OverCost(String),
    /// The command the project runs on every piece failed. These facts say how.
    CommandFailed(Vec<String>),
    /// Its branch moved on to this commit, which changes more than the default branch brought in
    /// since the verified one, for the reason given.
    Changed(CommitId, String),
    /// Its checks failed, and failed again when they were run once more. These facts say which.
    ChecksFailed(Vec<String>),
    /// It conflicts with the default branch, in the way given.
    Conflicts(String),
    /// It cannot be merged as it is.
    Blocked(String),
}

#[derive(Default)]
struct Watched {
    asks: Vec<(RepoSource, BranchName)>,
    reopenable: Vec<(ItemName, RepoSource)>,
    held: Vec<(ItemName, Option<GateKind>, RepoName, RepoSource)>,
    noted: Vec<(ItemName, RepoSource)>,
    gone: Vec<ItemName>,
}

fn notice_pieces(notices: &[String]) -> Vec<ItemName> {
    let mut pieces: Vec<ItemName> = Vec::new();
    for piece in notices.iter().filter_map(|notice| piece_of(notice)) {
        if !pieces.contains(&piece) {
            pieces.push(piece);
        }
    }
    pieces
}

/// What became of merging verified work.
pub(super) enum Merge {
    /// It is behind the plume: merged, or with whoever has to put it right.
    Over,
    Waits {
        work: ItemName,
        priority: bool,
        stage: Stage,
    },
}

impl<P: RoostPorts> Desk<P> {
    /// Merges the pull request of work that a verifier passed, if it is still green and merges
    /// into the default branch as it is now. Nothing is merged twice: a pull request that is
    /// already merged is found out from the forge. Work that is not first in its repo's line asks
    /// the forge nothing.
    pub(super) async fn merge_verified(
        &self,
        verification: &ItemName,
        repo: &RepoName,
    ) -> Result<Merge, Trouble> {
        let verification = self.read(verification).await?;
        let reviewed = verification
            .result
            .as_ref()
            .and_then(|result| result.final_commit.clone());
        let judged = verification.card.name.clone();
        let (Some(work), Some(commit)) = (verification.card.verifies.clone(), reviewed) else {
            self.over(&judged)?;
            return Ok(Merge::Over);
        };
        let built = self.read(&work).await?;
        if built.brief.verify.after_merge() || built.card.withdrawn.is_some() {
            self.over(&judged)?;
            return Ok(Merge::Over);
        }
        let priority = built.card.priority;
        let queued = Queued {
            item: judged.clone(),
            work: work.clone(),
            repo: repo.clone(),
            priority,
        };
        let waits = |stage| Merge::Waits {
            work: work.clone(),
            priority,
            stage,
        };
        let _turn = match self.take_turn(&queued)? {
            Ok(turn) => turn,
            Err(behind) => return Ok(waits(Stage::InLine { behind })),
        };
        let source = self.source(repo)?;
        if self.is_on_default(&source, &commit).await? {
            self.merge_landed(&work, &source, &commit).await?;
            self.over(&judged)?;
            return Ok(Merge::Over);
        }
        let branch = BranchName::for_item(&work);
        let found = self
            .ports
            .forge()
            .find(&source, &branch)
            .await
            .map_err(opened)?;
        let pull = match found {
            Some(pull) if pull.closed => {
                let why = format!("{} was closed", pull.name);
                self.not_merged(&judged, &work, &why, &pull, None).await?;
                return Ok(Merge::Over);
            }
            Some(pull) => pull,
            None => {
                let title = self.pull_title(&source, &built, &commit).await?;
                let opening = self.ports.forge().find_or_open(&source, &branch, &title);
                match opening.await {
                    Ok(pull) => pull,
                    Err(OpenPullRequestError::BranchNotPushed(_)) => {
                        self.over(&judged)?;
                        return Ok(Merge::Over);
                    }
                    Err(error) => return Err(opened(error)),
                }
            }
        };
        let gates = self.gates_of(&work).await?;
        match self.land(&judged, &source, &commit, &pull, &gates).await? {
            Landing::Waiting(stage) => Ok(waits(stage)),
            landing @ (Landing::Merged(_)
            | Landing::Guarded(_)
            | Landing::HeldForApproval
            | Landing::StoredData(_)
            | Landing::OverCost(_)
            | Landing::Changed(..)
            | Landing::ChecksFailed(_)
            | Landing::CommandFailed(_)
            | Landing::Conflicts(_)
            | Landing::Blocked(_)) => {
                self.after_landing(&judged, &work, landing, &pull, (&source, &commit))
                    .await?;
                Ok(Merge::Over)
            }
        }
    }

    /// Does what a landing that ended as given needs: lets the work go if it merged,
    /// puts work that cannot land right by a rework or a new verification, or leaves it for a
    /// person at the gate that holds it.
    async fn after_landing(
        &self,
        judged: &ItemName,
        work: &ItemName,
        landing: Landing,
        pull: &PullRequest,
        built: (&RepoSource, &CommitId),
    ) -> Result<(), Trouble> {
        match landing {
            Landing::Merged(landed) => {
                if let Some(commit) = landed {
                    self.watch_release(work, built.0, &commit);
                }
                self.merge_landed(work, built.0, built.1).await?;
                self.close_pulls_after_a_merge().await?;
                self.over(judged)
            }
            Landing::Waiting(_) => Ok(()),
            Landing::Guarded(files) => {
                let why = format!("it changes guarded files: {}", files.join(", "));
                self.notice(format!(
                    "{work} is verified but changes guarded files, so it is not merged: {}",
                    files.join(", ")
                ))?;
                self.waits_for_a_person(judged, work, &why, pull, Some(GateKind::YourApproval))
                    .await
            }
            Landing::HeldForApproval => {
                let why = "it is held for a person's approval".to_owned();
                self.notice(format!(
                    "{work} is verified but held for a person's approval, so it is not merged"
                ))?;
                self.waits_for_a_person(judged, work, &why, pull, Some(GateKind::YourApproval))
                    .await
            }
            Landing::StoredData(files) => {
                let why = format!("it deletes or converts stored data: {}", files.join(", "));
                self.notice(format!(
                    "{work} is verified but deletes or converts stored data, so it is not \
                     merged: {}",
                    files.join(", ")
                ))?;
                self.waits_for_a_person(judged, work, &why, pull, Some(GateKind::YourApproval))
                    .await
            }
            Landing::OverCost(why) => {
                self.notice(format!("{work} is verified but was not merged: {why}"))?;
                self.waits_for_a_person(judged, work, &why, pull, Some(GateKind::CostLimit))
                    .await
            }
            Landing::Changed(head, why) => self.verify_again(judged, work, &head, &why, pull).await,
            Landing::ChecksFailed(facts) => {
                let headline =
                    format!("the checks of {} failed at commit {}", pull.name, pull.head);
                self.rework(
                    judged,
                    work,
                    GateKind::ChecksAreGreen,
                    &headline,
                    &facts,
                    pull,
                )
                .await
            }
            Landing::CommandFailed(facts) => {
                let headline = format!(
                    "the command of the project's gates failed at commit {}",
                    pull.head
                );
                self.rework(judged, work, GateKind::RunCommand, &headline, &facts, pull)
                    .await
            }
            Landing::Conflicts(why) => {
                self.rework(
                    judged,
                    work,
                    GateKind::FitsOnMain,
                    &why,
                    std::slice::from_ref(&why),
                    pull,
                )
                .await
            }
            Landing::Blocked(why) => {
                self.notice(format!("{work} is verified but was not merged: {why}"))?;
                self.waits_for_a_person(judged, work, &why, pull, None)
                    .await
            }
        }
    }

    /// Has work whose diff changed after it was verified verified again at its new head, which
    /// merges it once that passes. Work is verified again only a few times, so a branch that keeps
    /// changing is left for a person.
    async fn verify_again(
        &self,
        judged: &ItemName,
        work: &ItemName,
        head: &CommitId,
        why: &str,
        pull: &PullRequest,
    ) -> Result<(), Trouble> {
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
                self.merge_settled(work).await?;
                self.over(judged)
            }
            Err(VerifyAgainError::TooOften) => {
                self.not_merged(
                    judged,
                    work,
                    &format!("{why}, and it was verified again as often as it may be"),
                    pull,
                    Some(GateKind::MatchesItsSpec),
                )
                .await
            }
            Err(VerifyAgainError::NotFound | VerifyAgainError::NotVerified) => {
                self.not_merged(judged, work, why, pull, Some(GateKind::MatchesItsSpec))
                    .await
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

    /// Has verified work that cannot land put right by a rework, whose first note says why, which
    /// is verified and merged in its turn. The plume that was to merge the work takes the rework
    /// next, if no other has by then. Work is reworked only a few times, so work that keeps
    /// failing is left for a person.
    async fn rework(
        &self,
        judged: &ItemName,
        work: &ItemName,
        failed: GateKind,
        headline: &str,
        facts: &[String],
        pull: &PullRequest,
    ) -> Result<(), Trouble> {
        let by: PlumeName = self.ledger.record().setup.plume;
        let gate = Some(failed);
        let reason = match failed {
            GateKind::FitsOnMain => ReworkReason::Conflict,
            GateKind::ChecksAreGreen
            | GateKind::RunCommand
            | GateKind::MatchesItsSpec
            | GateKind::DesignSignOff
            | GateKind::YourApproval
            | GateKind::CostLimit => ReworkReason::CiFailed,
        };
        let Ok(why) = Prose::parse(&facts.join("\n")).or_else(|_| Prose::parse(headline)) else {
            return self.not_merged(judged, work, headline, pull, gate).await;
        };
        let asked = self
            .board()
            .open_rework(work, &pull.head, reason, &why, &by)
            .await;
        match asked {
            Ok(rework) => {
                self.notice(format!(
                    "{work} is verified but cannot land: {headline}. {rework} puts it right, and \
                     it is verified and merged once that is done"
                ))?;
                self.merge_settled(work).await?;
                self.take_next(judged, rework)?;
                self.over(judged)
            }
            Err(OpenReworkError::TooOften) => {
                self.not_merged(
                    judged,
                    work,
                    &format!(
                        "{headline}, and it was put right {MOST_REWORKS_TO_LAND} times to land \
                         without success"
                    ),
                    pull,
                    gate,
                )
                .await
            }
            Err(OpenReworkError::NotFound | OpenReworkError::NotVerified) => {
                self.not_merged(judged, work, headline, pull, gate).await
            }
            Err(
                error @ (OpenReworkError::Contended
                | OpenReworkError::InvalidFields(_)
                | OpenReworkError::ServerUnreachable(_)
                | OpenReworkError::BoardUnavailable
                | OpenReworkError::ServerMisbehaved(_)),
            ) => Err(Trouble::server(&error)),
        }
    }

    /// The gates that work must pass: its project's, or the standard five if no project sent it.
    pub(super) async fn gates_of(&self, work: &ItemName) -> Result<MergeGates, Trouble> {
        self.ports
            .projects()
            .item_merge_gates(work)
            .await
            .map_err(|error| Trouble::server(&error))
    }

    async fn not_merged(
        &self,
        judged: &ItemName,
        work: &ItemName,
        why: &str,
        pull: &PullRequest,
        gate: Option<GateKind>,
    ) -> Result<(), Trouble> {
        self.notice(format!("{work} is verified but was not merged: {why}"))?;
        self.waits_for_a_person(judged, work, why, pull, gate).await
    }

    /// Tells the board that the work waits for a person to merge it, and lets it go. A plume looks
    /// again at the pull request now and then, once it holds nothing.
    async fn waits_for_a_person(
        &self,
        judged: &ItemName,
        work: &ItemName,
        why: &str,
        pull: &PullRequest,
        gate: Option<GateKind>,
    ) -> Result<(), Trouble> {
        self.report_wait(work, why, pull, gate).await?;
        self.over(judged)
    }

    async fn report_wait(
        &self,
        work: &ItemName,
        why: &str,
        pull: &PullRequest,
        gate: Option<GateKind>,
    ) -> Result<(), Trouble> {
        let link = if pull.url.is_empty() {
            &pull.name
        } else {
            &pull.url
        };
        self.tell_a_person(work, why, link, gate).await
    }

    pub(super) async fn tell_a_person(
        &self,
        work: &ItemName,
        why: &str,
        link: &str,
        gate: Option<GateKind>,
    ) -> Result<(), Trouble> {
        let wait = MergeWait {
            why: one_line(why),
            pull_request: one_line(link),
            gate,
        };
        match self.board().report_merge(work, Some(&wait)).await {
            Ok(()) | Err(ReportMergeError::NotFound | ReportMergeError::NotDoneWork) => Ok(()),
            Err(
                error @ (ReportMergeError::Contended
                | ReportMergeError::InvalidFields(_)
                | ReportMergeError::ServerUnreachable(_)
                | ReportMergeError::BoardUnavailable
                | ReportMergeError::ServerMisbehaved(_)),
            ) => Err(Trouble::server(&error)),
        }
    }

    /// Says that work no longer waits for a person to merge it, once its pull request is merged
    /// or closed. Work whose pull request was closed without a merge is withdrawn, and put back
    /// if the pull request is reopened. It looks at the pull requests of the repos this roost has,
    /// at most once in a while, and less often while work of this plume waits for the forge, so
    /// that both together ask it no more than one of them would.
    pub(super) async fn settle_merge_waits(&self) -> Result<Option<(ItemName, RepoName)>, Trouble> {
        let now = self.ports.clock().now();
        let mut every = self.ports.pace().pull_poll;
        if self.asks_the_forge() {
            every *= TURNS_OF_WAITING_WORK;
        }
        {
            let mut signs = self.signs();
            if signs
                .merges_looked_at
                .is_some_and(|looked| now < looked.plus(every))
            {
                return Ok(None);
            }
            signs.merges_looked_at = Some(now);
            signs.forge_asked_at = Some(now);
        }
        let Loaded {
            view: board,
            cards,
            removed_after_closed_pull: removed,
        } = self
            .board()
            .load_with_removed()
            .await
            .map_err(|error| Trouble::server(&error))?;
        let Watched {
            asks,
            reopenable,
            held,
            noted,
            gone,
        } = self.watched(&board, &cards, removed).await?;
        let looks = self.pull_looks(&asks).await?;
        let look_of = |source: &RepoSource, work: &ItemName| {
            looks
                .get(&(source.name.clone(), BranchName::for_item(work)))
                .cloned()
        };
        for (work, source) in reopenable {
            if look_of(&source, &work).is_some_and(|look| look.state == PullState::Open) {
                self.reopened(&work, &source).await?;
            }
        }
        let mut gate_gone = None;
        let mut over = gone;
        for (work, held_at, repo, source) in held {
            let Some(look) = look_of(&source, &work) else {
                continue;
            };
            match look.state {
                PullState::Open => {
                    if held_at == Some(GateKind::YourApproval)
                        && let Some(verification) = passing_verification(&work, &cards)
                        && self
                            .rework_if_it_no_longer_fits(&verification, &work, &source, &look)
                            .await?
                    {
                        continue;
                    }
                    if gate_gone.is_none()
                        && let Some(gate) = held_at
                        && let Some(verification) = self
                            .verification_if_gate_is_gone(&work, gate, &source, &cards)
                            .await?
                    {
                        gate_gone = Some((verification, repo));
                    }
                }
                PullState::Merged | PullState::Missing => {
                    self.merge_held_work_landed(&work, &source, &cards).await?;
                    over.push(work);
                }
                PullState::Closed if self.replaced_by_a_merged_version(&work, &cards).await? => {
                    self.merge_settled(&work).await?;
                    over.push(work);
                }
                PullState::Closed => {
                    self.let_go(&work).await?;
                    over.push(work);
                }
            }
        }
        for (piece, source) in noted {
            let Some(look) = look_of(&source, &piece) else {
                continue;
            };
            let landed_or_replaced = match look.state {
                PullState::Merged => true,
                PullState::Closed => self.replaced_by_a_merged_version(&piece, &cards).await?,
                PullState::Open | PullState::Missing => false,
            };
            if landed_or_replaced {
                over.push(piece);
            }
        }
        self.forget_notes_of(&over)?;
        self.close_pulls_of_withdrawn_and_replaced(&cards).await?;
        Ok(gate_gone)
    }

    /// The branches whose pull requests settling merge waits looks at: of work that waits for a
    /// person, and of work withdrawn or removed because its pull request was closed.
    async fn watched(
        &self,
        board: &BoardView,
        cards: &[Card],
        removed: Vec<ItemName>,
    ) -> Result<Watched, Trouble> {
        let waiting = board.waiting.cards.iter().filter_map(|card| {
            card.merge_wait
                .as_ref()
                .map(|wait| (card.name.clone(), wait.gate))
        });
        let closed = Remark::pull_request_closed();
        let withdrawn = board.withdrawn.cards.iter().filter(|card| {
            card.withdrawn
                .as_ref()
                .is_some_and(|withdrawal| withdrawal.reason == closed)
                && matches!(card.state, CardState::Done { .. })
        });
        let mut watched = Watched::default();
        for work in withdrawn.map(|card| card.name.clone()).chain(removed) {
            let branch = BranchName::for_item(&work);
            let source = match self.settled_source(&branch) {
                Some(source) => Some(source),
                None => self.source_of(&work).await?,
            };
            if let Some(source) = source {
                watched.asks.push((source.clone(), branch));
                watched.reopenable.push((work, source));
            }
        }
        for (work, held_at) in waiting {
            let item = self.read(&work).await?;
            let Some(repo) = item.brief.repo else {
                continue;
            };
            let Ok(source) = self.source(&repo) else {
                continue;
            };
            watched
                .asks
                .push((source.clone(), BranchName::for_item(&work)));
            watched.held.push((work, held_at, repo, source));
        }
        for piece in notice_pieces(&self.ledger.record().notices) {
            match cards.iter().find(|card| card.name == piece) {
                None => watched.gone.push(piece),
                Some(card) if card.withdrawn.is_some() => watched.gone.push(piece),
                Some(card) if card.merge_wait.is_none() => {
                    if let Some(source) = self.source_of(&piece).await? {
                        watched
                            .asks
                            .push((source.clone(), BranchName::for_item(&piece)));
                        watched.noted.push((piece, source));
                    }
                }
                Some(_) => {}
            }
        }
        Ok(watched)
    }

    /// Removes the notices about pieces that are over: landed, withdrawn or gone from the board.
    /// Notices about pieces that still wait, or that a rework puts right, stay.
    fn forget_notes_of(&self, over: &[ItemName]) -> Result<(), Trouble> {
        if over.is_empty() {
            return Ok(());
        }
        self.ledger.change(|record| {
            record
                .notices
                .retain(|notice| piece_of(notice).is_none_or(|piece| !over.contains(&piece)));
        })?;
        Ok(())
    }

    /// The latest passing verification of work held at a gate its project has since removed or set
    /// so that it no longer holds the work, for a free plume to take up as its merging duty.
    /// Nothing is landed from here.
    async fn verification_if_gate_is_gone(
        &self,
        work: &ItemName,
        gate: GateKind,
        source: &RepoSource,
        cards: &[Card],
    ) -> Result<Option<ItemName>, Trouble> {
        let gates = self.gates_of(work).await?;
        let kept = gates.gates().iter().find(|kept| kept.kind() == gate);
        let still_held = match kept {
            Some(Gate::CostLimit(limit)) => self.spent_on(work).await? > *limit,
            Some(Gate::YourApproval(Approval::ProtectedFiles)) => {
                self.still_changes_what_is_protected(work, source, cards)
                    .await?
            }
            Some(
                Gate::FitsOnMain
                | Gate::ChecksAreGreen
                | Gate::MatchesItsSpec
                | Gate::DesignSignOff
                | Gate::YourApproval(Approval::Everything)
                | Gate::RunCommand(_),
            ) => true,
            None => false,
        };
        if still_held {
            return Ok(None);
        }
        Ok(passing_verification(work, cards))
    }

    /// Whether work held at Your approval, set to protected files only, still changes some, or
    /// deletes or converts stored data. What cannot be told counts as still held.
    async fn still_changes_what_is_protected(
        &self,
        work: &ItemName,
        source: &RepoSource,
        cards: &[Card],
    ) -> Result<bool, Trouble> {
        let Some(verification) = passing_verification(work, cards) else {
            return Ok(true);
        };
        let Some(verified) = self
            .read(&verification)
            .await?
            .result
            .and_then(|result| result.final_commit)
        else {
            return Ok(true);
        };
        match self
            .approved(source, &verified, Approval::ProtectedFiles)
            .await
        {
            Ok(held) => Ok(held.is_some()),
            Err(_) => Ok(true),
        }
    }

    /// Has work that waits for a person, whose pull request now conflicts with the default branch,
    /// put right by one rework, which takes it off the wait. It says whether it did. Whether it conflicts is found out in
    /// this machine's copy of the repo, so the forge is asked only once something conflicts. A
    /// pull request that is only behind, or whose mergeability cannot be told yet, is left alone.
    async fn rework_if_it_no_longer_fits(
        &self,
        verification: &ItemName,
        work: &ItemName,
        source: &RepoSource,
        look: &PullLook,
    ) -> Result<bool, Trouble> {
        let Some(verified) = self
            .read(verification)
            .await?
            .result
            .and_then(|result| result.final_commit)
        else {
            return Ok(false);
        };
        let conflicts = match self
            .ports
            .workspaces()
            .mergeability(source, &verified)
            .await
        {
            Ok(Mergeability::Conflicts(files)) => Some(files),
            Ok(Mergeability::Clean) | Err(_) => None,
        };
        let branch = BranchName::for_item(work);
        let red = conflicts.is_none()
            && !self.signs().held_green.contains(&verified)
            && self
                .held_checks_if_changed(source, &branch, &verified, look)
                .await?
                == CiState::Failed;
        if conflicts.is_none() && !red {
            return Ok(false);
        }
        let Some(pull) = self
            .ports
            .forge()
            .find(source, &branch)
            .await
            .map_err(opened)?
        else {
            return Ok(false);
        };
        if pull.closed || pull.merged {
            return Ok(false);
        }
        if let Some(files) = conflicts {
            let files: Vec<String> = files
                .iter()
                .map(|file| file.display().to_string())
                .collect();
            let why = format!(
                "{} conflicts with the default branch in: {}",
                pull.name,
                files.join(", ")
            );
            self.rework(
                verification,
                work,
                GateKind::FitsOnMain,
                &why,
                std::slice::from_ref(&why),
                &pull,
            )
            .await?;
            return Ok(true);
        }
        let facts = self.failed_again(source, &verified, &pull.name).await;
        let headline = format!("the checks of {} failed at commit {}", pull.name, verified);
        self.rework(
            verification,
            work,
            GateKind::ChecksAreGreen,
            &headline,
            &facts,
            &pull,
        )
        .await?;
        Ok(true)
    }

    /// Reads the checks of a commit of held work in detail only where its pull request's light look
    /// does not already tell them and changed since they were last read. Otherwise the light look
    /// is taken as it is, and what it cannot tell counts as still waiting.
    async fn held_checks_if_changed(
        &self,
        source: &RepoSource,
        branch: &BranchName,
        verified: &CommitId,
        look: &PullLook,
    ) -> Result<CiState, Trouble> {
        if look.head.as_ref() == Some(verified) {
            match look.checks {
                Some(state @ (CiState::Passed | CiState::Absent)) => {
                    self.signs().held_green.insert(verified.clone());
                    return Ok(state);
                }
                Some(state @ (CiState::Pending | CiState::Unreported)) => return Ok(state),
                Some(CiState::Failed) | None => {}
            }
        }
        if !self.detail_due(source, branch, look) {
            return Ok(CiState::Pending);
        }
        let was_rerun = self.signs().rerun.contains(verified);
        let state = self.held_checks(source, verified).await?;
        if !was_rerun && self.signs().rerun.contains(verified) {
            self.forget_detail(source, branch);
        }
        Ok(state)
    }

    /// Reads the checks of a commit of held work, and remembers a commit whose checks passed so
    /// the forge is not asked again. Checks that failed once are run once more and count as still
    /// waiting; only checks that failed after that say `Failed`.
    async fn held_checks(
        &self,
        source: &RepoSource,
        commit: &CommitId,
    ) -> Result<CiState, Trouble> {
        match self.checks_at(source, commit).await? {
            CiState::Failed if !self.signs().rerun.contains(commit) => {
                self.ports
                    .forge()
                    .rerun_failed(source, commit)
                    .await
                    .map_err(read)?;
                self.signs().rerun.insert(commit.clone());
                Ok(CiState::Pending)
            }
            state @ (CiState::Passed | CiState::Absent) => {
                self.signs().held_green.insert(commit.clone());
                Ok(state)
            }
            state @ (CiState::Pending | CiState::Unreported | CiState::Failed) => Ok(state),
        }
    }

    /// Makes landing work held at a removed gate the duty of this plume, if it holds nothing.
    pub(super) fn take_up_merging(
        &self,
        verification: ItemName,
        repo: RepoName,
    ) -> Result<(), Trouble> {
        self.ledger.change(|record| {
            if matches!(record.duty, Duty::Free) {
                record.duty = Duty::Merging {
                    item: verification,
                    repo,
                };
            }
        })?;
        Ok(())
    }

    pub(super) async fn merge_settled(&self, work: &ItemName) -> Result<(), Trouble> {
        self.report_landed(work, &[]).await
    }

    /// Settles the merge of work that reached the default branch, saying which kept pictures it
    /// changed.
    async fn merge_landed(
        &self,
        work: &ItemName,
        source: &RepoSource,
        commit: &CommitId,
    ) -> Result<(), Trouble> {
        let pictures = self.kept_pictures(source, commit).await?;
        self.report_landed(work, &pictures).await
    }

    async fn merge_held_work_landed(
        &self,
        work: &ItemName,
        source: &RepoSource,
        cards: &[Card],
    ) -> Result<(), Trouble> {
        let landed = self
            .ports
            .forge()
            .find(source, &BranchName::for_item(work))
            .await
            .map_err(opened)?
            .and_then(|pull| pull.merge_commit);
        if let Some(commit) = landed {
            self.watch_release(work, source, &commit);
        }
        let Some(verification) = passing_verification(work, cards) else {
            return self.merge_settled(work).await;
        };
        let reviewed = self
            .read(&verification)
            .await?
            .result
            .and_then(|result| result.final_commit);
        match reviewed {
            Some(commit) => self.merge_landed(work, source, &commit).await,
            None => self.merge_settled(work).await,
        }
    }

    async fn kept_pictures(
        &self,
        source: &RepoSource,
        commit: &CommitId,
    ) -> Result<Vec<Line>, Trouble> {
        match self.ports.workspaces().changes(source, commit).await {
            Ok(changes) => Ok(changes
                .files
                .iter()
                .map(|file| file.display().to_string())
                .filter(|path| screen_of(path).is_some())
                .flat_map(|path| Line::parse(&path))
                .collect()),
            Err(MergeabilityError::UnknownCommit(_)) => Ok(Vec::new()),
            Err(error) => Err(merging(error)),
        }
    }

    async fn report_landed(&self, work: &ItemName, pictures: &[Line]) -> Result<(), Trouble> {
        match self.board().report_landed(work, pictures).await {
            Ok(()) | Err(ReportMergeError::NotFound | ReportMergeError::NotDoneWork) => Ok(()),
            Err(
                error @ (ReportMergeError::Contended
                | ReportMergeError::InvalidFields(_)
                | ReportMergeError::ServerUnreachable(_)
                | ReportMergeError::BoardUnavailable
                | ReportMergeError::ServerMisbehaved(_)),
            ) => Err(Trouble::server(&error)),
        }
    }

    async fn let_go(&self, work: &ItemName) -> Result<(), Trouble> {
        let by: PlumeName = self.ledger.record().setup.plume;
        let withdrawn = self
            .board()
            .withdraw(work, &by, &Remark::pull_request_closed())
            .await;
        match withdrawn {
            Ok(_)
            | Err(
                WithdrawItemError::NotFound
                | WithdrawItemError::HeldBy { .. }
                | WithdrawItemError::AwaitsAnswer { .. }
                | WithdrawItemError::AlreadyDone,
            ) => Ok(()),
            Err(
                error @ (WithdrawItemError::Contended
                | WithdrawItemError::InvalidFields(_)
                | WithdrawItemError::ServerUnreachable(_)
                | WithdrawItemError::BoardUnavailable
                | WithdrawItemError::ServerMisbehaved(_)),
            ) => Err(Trouble::server(&error)),
        }
    }

    async fn reopened(&self, work: &ItemName, source: &RepoSource) -> Result<(), Trouble> {
        let branch = BranchName::for_item(work);
        let pull = self
            .ports
            .forge()
            .find_or_open(source, &branch, "")
            .await
            .map_err(opened)?;
        self.report_wait(work, "its pull request was reopened", &pull, None)
            .await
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
        &self,
        item: &ItemName,
        repo: &RepoSource,
        verified: &CommitId,
        pull: &PullRequest,
        gates: &MergeGates,
    ) -> Result<Landing, Trouble> {
        if pull.merged {
            return Ok(Landing::Merged(pull.merge_commit.clone()));
        }
        let commit = if pull.head == *verified {
            verified
        } else {
            let moved = format!(
                "the branch of {} moved on to {} with more than the default branch \
                 since {verified} was verified",
                pull.name, pull.head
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
        for gate in gates.gates() {
            let held = match gate {
                Gate::FitsOnMain => self.fits_on_main(repo, commit, pull).await?,
                Gate::ChecksAreGreen => self.checks_are_green(repo, commit, pull).await?,
                Gate::YourApproval(approval) => self.approved(repo, commit, *approval).await?,
                Gate::RunCommand(command) => self.runs_command(repo, commit, command).await?,
                Gate::CostLimit(limit) => self.within_cost(item, *limit).await?,
                Gate::MatchesItsSpec | Gate::DesignSignOff => None,
            };
            if let Some(landing) = held {
                return Ok(landing);
            }
        }
        self.merge_by_rebase_or_squash(item, repo, pull, commit)
            .await
    }

    async fn approved(
        &self,
        repo: &RepoSource,
        commit: &CommitId,
        approval: Approval,
    ) -> Result<Option<Landing>, Trouble> {
        if approval == Approval::Everything {
            return Ok(Some(Landing::HeldForApproval));
        }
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
            return Ok(Some(Landing::Guarded(guarded)));
        }
        let scripts: Vec<(String, &str)> = changes
            .scripts
            .iter()
            .map(|(file, text)| (file.display().to_string(), text.as_str()))
            .collect();
        let stored: Vec<String> =
            StoredData::changed_by(scripts.iter().map(|(file, text)| (file.as_str(), *text)))
                .into_iter()
                .map(str::to_owned)
                .collect();
        Ok((!stored.is_empty()).then_some(Landing::StoredData(stored)))
    }

    async fn runs_command(
        &self,
        repo: &RepoSource,
        commit: &CommitId,
        command: &CheckCommand,
    ) -> Result<Option<Landing>, Trouble> {
        let passed = (commit.clone(), command.clone());
        if self.signs().ran.contains(&passed) {
            return Ok(None);
        }
        let Ok(_turn) = self.occupy_for_command() else {
            return Ok(Some(Landing::Waiting(Stage::Looking)));
        };
        let plume = self.ledger.record().setup.plume;
        let order = CheckoutOrder {
            plume: plume.clone(),
            repo: repo.clone(),
            commit: commit.clone(),
            keep_ignored: false,
        };
        let folder = self.ports.workspaces().open_checkout(&order).await?;
        let order = CheckOrder {
            command: command.clone(),
            folder,
            limit: self.pace_now().check,
            toolchain: self.toolchain(),
        };
        let scribe = Arc::new(Scribe::new(Arc::clone(&self.ledger)));
        let outcome = self.ports.checks().run(&order, scribe).await;
        let place = Place {
            plume,
            repo: repo.name.clone(),
        };
        let closed = self.ports.workspaces().close_checkout(&place).await;
        let outcome = outcome?;
        self.ledger.clear_away().await?;
        closed?;
        let run = outcome.into_run(&order, 1);
        if run.passed {
            self.signs().ran.insert(passed);
            return Ok(None);
        }
        let mut facts = vec![format!("`{command}` failed at commit {commit}")];
        facts.extend(run.output.map(|output| output.to_string()));
        Ok(Some(Landing::CommandFailed(facts)))
    }

    /// What the work cost, counted once from the work its rework chain started with, whose cost
    /// already holds every verification and rework that followed it.
    async fn spent_on(&self, work: &ItemName) -> Result<Micros, Trouble> {
        let mut first = self.read(work).await?;
        while let Some(reworked) = first.card.reworks.clone() {
            first = self.read(&reworked).await?;
        }
        Ok(first.cost.priced)
    }

    async fn within_cost(
        &self,
        item: &ItemName,
        limit: Micros,
    ) -> Result<Option<Landing>, Trouble> {
        let work = self
            .read(item)
            .await?
            .card
            .verifies
            .unwrap_or_else(|| item.clone());
        let spent = self.spent_on(&work).await?;
        Ok((spent > limit).then(|| {
            Landing::OverCost(format!(
                "it cost more than the limit of ${}: ${} was spent",
                money(limit),
                money(spent)
            ))
        }))
    }

    async fn checks_are_green(
        &self,
        repo: &RepoSource,
        commit: &CommitId,
        pull: &PullRequest,
    ) -> Result<Option<Landing>, Trouble> {
        match self.checks_at(repo, commit).await? {
            CiState::Passed | CiState::Absent => Ok(None),
            CiState::Pending | CiState::Unreported => Ok(Some(Landing::Waiting(Stage::Checks))),
            CiState::Failed if !self.signs().rerun.contains(commit) => {
                self.ports
                    .forge()
                    .rerun_failed(repo, commit)
                    .await
                    .map_err(read)?;
                self.signs().rerun.insert(commit.clone());
                Ok(Some(Landing::Waiting(Stage::Checks)))
            }
            CiState::Failed => Ok(Some(Landing::ChecksFailed(
                self.failed_again(repo, commit, &pull.name).await,
            ))),
        }
    }

    async fn fits_on_main(
        &self,
        repo: &RepoSource,
        commit: &CommitId,
        pull: &PullRequest,
    ) -> Result<Option<Landing>, Trouble> {
        let mergeable = self
            .ports
            .workspaces()
            .mergeability(repo, commit)
            .await
            .map_err(merging)?;
        let Mergeability::Conflicts(files) = mergeable else {
            return Ok(None);
        };
        let files: Vec<String> = files
            .iter()
            .map(|file| file.display().to_string())
            .collect();
        Ok(Some(Landing::Conflicts(format!(
            "{} conflicts with the default branch in: {}",
            pull.name,
            files.join(", ")
        ))))
    }

    async fn merge_by_rebase_or_squash(
        &self,
        item: &ItemName,
        repo: &RepoSource,
        pull: &PullRequest,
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
            self.signs().refused_since.remove(commit);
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
            Err(MergeError::Conflict) => Ok(Landing::Conflicts(format!(
                "{} conflicts with the default branch",
                pull.name
            ))),
            Err(MergeError::MethodNotAllowed) => {
                let now = self.ports.clock().now();
                let since = *self
                    .signs()
                    .refused_since
                    .entry(commit.clone())
                    .or_insert(now);
                if now < since.plus(self.ports.pace().merge_allowed) {
                    return Ok(Landing::Waiting(Stage::Looking));
                }
                self.signs().refused_since.remove(commit);
                Ok(Landing::Blocked(
                    "the repo allows neither rebase nor squash merges, or does not yet allow \
                     this merge"
                        .to_owned(),
                ))
            }
            Err(MergeError::Behind) => {
                let times = self.count_update(item, commit)?;
                Ok(Landing::Waiting(Stage::Updating { times }))
            }
            Err(MergeError::HeadMoved { .. } | MergeError::Computing) => {
                Ok(Landing::Waiting(Stage::Looking))
            }
            Err(MergeError::NotClean { state }) => Ok(Landing::Blocked(format!(
                "{} is not clean: {state}",
                pull.name
            ))),
            Err(MergeError::ForgeUnreachable(why)) => Err(Trouble::Remote(why)),
            Err(MergeError::OutOfAllowance(why)) => Err(Trouble::Allowance(why)),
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

fn passing_verification(work: &ItemName, cards: &[Card]) -> Option<ItemName> {
    cards
        .iter()
        .filter(|card| {
            card.verifies.as_ref() == Some(work)
                && matches!(
                    card.state,
                    CardState::Done {
                        verdict: Some(Verdict::Pass),
                        ..
                    }
                )
        })
        .max_by_key(|card| card.added_at)
        .map(|card| card.name.clone())
}

fn one_line(text: &str) -> Line {
    let joined = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let shown: String = joined.chars().take(MOST_LINE).collect();
    Line::parse(&shown).unwrap_or_else(|_| Line::unknown())
}
