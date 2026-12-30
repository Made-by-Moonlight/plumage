use std::collections::{HashMap, HashSet};
use std::future::ready;
use std::pin::pin;
use std::time::Duration;

use plumage_kernel::{CommitId, ItemName, Line, Phase, StatusSource, TextError, UnixMillis};

use super::keeper::{Hold, Keeper};
use super::pace::{Pace, Watch};
use super::signal::{First, race};
use crate::{
    Admittance, Clock, Conversation, Doing, Duty, HarnessEvent, HarnessSession, LoginNeeded,
    PermissionPolicy, Place, PromptError, RoostPorts, SessionId, Standing, StatusSaid, ToolCall,
    ToolKind, ToolStatus, TurnEnd, Workspaces as _, full_reason,
};

/// For a session that was cut short and is carried on.
pub const PROMPT_AGAIN: &str = "You were interrupted. Every command you had running was stopped, and your files are as you \
     left them. Call `whoami` again before anything else, because your tools were started anew. \
     Then carry on with the item it returns.";
/// For an agent that ended its turn with its item still open. It is asked again while the agent
/// keeps making progress, and a few times more when it does not.
pub const ASK: &str = "You ended your turn, but your item is still open. Do one of these now. If it is done, call \
     `submit`, with your verdict if you are the verifier. If somebody has to carry on, call \
     `save_handoff`. If only a person can decide how to go on, call `ask`. If you cannot do it, \
     call `release` and say why. Then end your turn.";
/// For a designer's agent that ended its turn without answering.
pub const ASK_REPLY: &str = "You ended your turn, but you have not answered in the chat. Call `reply` now with your \
     answer, then end your turn.";
pub const PROMPT: &str = "You are a plume. Call `whoami` and follow what it returns.";
const LONGEST_LAST_WORDS: usize = 300;

/// What agents may do without asking. A roost has nobody to ask.
pub fn permissions() -> PermissionPolicy {
    PermissionPolicy::AllowOnly(vec![
        ToolKind::Read,
        ToolKind::Edit,
        ToolKind::Delete,
        ToolKind::Move,
        ToolKind::Search,
        ToolKind::Execute,
        ToolKind::Think,
        ToolKind::Fetch,
    ])
}

/// Why a session came to its end.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ending {
    /// The agent ended its turn, or ran out of room. Holds the end of what it said.
    Turn(String),
    Failed(String),
    /// The harness's usage limit was reached. Holds what the harness said about it.
    UsageLimited(String),
    LoggedOut(LoginNeeded),
    /// Its item is behind it, but it did not end its turn.
    Lingered,
    Quiet,
    RanTooLong,
    ClaimLost,
    /// The item's project was suspended, and its sessions are to end at once.
    Suspended,
}

#[derive(Default)]
struct Seen {
    open_tools: HashSet<String>,
    current: Option<(String, ToolKind)>,
    named: HashMap<String, (String, ToolKind)>,
    latest: Option<String>,
    streak_of: Option<(String, ToolKind)>,
    streak: u32,
    failing: Option<(String, ToolKind)>,
    failures: u32,
    last_words: String,
}

impl Seen {
    fn is_looping(&self, after: u32) -> bool {
        self.repeats() >= after
    }

    fn repeats(&self) -> u32 {
        let latest = self.latest.as_ref().and_then(|id| self.named.get(id));
        match latest {
            None => 0,
            Some(this) if self.streak_of.as_ref() == Some(this) => self.streak + 1,
            Some(_) => 1,
        }
    }

    fn is_failing(&self, after: u32) -> bool {
        self.failures >= after
    }

    fn count_outcome(&mut self, call: &ToolCall) {
        let this = self
            .named
            .get(&call.id)
            .cloned()
            .unwrap_or_else(|| (call.title.clone(), call.kind));
        match call.status {
            ToolStatus::Failed => {
                if self.failing.as_ref() == Some(&this) {
                    self.failures += 1;
                } else {
                    self.failures = 1;
                    self.failing = Some(this);
                }
            }
            ToolStatus::Succeeded => {
                if self.failing.as_ref() == Some(&this) {
                    self.failing = None;
                    self.failures = 0;
                }
            }
            ToolStatus::Pending | ToolStatus::Running => {}
        }
    }

    fn observed(&self, looks: &Looks) -> Result<StatusSaid, TextError> {
        let (quiet, after) = (looks.quiet, looks.pace.looping_after);
        let current = self.current.as_ref().map(|(_, kind)| *kind);
        let doing = match current {
            Some(kind) => doing_with(kind),
            None => "between tool calls",
        };
        let looping = self.is_looping(after);
        let failing = self.is_failing(looks.pace.failing_after);
        let phase = match (looping || failing, current) {
            (true, _) => Phase::Stuck,
            (false, Some(ToolKind::Edit | ToolKind::Delete | ToolKind::Move)) => Phase::Building,
            (false, Some(ToolKind::Execute)) => Phase::Checking,
            (false, _) => Phase::Reading,
        };
        let issue = if looping {
            Some("repeating the same tool call")
        } else if failing {
            Some("the same command keeps failing")
        } else if looks.ran >= looks.pace.session / 4 * 3 {
            Some("running for a long time")
        } else if looks.quiet >= looks.patience / 2 {
            Some("gone quiet")
        } else {
            None
        }
        .map(Line::parse)
        .transpose()?;
        Ok(StatusSaid {
            source: StatusSource::Observed,
            phase,
            line: Line::parse(&format!("{doing}; quiet for {}s", quiet.as_secs()))?,
            issue,
        })
    }

    fn name_call(&mut self, call: &ToolCall, started: bool) {
        if started {
            let finished = self
                .latest
                .take()
                .and_then(|id| self.named.get(&id).cloned());
            if let Some(finished) = finished {
                if self.streak_of.as_ref() == Some(&finished) {
                    self.streak += 1;
                } else {
                    self.streak_of = Some(finished);
                    self.streak = 1;
                }
            }
            self.latest = Some(call.id.clone());
        }
        self.named
            .insert(call.id.clone(), (call.title.clone(), call.kind));
    }

    fn take_in(&mut self, event: HarnessEvent) {
        if let HarnessEvent::ToolStarted(call) | HarnessEvent::ToolUpdated(call) = &event {
            let started = matches!(event, HarnessEvent::ToolStarted(_));
            self.name_call(call, started);
            self.count_outcome(call);
        }
        match event {
            HarnessEvent::ToolStarted(call) | HarnessEvent::ToolUpdated(call) => {
                match call.status {
                    ToolStatus::Pending | ToolStatus::Running => {
                        self.current = Some((call.id.clone(), call.kind));
                        self.open_tools.insert(call.id);
                    }
                    ToolStatus::Succeeded | ToolStatus::Failed => {
                        if self.current.as_ref().is_some_and(|(id, _)| *id == call.id) {
                            self.current = None;
                        }
                        self.open_tools.remove(&call.id);
                    }
                }
            }
            HarnessEvent::Thought(_) => {}
            HarnessEvent::Text(text) => {
                self.last_words.push_str(&text);
                let excess = self
                    .last_words
                    .chars()
                    .count()
                    .saturating_sub(LONGEST_LAST_WORDS);
                if excess > 0 {
                    self.last_words = self.last_words.chars().skip(excess).collect();
                }
            }
        }
    }
}

struct Idle {
    turns: u32,
    mark: (Option<CommitId>, usize),
}

fn said_usage_limit(words: &str) -> bool {
    words.to_lowercase().contains("individual quota reached")
}

struct Looks<'a> {
    quiet: Duration,
    ran: Duration,
    patience: Duration,
    pace: &'a Pace,
}

fn doing_with(kind: ToolKind) -> &'static str {
    match kind {
        ToolKind::Read => "reading files",
        ToolKind::Edit => "editing files",
        ToolKind::Delete => "deleting files",
        ToolKind::Move => "moving files",
        ToolKind::Search => "searching",
        ToolKind::Execute => "running a command",
        ToolKind::Think => "thinking",
        ToolKind::Fetch => "fetching",
        ToolKind::SwitchMode => "switching mode",
        ToolKind::Other => "using a tool",
    }
}

fn is_over(standing: &Standing) -> bool {
    match standing {
        Standing::NothingAsked
        | Standing::Unanswered { .. }
        | Standing::Working { .. }
        | Standing::Chatting { .. } => false,
        Standing::Answered { .. }
        | Standing::NoWork
        | Standing::Submitted { .. }
        | Standing::Judged { .. }
        | Standing::GaveUp { .. }
        | Standing::Asked { .. }
        | Standing::Split { .. }
        | Standing::WorkspaceFailed { .. }
        | Standing::RemoteUnreachable { .. }
        | Standing::ClaimLost { .. } => true,
    }
}

fn can_go_on(end: TurnEnd) -> bool {
    match end {
        TurnEnd::Finished | TurnEnd::OutOfTokens | TurnEnd::OutOfRequests => true,
        TurnEnd::Refused | TurnEnd::Cancelled => false,
    }
}

/// The agent has an item, the server answers, and nothing was said about the item's end.
fn reminder(standing: &Standing) -> Option<&'static str> {
    match standing {
        Standing::Working {
            unheard: None,
            handed_off: false,
            ..
        } => Some(ASK),
        Standing::Chatting { .. } => Some(ASK_REPLY),
        Standing::NothingAsked
        | Standing::Unanswered { .. }
        | Standing::Working { .. }
        | Standing::Answered { .. }
        | Standing::NoWork
        | Standing::Submitted { .. }
        | Standing::Judged { .. }
        | Standing::GaveUp { .. }
        | Standing::Asked { .. }
        | Standing::Split { .. }
        | Standing::WorkspaceFailed { .. }
        | Standing::RemoteUnreachable { .. }
        | Standing::ClaimLost { .. } => None,
    }
}

impl<P: RoostPorts> Keeper<P> {
    /// Prompts the agent and follows it until there is a reason to stop it.
    pub(super) async fn follow<S, A>(&self, running: &S, admitted: &A, prompt: &str) -> Ending
    where
        S: HarnessSession,
        A: Admittance<P::Board, P::Workspaces>,
    {
        let clock = self.ports.clock();
        let stretched = self.pace_now();
        let pace = &stretched;
        self.ledger.begin_transcript();
        let mut turn = Box::pin(running.prompt(prompt));
        let mut idle = Idle {
            turns: 0,
            mark: self.progress().await,
        };
        let mut watch = Watch::start(clock.now(), running.last_activity(), pace.look);
        let mut seen = Seen::default();
        let mut renewed: Option<UnixMillis> = None;
        let mut reported: Option<UnixMillis> = None;
        let mut over_since: Option<UnixMillis> = None;
        loop {
            match race(turn.as_mut(), self.read_events(running, &mut seen)).await {
                First::Left(Ok(end)) => {
                    while let First::Left(Some(event)) = race(running.next_event(), ready(())).await
                    {
                        self.ledger.hear(&event);
                        seen.take_in(event);
                    }
                    let said = seen
                        .last_words
                        .split_whitespace()
                        .collect::<Vec<_>>()
                        .join(" ");
                    if said_usage_limit(&said) {
                        return Ending::UsageLimited(said);
                    }
                    if can_go_on(end)
                        && let Some(reminder) = reminder(&admitted.standing())
                    {
                        if !self.progressed(&mut idle).await {
                            return Ending::Turn(said);
                        }
                        seen.open_tools.clear();
                        turn = Box::pin(running.prompt(reminder));
                        continue;
                    }
                    return Ending::Turn(said);
                }
                First::Left(Err(PromptError::LoginRequired(needed))) => {
                    return Ending::LoggedOut(needed);
                }
                First::Left(Err(PromptError::UsageLimit(said))) => {
                    return Ending::UsageLimited(said);
                }
                First::Left(Err(error)) => return Ending::Failed(full_reason(&error)),
                First::Right(()) => {}
            }
            let now = clock.now();
            watch.look(now, running.last_activity());
            let standing = admitted.standing();
            if is_over(&standing) {
                if now.since(*over_since.get_or_insert(now)) >= pace.wind_down {
                    return Ending::Lingered;
                }
                continue;
            }
            if watch.ran >= pace.session {
                return Ending::RanTooLong;
            }
            let patience = if seen.open_tools.is_empty() {
                pace.quiet
            } else {
                pace.quiet_in_a_tool
            };
            if watch.quiet >= patience {
                return Ending::Quiet;
            }
            if let Standing::Working { item, .. } = &standing {
                self.take_note_of(item, running.id()).await;
                self.ledger.show(Doing::Working { item: item.clone() });
            }
            if reported.is_none_or(|at| now.since(at) >= pace.observe)
                && self.report_observed(&seen, &watch, patience).await
            {
                reported = Some(now);
            }
            if !seen.is_looping(pace.looping_after)
                && renewed.is_none_or(|at| now.since(at) >= pace.renew)
            {
                renewed = Some(now);
                if let Duty::Working { item, .. } = self.ledger.record().duty {
                    match self.keep_hold(&item).await {
                        Ok(Hold::Ours) | Err(_) => {}
                        Ok(Hold::OursToEnd) => return Ending::Suspended,
                        Ok(Hold::Done | Hold::Lost) => return Ending::ClaimLost,
                    }
                }
                if !self.keep_designer_holds().await {
                    return Ending::ClaimLost;
                }
            }
        }
    }

    /// Renews the hold on the work a designer's session answers in. False once lost.
    async fn keep_designer_holds(&self) -> bool {
        if let Some((project, work)) = &self.chatting {
            return self.keep_chat(project, work).await;
        }
        true
    }

    /// Whether the agent may be asked to carry on after a turn that left its item open.
    async fn progressed(&self, idle: &mut Idle) -> bool {
        let now = self.progress().await;
        if now == idle.mark {
            idle.turns += 1;
        } else {
            idle.turns = 0;
            idle.mark = now;
        }
        idle.turns <= self.ports.pace().carry_on
    }

    async fn progress(&self) -> (Option<CommitId>, usize) {
        let record = self.ledger.record();
        let Some((item, repo)) = record.duty.holding() else {
            return (None, 0);
        };
        let place = Place {
            plume: record.setup.plume.clone(),
            repo: repo.clone(),
        };
        let commit = match self.ports.workspaces().save(&place).await {
            Ok(saved) => saved.commit,
            Err(_) => None,
        };
        let notes = match self.read(item).await {
            Ok(detail) => detail.progress.len(),
            Err(_) => 0,
        };
        (commit, notes)
    }

    async fn read_events<S: HarnessSession>(&self, running: &S, seen: &mut Seen) {
        let mut look = pin!(self.ports.clock().sleep(self.ports.pace().look));
        loop {
            match race(look.as_mut(), running.next_event()).await {
                First::Left(()) => return,
                First::Right(Some(event)) => {
                    self.ledger.hear(&event);
                    seen.take_in(event);
                }
                First::Right(None) => return look.await,
            }
        }
    }

    /// The server may have given the agent another item than the one the roost took for it, if
    /// that claim lapsed before the agent asked.
    async fn report_observed(&self, seen: &Seen, watch: &Watch, patience: Duration) -> bool {
        let Duty::Working { item, .. } = self.ledger.record().duty else {
            return false;
        };
        let pace = self.pace_now();
        let looks = Looks {
            quiet: watch.quiet,
            ran: watch.ran,
            patience,
            pace: &pace,
        };
        if let Ok(said) = seen.observed(&looks) {
            match self
                .board()
                .report_status(&item, &self.ledger.record().setup.plume, &said)
                .await
            {
                Ok(()) | Err(_) => {}
            }
        }
        true
    }

    async fn take_note_of(&self, given: &ItemName, session: &SessionId) {
        match self.ledger.record().duty {
            Duty::Working { item, .. } if item == *given => {}
            Duty::Working { .. } | Duty::Free | Duty::Submitted { .. } | Duty::Merging { .. } => {
                match self.begin(given).await {
                    Ok(_) | Err(_) => {}
                }
            }
        }
        let noted = self.ledger.change(|record| {
            record.conversation = Some(Conversation {
                session: session.clone(),
                item: given.clone(),
                submitted: false,
            });
        });
        match noted {
            Ok(()) | Err(_) => {}
        }
    }
}
