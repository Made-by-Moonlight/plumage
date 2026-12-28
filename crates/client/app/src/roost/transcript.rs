use std::collections::VecDeque;

use plumage_kernel::UnixMillis;

use crate::{HarnessEvent, ToolCall, ToolStatus};

const MOST_ENTRIES: usize = 200;
const MOST_CHARS: usize = 8_000;

/// One thing a person watching a session sees.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Heard {
    /// What the agent said, in the order it said it.
    Said(String),
    /// What the agent thought, apart from what it said.
    Thought(String),
    /// A tool call as it stands now, with what it printed.
    Tool(ToolCall),
}

/// One moment of a [`Transcript`]. The number never changes and never repeats, so that a watcher
/// can tell which moments it has already shown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Moment {
    pub serial: u64,
    pub heard: Heard,
    /// When it began.
    pub at: UnixMillis,
    /// When it last grew or changed.
    pub until: UnixMillis,
}

/// The end of what a plume's current session did, kept for people who watch it. It is only ever
/// written from what the harness sends; nothing a watcher does can add to it or reach the session.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Transcript {
    pub moments: VecDeque<Moment>,
    next: u64,
}

fn tail(text: &mut String) {
    let excess = text.chars().count().saturating_sub(MOST_CHARS);
    if excess > 0 {
        *text = text.chars().skip(excess).collect();
    }
}

impl Transcript {
    /// What was heard, oldest first, as another program passed it on.
    pub fn of(moments: impl IntoIterator<Item = Moment>) -> Self {
        let moments: VecDeque<Moment> = moments.into_iter().collect();
        let next = moments.back().map_or(0, |last| last.serial + 1);
        Self { moments, next }
    }

    /// The last time anything was heard, if anything was.
    pub fn last_heard(&self) -> Option<UnixMillis> {
        self.moments.iter().map(|moment| moment.until).max()
    }

    /// Whether the newest tool call has not ended, which is when a long silence is allowed longer.
    pub fn has_open_tool(&self) -> bool {
        self.moments.iter().any(|moment| match &moment.heard {
            Heard::Tool(call) => matches!(call.status, ToolStatus::Pending | ToolStatus::Running),
            Heard::Said(_) | Heard::Thought(_) => false,
        })
    }

    pub fn hear(&mut self, event: &HarnessEvent, now: UnixMillis) {
        match event {
            HarnessEvent::Text(more) => {
                if let Some(Moment {
                    heard: Heard::Said(said),
                    until,
                    ..
                }) = self.moments.back_mut()
                {
                    said.push_str(more);
                    tail(said);
                    *until = now;
                } else {
                    let mut said = more.clone();
                    tail(&mut said);
                    self.push(Heard::Said(said), now);
                }
            }
            HarnessEvent::Thought(more) => {
                if let Some(Moment {
                    heard: Heard::Thought(thought),
                    until,
                    ..
                }) = self.moments.back_mut()
                {
                    thought.push_str(more);
                    tail(thought);
                    *until = now;
                } else {
                    let mut thought = more.clone();
                    tail(&mut thought);
                    self.push(Heard::Thought(thought), now);
                }
            }
            HarnessEvent::ToolStarted(call) | HarnessEvent::ToolUpdated(call) => {
                let mut call = call.clone();
                tail(&mut call.output);
                let known =
                    self.moments
                        .iter_mut()
                        .rev()
                        .find_map(|moment| match &mut moment.heard {
                            Heard::Tool(known) if known.id == call.id => {
                                Some((known, &mut moment.until))
                            }
                            Heard::Tool(_) | Heard::Said(_) | Heard::Thought(_) => None,
                        });
                match known {
                    Some((known, until)) => {
                        *known = call;
                        *until = now;
                    }
                    None => self.push(Heard::Tool(call), now),
                }
            }
        }
    }

    fn push(&mut self, heard: Heard, now: UnixMillis) {
        self.moments.push_back(Moment {
            serial: self.next,
            heard,
            at: now,
            until: now,
        });
        self.next += 1;
        while self.moments.len() > MOST_ENTRIES {
            self.moments.pop_front();
        }
    }
}

#[cfg(test)]
mod tests {
    use plumage_kernel::UnixMillis;

    use super::{Heard, MOST_ENTRIES, Transcript};
    use crate::{HarnessEvent, ToolCall, ToolKind, ToolStatus};

    fn at(millis: i64) -> UnixMillis {
        UnixMillis::new(millis)
    }

    fn call(id: &str, status: ToolStatus, output: &str) -> ToolCall {
        ToolCall {
            id: id.to_owned(),
            title: "just test".to_owned(),
            kind: ToolKind::Execute,
            status,
            output: output.to_owned(),
        }
    }

    #[test]
    fn what_is_said_in_pieces_is_one_moment() {
        let mut transcript = Transcript::default();
        transcript.hear(&HarnessEvent::Text("hel".to_owned()), at(0));
        transcript.hear(&HarnessEvent::Text("lo".to_owned()), at(0));
        assert_eq!(transcript.moments.len(), 1);
        assert_eq!(transcript.moments[0].heard, Heard::Said("hello".to_owned()));
    }

    #[test]
    fn thoughts_are_kept_apart_from_what_is_said() {
        let mut transcript = Transcript::default();
        transcript.hear(&HarnessEvent::Thought("hm".to_owned()), at(0));
        transcript.hear(&HarnessEvent::Thought("mm".to_owned()), at(0));
        transcript.hear(&HarnessEvent::Text("ok".to_owned()), at(0));
        transcript.hear(&HarnessEvent::Thought("again".to_owned()), at(0));
        assert_eq!(transcript.moments.len(), 3);
        assert_eq!(
            transcript.moments[0].heard,
            Heard::Thought("hmmm".to_owned())
        );
        assert_eq!(transcript.moments[1].heard, Heard::Said("ok".to_owned()));
        assert_eq!(
            transcript.moments[2].heard,
            Heard::Thought("again".to_owned())
        );
    }

    #[test]
    fn a_tool_call_is_updated_where_it_started() {
        let mut transcript = Transcript::default();
        let started = call("a", ToolStatus::Running, "");
        transcript.hear(&HarnessEvent::ToolStarted(started), at(0));
        transcript.hear(&HarnessEvent::Text("waiting".to_owned()), at(0));
        let done = call("a", ToolStatus::Succeeded, "ok");
        transcript.hear(&HarnessEvent::ToolUpdated(done.clone()), at(0));
        assert_eq!(transcript.moments.len(), 2);
        assert_eq!(transcript.moments[0].heard, Heard::Tool(done));
    }

    #[test]
    fn the_oldest_moments_go_first_and_serials_are_not_reused() {
        let mut transcript = Transcript::default();
        for number in 0..MOST_ENTRIES + 5 {
            let id = number.to_string();
            transcript.hear(
                &HarnessEvent::ToolStarted(call(&id, ToolStatus::Running, "")),
                at(0),
            );
        }
        assert_eq!(transcript.moments.len(), MOST_ENTRIES);
        assert_eq!(transcript.moments[0].serial, 5);
    }

    #[test]
    fn long_text_and_output_keep_only_their_end() {
        let mut transcript = Transcript::default();
        transcript.hear(&HarnessEvent::Text("a".repeat(9_000) + "end"), at(0));
        let Heard::Said(said) = &transcript.moments[0].heard else {
            panic!("expected what was said");
        };
        assert!(said.ends_with("end") && said.chars().count() == 8_000);
        transcript.hear(
            &HarnessEvent::ToolStarted(call("b", ToolStatus::Running, &"b".repeat(9_000))),
            at(0),
        );
        let Heard::Tool(tool) = &transcript.moments[1].heard else {
            panic!("expected a tool call");
        };
        assert_eq!(tool.output.chars().count(), 8_000);
    }

    #[test]
    fn a_moment_knows_when_it_began_and_when_it_last_changed() {
        let mut transcript = Transcript::default();
        assert_eq!(transcript.last_heard(), None);
        transcript.hear(&HarnessEvent::Text("a".to_owned()), at(1_000));
        transcript.hear(&HarnessEvent::Text("b".to_owned()), at(4_000));
        transcript.hear(
            &HarnessEvent::ToolStarted(call("t", ToolStatus::Running, "")),
            at(5_000),
        );
        transcript.hear(
            &HarnessEvent::ToolUpdated(call("t", ToolStatus::Succeeded, "ok")),
            at(9_000),
        );
        assert_eq!(
            (transcript.moments[0].at, transcript.moments[0].until),
            (at(1_000), at(4_000))
        );
        assert_eq!(
            (transcript.moments[1].at, transcript.moments[1].until),
            (at(5_000), at(9_000))
        );
        assert_eq!(transcript.last_heard(), Some(at(9_000)));
    }

    #[test]
    fn a_tool_call_is_open_until_it_ends() {
        let mut transcript = Transcript::default();
        assert!(!transcript.has_open_tool());
        transcript.hear(
            &HarnessEvent::ToolStarted(call("t", ToolStatus::Running, "")),
            at(0),
        );
        assert!(transcript.has_open_tool());
        transcript.hear(
            &HarnessEvent::ToolUpdated(call("t", ToolStatus::Failed, "")),
            at(1),
        );
        assert!(!transcript.has_open_tool());
    }
}
