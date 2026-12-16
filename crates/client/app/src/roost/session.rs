use std::collections::HashSet;
use std::future::ready;
use std::pin::pin;

use plumage_kernel::{ItemName, UnixMillis};

use super::keeper::Keeper;
use super::pace::Watch;
use super::signal::{First, race};
use crate::{
    Admittance, Clock, Conversation, Doing, Duty, HarnessEvent, HarnessSession, PermissionPolicy,
    RoostPorts, SessionId, Standing, ToolKind, ToolStatus, full_reason,
};

/// For a session that was cut short and is carried on.
pub const PROMPT_AGAIN: &str = "You were interrupted. Every command you had running was stopped, and your files are as you \
     left them. Call `whoami` again before anything else, because your tools were started anew. \
     Then carry on with the item it returns.";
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
    /// Its item is behind it, but it did not end its turn.
    Lingered,
    Quiet,
    RanTooLong,
    ClaimLost,
}

#[derive(Default)]
struct Seen {
    open_tools: HashSet<String>,
    last_words: String,
}

impl Seen {
    fn take_in(&mut self, event: HarnessEvent) {
        match event {
            HarnessEvent::ToolStarted(call) | HarnessEvent::ToolUpdated(call) => {
                match call.status {
                    ToolStatus::Pending | ToolStatus::Running => {
                        self.open_tools.insert(call.id);
                    }
                    ToolStatus::Succeeded | ToolStatus::Failed => {
                        self.open_tools.remove(&call.id);
                    }
                }
            }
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

fn is_over(standing: &Standing) -> bool {
    match standing {
        Standing::NothingAsked | Standing::Unanswered { .. } | Standing::Working { .. } => false,
        Standing::NoWork
        | Standing::Submitted { .. }
        | Standing::Judged { .. }
        | Standing::GaveUp { .. }
        | Standing::WorkspaceFailed { .. }
        | Standing::RemoteUnreachable { .. }
        | Standing::ClaimLost { .. } => true,
    }
}

impl<P: RoostPorts> Keeper<P> {
    /// Prompts the agent and follows it until there is a reason to stop it.
    pub(super) async fn follow<S, A>(&self, running: &S, admitted: &A, prompt: &str) -> Ending
    where
        S: HarnessSession,
        A: Admittance<P::Board, P::Workspaces>,
    {
        let (clock, pace) = (self.ports.clock(), self.ports.pace());
        let mut turn = pin!(running.prompt(prompt));
        let mut watch = Watch::start(clock.now(), running.last_activity(), pace.look);
        let mut seen = Seen::default();
        let mut renewed: Option<UnixMillis> = None;
        let mut over_since: Option<UnixMillis> = None;
        loop {
            match race(turn.as_mut(), self.read_events(running, &mut seen)).await {
                First::Left(Ok(_end)) => {
                    while let First::Left(Some(event)) = race(running.next_event(), ready(())).await
                    {
                        seen.take_in(event);
                    }
                    let last_words = seen.last_words.split_whitespace().collect::<Vec<_>>();
                    return Ending::Turn(last_words.join(" "));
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
            if renewed.is_none_or(|at| now.since(at) >= pace.renew) {
                renewed = Some(now);
                if let Duty::Working { item, .. } = self.ledger.record().duty
                    && matches!(self.keep_hold(&item).await, Ok(false))
                {
                    return Ending::ClaimLost;
                }
            }
        }
    }

    async fn read_events<S: HarnessSession>(&self, running: &S, seen: &mut Seen) {
        let mut look = pin!(self.ports.clock().sleep(self.ports.pace().look));
        loop {
            match race(look.as_mut(), running.next_event()).await {
                First::Left(()) => return,
                First::Right(Some(event)) => seen.take_in(event),
                First::Right(None) => return look.await,
            }
        }
    }

    /// The server may have given the agent another item than the one the roost took for it, if
    /// that claim lapsed before the agent asked.
    async fn take_note_of(&self, given: &ItemName, session: &SessionId) {
        match self.ledger.record().duty {
            Duty::Working { item, .. } if item == *given => {}
            Duty::Working { .. } | Duty::Free | Duty::Submitted { .. } => {
                match self.begin(given).await {
                    Ok(()) | Err(_) => {}
                }
            }
        }
        let noted = self.ledger.change(|record| {
            record.conversation = Some(Conversation {
                session: session.clone(),
                item: given.clone(),
            });
        });
        match noted {
            Ok(()) | Err(_) => {}
        }
    }
}
