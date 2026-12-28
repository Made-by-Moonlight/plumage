use std::time::Duration;

use plumage_client_domain::span_label;
use plumage_kernel::{PlumeName, UnixMillis};

use crate::{
    BoardApi, Heard, ListPlumesError, Pace, PlumesActions, RoostControl, ToolStatus, Transcript,
};

const QUIET_NOTICED_AFTER: Duration = Duration::from_mins(1);

/// How a command in a watched session stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Waiting,
    Running,
    Passed,
    Failed,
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
    /// The plume is not in that session any more; what is shown is where it ended.
    Over,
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
    /// `working` is whether the plume is still in this session.
    pub fn of(transcript: &Transcript, now: UnixMillis, pace: &Pace, working: bool) -> Self {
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
        let pulse = if !working {
            Pulse::Over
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
            (Pulse::Over, _) => "Not in a session".to_owned(),
            (Pulse::Live, None) => "Starting".to_owned(),
            (Pulse::Live, Some(line)) => match &line.what {
                WatchedWhat::Thought(_) => "Thinking".to_owned(),
                WatchedWhat::Said(_) => "Writing".to_owned(),
                WatchedWhat::Command(command) => match command.outcome {
                    Outcome::Waiting | Outcome::Running => format!("Running {}", command.title),
                    Outcome::Passed | Outcome::Failed => "Between steps".to_owned(),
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
    /// Whether its session runs on this machine. Otherwise only its status is known.
    pub here: bool,
}

/// A plume opened for watching.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WatchedPlume {
    pub plume: PlumeName,
    pub work: Option<String>,
    pub harness: Option<String>,
    /// Its status line, which is all there is for a plume that works on another machine.
    pub status: String,
    /// Its session, if it runs on this machine.
    pub session: Option<Watched>,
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
        let mut entries = Vec::new();
        for row in view.plumes {
            if row.running_on.is_none() {
                entries.push(WatchEntry {
                    plume: row.plume,
                    work: None,
                    doing: row.doing,
                    is_quiet: false,
                    here: false,
                });
            } else if row.at_work_here
                && let Some(local) = self.roost
                && let Ok(transcript) = local.watch(&row.plume).await
            {
                let watched = Watched::of(&transcript, now, self.pace, true);
                entries.push(WatchEntry {
                    plume: row.plume,
                    work: row.work,
                    is_quiet: matches!(watched.pulse, Pulse::Quiet { .. }),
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
        let session = match (
            row.as_ref().is_some_and(|row| row.running_on.is_some()),
            self.roost,
        ) {
            (true, Some(local)) => match local.watch(plume).await {
                Ok(transcript) => {
                    let working = row.as_ref().is_some_and(|row| row.at_work_here);
                    Some(Watched::of(&transcript, now, self.pace, working))
                }
                Err(_gone_meanwhile) => None,
            },
            (true, None) | (false, _) => None,
        };
        Ok(WatchedPlume {
            plume: plume.clone(),
            work: row.as_ref().and_then(|row| row.work.clone()),
            harness: row.as_ref().and_then(|row| row.running_on.clone()),
            status: row.map_or_else(|| "not known".to_owned(), |row| row.doing),
            session,
        })
    }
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

    use plumage_kernel::UnixMillis;

    use super::{Outcome, Pulse, Watched, WatchedWhat, limit_words, took_words};
    use crate::{HarnessEvent, Pace, ToolCall, ToolKind, ToolStatus, Transcript};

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
        let watched = Watched::of(&transcript, at(12), &Pace::default(), true);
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
            Watched::of(&transcript, at(0), &pace, true).doing,
            "Starting"
        );
        transcript.hear(&HarnessEvent::Thought("hm".to_owned()), at(0));
        assert_eq!(
            Watched::of(&transcript, at(1), &pace, true).doing,
            "Thinking"
        );
        transcript.hear(&HarnessEvent::ToolStarted(call(ToolStatus::Running)), at(1));
        assert_eq!(
            Watched::of(&transcript, at(2), &pace, true).doing,
            "Running just test"
        );
    }

    #[test]
    fn a_quiet_plume_says_so_with_the_limit_the_roost_really_uses() {
        let mut transcript = Transcript::default();
        let pace = Pace::default();
        transcript.hear(&HarnessEvent::Text("hi".to_owned()), at(0));
        let quiet = Watched::of(&transcript, at(10 * 60), &pace, true);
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
        let in_a_tool = Watched::of(&transcript, at(45 * 60), &pace, true);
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
        let watched = Watched::of(&transcript, at(29 * 60 + 5), &Pace::default(), true);
        assert_eq!(watched.pulse, Pulse::Live);
    }

    #[test]
    fn a_plume_out_of_its_session_is_over_not_quiet() {
        let mut transcript = Transcript::default();
        transcript.hear(&HarnessEvent::Text("hi".to_owned()), at(0));
        let watched = Watched::of(&transcript, at(3600), &Pace::default(), false);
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
