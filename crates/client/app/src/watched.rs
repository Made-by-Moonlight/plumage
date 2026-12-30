use std::time::Duration;

use plumage_client_domain::{BoardView, Card, CardState, span_label, total_text};
use plumage_kernel::{ItemKind, PlumeName, UnixMillis};

use crate::{
    BoardActions, BoardApi, Heard, ListPlumesError, Pace, PlumeRow, PlumesActions, RoostControl,
    ToolStatus, Transcript,
};

const QUIET_NOTICED_AFTER: Duration = Duration::from_mins(1);

/// How a command in a watched session stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Waiting,
    Running,
    Passed,
    Failed,
    /// It was under way when the plume was paused.
    Paused,
}

/// A command as a person watching sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WatchedCommand {
    pub title: String,
    pub output: String,
    pub outcome: Outcome,
    /// How long it ran, or has run so far.
    pub took: Duration,
}

/// What one line of a watched session is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WatchedWhat {
    Thought(String),
    Said(String),
    Command(WatchedCommand),
}

/// One line of a watched session, with when it began.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WatchedLine {
    pub at: UnixMillis,
    pub what: WatchedWhat,
}

/// Whether the session being watched is going on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pulse {
    Live,
    /// Nothing new has come for a while. Plumage stops the session after `stops_after` of
    /// quiet and tries again.
    Quiet {
        quiet_for: Duration,
        stops_after: Duration,
    },
    /// A person paused the plume. What is shown is where it stopped, and it carries on from
    /// there.
    Paused,
    /// The plume is not in that session any more; what is shown is where it ended.
    Over,
}

/// Where the plume stands towards the session that is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Presence {
    Working,
    Paused,
    Gone,
}

/// A plume's current session, shaped for a person who only looks. It is built from a transcript,
/// which only the harness writes, so nothing here can reach the session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Watched {
    pub lines: Vec<WatchedLine>,
    pub pulse: Pulse,
    pub doing: String,
}

impl Watched {
    pub fn of(transcript: &Transcript, now: UnixMillis, pace: &Pace, standing: Presence) -> Self {
        let lines: Vec<WatchedLine> = transcript
            .moments
            .iter()
            .map(|moment| WatchedLine {
                at: moment.at,
                what: match &moment.heard {
                    Heard::Said(said) => WatchedWhat::Said(said.clone()),
                    Heard::Thought(thought) => WatchedWhat::Thought(thought.clone()),
                    Heard::Tool(call) => WatchedWhat::Command(WatchedCommand {
                        title: call.title.clone(),
                        output: call.output.clone(),
                        outcome: match call.status {
                            ToolStatus::Pending | ToolStatus::Running
                                if standing == Presence::Paused =>
                            {
                                Outcome::Paused
                            }
                            ToolStatus::Pending => Outcome::Waiting,
                            ToolStatus::Running => Outcome::Running,
                            ToolStatus::Succeeded => Outcome::Passed,
                            ToolStatus::Failed => Outcome::Failed,
                        },
                        took: moment.until.since(moment.at),
                    }),
                },
            })
            .collect();
        let quiet_for = transcript
            .last_heard()
            .map_or(Duration::ZERO, |last| now.since(last));
        let stops_after = if transcript.has_open_tool() {
            pace.quiet_in_a_tool
        } else {
            pace.quiet
        };
        let pulse = if standing == Presence::Gone {
            Pulse::Over
        } else if standing == Presence::Paused {
            Pulse::Paused
        } else if quiet_for >= QUIET_NOTICED_AFTER {
            Pulse::Quiet {
                quiet_for,
                stops_after,
            }
        } else {
            Pulse::Live
        };
        let doing = match (pulse, lines.last()) {
            (Pulse::Quiet { quiet_for, .. }, _) => format!("Quiet for {}", span_label(quiet_for)),
            (Pulse::Paused, _) => "Paused by you".to_owned(),
            (Pulse::Over, _) => "Not in a session".to_owned(),
            (Pulse::Live, None) => "Starting".to_owned(),
            (Pulse::Live, Some(line)) => match &line.what {
                WatchedWhat::Thought(_) => "Thinking".to_owned(),
                WatchedWhat::Said(_) => "Writing".to_owned(),
                WatchedWhat::Command(command) => match command.outcome {
                    Outcome::Waiting | Outcome::Running => format!("Running {}", command.title),
                    Outcome::Passed | Outcome::Failed | Outcome::Paused => {
                        "Between steps".to_owned()
                    }
                },
            },
        };
        Self {
            lines,
            pulse,
            doing,
        }
    }

    /// What the foot of the view says about the session.
    pub fn pulse_words(&self) -> String {
        match self.pulse {
            Pulse::Live => "Live. Watching does not disturb it.".to_owned(),
            Pulse::Quiet {
                quiet_for,
                stops_after,
            } => format!(
                "Nothing new for {}. After {} Plumage stops it and tries again.",
                span_label(quiet_for),
                limit_words(stops_after)
            ),
            Pulse::Paused => "Paused. It carries on from here when you resume it.".to_owned(),
            Pulse::Over => "This session has ended. What is shown is where it ended.".to_owned(),
        }
    }
}

/// One plume in the list of what is being worked on now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WatchEntry {
    pub plume: PlumeName,
    /// What it works on, if it does.
    pub work: Option<String>,
    /// What it is doing, or how long it has been quiet.
    pub doing: String,
    pub is_quiet: bool,
    pub is_paused: bool,
    /// Whether its session runs on this machine. Otherwise only its status is known.
    pub here: bool,
}

/// The work a watched plume is at, as the board knows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WatchedWork {
    /// What a person calls the work.
    pub title: String,
    /// Whether the plume checks the work, not builds it.
    pub checking: bool,
    /// The harness and model it runs on.
    pub craft: Option<String>,
    /// How long it has been at it, if the board knows when it began.
    pub for_how_long: Option<Duration>,
    /// What it has cost so far, if the board could say.
    pub cost: Option<String>,
    /// The work whose thread a person talks in.
    pub thread: Option<String>,
}

/// A plume opened for watching.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WatchedPlume {
    pub plume: PlumeName,
    pub work: Option<WatchedWork>,
    /// Its status line, which is all there is for a plume that works on another machine.
    pub status: String,
    /// Its session, if it runs on this machine.
    pub session: Option<Watched>,
}

/// What this machine can say about a session that has ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionRead {
    /// The plume ran on another machine, and what a session printed stays where it ran.
    Elsewhere,
    /// The plume runs here, but this machine no longer has that session.
    NotKept,
    Kept(Watched),
}

/// Reads sessions for a person to look at. It only reads: nothing it does reaches a session, and
/// nothing a session printed goes anywhere but to the person looking.
pub struct WatchActions<'a, A, R> {
    pub board: &'a A,
    pub roost: Option<&'a R>,
    pub pace: &'a Pace,
}

impl<A: BoardApi, R: RoostControl> WatchActions<'_, A, R> {
    /// The plumes at work on this machine and those other machines told the board about, for
    /// the list beside a watched session.
    pub async fn list(
        &self,
        since: UnixMillis,
        now: UnixMillis,
    ) -> Result<Vec<WatchEntry>, ListPlumesError> {
        let view = PlumesActions {
            board: self.board,
            roost: self.roost,
        }
        .load(since, now)
        .await?;
        let board = self.board_cards().await;
        let mut entries = Vec::new();
        for row in view.plumes {
            if row.running_on.is_none() {
                if let Some(card) = held_by(&board, &row.plume) {
                    entries.push(WatchEntry {
                        plume: row.plume,
                        work: Some(card.title.as_str().to_owned()),
                        doing: row.doing,
                        is_quiet: false,
                        is_paused: false,
                        here: false,
                    });
                }
            } else if (row.at_work_here || row.paused_here)
                && let Some(local) = self.roost
                && let Ok(transcript) = local.watch(&row.plume).await
            {
                let standing = if row.paused_here {
                    Presence::Paused
                } else {
                    Presence::Working
                };
                let watched = Watched::of(&transcript, now, self.pace, standing);
                let title = row.work.as_ref().map(|slug| {
                    named(&board, slug)
                        .map_or_else(|| slug.clone(), |card| card.title.as_str().to_owned())
                });
                entries.push(WatchEntry {
                    plume: row.plume,
                    work: title,
                    is_quiet: matches!(watched.pulse, Pulse::Quiet { .. }),
                    is_paused: row.paused_here,
                    doing: watched.doing,
                    here: true,
                });
            }
        }
        Ok(entries)
    }

    /// Opens one plume. A plume that is not on this machine has no session to show.
    pub async fn open(
        &self,
        plume: &PlumeName,
        since: UnixMillis,
        now: UnixMillis,
    ) -> Result<WatchedPlume, ListPlumesError> {
        let view = PlumesActions {
            board: self.board,
            roost: self.roost,
        }
        .load(since, now)
        .await?;
        let row = view.plumes.into_iter().find(|row| row.plume == *plume);
        let board = self.board_cards().await;
        let card = row
            .as_ref()
            .and_then(|row| row.work.as_deref())
            .and_then(|slug| named(&board, slug))
            .or_else(|| held_by(&board, plume));
        let work = match (card, row.as_ref().and_then(|row| row.work.clone())) {
            (Some(card), _) => Some(self.work_of(card, &board, row.as_ref(), now).await),
            (None, Some(slug)) => Some(WatchedWork {
                title: slug,
                checking: false,
                craft: row.as_ref().and_then(|row| row.running_on.clone()),
                for_how_long: None,
                cost: None,
                thread: None,
            }),
            (None, None) => None,
        };
        let session = match (
            row.as_ref().is_some_and(|row| row.running_on.is_some()),
            self.roost,
        ) {
            (true, Some(local)) => match local.watch(plume).await {
                Ok(transcript) => {
                    let standing = match row.as_ref() {
                        Some(row) if row.paused_here => Presence::Paused,
                        Some(row) if row.at_work_here => Presence::Working,
                        Some(_) | None => Presence::Gone,
                    };
                    Some(Watched::of(&transcript, now, self.pace, standing))
                }
                Err(_gone_meanwhile) => None,
            },
            (true, None) | (false, _) => None,
        };
        Ok(WatchedPlume {
            plume: plume.clone(),
            work,
            status: row.map_or_else(|| "not known".to_owned(), |row| row.doing),
            session,
        })
    }
}

impl<A: BoardApi, R: RoostControl> WatchActions<'_, A, R> {
    /// A session that has ended, as the machine that ran it kept it. Only reads.
    pub async fn read_session(
        &self,
        plume: &PlumeName,
        began: UnixMillis,
        since: UnixMillis,
        now: UnixMillis,
    ) -> Result<SessionRead, ListPlumesError> {
        let view = PlumesActions {
            board: self.board,
            roost: self.roost,
        }
        .load(since, now)
        .await?;
        let here = view
            .plumes
            .iter()
            .any(|row| row.plume == *plume && row.running_on.is_some());
        let Some(local) = self.roost.filter(|_| here) else {
            return Ok(SessionRead::Elsewhere);
        };
        match local.read_session(plume, began).await {
            Ok(transcript) if transcript.moments.is_empty() => Ok(SessionRead::NotKept),
            Ok(transcript) => Ok(SessionRead::Kept(Watched::of(
                &transcript,
                now,
                self.pace,
                Presence::Gone,
            ))),
            Err(_gone_meanwhile) => Ok(SessionRead::NotKept),
        }
    }
}

impl<A: BoardApi, R: RoostControl> WatchActions<'_, A, R> {
    async fn board_cards(&self) -> Vec<Card> {
        match (BoardActions { api: self.board }).load().await {
            Ok(view) => every_card(&view).cloned().collect(),
            Err(_board_unavailable) => Vec::new(),
        }
    }

    async fn work_of(
        &self,
        card: &Card,
        board: &[Card],
        row: Option<&PlumeRow>,
        now: UnixMillis,
    ) -> WatchedWork {
        let cost = (BoardActions { api: self.board })
            .show(&card.name)
            .await
            .map_or_else(
                |_cost_unknown| None,
                |detail| Some(total_text(&detail.cost)),
            );
        let craft = match card.craft() {
            Some(craft) => Some(match &craft.model {
                Some(model) => format!("{} {model}", craft.harness),
                None => craft.harness.to_string(),
            }),
            None => row.and_then(|row| row.running_on.clone()),
        };
        WatchedWork {
            title: card.title.as_str().to_owned(),
            checking: card.kind == ItemKind::Verification,
            craft,
            for_how_long: card.picked_up_at.map(|began| now.since(began)),
            cost,
            thread: thread_of(card, board),
        }
    }
}

/// The work whose thread a person talks in about this card. A check has no decision of its own,
/// so it uses the one of the item it checks.
fn thread_of(card: &Card, board: &[Card]) -> Option<String> {
    card.decided_in
        .as_ref()
        .or_else(|| {
            card.verifies
                .as_ref()
                .and_then(|built| named(board, built.as_str()))
                .and_then(|built| built.decided_in.as_ref())
        })
        .map(|id| id.work().to_string())
}

fn every_card(board: &BoardView) -> impl Iterator<Item = &Card> {
    board
        .waiting
        .cards
        .iter()
        .chain(board.columns.iter().flat_map(|column| &column.cards))
        .chain(&board.withdrawn.cards)
}

fn named<'b>(cards: &'b [Card], slug: &str) -> Option<&'b Card> {
    cards.iter().find(|card| card.name.as_str() == slug)
}

fn held_by<'b>(cards: &'b [Card], plume: &PlumeName) -> Option<&'b Card> {
    cards.iter().find(
        |card| matches!(&card.state, CardState::Claimed { plume: holder, .. } if holder == plume),
    )
}

fn limit_words(limit: Duration) -> String {
    let minutes = limit.as_secs() / 60;
    match (minutes / 60, minutes % 60) {
        (1, 0) => "an hour".to_owned(),
        (hours, 0) if hours > 1 => format!("{hours} hours"),
        _ if minutes == 1 => "a minute".to_owned(),
        _ => format!("{minutes} minutes"),
    }
}

/// How long a command took, for the line of its result.
pub fn took_words(took: Duration) -> String {
    if took < Duration::from_secs(10) {
        format!("{:.1} s", took.as_secs_f64())
    } else if took < Duration::from_mins(1) {
        format!("{} s", took.as_secs())
    } else {
        let secs = took.as_secs();
        format!("{} min {:02}", secs / 60, secs % 60)
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use plumage_client_domain::{Card, CardState};
    use plumage_kernel::{DecisionId, ItemKind, ItemLevel, ItemName, Title, UnixMillis};

    use super::{
        Outcome, Presence, Pulse, Watched, WatchedWhat, limit_words, thread_of, took_words,
    };
    use crate::{HarnessEvent, Pace, ToolCall, ToolKind, ToolStatus, Transcript};

    fn card(name: &str, verifies: Option<&str>, decided_in: Option<&str>) -> Card {
        Card {
            name: ItemName::parse(name).unwrap(),
            title: Title::parse("Rotate plume tokens daily").unwrap(),
            kind: if verifies.is_some() {
                ItemKind::Verification
            } else {
                ItemKind::Work
            },
            level: ItemLevel::Standard,
            priority: false,
            verifies: verifies.map(|item| ItemName::parse(item).unwrap()),
            tags: Vec::new(),
            added_at: at(0),
            state: CardState::Open,
            needs_person: false,
            to_explain: None,
            withdrawn: None,
            waits_on_withdrawn: Vec::new(),
            suspended: None,
            waits_on_suspended: Vec::new(),
            repo_gap: None,
            needs: Vec::new(),
            reworks: None,
            decided_in: decided_in.map(|id| DecisionId::parse(id).unwrap()),
            project: None,
            decision: None,
            claimed_before: false,
            picked_up_at: None,
            given_up: Vec::new(),
            held_back: Vec::new(),
            after_merge: None,
            merge_wait: None,
            design: None,
        }
    }

    #[test]
    fn a_check_talks_in_the_thread_of_the_item_it_checks() {
        let built = card("token-rotation", None, Some("tokens-d12"));
        let check = card("verify-token-rotation", Some("token-rotation"), None);
        let board = vec![built.clone(), check.clone()];

        assert_eq!(thread_of(&check, &board).as_deref(), Some("tokens"));
        assert_eq!(thread_of(&built, &board).as_deref(), Some("tokens"));
    }

    #[test]
    fn a_check_of_an_item_with_no_decision_has_no_thread() {
        let built = card("token-rotation", None, None);
        let check = card("verify-token-rotation", Some("token-rotation"), None);

        assert_eq!(thread_of(&check, &[built]), None);
    }

    fn at(secs: i64) -> UnixMillis {
        UnixMillis::new(secs * 1000)
    }

    fn call(status: ToolStatus) -> ToolCall {
        ToolCall {
            id: "t".to_owned(),
            title: "just test".to_owned(),
            kind: ToolKind::Execute,
            status,
            output: "ok".to_owned(),
        }
    }

    #[test]
    fn lines_follow_the_transcript_in_order_with_their_kinds() {
        let mut transcript = Transcript::default();
        transcript.hear(&HarnessEvent::Thought("hm".to_owned()), at(0));
        transcript.hear(&HarnessEvent::Text("ok".to_owned()), at(1));
        transcript.hear(&HarnessEvent::ToolStarted(call(ToolStatus::Running)), at(2));
        transcript.hear(&HarnessEvent::ToolUpdated(call(ToolStatus::Failed)), at(11));
        let watched = Watched::of(&transcript, at(12), &Pace::default(), Presence::Working);
        assert_eq!(watched.lines.len(), 3);
        assert_eq!(watched.lines[0].what, WatchedWhat::Thought("hm".to_owned()));
        assert_eq!(watched.lines[1].what, WatchedWhat::Said("ok".to_owned()));
        let WatchedWhat::Command(command) = &watched.lines[2].what else {
            panic!("expected a command");
        };
        assert_eq!(command.outcome, Outcome::Failed);
        assert_eq!(command.took, Duration::from_secs(9));
        assert_eq!(watched.pulse, Pulse::Live);
        assert_eq!(watched.doing, "Between steps");
    }

    #[test]
    fn what_it_is_doing_follows_the_last_line() {
        let mut transcript = Transcript::default();
        let pace = Pace::default();
        assert_eq!(
            Watched::of(&transcript, at(0), &pace, Presence::Working).doing,
            "Starting"
        );
        transcript.hear(&HarnessEvent::Thought("hm".to_owned()), at(0));
        assert_eq!(
            Watched::of(&transcript, at(1), &pace, Presence::Working).doing,
            "Thinking"
        );
        transcript.hear(&HarnessEvent::ToolStarted(call(ToolStatus::Running)), at(1));
        assert_eq!(
            Watched::of(&transcript, at(2), &pace, Presence::Working).doing,
            "Running just test"
        );
    }

    #[test]
    fn a_paused_plume_keeps_where_it_stopped_and_says_it_carries_on() {
        let mut transcript = Transcript::default();
        transcript.hear(&HarnessEvent::ToolStarted(call(ToolStatus::Running)), at(0));
        let paused = Watched::of(
            &transcript,
            at(3 * 3600),
            &Pace::default(),
            Presence::Paused,
        );
        assert_eq!(paused.pulse, Pulse::Paused);
        assert_eq!(paused.doing, "Paused by you");
        assert_eq!(
            paused.pulse_words(),
            "Paused. It carries on from here when you resume it."
        );
        let WatchedWhat::Command(command) = &paused.lines[0].what else {
            panic!("a command was heard");
        };
        assert_eq!(command.outcome, Outcome::Paused);
    }

    #[test]
    fn a_quiet_plume_says_so_with_the_limit_the_roost_really_uses() {
        let mut transcript = Transcript::default();
        let pace = Pace::default();
        transcript.hear(&HarnessEvent::Text("hi".to_owned()), at(0));
        let quiet = Watched::of(&transcript, at(10 * 60), &pace, Presence::Working);
        assert_eq!(
            quiet.pulse,
            Pulse::Quiet {
                quiet_for: Duration::from_mins(10),
                stops_after: pace.quiet
            }
        );
        assert_eq!(quiet.doing, "Quiet for 10 min");
        assert_eq!(
            quiet.pulse_words(),
            "Nothing new for 10 min. After 5 minutes Plumage stops it and tries again."
        );
        transcript.hear(
            &HarnessEvent::ToolStarted(call(ToolStatus::Running)),
            at(11 * 60),
        );
        let in_a_tool = Watched::of(&transcript, at(45 * 60), &pace, Presence::Working);
        assert_eq!(
            in_a_tool.pulse_words(),
            "Nothing new for 34 min. After an hour Plumage stops it and tries again."
        );
    }

    #[test]
    fn thinking_for_a_long_time_is_not_quiet() {
        let mut transcript = Transcript::default();
        for minute in 0..30 {
            transcript.hear(&HarnessEvent::Thought(".".to_owned()), at(minute * 60));
        }
        let watched = Watched::of(
            &transcript,
            at(29 * 60 + 5),
            &Pace::default(),
            Presence::Working,
        );
        assert_eq!(watched.pulse, Pulse::Live);
    }

    #[test]
    fn a_plume_out_of_its_session_is_over_not_quiet() {
        let mut transcript = Transcript::default();
        transcript.hear(&HarnessEvent::Text("hi".to_owned()), at(0));
        let watched = Watched::of(&transcript, at(3600), &Pace::default(), Presence::Gone);
        assert_eq!(watched.pulse, Pulse::Over);
        assert_eq!(watched.doing, "Not in a session");
    }

    #[test]
    fn limits_and_durations_are_put_in_words() {
        assert_eq!(limit_words(Duration::from_hours(1)), "an hour");
        assert_eq!(limit_words(Duration::from_hours(2)), "2 hours");
        assert_eq!(limit_words(Duration::from_mins(1)), "a minute");
        assert_eq!(limit_words(Duration::from_mins(90)), "90 minutes");
        assert_eq!(took_words(Duration::from_millis(100)), "0.1 s");
        assert_eq!(took_words(Duration::from_secs(17)), "17 s");
        assert_eq!(took_words(Duration::from_secs(100)), "1 min 40");
    }
}
