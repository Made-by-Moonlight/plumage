use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::Duration;

use plumage_kernel::{CommitId, ItemName, Prose, UnixMillis};

use super::ledger::{Ledger, Scribe};
use super::pace::Backoff;
use super::session::{Ending, PROMPT, PROMPT_AGAIN, permissions};
use super::signal::{First, race};
use super::trouble::Trouble;
use crate::{
    ActOnClaimError, Admittance as _, AgentDoor as _, AgentSession, Assignee, BoardActions,
    ClaimAction, ClaimItemError, Clock as _, Doing, Duty, FilesKept, GiveBackError,
    HarnessSession as _, Harnesses, ItemDetail, Leftovers, PlumeRecord, RoostPorts, Seat,
    SessionLaunch, Standing, StartSessionError, Submission, Tally, full_reason,
};

pub(super) enum Rest {
    No,
    For(Duration),
    UntilAsked,
}

type Session<P> = AgentSession<<P as RoostPorts>::Board, <P as RoostPorts>::Workspaces>;

enum Found<P: RoostPorts> {
    Nothing,
    AwaitingCheck(ItemName),
    Work(ItemName, Box<Session<P>>),
}

/// Looks after one plume: finds it work, runs one session at a time, and ends each one fully
/// before the next.
///
/// It can be stopped or killed at any moment. Everything it needs to carry on is in the plume's
/// record and on the board, so a new keeper for the same record picks up where this one was.
pub struct Keeper<P: RoostPorts> {
    pub(super) ports: Arc<P>,
    pub(super) ledger: Arc<Ledger<P>>,
    ask: Backoff,
    pub(super) retry: Backoff,
    remote_failed: bool,
    /// When the server will let go of the paused claim, by its own clock.
    pub(super) pause_ends: Option<UnixMillis>,
}

impl<P: RoostPorts> Drop for Keeper<P> {
    fn drop(&mut self) {
        self.ledger.asks.has_ended();
    }
}

pub(super) fn submission_on(item: &ItemDetail) -> Option<Submission> {
    item.result.as_ref().map(|result| Submission {
        summary: result.summary.clone(),
        final_commit: result.final_commit.clone(),
    })
}

impl<P: RoostPorts> Keeper<P> {
    pub(super) fn new(ports: Arc<P>, ledger: Arc<Ledger<P>>) -> Self {
        let (ask, retry) = (ports.pace().ask, ports.pace().retry);
        Self {
            ports,
            ledger,
            ask: Backoff::new(ask),
            retry: Backoff::new(retry),
            remote_failed: false,
            pause_ends: None,
        }
    }

    /// Runs until asked to stop, and returns once nothing of the plume is running.
    pub async fn run(mut self) {
        let ledger = Arc::clone(&self.ledger);
        while !ledger.asks.stopping() {
            let paused = ledger.asks.paused();
            let stepped = if paused {
                self.sit_out().await
            } else {
                self.pause_ends = None;
                self.step().await
            };
            let rest = match stepped {
                Ok(rest) => rest,
                Err(trouble) => self.hold_off(&trouble),
            };
            match rest {
                Rest::No => {}
                Rest::For(wait) => {
                    let asked = race(
                        self.ports.clock().sleep(wait),
                        ledger.asks.anything_asked(paused),
                    );
                    if let First::Right(()) = asked.await {
                        self.retry.reset();
                    }
                }
                Rest::UntilAsked => ledger.asks.anything_asked(paused).await,
            }
        }
        ledger.show(Doing::Stopped);
    }

    fn hold_off(&mut self, trouble: &Trouble) -> Rest {
        let why = trouble.words();
        if let Trouble::Damaged(_) = trouble {
            return match self.give_up_on_plume(why) {
                Ok(rest) => rest,
                Err(unrecorded) => self.hold_off(&unrecorded),
            };
        }
        self.remote_failed = matches!(trouble, Trouble::Remote(_));
        let wait = self.retry.step();
        let until = self.ports.clock().now().plus(wait);
        self.ledger.show(Doing::Held { why, until });
        Rest::For(wait)
    }

    fn give_up_on_plume(&self, why: impl Into<String>) -> Result<Rest, Trouble> {
        let why = why.into();
        self.ledger.change(|record| record.faulty = Some(why))?;
        Ok(Rest::No)
    }

    async fn step(&mut self) -> Result<Rest, Trouble> {
        self.ledger.clear_away().await?;
        if let Some(why) = self.ledger.record().faulty {
            self.ledger.show(Doing::Faulty { why });
            return Ok(Rest::UntilAsked);
        }
        let ledger = Arc::clone(&self.ledger);
        let Some(found) = ledger.asks.unless_halted(self.find_work()).await else {
            return Ok(Rest::No);
        };
        let found = found?;
        self.remote_failed = false;
        match found {
            Found::Nothing => {
                self.retry.reset();
                ledger.show(Doing::Idle);
                Ok(Rest::For(self.ask.step()))
            }
            Found::AwaitingCheck(item) => {
                self.retry.reset();
                ledger.show(Doing::AwaitingCheck { item });
                Ok(Rest::For(self.ports.pace().renew))
            }
            Found::Work(item, session) => {
                self.ask.reset();
                self.work(item, *session).await
            }
        }
    }

    pub(super) fn board(&self) -> BoardActions<'_, P::Board> {
        BoardActions {
            api: self.ports.board(),
        }
    }

    /// Takes the plume's item before any harness starts, so a plume without work costs nothing.
    /// The claim is the server's one atomic step, and `whoami` is answered with the same item.
    async fn find_work(&self) -> Result<Found<P>, Trouble> {
        let mut duty = self.ledger.record().duty;
        if let Duty::Working { item, .. } | Duty::Submitted { item } = &duty
            && !self.keep_hold(item).await?
        {
            self.ledger.change(|record| record.duty = Duty::Free)?;
            duty = Duty::Free;
        }
        match duty {
            Duty::Submitted { item } => Ok(Found::AwaitingCheck(item)),
            Duty::Working {
                item,
                submitted_before,
            } => {
                let now = self.read(&item).await?;
                if submission_on(&now) == submitted_before {
                    let session = self.open().await?;
                    return Ok(Found::Work(item, Box::new(session)));
                }
                self.ledger
                    .change(|record| record.duty = Duty::Submitted { item: item.clone() })?;
                Ok(Found::AwaitingCheck(item))
            }
            Duty::Free => {
                let remote_answers = if self.remote_failed {
                    Some(self.open().await?)
                } else {
                    None
                };
                let setup = self.ledger.record().setup;
                let assignee = Assignee {
                    plume: setup.plume,
                    repo: setup.repo.name,
                    tags: setup.tags,
                };
                let offered = self.board().assign_item(&assignee).await;
                let Some(card) = offered.map_err(|error| Trouble::server(&error))? else {
                    return Ok(Found::Nothing);
                };
                self.begin(&card.name).await?;
                let session = match remote_answers {
                    Some(session) => session,
                    None => self.open().await?,
                };
                Ok(Found::Work(card.name, Box::new(session)))
            }
        }
    }

    pub(super) async fn read(&self, item: &ItemName) -> Result<ItemDetail, Trouble> {
        let shown = self.board().show(item).await;
        shown.map_err(|error| Trouble::server(&error))
    }

    /// Notes that the plume works on this item from now on.
    pub(super) async fn begin(&self, item: &ItemName) -> Result<(), Trouble> {
        let submitted_before = submission_on(&self.read(item).await?);
        self.ledger.change(|record| {
            record.tally.unfinished = 0;
            record.tally.broken_off = 0;
            record.conversation = None;
            record.duty = Duty::Working {
                item: item.clone(),
                submitted_before,
            };
        })?;
        Ok(())
    }

    async fn open(&self) -> Result<Session<P>, Trouble> {
        let setup = self.ledger.record().setup;
        let seat = Seat {
            plume: setup.plume,
            tags: setup.tags,
            repo: setup.repo,
        };
        let (board, workspaces) = (self.ports.board().clone(), self.ports.workspaces().clone());
        Ok(AgentSession::open(board, workspaces, seat).await?)
    }

    /// Renews the plume's claim, or takes it again if it lapsed and nobody else has the item.
    /// `false` means the plume no longer has it.
    pub(super) async fn keep_hold(&self, item: &ItemName) -> Result<bool, Trouble> {
        let plume = self.ledger.record().setup.plume;
        match self.board().act(item, &plume, ClaimAction::Renew).await {
            Ok(_) => return Ok(true),
            Err(ActOnClaimError::LeaseExpired) => {}
            Err(
                ActOnClaimError::NotFound
                | ActOnClaimError::NotClaimed
                | ActOnClaimError::ClaimedByOther { .. }
                | ActOnClaimError::AlreadyDone,
            ) => return Ok(false),
            Err(
                error @ (ActOnClaimError::Contended
                | ActOnClaimError::InvalidFields(_)
                | ActOnClaimError::ServerUnreachable(_)
                | ActOnClaimError::BoardUnavailable
                | ActOnClaimError::ServerMisbehaved(_)),
            ) => return Err(Trouble::server(&error)),
        }
        match self.board().claim(item, &plume).await {
            Ok(_) => Ok(true),
            Err(
                ClaimItemError::NotFound
                | ClaimItemError::ClaimedByOther { .. }
                | ClaimItemError::AlreadyDone
                | ClaimItemError::OwnWork
                | ClaimItemError::NeedsPerson,
            ) => Ok(false),
            Err(
                error @ (ClaimItemError::Contended
                | ClaimItemError::InvalidFields(_)
                | ClaimItemError::ServerUnreachable(_)
                | ClaimItemError::BoardUnavailable
                | ClaimItemError::ServerMisbehaved(_)),
            ) => Err(Trouble::server(&error)),
        }
    }

    async fn work(&mut self, item: ItemName, session: Session<P>) -> Result<Rest, Trouble> {
        let PlumeRecord {
            setup,
            conversation,
            ..
        } = self.ledger.record();
        let mut definitions = self.ports.definitions().iter();
        let Some(harness) = definitions.find(|known| known.name == setup.harness) else {
            let why = format!("this roost knows no harness called {}", setup.harness);
            return self.give_up_on_plume(why);
        };
        let workspace = session.folder().to_owned();
        let admitted = self.ports.door().admit(session)?;
        let mut launch = SessionLaunch {
            harness: harness.clone(),
            workspace,
            mcp_servers: vec![admitted.mcp_server().clone()],
            instructions: String::new(),
            model: setup.model,
            mode: None,
            permissions: permissions(),
            resume: conversation
                .filter(|cut_short| cut_short.item == item)
                .map(|cut_short| cut_short.session),
        };
        let ledger = Arc::clone(&self.ledger);
        ledger.show(Doing::Starting { item });
        let mut started = self.launch(&launch).await;
        if launch.resume.is_some() && matches!(started, Some(Err(_))) {
            ledger.clear_away().await?;
            ledger.change(|record| record.conversation = None)?;
            launch.resume = None;
            started = self.launch(&launch).await;
        }
        let running = match started {
            Some(Ok(running)) => running,
            Some(Err(error)) => {
                ledger.clear_away().await?;
                return Err(match error {
                    StartSessionError::NotRecorded(error) => error.into(),
                    error @ (StartSessionError::BadWorkspace(_)
                    | StartSessionError::CannotLaunch { .. }
                    | StartSessionError::Exited { .. }
                    | StartSessionError::TimedOut
                    | StartSessionError::LoginRequired
                    | StartSessionError::CannotResume
                    | StartSessionError::ModelRefused { .. }
                    | StartSessionError::ModeRefused { .. }
                    | StartSessionError::Refused(_)
                    | StartSessionError::Misbehaved(_)) => Trouble::harness(&error),
                });
            }
            None => return ledger.clear_away().await.map(|()| Rest::No),
        };
        let carried_on = launch.resume.is_some();
        let prompt = if carried_on { PROMPT_AGAIN } else { PROMPT };
        let following = self.follow(&running, &admitted, prompt);
        let ending = ledger.asks.unless_halted(following).await;
        let stopped = if ending.is_none() && ledger.asks.paused() {
            running.stop_now().await
        } else {
            running.stop().await
        };
        drop(running);
        stopped?;
        ledger.clear_away().await?;
        if ending.is_some() {
            ledger.change(|record| record.conversation = None)?;
        } else if ledger.asks.paused() {
            self.show_paused(None);
        }
        let handed_back = race(admitted.end(), ledger.asks.stop_asked()).await;
        match (ending, handed_back) {
            (_, First::Left(None) | First::Right(())) => Ok(Rest::No),
            (None, First::Left(Some(session))) => {
                self.surface(&session).await?;
                Ok(Rest::No)
            }
            (Some(_), First::Left(Some(session)))
                if carried_on && matches!(session.standing(), Standing::NothingAsked) =>
            {
                Ok(Rest::No)
            }
            (Some(ending), First::Left(Some(session))) => self.settle(ending, session).await,
        }
    }

    /// `None` if the roost was asked to pause or stop meanwhile.
    async fn launch(
        &self,
        launch: &SessionLaunch,
    ) -> Option<Result<<P::Harnesses as Harnesses>::Session, StartSessionError>> {
        if !self.ledger.asks.may_start() {
            return None;
        }
        let scribe = Arc::new(Scribe::new(Arc::clone(&self.ledger)));
        let starting = self.ports.harnesses().start(launch, scribe);
        self.ledger.asks.unless_halted(starting).await
    }

    /// Decides what a session that ended means for the plume. Nothing of it is running any more.
    async fn settle(&mut self, ending: Ending, session: Session<P>) -> Result<Rest, Trouble> {
        self.surface(&session).await?;
        let limits = self.ports.pace().clone();
        match session.standing() {
            Standing::Submitted { item, .. } => {
                self.retry.reset();
                self.ledger.change(|record| {
                    record.tally = Tally::default();
                    record.duty = Duty::Submitted { item };
                })?;
                Ok(Rest::No)
            }
            Standing::Judged { .. } | Standing::GaveUp { .. } => {
                self.retry.reset();
                self.ledger.change(|record| {
                    record.tally = Tally::default();
                    record.duty = Duty::Free;
                })?;
                Ok(Rest::No)
            }
            Standing::NoWork | Standing::ClaimLost { .. } => self.lost(limits.unfinished),
            Standing::RemoteUnreachable { why, .. } => Err(Trouble::Remote(why)),
            Standing::Unanswered { why } => Err(Trouble::Server(why)),
            Standing::WorkspaceFailed { problem, .. } => {
                self.ledger.change(|record| {
                    record.tally.no_files += 1;
                    record.duty = Duty::Free;
                })?;
                if let Some(what) = problem.damage() {
                    return Err(Trouble::Damaged(what.to_owned()));
                }
                let why = full_reason(&*problem);
                let times = self.ledger.record().tally.no_files;
                if times >= limits.no_files {
                    return self.give_up_on_plume(format!(
                        "its files could not be made ready {times} times in a row, last because \
                         {why}"
                    ));
                }
                Err(Trouble::Workspace(why))
            }
            Standing::NothingAsked => self.never_asked(ending, limits.never_asked),
            Standing::Working { item, unheard } => {
                if ending == Ending::ClaimLost {
                    return self.lost(limits.unfinished);
                }
                if let Some(why) = unheard {
                    return Err(Trouble::Server(why));
                }
                let broke_off = matches!(ending, Ending::Failed(_));
                self.ledger.change(|record| {
                    if broke_off {
                        record.tally.broken_off += 1;
                    } else {
                        record.tally.unfinished += 1;
                    }
                    record.tally.lost = 0;
                    record.tally.no_files = 0;
                    record.tally.never_asked = 0;
                })?;
                let why = unfinished_because(&ending);
                let tally = self.ledger.record().tally;
                if tally.unfinished >= limits.unfinished {
                    return self.give_back(&item, tally.unfinished, &why, session).await;
                }
                if tally.broken_off >= limits.broken_off {
                    return self.give_back(&item, tally.broken_off, &why, session).await;
                }
                Err(Trouble::Harness(format!("a session on {item} {why}")))
            }
        }
    }

    /// Keeps what the session could not write on an item where a person can see it.
    async fn surface(&self, session: &Session<P>) -> Result<(), Trouble> {
        let mut notices = Vec::new();
        for leftovers in session.unrecorded_leftovers() {
            let reading = self.read(&leftovers.item);
            let known = match self.ledger.asks.unless_halted(reading).await {
                Some(Ok(item)) => commits_on(&item),
                Some(Err(_)) | None => Vec::new(),
            };
            notices.extend(left_behind(leftovers, &known));
        }
        if let Standing::WorkspaceFailed {
            item,
            problem,
            not_released,
            not_logged,
        } = session.standing()
            && (not_released.is_some() || not_logged.is_some())
        {
            let why = full_reason(&*problem);
            notices.push(format!(
                "{item} could not be given back properly; its files were not ready: {why}"
            ));
        }
        self.ledger
            .change(|record| record.notices.append(&mut notices))?;
        Ok(())
    }

    fn lost(&mut self, limit: u32) -> Result<Rest, Trouble> {
        self.ledger.change(|record| {
            record.tally.lost += 1;
            record.duty = Duty::Free;
        })?;
        let times = self.ledger.record().tally.lost;
        if times >= limit {
            return self.give_up_on_plume(format!(
                "it lost its claim in {times} sessions in a row; check that the server's lease is \
                 longer than {:?} and that no other roost runs a plume with this name",
                self.ports.pace().renew
            ));
        }
        Ok(Rest::For(self.ask.step()))
    }

    fn never_asked(&self, ending: Ending, limit: u32) -> Result<Rest, Trouble> {
        let how = match ending {
            Ending::Failed(why) => return Err(Trouble::Harness(why)),
            Ending::ClaimLost => return Ok(Rest::No),
            Ending::Turn(last_words) if last_words.is_empty() => "said nothing".to_owned(),
            Ending::Turn(last_words) => format!("ended with {last_words:?}"),
            Ending::Quiet => "went quiet".to_owned(),
            Ending::RanTooLong | Ending::Lingered => "ran for too long".to_owned(),
        };
        self.ledger.change(|record| record.tally.never_asked += 1)?;
        let times = self.ledger.record().tally.never_asked;
        if times >= limit {
            return self.give_up_on_plume(format!(
                "its agent never called `whoami` in {times} sessions in a row; the last one {how}"
            ));
        }
        Ok(Rest::No)
    }

    /// Gives an item back on the agent's behalf, with its files saved and the reason in its log.
    async fn give_back(
        &mut self,
        item: &ItemName,
        times: u32,
        why: &str,
        mut session: Session<P>,
    ) -> Result<Rest, Trouble> {
        let ledger = Arc::clone(&self.ledger);
        let reason = format!(
            "{times} sessions in a row ended without submitting or releasing it. The last one {why}"
        );
        let reason = Prose::parse(&reason).map_err(|error| Trouble::harness(&error))?;
        loop {
            let releasing = session.release(reason.clone());
            let Some(released) = ledger.asks.unless_halted(releasing).await else {
                return Ok(Rest::No);
            };
            match released {
                Ok(FilesKept::Failed(error)) => {
                    let why = full_reason(&error);
                    ledger.change(|record| {
                        record.notices.push(format!(
                            "{item} was given back, but its files are only in the workspace: {why}"
                        ));
                    })?;
                    break;
                }
                Ok(FilesKept::On(_) | FilesKept::NothingNew | FilesKept::ThrownAway)
                | Err(
                    GiveBackError::ClaimLost
                    | GiveBackError::NoItemYet
                    | GiveBackError::SessionOver,
                ) => break,
                Err(error @ (GiveBackError::ReasonNotSaved(_) | GiveBackError::NotReleased(_))) => {
                    if let Rest::For(wait) = self.hold_off(&Trouble::server(&error)) {
                        let sleep = self.ports.clock().sleep(wait);
                        race(sleep, ledger.asks.anything_asked(false)).await;
                    }
                }
            }
        }
        ledger.change(|record| {
            record.tally.unfinished = 0;
            record.tally.broken_off = 0;
            record.tally.given_back += 1;
            record.duty = Duty::Free;
        })?;
        let given_back = ledger.record().tally.given_back;
        if given_back >= self.ports.pace().given_back {
            return self.give_up_on_plume(format!(
                "it finished none of its last {given_back} items, though it had {times} sessions \
                 for each; the last one {why}"
            ));
        }
        Ok(Rest::No)
    }
}

fn unfinished_because(ending: &Ending) -> String {
    match ending {
        Ending::Turn(last_words) if last_words.is_empty() => {
            "ended its turn without submitting it".to_owned()
        }
        Ending::Turn(last_words) => {
            format!("ended its turn without submitting it, saying {last_words:?}")
        }
        Ending::Failed(why) => format!("failed: {why}"),
        Ending::Quiet => "went quiet and was stopped".to_owned(),
        Ending::RanTooLong => "ran for too long and was stopped".to_owned(),
        Ending::Lingered | Ending::ClaimLost => "was stopped".to_owned(),
    }
}

fn commits_on(item: &ItemDetail) -> Vec<CommitId> {
    let submitted = item
        .result
        .iter()
        .filter_map(|result| result.final_commit.clone());
    let logged = item
        .progress
        .iter()
        .filter_map(|entry| entry.commit.clone());
    submitted.chain(logged).collect()
}

/// `None` if the item already names all there is, as submitted or in its log.
fn left_behind(leftovers: &Leftovers, known: &[CommitId]) -> Option<String> {
    let branches: BTreeSet<&str> = leftovers
        .saved
        .iter()
        .filter(|saved| !known.contains(&saved.commit))
        .map(|saved| saved.branch.as_str())
        .collect();
    let saved = branches.iter().map(|branch| format!("saved on {branch}"));
    let kept = leftovers
        .kept
        .iter()
        .map(|kept| format!("kept whole at {}", kept.display()));
    let dropped = match leftovers.dropped.len() {
        0 => None,
        count => Some(format!("{count} ignored files deleted")),
    };
    let what: Vec<String> = saved.chain(kept).chain(dropped).collect();
    (!what.is_empty()).then(|| {
        format!(
            "work left on {} is not in its log: {}",
            leftovers.item,
            what.join(", ")
        )
    })
}
