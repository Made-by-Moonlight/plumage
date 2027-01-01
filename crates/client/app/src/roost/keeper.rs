use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::num::NonZeroU32;
use std::ops::Deref;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use plumage_client_domain::{chain_for, first_usable};
use plumage_kernel::{
    CheckCommand, CommitId, Craft, ItemLevel, ItemName, Line, ProjectId, Prose, ReleaseReason,
    RepoName, UnixMillis, WorkId,
};

use super::ledger::{Ledger, Scribe};
use super::merging::Merge;
use super::pace::{Backoff, Pace};
use super::releasing::Landed;
use super::roster::{Known, SetAside, Slot};
use super::session::{Ending, PROMPT, PROMPT_AGAIN, permissions};
use super::signal::{First, Order, race};
use super::sweeping::{
    HELD_BACK_SLOWDOWN, READS_KEPT, not_removed, removed, with_build_jobs, with_debug_info,
};
use super::tending::{Tender, is_changed};
use super::trouble::Trouble;
use crate::agent::{Files, checks_failed, failed_checks, failing_checks};
use crate::{
    ActOnClaimError, Admittance as _, AgentDoor as _, AgentSession, Assigned, Awaited,
    BoardActions, BoardApi as _, BoardApiError, Card, CardState, CheckRun, ClaimAction,
    ClaimItemError, Clock as _, Conversation, Doing, Duty, FilesKept, GiveBackError,
    HarnessDefinition, HarnessMissing, HarnessSession, Harnesses, ItemChanges, ItemDetail,
    Leftovers, Offered, Place, PlumeRecord, PlumeSetup, RemoteAddress, RepoSource, Role,
    RoostPorts, RunReport, Seat, SessionId, SessionLaunch, Stage, Standing, StartSessionError,
    Tally, Toolchain, Waiting, Workspaces as _, full_reason,
};
use crate::{Crossing, crossing, crossings};
use crate::{GitIdentity, NO_IDENTITY};

pub(super) enum Rest {
    No,
    For(Duration),
    UntilAsked,
    /// The plume was removed. There is nothing left to keep.
    Gone,
}

/// How many handed in items of one plume may wait for their checks at once. Every one of them may
/// come back to the same plume, and work started meanwhile does not have theirs, so more would
/// mostly add conflicts. Work that waits to be merged holds no claim and is not counted.
const MOST_HANDED_IN: usize = 2;

/// How long a plume may go without a status before its next tool result reminds it.
const STALE_STATUS_AFTER: Duration = Duration::from_mins(10);

pub(super) type Session<P> = AgentSession<<P as RoostPorts>::Board, <P as RoostPorts>::Workspaces>;

enum Found<P: RoostPorts> {
    Nothing,
    /// The roost has no repo to take work from.
    NoRepos,
    /// What the plume has to do changed. Look again.
    Changed,
    /// A release waits to be installed, so nothing new is taken.
    Closed,
    /// This many plumes hold work, which is as many as the roost allows.
    Full(NonZeroU32),
    ToCheck(Box<ItemDetail>),
    /// As much of what it handed in waits as may, this item for longest.
    HandedInEnough(ItemName),
    /// The item it was given overlaps work in progress too much, and was given back.
    HeldBack(Box<ItemDetail>, Box<Crossing>),
    OutOfTries(Box<ItemDetail>, u32),
    /// The project of the item was suspended, and no session is to go on with it.
    Suspended(Box<ItemDetail>),
    Work {
        item: ItemName,
        session: Box<Session<P>>,
        /// What an agent that submitted before has to hear.
        news: Option<String>,
    },
}

/// What became of the plume's claim on an item.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Hold {
    Ours,
    /// Ours, but its project was suspended and its session is to save the work and end. Work that is
    /// submitted already only finishes its checks.
    OursToEnd,
    /// Somebody said that the item is done.
    Done,
    Lost,
}

impl Hold {
    pub(super) fn is_ours(self) -> bool {
        match self {
            Hold::Ours | Hold::OursToEnd => true,
            Hold::Done | Hold::Lost => false,
        }
    }

    fn on(card: &Card) -> Self {
        if card.suspended_at_once().is_some() {
            Hold::OursToEnd
        } else {
            Hold::Ours
        }
    }
}

pub(super) fn suspended_because(card: &Card) -> String {
    let project = card
        .project
        .as_ref()
        .map_or_else(|| "its project".to_owned(), ToString::to_string);
    match &card.suspended {
        Some(suspension) => format!("{} suspended {project}", suspension.by),
        None => format!("{project} was suspended"),
    }
}

/// Looks after one plume: finds it work, runs one session at a time, and ends each one fully
/// before the next.
///
/// It can be stopped or killed at any moment. Everything it needs to carry on is in the plume's
/// record and on the board, so a new keeper for the same record picks up where this one was.
pub struct Keeper<P: RoostPorts> {
    desk: Desk<P>,
    pub(super) ask: Backoff,
    pub(super) retry: Backoff,
    /// The repo whose remote could not be reached last, to try before taking more work there.
    remote_failed: Option<RepoSource>,
    /// The server may have given the plume an item that nobody wrote down yet. A roost that was
    /// killed cannot tell, so this starts out true for a plume from before.
    pub(super) may_hold: bool,
    /// When the server will let go of the paused claim, by its own clock.
    pub(super) pause_ends: Option<UnixMillis>,
    /// The work whose chat a designer's running session answers in.
    pub(super) chatting: Option<(ProjectId, WorkId)>,
    /// An item was held since the build output was last removed. A roost that was killed cannot
    /// tell, so this starts out true.
    pub(super) unswept: bool,
    /// What sessions spent, not yet told to the board. A pause does not wait for the board.
    unreported: Vec<(Spent, RunReport)>,
    /// Work whose checks passed here, and whose pull request was not looked at yet.
    pub(super) awaiting: Option<(CommitId, Vec<CheckRun>)>,
    /// What the next session of the plume has to hear about its pull request.
    pub(super) pull_news: Option<String>,
    /// The failed jobs and log lines of the last pull request sent back for failed checks.
    pub(super) last_failure: Option<String>,
    /// When a plume that gave back too many items tries another. A restart starts the wait anew.
    next_trial: Option<UnixMillis>,
}

impl<P: RoostPorts> Deref for Keeper<P> {
    type Target = Desk<P>;

    fn deref(&self) -> &Desk<P> {
        &self.desk
    }
}

impl<P: RoostPorts> Drop for Keeper<P> {
    fn drop(&mut self) {
        self.ledger.asks.has_ended();
    }
}

/// What a plume's keeper and the tender beside it both work from.
pub struct Desk<P: RoostPorts> {
    pub(super) ports: Arc<P>,
    pub(super) ledger: Arc<Ledger<P>>,
    pub(super) known: Arc<Mutex<Known<P>>>,
    signs: Arc<Mutex<Signs>>,
    occupied: Arc<Mutex<Occupant>>,
    by_tender: bool,
}

/// Who is using the plume's checkout folder, session trace and running session, none of which
/// two can share.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Occupant {
    #[default]
    Nobody,
    Keeper,
    Tender,
}

/// The keeper is at work in the plume's checkout.
#[derive(Debug)]
pub(super) struct KeeperAtWork;

/// Held while the keeper or the tender has the plume's checkout and session to itself.
pub(super) struct Occupying {
    occupied: Arc<Mutex<Occupant>>,
}

impl Drop for Occupying {
    fn drop(&mut self) {
        *self.occupied.lock().unwrap_or_else(PoisonError::into_inner) = Occupant::Nobody;
    }
}

impl<P: RoostPorts> Clone for Desk<P> {
    fn clone(&self) -> Self {
        Self {
            ports: Arc::clone(&self.ports),
            ledger: Arc::clone(&self.ledger),
            known: Arc::clone(&self.known),
            signs: Arc::clone(&self.signs),
            occupied: Arc::clone(&self.occupied),
            by_tender: self.by_tender,
        }
    }
}

impl<P: RoostPorts> Desk<P> {
    /// The same desk, for the tender, which may not use the plume's checkout while its keeper
    /// does.
    pub(super) fn for_tender(mut self) -> Self {
        self.by_tender = true;
        self
    }

    /// Takes the plume's checkout and session for `who`, unless the other has them.
    fn occupy(&self, who: Occupant) -> Option<Occupying> {
        let mut occupied = self.occupied.lock().unwrap_or_else(PoisonError::into_inner);
        if *occupied != Occupant::Nobody {
            return None;
        }
        *occupied = who;
        Some(Occupying {
            occupied: Arc::clone(&self.occupied),
        })
    }

    /// What the tender has to hold while it runs a command in the plume's checkout. The keeper
    /// holds it for the whole of a step, so its own work is never asked to take it. `None`
    /// where the keeper is at work.
    pub(super) fn occupy_for_command(&self) -> Result<Option<Occupying>, KeeperAtWork> {
        if !self.by_tender {
            return Ok(None);
        }
        self.occupy(Occupant::Tender).map(Some).ok_or(KeeperAtWork)
    }

    /// What sessions and checks started now find first on `PATH`, and the build jobs they may run
    /// at once while the machine is held to a limit.
    pub(super) fn toolchain(&self) -> Toolchain {
        let known = self.known.lock().unwrap_or_else(PoisonError::into_inner);
        let toolchain = self.with_shared_cache(known.toolchain.clone());
        let toolchain = with_debug_info(toolchain);
        with_build_jobs(toolchain, known.resource_limit.limit())
    }

    /// The pace for now: stretched while the machine is held to a limit.
    pub(super) fn pace_now(&self) -> Pace {
        let limited = self
            .known
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .resource_limit
            .limit()
            .is_some();
        let slowdown = if limited { HELD_BACK_SLOWDOWN } else { 1 };
        self.ports.pace().stretched(slowdown)
    }

    pub(super) fn signs(&self) -> MutexGuard<'_, Signs> {
        self.signs.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Every repo plumes here take work from now.
    pub(super) fn repos(&self) -> Vec<RepoSource> {
        let known = self.known.lock().unwrap_or_else(PoisonError::into_inner);
        known.repos.clone()
    }

    pub(super) fn known(&self) -> MutexGuard<'_, Known<P>> {
        self.known.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Where the roost reaches the repo, if it has it.
    pub(super) fn source(&self, repo: &RepoName) -> Result<RepoSource, Trouble> {
        let found = self.repos().into_iter().find(|one| one.name == *repo);
        found.ok_or_else(|| {
            Trouble::Workspace(format!(
                "this roost has no repo {repo}; add it with `plumage repo add {repo} REMOTE`"
            ))
        })
    }

    /// The repo the item is built or verified in: its own, or that of the work it verifies.
    pub(super) async fn repo_of(&self, item: &ItemDetail) -> Result<RepoName, Trouble> {
        let own = match (&item.brief.repo, &item.card.verifies) {
            (Some(repo), _) => Some(repo.clone()),
            (None, Some(work)) => self.read(work).await?.brief.repo,
            (None, None) => None,
        };
        own.ok_or_else(|| Trouble::Workspace(format!("{} names no repo", item.card.name)))
    }

    /// Renews the plume's claim, or takes it again if it lapsed and nobody else has the item.
    pub(super) async fn keep_hold(&self, item: &ItemName) -> Result<Hold, Trouble> {
        let plume = self.ledger.record().setup.plume;
        match self.board().act(item, &plume, ClaimAction::Renew).await {
            Ok(card) => return Ok(Hold::on(&card)),
            Err(ActOnClaimError::LeaseExpired) => {}
            Err(ActOnClaimError::AlreadyDone) => return Ok(Hold::Done),
            Err(
                ActOnClaimError::NotFound
                | ActOnClaimError::NotClaimed
                | ActOnClaimError::ClaimedByOther { .. },
            ) => return Ok(Hold::Lost),
            Err(
                error @ (ActOnClaimError::Contended
                | ActOnClaimError::InvalidFields(_)
                | ActOnClaimError::ServerUnreachable(_)
                | ActOnClaimError::BoardUnavailable
                | ActOnClaimError::ServerMisbehaved(_)),
            ) => return Err(Trouble::server(&error)),
        }
        match self.board().claim(item, &plume).await {
            Ok(card) => Ok(Hold::on(&card)),
            Err(ClaimItemError::AlreadyDone) => Ok(Hold::Done),
            Err(error) => passing(&error).map_or(Ok(Hold::Lost), Err),
        }
    }

    /// Forgets the item, which is behind the plume for good.
    pub(super) fn finished(&self) -> Result<(), Trouble> {
        self.ledger.change(|record| {
            record.tally = Tally::default();
            record.conversation = None;
            record.duty = Duty::Free;
        })?;
        Ok(())
    }

    pub(super) fn board(&self) -> BoardActions<'_, P::Board> {
        BoardActions {
            api: self.ports.board(),
        }
    }

    pub(super) async fn read(&self, item: &ItemName) -> Result<ItemDetail, Trouble> {
        let shown = self.board().show(item).await;
        shown.map_err(|error| Trouble::server(&error))
    }
}

/// What was seen of the forge. A restart sees it anew.
#[derive(Debug, Default)]
pub(super) struct Signs {
    /// The commits whose failed pull request checks were run again, which is done once.
    pub rerun: HashSet<CommitId>,
    /// The commits of work held for a person whose checks were seen passing, which are not read again.
    pub held_green: HashSet<CommitId>,
    /// The commits and the commands of a project's gate that passed on them.
    pub ran: HashSet<(CommitId, CheckCommand)>,
    /// The commits without any reported check, and since when each was seen so.
    pub without_checks: HashMap<CommitId, UnixMillis>,
    /// The commit whose pull request was last given a title, and that title.
    pub titled: Option<(CommitId, String)>,
    /// How often the forge was asked to bring the branch of a verified or handed in item up to
    /// date, and the commit it was at when that was last asked.
    pub updated: BTreeMap<ItemName, (CommitId, u32)>,
    /// The commits whose merge the forge refuses with both methods, and since when.
    pub refused_since: HashMap<CommitId, UnixMillis>,
    pub merges_looked_at: Option<UnixMillis>,
    /// When the forge was last asked about work that waits.
    pub forge_asked_at: Option<UnixMillis>,
    /// The items whose pull requests were seen to need nothing more from the sweep that closes
    /// pull requests of withdrawn and replaced work.
    pub pulls_swept: BTreeSet<ItemName>,
    /// The merges whose release runs are looked at, as long as one may still fail or be put right.
    pub landed: Vec<Landed>,
    pub releases_looked_at: Option<UnixMillis>,
}

impl<P: RoostPorts> Keeper<P> {
    pub(super) fn new(
        ports: Arc<P>,
        ledger: Arc<Ledger<P>>,
        known: Arc<Mutex<Known<P>>>,
        may_hold: bool,
    ) -> Self {
        let (ask, retry) = (ports.pace().ask, ports.pace().retry);
        Self {
            desk: Desk {
                ports,
                ledger,
                known,
                signs: Arc::default(),
                occupied: Arc::default(),
                by_tender: false,
            },
            ask: Backoff::new(ask),
            retry: Backoff::new(retry),
            remote_failed: None,
            unreported: Vec::new(),
            may_hold,
            pause_ends: None,
            chatting: None,
            unswept: true,
            awaiting: None,
            pull_news: None,
            last_failure: None,
            next_trial: None,
        }
    }

    /// The remote this plume was last in trouble with: the one it failed to open, else that of the
    /// repo it holds, else the roost's first.
    fn remote_in_trouble(&self) -> Option<RemoteAddress> {
        if let Some(failed) = &self.remote_failed {
            return Some(failed.remote.clone());
        }
        let repos = self.repos();
        let holding = self
            .ledger
            .record()
            .duty
            .holding()
            .map(|(_, repo)| repo.clone());
        let found = holding.and_then(|name| repos.iter().find(|one| one.name == name));
        found.or(repos.first()).map(|one| one.remote.clone())
    }

    /// Looks at the machine's own git settings again, so that what a person just set there counts,
    /// and has the plume's workspaces commit with the identity that follows. `None` while nothing
    /// sets one.
    async fn settle_identity(&self) -> Option<GitIdentity> {
        let machine = self.ports.workspaces().machine_identity().await;
        let own = self.ledger.record().identity;
        let chosen = {
            let mut known = self.known.lock().unwrap_or_else(PoisonError::into_inner);
            known.machine = machine;
            known.identity_for(own.as_ref())
        }?;
        let setup = self.ledger.record().setup;
        if let Some(craft) = setup.craft() {
            self.ports.workspaces().use_craft(&setup.plume, &craft);
        }
        self.ports
            .workspaces()
            .use_identity(&setup.plume, &chosen.identity);
        Some(chosen.identity)
    }

    /// What the plume's commits and sessions carry.
    pub(super) fn identity(&self) -> Result<GitIdentity, Trouble> {
        let own = self.ledger.record().identity;
        let known = self.known.lock().unwrap_or_else(PoisonError::into_inner);
        let chosen = known.identity_for(own.as_ref());
        chosen
            .map(|chosen| chosen.identity)
            .ok_or_else(|| Trouble::Workspace(NO_IDENTITY.to_owned()))
    }

    /// Runs until asked to stop, and returns once nothing of the plume is running.
    pub async fn run(self) {
        let tender = Tender::new(self.desk.clone().for_tender());
        race(self.keep(), tender.run()).await;
    }

    async fn keep(mut self) {
        let ledger = Arc::clone(&self.ledger);
        loop {
            let order = ledger.asks.order();
            let held = ledger.record().duty.holding().is_some();
            let stepped = match order {
                Order::Stop => break,
                Order::Leave => Ok(self.leave().await),
                Order::Pause => self.sit_out().await,
                Order::Run => {
                    self.pause_ends = None;
                    match self.occupy(Occupant::Keeper) {
                        Some(_turn) => self.step().await,
                        None => Ok(Rest::For(self.ports.pace().pull_poll)),
                    }
                }
            };
            let rest = match stepped {
                Ok(rest) => rest,
                Err(trouble) => self.hold_off(&trouble),
            };
            if held && ledger.record().duty.holding().is_none() {
                self.known()
                    .wake_others_waiting_for_place(&ledger.record().setup.plume);
            }
            if order == Order::Run {
                ledger.asks.unless_halted(self.send_usage()).await;
            }
            match rest {
                Rest::No => {}
                Rest::For(wait) => {
                    let sleep = self.ports.clock().sleep(wait);
                    let news = race(ledger.asks.anything_asked(order), self.news_of_work(order));
                    if let First::Right(First::Left(())) = race(sleep, news).await {
                        self.retry.reset();
                    }
                }
                Rest::UntilAsked => ledger.asks.anything_asked(order).await,
                Rest::Gone => return,
            }
        }
        ledger.show(Doing::Stopped);
    }

    pub(super) fn hold_off(&mut self, trouble: &Trouble) -> Rest {
        let why = trouble.words();
        if let Trouble::Damaged(_) = trouble {
            return match self.give_up_on_plume(why) {
                Ok(rest) => rest,
                Err(unrecorded) => self.hold_off(&unrecorded),
            };
        }
        if matches!(trouble, Trouble::Remote(_)) {
            if let Some(remote) = self.remote_in_trouble() {
                self.known().cut_off_from(remote);
            }
        } else {
            self.remote_failed = None;
        }
        let stepped = self.retry.step();
        let wait = trouble.resets_in().unwrap_or(stepped);
        let until = self.ports.clock().now().plus(wait);
        self.ledger.show(Doing::Held { why, until });
        Rest::For(wait)
    }

    pub(super) fn give_up_on_plume(&self, why: impl Into<String>) -> Result<Rest, Trouble> {
        let why = why.into();
        self.ledger.change(|record| {
            record.tally.given_back = 0;
            record.faulty = Some(why);
        })?;
        Ok(Rest::No)
    }

    /// A fault of the plume itself waits for a person. Items it gave back may have failed for a
    /// reason outside it that has passed since, so after a while it tries one more.
    fn rest_from_fault(&mut self, why: String) -> Result<Rest, Trouble> {
        let given_back = self.ledger.record().tally.given_back;
        let pace = self.ports.pace();
        let Some(more) = given_back.checked_sub(pace.given_back) else {
            self.ledger.show(Doing::Faulty { why });
            return Ok(Rest::UntilAsked);
        };
        let now = self.ports.clock().now();
        let (first, most) = pace.after_giving_back;
        let wait = first.saturating_mul(2_u32.saturating_pow(more)).min(most);
        let until = *self.next_trial.get_or_insert_with(|| now.plus(wait));
        if now >= until {
            self.ledger.change(|record| record.faulty = None)?;
            return Ok(Rest::No);
        }
        self.ledger.show(Doing::Held { why, until });
        let left = u64::try_from(until.get() - now.get()).unwrap_or_default();
        Ok(Rest::For(Duration::from_millis(left)))
    }

    async fn step(&mut self) -> Result<Rest, Trouble> {
        self.ledger.clear_away().await?;
        if let Some(why) = self.ledger.record().faulty {
            return self.rest_from_fault(why);
        }
        self.next_trial = None;
        if let Some(missing) = self.missing_harness() {
            let wait = self.ask.step();
            self.ledger.show(Doing::Held {
                why: missing.to_string(),
                until: self.ports.clock().now().plus(wait),
            });
            return Ok(Rest::For(wait));
        }
        if self.settle_identity().await.is_none() {
            let wait = self.ask.step();
            self.ledger.show(Doing::Held {
                why: NO_IDENTITY.to_owned(),
                until: self.ports.clock().now().plus(wait),
            });
            return Ok(Rest::For(wait));
        }
        if self.ledger.record().setup.role == Role::Designer {
            return self.design().await;
        }
        let ledger = Arc::clone(&self.ledger);
        if let Duty::Merging { item, repo } = ledger.record().duty {
            let merging = self.merge_or_queue(&item, &repo);
            return match ledger.asks.unless_halted(merging).await {
                Some(merged) => merged.map(|()| Rest::No),
                None => Ok(Rest::No),
            };
        }
        if let Some(wait) = self.sweep().await? {
            return Ok(Rest::For(wait));
        }
        self.look_at_releases().await;
        if let Some((verification, repo)) = self.settle_merge_waits().await? {
            self.take_up_merging(verification, repo)?;
            if matches!(ledger.record().duty, Duty::Merging { .. }) {
                return Ok(Rest::No);
            }
        }
        let Some(found) = ledger.asks.unless_halted(self.find_work()).await else {
            return Ok(Rest::No);
        };
        let found = found?;
        self.remote_failed = None;
        match found {
            Found::Nothing => {
                self.retry.reset();
                ledger.show(Doing::Idle);
                Ok(Rest::For(self.ask.step()))
            }
            Found::NoRepos => {
                self.retry.reset();
                let wait = self.ask.step();
                ledger.show(Doing::Held {
                    why: "this roost has no repo to take work from; add one with `plumage repo \
                          add NAME REMOTE`"
                        .to_owned(),
                    until: self.ports.clock().now().plus(wait),
                });
                Ok(Rest::For(wait))
            }
            Found::Changed => Ok(Rest::No),
            Found::Full(limit) => {
                self.retry.reset();
                let wait = self.ask.step();
                ledger.show(Doing::WaitingForPlace { limit });
                Ok(Rest::For(wait))
            }
            Found::Closed => {
                self.retry.reset();
                ledger.show(Doing::WaitingForUpdate);
                Ok(Rest::UntilAsked)
            }
            Found::ToCheck(item) => self.check(&item).await,
            Found::HandedInEnough(item) => {
                self.retry.reset();
                ledger.show(Doing::AwaitingCheck { item });
                Ok(Rest::For(self.ask.step()))
            }
            Found::HeldBack(item, crossing) => self.hold_back(&item, &crossing).await,
            Found::Suspended(item) => self.put_aside(&item).await,
            Found::OutOfTries(item, tries) => {
                let left = failing_checks(&item);
                self.out_of_tries(&item, tries, &left).await
            }
            Found::Work {
                item,
                session,
                news,
            } => {
                self.ask.reset();
                self.work(item, *session, news).await
            }
        }
    }

    /// Merges verified work if it can be at once, and otherwise leaves it to the plume's tender.
    async fn merge_or_queue(&self, item: &ItemName, repo: &RepoName) -> Result<(), Trouble> {
        let judged = self.read(item).await?;
        if let Some(work) = &judged.card.verifies {
            self.ledger.show(Doing::Merging { work: work.clone() });
        }
        let (work, priority, stage) = match self.merge_verified(item, repo).await {
            Ok(Merge::Waits {
                work,
                priority,
                stage,
            }) => (work, priority, stage),
            Ok(Merge::Over) => return Ok(()),
            Err(trouble @ Trouble::Checks(_)) => {
                let Some(work) = judged.card.verifies else {
                    return Err(trouble);
                };
                let priority = match self.read(&work).await {
                    Ok(built) => built.card.priority,
                    Err(_) => false,
                };
                let why = trouble.words();
                (work, priority, Stage::Trouble { why })
            }
            Err(trouble) => return Err(trouble),
        };
        let now = self.ports.clock().now();
        if !matches!(stage, Stage::InLine { .. }) {
            self.signs().forge_asked_at = Some(now);
        }
        self.ledger.show_stage(item, stage);
        let waiting = Waiting {
            item: item.clone(),
            repo: repo.clone(),
            since: now,
            priority,
            updates: self.updates_of(item),
            what: Awaited::Merge { work },
        };
        self.ledger.change(|record| {
            record.waiting.push(waiting);
            record.tally = Tally::default();
            record.conversation = None;
            record.duty = Duty::Free;
        })?;
        self.ledger.tending.try_again();
        Ok(())
    }

    /// A plume that could not start on an item takes none, so that another plume can. Every chain
    /// names the same harnesses, so one that none can run is a machine that can run no item.
    fn missing_harness(&self) -> Option<HarnessMissing> {
        let PlumeRecord { setup, duty, .. } = self.ledger.record();
        match duty {
            Duty::Free if setup.role == Role::Designer => {
                let mut definitions = self.ports.definitions().iter();
                let harness = definitions.find(|known| known.name == setup.harness)?;
                let toolchain = self.toolchain();
                self.ports.harnesses().look_for(harness, &toolchain).err()
            }
            Duty::Free => {
                let toolchain = self.toolchain();
                let chain = chain_for(ItemLevel::Standard);
                if first_usable(&chain, |name| self.can_run(name, &toolchain)).is_some() {
                    return None;
                }
                let first = chain.first()?;
                let mut definitions = self.ports.definitions().iter();
                let harness = definitions.find(|known| known.name == first.harness)?;
                self.ports.harnesses().look_for(harness, &toolchain).err()
            }
            Duty::Working { .. } | Duty::Submitted { .. } | Duty::Merging { .. } => None,
        }
    }

    fn can_run(&self, name: &str, toolchain: &Toolchain) -> bool {
        let mut definitions = self.ports.definitions().iter();
        definitions
            .find(|known| known.name == name)
            .is_some_and(|one| self.ports.harnesses().look_for(one, toolchain).is_ok())
    }

    /// The harness and model to run the item on: the first link of its level's chain that this
    /// machine can run, whose account is not at its usage limit and which worked when last tried.
    /// A verification prefers a harness that did not build the work, and runs on one that did
    /// rather than wait. If none worked, the one that failed longest ago is tried again.
    async fn link_for(
        &self,
        item: &ItemDetail,
    ) -> Result<(HarnessDefinition, Option<String>), Trouble> {
        let level = item.card.level;
        let built_on = match &item.card.verifies {
            Some(work) => self.built_on(work).await?,
            None => Vec::new(),
        };
        let toolchain = self.toolchain();
        let chain = chain_for(level);
        let now = self.ports.clock().now();
        let limited = self.limited_until(now);
        let set_aside = self.set_aside_until(now);
        let installed: Vec<_> = chain
            .iter()
            .filter(|link| self.can_run(link.harness, &toolchain))
            .collect();
        let open = installed
            .iter()
            .filter(|link| !limited.contains_key(link.harness));
        let chosen = open.min_by_key(|link| {
            (
                set_aside.get(link.harness).copied(),
                built_on.iter().any(|harness| harness == link.harness),
            )
        });
        if let Some(link) = chosen {
            let mut definitions = self.ports.definitions().iter();
            let harness = definitions
                .find(|known| known.name == link.harness)
                .ok_or_else(|| Trouble::harness(&NoUsableLink { level }))?;
            return Ok((harness.clone(), link.model.map(str::to_owned)));
        }
        let waiting: Vec<_> = installed
            .iter()
            .filter_map(|link| limited.get(link.harness).map(|said| (link.harness, said)))
            .collect();
        let Some(soonest) = waiting.iter().map(|(_, (until, _))| *until).min() else {
            return Err(Trouble::harness(&NoUsableLink { level }));
        };
        let seconds = (soonest.get() - now.get()).max(0) / 1000 + 1;
        let said: Vec<String> = waiting
            .iter()
            .map(|(harness, (_, said))| format!("{harness}: {said}"))
            .collect();
        Err(Trouble::UsageLimit(format!(
            "resets in {seconds}s at the earliest; every harness in the {level} chain is at its \
             usage limit ({})",
            said.join("; ")
        )))
    }

    /// The harnesses that did not work when last tried and are not tried again yet, unless
    /// nothing else is left.
    fn set_aside_until(&self, now: UnixMillis) -> BTreeMap<String, UnixMillis> {
        let known = self.known.lock().unwrap_or_else(PoisonError::into_inner);
        let resting = known.set_aside.iter().filter(|(_, one)| one.until > now);
        resting
            .map(|(harness, one)| (harness.clone(), one.until))
            .collect()
    }

    /// Has every plume of this roost leave the harness alone for a while, longer each time it
    /// fails again, and tells a person why.
    fn set_aside(&self, harness: &str, why: &str) -> Result<(), Trouble> {
        let (first, most) = self.ports.pace().set_aside;
        let now = self.ports.clock().now();
        {
            let mut known = self.known.lock().unwrap_or_else(PoisonError::into_inner);
            let failures = known
                .set_aside
                .get(harness)
                .map_or(1, |one| one.failures.saturating_add(1));
            let doubled = 2_u32.saturating_pow(failures - 1);
            let until = now.plus(first.saturating_mul(doubled).min(most));
            let resting = SetAside { until, failures };
            known.set_aside.insert(harness.to_owned(), resting);
        }
        let about = set_aside_notice(harness);
        let why: Vec<&str> = why.split_whitespace().collect();
        self.ledger.change(|record| {
            record.notices.retain(|notice| !notice.starts_with(&about));
            record.notices.push(format!("{about}{}", why.join(" ")));
        })?;
        Ok(())
    }

    fn works_again(&self, harness: &str) -> Result<(), Trouble> {
        let ledgers: Vec<_> = {
            let mut known = self.known.lock().unwrap_or_else(PoisonError::into_inner);
            known.set_aside.remove(harness);
            known.plumes.values().cloned().collect()
        };
        let about = set_aside_notice(harness);
        for ledger in ledgers {
            let notices = ledger.record().notices;
            if notices.iter().any(|notice| notice.starts_with(&about)) {
                ledger.change(|record| {
                    record.notices.retain(|notice| !notice.starts_with(&about));
                })?;
            }
        }
        Ok(())
    }

    /// Goes on with the item on another harness at once, or waits if none works.
    async fn switch_harness(&mut self, item: &ItemDetail, why: String) -> Result<Rest, Trouble> {
        self.ledger.change(|record| record.conversation = None)?;
        let (next, _) = self.link_for(item).await?;
        let now = self.ports.clock().now();
        if self.set_aside_until(now).contains_key(&next.name) {
            return Err(Trouble::Harness(why));
        }
        Ok(Rest::No)
    }

    /// The harnesses that built the work a verification checks, through every earlier piece of
    /// work it reworks. A verifier runs on another one if it can.
    async fn built_on(&self, work: &ItemName) -> Result<Vec<String>, Trouble> {
        let mut harnesses: Vec<String> = Vec::new();
        let mut next = Some(work.clone());
        let mut seen: Vec<ItemName> = Vec::new();
        while let Some(name) = next.take() {
            if seen.contains(&name) {
                break;
            }
            let built = self.read(&name).await?;
            let ran: Vec<String> = built
                .sessions
                .iter()
                .filter(|run| run.item.as_ref() == Some(&name))
                .map(|run| run.harness.clone())
                .collect();
            if ran.is_empty() {
                harnesses.extend(built.card.craft().map(|craft| craft.harness.to_string()));
            } else {
                harnesses.extend(ran);
            }
            next = built.links.reworks;
            seen.push(name);
        }
        harnesses.sort();
        harnesses.dedup();
        Ok(harnesses)
    }

    fn use_craft(&self, setup: &PlumeSetup, harness: &HarnessDefinition, model: Option<&str>) {
        if let Ok(craft) = Craft::parse(&harness.name, model, setup.effort.as_deref()) {
            self.ports.workspaces().use_craft(&setup.plume, &craft);
        }
    }

    fn limited_until(&self, now: UnixMillis) -> BTreeMap<String, (UnixMillis, String)> {
        let mut known = self.known.lock().unwrap_or_else(PoisonError::into_inner);
        known.limited.retain(|_, (until, _)| *until > now);
        known.limited.clone()
    }

    fn note_limit(&mut self, harness: &str, ending: Option<&Ending>) {
        let Some(Ending::UsageLimited(said)) = ending else {
            return;
        };
        let wait = Trouble::UsageLimit(said.clone())
            .resets_in()
            .unwrap_or_else(|| self.retry.step());
        let until = self.ports.clock().now().plus(wait);
        let mut known = self.known.lock().unwrap_or_else(PoisonError::into_inner);
        known
            .limited
            .insert(harness.to_owned(), (until, said.clone()));
    }

    /// Carries on with the next link of the item's chain, or waits if the chain has none left.
    async fn hand_on_after_limit(&mut self, item: &ItemName) -> Result<Rest, Trouble> {
        let detail = self.read(item).await?;
        self.link_for(&detail).await?;
        self.ledger.change(|record| record.conversation = None)?;
        Ok(Rest::No)
    }

    /// Takes the plume's item before any harness starts, so a plume without work costs nothing.
    /// The claim is the server's one atomic step, and `whoami` is answered with the same item.
    async fn find_work(&mut self) -> Result<Found<P>, Trouble> {
        let mut duty = self.ledger.record().duty;
        let mut to_end = false;
        if let Duty::Working { item, .. } | Duty::Submitted { item, .. } = &duty {
            match self.keep_hold(item).await? {
                Hold::Ours => {}
                Hold::OursToEnd => to_end = true,
                Hold::Done => {
                    self.finished()?;
                    duty = Duty::Free;
                }
                Hold::Lost => {
                    self.ledger.change(|record| record.duty = Duty::Free)?;
                    duty = Duty::Free;
                }
            }
        }
        match duty {
            Duty::Submitted { item, repo } => {
                let now = self.read(&item).await?;
                if failed_checks(&now).is_empty() {
                    return Ok(Found::ToCheck(Box::new(now)));
                }
                let known = self.ledger.record().tally.failed_checks;
                let tries = tries_on(&now).max(known + 1);
                if tries >= self.ports.pace().failed_checks {
                    return Ok(Found::OutOfTries(Box::new(now), tries));
                }
                self.ledger.change(|record| {
                    record.tally.failed_checks = tries;
                    record.duty = Duty::Working {
                        item: item.clone(),
                        repo: repo.clone(),
                        submitted_before: Offered::on(&now),
                    };
                })?;
                Ok(Found::Changed)
            }
            Duty::Working {
                item,
                repo,
                submitted_before,
            } => {
                let now = self.read(&item).await?;
                if Offered::on(&now) == submitted_before {
                    if to_end {
                        return Ok(Found::Suspended(Box::new(now)));
                    }
                    let session = Box::new(self.open(&repo).await?);
                    let tries = self.ledger.record().tally.failed_checks;
                    let most = self.ports.pace().failed_checks;
                    let news = self.pull_news.take().or_else(|| {
                        (tries > 0 && !failed_checks(&now).is_empty())
                            .then(|| checks_failed(&now, tries, most))
                    });
                    return Ok(Found::Work {
                        item,
                        session,
                        news,
                    });
                }
                self.ledger
                    .change(|record| record.duty = Duty::Submitted { item, repo })?;
                Ok(Found::Changed)
            }
            Duty::Merging { .. } => Ok(Found::Changed),
            Duty::Free if self.ledger.asks.intake_closed() => Ok(Found::Closed),
            Duty::Free => {
                let plume = self.ledger.record().setup.plume;
                let taken = self.known().take_slot(&plume);
                let _slot = Slot::new(Arc::clone(&self.known), plume);
                if let Err(limit) = taken {
                    return Ok(Found::Full(limit));
                }
                if let Some(found) = self.take_own_work().await? {
                    return Ok(found);
                }
                let handed_in: Vec<ItemName> = self
                    .ledger
                    .record()
                    .waiting
                    .into_iter()
                    .filter(|one| matches!(one.what, Awaited::Checks { .. }))
                    .map(|one| one.item)
                    .collect();
                match handed_in.first() {
                    Some(first) if handed_in.len() >= MOST_HANDED_IN => {
                        Ok(Found::HandedInEnough(first.clone()))
                    }
                    Some(_) | None => self.take_new_work().await,
                }
            }
        }
    }

    /// Takes back what this plume has to put right, before anything new: first what it handed in
    /// itself, then what reworks the work it could not merge.
    async fn take_own_work(&mut self) -> Result<Option<Found<P>>, Trouble> {
        let waiting = self.ledger.record().waiting;
        for one in &waiting {
            if let Awaited::PutRight {
                facts,
                failed_checks,
                conversation,
            } = &one.what
            {
                let me = self.ledger.record().setup.plume;
                let changed = is_changed(one, &self.read(&one.item).await?, &me);
                if changed || !self.keep_hold(&one.item).await?.is_ours() {
                    self.over(&one.item)?;
                    return Ok(Some(Found::Changed));
                }
                let now = self.read(&one.item).await?;
                if now.result.is_none() {
                    self.begin(&one.item).await?;
                    self.over(&one.item)?;
                    return Ok(Some(Found::Changed));
                }
                self.ledger.change(|record| {
                    record.waiting.retain(|other| other.item != one.item);
                    record.duty = Duty::Submitted {
                        item: one.item.clone(),
                        repo: one.repo.clone(),
                    };
                    record.tally.failed_checks = *failed_checks;
                    record.conversation.clone_from(conversation);
                })?;
                self.ledger.forget_stage(&one.item);
                if !facts.is_empty() {
                    self.send_back(&now, facts).await?;
                }
                return Ok(Some(Found::Changed));
            }
        }
        for one in &waiting {
            if one.what != Awaited::Rework {
                continue;
            }
            let plume = self.ledger.record().setup.plume;
            self.may_hold = true;
            let claimed = self.board().claim(&one.item, &plume).await;
            if let Err(error) = claimed {
                if let Some(trouble) = passing(&error) {
                    return Err(trouble);
                }
                self.may_hold = false;
                self.over(&one.item)?;
                return Ok(Some(Found::Changed));
            }
            let repo = self.begin(&one.item).await?;
            self.may_hold = false;
            self.over(&one.item)?;
            let session = Box::new(self.open(&repo).await?);
            return Ok(Some(Found::Work {
                item: one.item.clone(),
                session,
                news: None,
            }));
        }
        Ok(None)
    }

    async fn take_new_work(&mut self) -> Result<Found<P>, Trouble> {
        let remote_answers = match self.remote_failed.clone() {
            Some(failed) => Some((failed.name.clone(), self.open(&failed.name).await?)),
            None => None,
        };
        let repos: Vec<RepoName> = self.repos().into_iter().map(|one| one.name).collect();
        if repos.is_empty() {
            return Ok(Found::NoRepos);
        }
        let setup = self.ledger.record().setup;
        let assignee = setup.assignee(repos);
        self.may_hold = true;
        let offered = self.board().assign_item(&assignee).await;
        let Some(Assigned { card, .. }) = offered.map_err(|error| Trouble::server(&error))? else {
            self.may_hold = false;
            return Ok(Found::Nothing);
        };
        let mut waiting = self.ledger.record().waiting.into_iter();
        if waiting.any(|one| one.item == card.name) {
            self.may_hold = false;
            return Ok(Found::Nothing);
        }
        let repo = self.begin(&card.name).await?;
        self.may_hold = false;
        if card.suspended_at_once().is_some() {
            return Ok(Found::Changed);
        }
        if let Some((detail, crossing)) = self.heavy_crossing(&card.name, &repo).await? {
            return Ok(Found::HeldBack(Box::new(detail), Box::new(crossing)));
        }
        let session = match remote_answers {
            Some((tried, session)) if tried == repo => session,
            Some(_) | None => self.open(&repo).await?,
        };
        Ok(Found::Work {
            item: card.name,
            session: Box::new(session),
            news: None,
        })
    }

    /// Work in progress of another plume that changes most of the files the item names.
    async fn heavy_crossing(
        &self,
        item: &ItemName,
        repo: &RepoName,
    ) -> Result<Option<(ItemDetail, Crossing)>, Trouble> {
        let detail = self.read(item).await?;
        if detail.card.verifies.is_some() {
            return Ok(None);
        }
        let plume = self.ledger.record().setup.plume;
        let mine = crossing::declared(&detail);
        let found = crossings(
            self.ports.board(),
            self.ports.workspaces(),
            &plume,
            repo,
            &mine,
        )
        .await;
        Ok(found
            .into_iter()
            .find(Crossing::is_heavy)
            .map(|crossing| (detail, crossing)))
    }

    /// Saves the work and gives the item back at once, because its project was suspended.
    async fn put_aside(&mut self, item: &ItemDetail) -> Result<Rest, Trouble> {
        let because = suspended_because(&item.card);
        let unsaved = self
            .part_with(item, &because, None, ReleaseReason::ProjectSuspended)
            .await?;
        self.finished()?;
        self.ledger
            .change(|record| record.notices.extend(unsaved))?;
        Ok(Rest::No)
    }

    /// Gives the item back, saying which work it waits for, and looks for other work meanwhile.
    /// The server keeps the item from this plume for a while, so that other items come first.
    async fn hold_back(&mut self, item: &ItemDetail, crossing: &Crossing) -> Result<Rest, Trouble> {
        let why = format!(
            "it changes most of the same files as work in progress: {}",
            crossing.words()
        );
        self.hand_over(
            item,
            &why,
            None,
            Files::Saved(None),
            ReleaseReason::Overlapping,
        )
        .await?;
        self.finished()?;
        let wait = self.ask.step();
        self.ledger.show(Doing::Held {
            why: format!("{} waits: {why}", item.card.name),
            until: self.ports.clock().now().plus(wait),
        });
        Ok(Rest::For(wait))
    }

    /// Notes that the plume works on this item from now on, and returns the repo it is in.
    pub(super) async fn begin(&self, item: &ItemName) -> Result<RepoName, Trouble> {
        let detail = self.read(item).await?;
        let repo = self.repo_of(&detail).await?;
        self.give_default_checks(&detail, &repo).await?;
        let submitted_before = Offered::on(&detail);
        self.ledger.change(|record| {
            record.tally.failed_checks = 0;
            record.tally.unfinished = 0;
            record.tally.broken_off = 0;
            record.conversation = None;
            record.duty = Duty::Working {
                item: item.clone(),
                repo: repo.clone(),
                submitted_before,
            };
        })?;
        Ok(repo)
    }

    /// Gives work the checks of its repo here that it lacks, after any it names itself. A server
    /// that will not take them leaves the item as it was, and a notice says so.
    async fn give_default_checks(&self, item: &ItemDetail, repo: &RepoName) -> Result<(), Trouble> {
        let defaults = self.source(repo)?.checks;
        let mut checks = item.brief.checks.clone();
        let own = checks.len();
        checks.extend(
            defaults
                .into_iter()
                .filter(|default| !item.brief.checks.contains(default)),
        );
        if item.card.verifies.is_some() || checks.len() == own {
            return Ok(());
        }
        let changes = ItemChanges {
            checks: Some(checks),
            ..ItemChanges::default()
        };
        let (name, plume) = (&item.card.name, self.ledger.record().setup.plume);
        if let Err(error) = self.board().edit(name, &plume, &changes).await {
            let why = full_reason(&error);
            self.ledger.change(|record| {
                let notice = format!("{name} was not given its repo's checks: {why}");
                record.notices.push(notice);
            })?;
        }
        Ok(())
    }

    /// The seat of a session that works in this repo, and reads any other the roost has.
    pub(super) fn seat(&self, repo: &RepoName) -> Result<Seat, Trouble> {
        let setup = self.ledger.record().setup;
        let craft = setup.craft();
        let model = match setup.model.as_deref().map(Line::parse) {
            Some(Ok(line)) => Some(line),
            Some(Err(_)) | None => None,
        };
        Ok(Seat {
            craft,
            plume: setup.plume,
            tags: setup.tags,
            repo: self.source(repo)?,
            repos: self.repos(),
            model,
        })
    }

    pub(super) async fn reads_folder_of(&self, repo: &RepoName) -> Result<PathBuf, Trouble> {
        let place = Place {
            plume: self.ledger.record().setup.plume,
            repo: repo.clone(),
        };
        let made = self.ports.workspaces().reads_folder(&place).await;
        made.map_err(|error| Trouble::Workspace(full_reason(&error)))
    }

    async fn shown_to(&self, detail: &ItemDetail) -> Result<Vec<PathBuf>, Trouble> {
        let own = self.repo_of(detail).await?;
        let reads = self.reads_folder_of(&own).await?;
        if detail.card.verifies.is_some() {
            return Ok(vec![reads]);
        }
        let workspaces = self.ports.workspaces();
        let mirrors = std::iter::once(&own)
            .chain(&detail.brief.reads)
            .map(|repo| workspaces.mirror_of(repo));
        Ok(mirrors.chain(std::iter::once(reads)).collect())
    }

    async fn open(&mut self, repo: &RepoName) -> Result<Session<P>, Trouble> {
        let seat = self.seat(repo)?;
        let source = seat.repo.clone();
        let (board, workspaces) = (self.ports.board().clone(), self.ports.workspaces().clone());
        let opened = AgentSession::open(board, workspaces, seat).await;
        let trouble = match opened {
            Ok(session) => {
                return Ok(session.reminding_after(self.ports.clock().clone(), STALE_STATUS_AFTER));
            }
            Err(error) => Trouble::from(error),
        };
        if matches!(trouble, Trouble::Remote(_)) {
            self.remote_failed = Some(source);
        }
        Err(trouble)
    }

    async fn work(
        &mut self,
        item: ItemName,
        session: Session<P>,
        news: Option<String>,
    ) -> Result<Rest, Trouble> {
        let PlumeRecord {
            setup,
            conversation,
            ..
        } = self.ledger.record();
        let detail = self.read(&item).await?;
        let (harness, model) = self.link_for(&detail).await?;
        self.use_craft(&setup, &harness, model.as_deref());
        let builds = detail.card.verifies.is_none();
        let workspace = session.folder().to_owned();
        let admitted = self.ports.door().admit(session)?;
        let conversation = conversation.filter(|earlier| builds && earlier.item == item);
        let news = news.filter(|_| conversation.as_ref().is_some_and(|one| one.submitted));
        let mut launch = SessionLaunch {
            harness: harness.clone(),
            workspace,
            mcp_servers: vec![admitted.mcp_server().clone()],
            instructions: String::new(),
            model,
            mode: None,
            permissions: permissions(),
            resume: conversation.map(|earlier| earlier.session),
            toolchain: self.toolchain(),
            builds,
            identity: self.identity()?,
            command: None,
            mirrors: self.shown_to(&detail).await?,
        };
        let ledger = Arc::clone(&self.ledger);
        ledger.show(Doing::Starting { item: item.clone() });
        let started_at = self.ports.clock().now();
        let running = match self.resume_or_start(&mut launch).await? {
            Some(Ok(running)) => running,
            Some(Err(error)) => {
                ledger.clear_away().await?;
                if !error.is_the_harness() {
                    return Err(Trouble::from(error));
                }
                let why = full_reason(&error);
                self.set_aside(&harness.name, &why)?;
                return self.switch_harness(&detail, why).await;
            }
            None => return ledger.clear_away().await.map(|()| Rest::No),
        };
        let carried_on = launch.resume.is_some();
        let following = self.follow(
            &running,
            &admitted,
            opening_prompt(carried_on, news.as_ref()),
        );
        let ending = ledger.asks.unless_halted(following).await;
        self.note_limit(&harness.name, ending.as_ref());
        let asked = !matches!(admitted.standing(), Standing::NothingAsked);
        let broken = ending.as_ref().and_then(|how| harness_failed(how, asked));
        let ended_at = self.ports.clock().now();
        self.note_run(&item, run_report(&running, &launch, started_at, ended_at));
        ledger.keep_session(started_at);
        let hurried = matches!(ledger.asks.order(), Order::Pause | Order::Leave);
        let stopped = if ending.is_none() && hurried {
            running.stop_now().await
        } else {
            running.stop().await
        };
        let id = running.id().clone();
        drop(running);
        stopped?;
        ledger.clear_away().await?;
        self.close_reads().await?;
        if ending.is_some() && builds {
            let conversation = to_carry_on(admitted.standing(), id);
            ledger.change(|record| record.conversation = conversation)?;
        } else if ledger.asks.paused() {
            self.show_paused(None);
        }
        if let Some(why) = &broken {
            self.set_aside(&harness.name, why)?;
        } else if asked {
            self.works_again(&harness.name)?;
        }
        let handed_back = race(admitted.end(), ledger.asks.stop_asked()).await;
        match (ending, handed_back) {
            (_, First::Left(None) | First::Right(())) => Ok(Rest::No),
            (None, First::Left(Some(session))) => {
                self.surface(&session).await?;
                Ok(Rest::No)
            }
            (Some(_), First::Left(Some(session))) if let Some(why) = &broken => {
                self.surface(&session).await?;
                drop(session);
                self.switch_harness(&detail, why.clone()).await
            }
            (Some(_), First::Left(Some(session)))
                if carried_on && matches!(session.standing(), Standing::NothingAsked) =>
            {
                Ok(Rest::No)
            }
            (Some(ending), First::Left(Some(session))) => self.settle(ending, session).await,
        }
    }

    fn note_run(&mut self, item: &ItemName, run: RunReport) {
        self.unreported.push((Spent::OnItem(item.clone()), run));
    }

    pub(super) fn note_design_run(&mut self, work: &WorkId, run: RunReport) {
        self.unreported.push((Spent::OnWork(work.clone()), run));
    }

    /// Tells the board what runs spent, oldest first, until one cannot be told. A board that
    /// cannot be reached is tried again after the next step. Nothing is ever told as zero.
    async fn send_usage(&mut self) {
        let plume = self.ledger.record().setup.plume;
        while let Some((spent, run)) = self.unreported.first() {
            let told = match spent {
                Spent::OnItem(item) => self.ports.board().report_usage(item, &plume, run).await,
                Spent::OnWork(work) => {
                    let board = self.ports.board();
                    board.report_design_usage(work, &plume, run).await
                }
            };
            match told {
                Err(
                    BoardApiError::Unreachable(_)
                    | BoardApiError::BoardUnavailable
                    | BoardApiError::Contended,
                ) => return,
                Ok(()) | Err(_) => {
                    self.unreported.remove(0);
                }
            }
        }
    }

    /// Throws away what the session did in the repos it read, so that none of it is kept.
    async fn close_reads(&self) -> Result<(), Trouble> {
        let record = self.ledger.record();
        let Some((_, repo)) = record.duty.holding() else {
            return Ok(());
        };
        let place = Place {
            plume: record.setup.plume.clone(),
            repo: repo.clone(),
        };
        match self.ports.workspaces().close_reads(&place).await {
            Err(error) => {
                let why = full_reason(&error);
                self.ledger.change(|record| {
                    let notice = not_removed(READS_KEPT, &place.repo, &why);
                    if !record.notices.contains(&notice) {
                        record.notices.push(notice);
                    }
                })?;
            }
            Ok(()) => {
                self.ledger
                    .change(|record| removed(record, READS_KEPT, &place.repo))?;
            }
        }
        Ok(())
    }

    /// Starts afresh if the earlier session cannot be carried on.
    async fn resume_or_start(
        &self,
        launch: &mut SessionLaunch,
    ) -> Result<Option<Started<P>>, Trouble> {
        let started = self.launch(launch).await;
        if launch.resume.is_none() || !matches!(started, Some(Err(_))) {
            return Ok(started);
        }
        self.ledger.clear_away().await?;
        self.ledger.change(|record| record.conversation = None)?;
        launch.resume = None;
        Ok(self.launch(launch).await)
    }

    /// `None` if the roost was asked to pause or stop meanwhile.
    pub(super) async fn launch(&self, launch: &SessionLaunch) -> Option<Started<P>> {
        if !self.ledger.asks.may_start() {
            return None;
        }
        let scribe = Arc::new(Scribe::new(Arc::clone(&self.ledger)));
        let starting = self.ports.harnesses().start(launch, scribe);
        self.ledger.asks.unless_halted(starting).await
    }

    /// Decides what a session that ended means for the plume. Nothing of it is running any more.
    fn workspace_failed(
        &mut self,
        problem: &crate::WorkspaceProblem,
        limits: &crate::Pace,
    ) -> Result<Rest, Trouble> {
        self.ledger.change(|record| {
            record.tally.no_files += 1;
            record.duty = Duty::Free;
        })?;
        if let Some(what) = problem.damage() {
            return Err(Trouble::Damaged(what.to_owned()));
        }
        let why = full_reason(problem);
        let times = self.ledger.record().tally.no_files;
        if times >= limits.no_files {
            return self.give_up_on_plume(format!(
                "its files could not be made ready {times} times in a row, last because {why}"
            ));
        }
        Err(Trouble::Workspace(why))
    }

    async fn settle(&mut self, ending: Ending, session: Session<P>) -> Result<Rest, Trouble> {
        self.surface(&session).await?;
        let limits = self.ports.pace().clone();
        match session.standing() {
            Standing::Submitted { item, .. } => {
                self.retry.reset();
                self.ledger.change(|record| {
                    record.tally = Tally {
                        failed_checks: record.tally.failed_checks,
                        given_back: record.tally.given_back,
                        lost: record.tally.lost,
                        ..Tally::default()
                    };
                    if let Some((_, repo)) = record.duty.holding() {
                        record.duty = Duty::Submitted {
                            item,
                            repo: repo.clone(),
                        };
                    }
                })?;
                Ok(Rest::No)
            }
            Standing::Judged { item, verdict } => {
                self.retry.reset();
                self.after_verdict(item, verdict)?;
                Ok(Rest::No)
            }
            Standing::GaveUp { .. } | Standing::Asked { .. } | Standing::Split { .. } => {
                self.retry.reset();
                self.finished()?;
                Ok(Rest::No)
            }
            Standing::NoWork | Standing::ClaimLost { .. } => self.lost(limits.unfinished),
            Standing::Chatting { .. } | Standing::Answered { .. } => Ok(Rest::No),
            Standing::RemoteUnreachable { why, .. } => Err(Trouble::Remote(why)),
            Standing::Unanswered { why } => Err(Trouble::Server(why)),
            Standing::WorkspaceFailed { problem, .. } => self.workspace_failed(&problem, &limits),
            Standing::NothingAsked => self.never_asked(ending, limits.never_asked),
            Standing::Working {
                item,
                unheard,
                handed_off,
            } => {
                if ending == Ending::Suspended {
                    return Ok(Rest::No);
                }
                if ending == Ending::ClaimLost {
                    return self.lost(limits.unfinished);
                }
                if let Some(why) = unheard {
                    return Err(Trouble::Server(why));
                }
                if let Ending::LoggedOut(needed) = &ending {
                    return Err(Trouble::harness(needed));
                }
                if let Ending::UsageLimited(_) = ending {
                    return self.hand_on_after_limit(&item).await;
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
                if handed_off && matches!(ending, Ending::Turn(_)) {
                    self.retry.reset();
                    return Ok(Rest::No);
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

    pub(super) fn lost(&mut self, limit: u32) -> Result<Rest, Trouble> {
        self.ledger.change(|record| {
            record.tally.lost += 1;
            record.conversation = None;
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

    pub(super) fn never_asked(&self, ending: Ending, limit: u32) -> Result<Rest, Trouble> {
        let how = match ending {
            Ending::Failed(why) => return Err(Trouble::Harness(why)),
            Ending::LoggedOut(needed) => return Err(Trouble::harness(&needed)),
            Ending::UsageLimited(_) | Ending::ClaimLost | Ending::Suspended => return Ok(Rest::No),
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
                        race(sleep, ledger.asks.anything_asked(Order::Run)).await;
                    }
                }
            }
        }
        self.count_given_back(&format!(
            "it had {times} sessions for each of them; the last one {why}"
        ))
    }

    /// The plume is done with an item that the roost gave back for it.
    pub(super) fn count_given_back(&self, how: &str) -> Result<Rest, Trouble> {
        self.ledger.change(|record| {
            record.tally = Tally {
                given_back: record.tally.given_back + 1,
                ..Tally::default()
            };
            record.conversation = None;
            record.duty = Duty::Free;
        })?;
        let given_back = self.ledger.record().tally.given_back;
        if given_back >= self.ports.pace().given_back {
            let why = format!("it finished none of its last {given_back} items: {how}");
            self.ledger.change(|record| record.faulty = Some(why))?;
        }
        Ok(Rest::No)
    }
}

type Started<P> = Result<<<P as RoostPorts>::Harnesses as Harnesses>::Session, StartSessionError>;

/// Trouble that a refused claim is about, or `None` if the item is just not to be had.
fn passing(error: &ClaimItemError) -> Option<Trouble> {
    match error {
        ClaimItemError::NotFound
        | ClaimItemError::AlreadyDone
        | ClaimItemError::ClaimedByOther { .. }
        | ClaimItemError::NeedsPerson
        | ClaimItemError::AwaitsAnswer { .. }
        | ClaimItemError::Withdrawn { .. }
        | ClaimItemError::Suspended { .. } => None,
        ClaimItemError::Contended
        | ClaimItemError::InvalidFields(_)
        | ClaimItemError::ServerUnreachable(_)
        | ClaimItemError::BoardUnavailable
        | ClaimItemError::ServerMisbehaved(_) => Some(Trouble::server(error)),
    }
}

fn set_aside_notice(harness: &str) -> String {
    format!("{harness} does not work, so other harnesses are used until it does: ")
}

/// Why a session says that its harness is broken, rather than anything about the item. A harness
/// that fails in the middle of the work may do so because of the item.
fn harness_failed(ending: &Ending, asked: bool) -> Option<String> {
    match ending {
        Ending::LoggedOut(needed) => Some(full_reason(needed)),
        Ending::Failed(why) if !asked => Some(why.clone()),
        Ending::Quiet if !asked => Some("it started but did not respond".to_owned()),
        Ending::Failed(_)
        | Ending::Quiet
        | Ending::Turn(_)
        | Ending::UsageLimited(_)
        | Ending::Lingered
        | Ending::RanTooLong
        | Ending::ClaimLost
        | Ending::Suspended => None,
    }
}

#[derive(Debug, thiserror::Error)]
#[error("no harness in the {level} chain is installed on this machine")]
struct NoUsableLink {
    level: ItemLevel,
}

fn opening_prompt(carried_on: bool, news: Option<&String>) -> &str {
    match news {
        _ if !carried_on => PROMPT,
        Some(news) => news,
        None => PROMPT_AGAIN,
    }
}

/// What a run of a session was spent on.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Spent {
    OnItem(ItemName),
    OnWork(WorkId),
}

pub(super) fn run_report<S: HarnessSession>(
    running: &S,
    launch: &SessionLaunch,
    started_at: UnixMillis,
    ended_at: UnixMillis,
) -> RunReport {
    RunReport {
        session: running.id().as_str().to_owned(),
        started_at,
        ended_at,
        harness: launch.harness.name.clone(),
        model: launch.model.clone(),
        tokens: running.usage(),
    }
}

/// The session that ended by itself, if the checks of its work may need it again.
fn to_carry_on(standing: Standing, session: SessionId) -> Option<Conversation> {
    match standing {
        Standing::Submitted { item, .. } => Some(Conversation {
            session,
            item,
            submitted: true,
        }),
        Standing::NothingAsked
        | Standing::Working { .. }
        | Standing::Chatting { .. }
        | Standing::Answered { .. }
        | Standing::Judged { .. }
        | Standing::GaveUp { .. }
        | Standing::Asked { .. }
        | Standing::Split { .. }
        | Standing::NoWork
        | Standing::ClaimLost { .. }
        | Standing::RemoteUnreachable { .. }
        | Standing::Unanswered { .. }
        | Standing::WorkspaceFailed { .. } => None,
    }
}

fn tries_on(item: &ItemDetail) -> u32 {
    match item.card.state {
        CardState::Claimed { failed_tries, .. } => failed_tries,
        CardState::Open | CardState::Waiting(_) | CardState::Done { .. } => 0,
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
        Ending::LoggedOut(needed) => format!("could not go on: {needed}"),
        Ending::UsageLimited(said) => format!("reached the harness's usage limit: {said}"),
        Ending::Quiet => "went quiet and was stopped".to_owned(),
        Ending::RanTooLong => "ran for too long and was stopped".to_owned(),
        Ending::Lingered | Ending::ClaimLost | Ending::Suspended => "was stopped".to_owned(),
    }
}

pub(super) fn commits_on(item: &ItemDetail) -> Vec<CommitId> {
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
pub(super) fn left_behind(leftovers: &Leftovers, known: &[CommitId]) -> Option<String> {
    what_is_left(leftovers, known)
        .map(|what| format!("work left on {} is not in its log: {what}", leftovers.item))
}

/// Where everything is that an item left, except for the commits already known.
pub(super) fn what_is_left(leftovers: &Leftovers, known: &[CommitId]) -> Option<String> {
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
    (!what.is_empty()).then(|| what.join(", "))
}
