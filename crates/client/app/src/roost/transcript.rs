use std::collections::VecDeque;

use crate::{HarnessEvent, ToolCall};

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

    pub fn hear(&mut self, event: &HarnessEvent) {
        match event {
            HarnessEvent::Text(more) => {
                if let Some(Moment {
                    heard: Heard::Said(said),
                    ..
                }) = self.moments.back_mut()
                {
                    said.push_str(more);
                    tail(said);
                } else {
                    let mut said = more.clone();
                    tail(&mut said);
                    self.push(Heard::Said(said));
                }
            }
            HarnessEvent::Thought(more) => {
                if let Some(Moment {
                    heard: Heard::Thought(thought),
                    ..
                }) = self.moments.back_mut()
                {
                    thought.push_str(more);
                    tail(thought);
                } else {
                    let mut thought = more.clone();
                    tail(&mut thought);
                    self.push(Heard::Thought(thought));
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
                            Heard::Tool(known) if known.id == call.id => Some(known),
                            Heard::Tool(_) | Heard::Said(_) | Heard::Thought(_) => None,
                        });
                match known {
                    Some(known) => *known = call,
                    None => self.push(Heard::Tool(call)),
                }
            }
        }
    }

    fn push(&mut self, heard: Heard) {
        self.moments.push_back(Moment {
            serial: self.next,
            heard,
        });
        self.next += 1;
        while self.moments.len() > MOST_ENTRIES {
            self.moments.pop_front();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Heard, MOST_ENTRIES, Transcript};
    use crate::{HarnessEvent, ToolCall, ToolKind, ToolStatus};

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
        transcript.hear(&HarnessEvent::Text("hel".to_owned()));
        transcript.hear(&HarnessEvent::Text("lo".to_owned()));
        assert_eq!(transcript.moments.len(), 1);
        assert_eq!(transcript.moments[0].heard, Heard::Said("hello".to_owned()));
    }

    #[test]
    fn thoughts_are_kept_apart_from_what_is_said() {
        let mut transcript = Transcript::default();
        transcript.hear(&HarnessEvent::Thought("hm".to_owned()));
        transcript.hear(&HarnessEvent::Thought("mm".to_owned()));
        transcript.hear(&HarnessEvent::Text("ok".to_owned()));
        transcript.hear(&HarnessEvent::Thought("again".to_owned()));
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
        transcript.hear(&HarnessEvent::ToolStarted(started));
        transcript.hear(&HarnessEvent::Text("waiting".to_owned()));
        let done = call("a", ToolStatus::Succeeded, "ok");
        transcript.hear(&HarnessEvent::ToolUpdated(done.clone()));
        assert_eq!(transcript.moments.len(), 2);
        assert_eq!(transcript.moments[0].heard, Heard::Tool(done));
    }

    #[test]
    fn the_oldest_moments_go_first_and_serials_are_not_reused() {
        let mut transcript = Transcript::default();
        for number in 0..MOST_ENTRIES + 5 {
            let id = number.to_string();
            transcript.hear(&HarnessEvent::ToolStarted(call(
                &id,
                ToolStatus::Running,
                "",
            )));
        }
        assert_eq!(transcript.moments.len(), MOST_ENTRIES);
        assert_eq!(transcript.moments[0].serial, 5);
    }

    #[test]
    fn long_text_and_output_keep_only_their_end() {
        let mut transcript = Transcript::default();
        transcript.hear(&HarnessEvent::Text("a".repeat(9_000) + "end"));
        let Heard::Said(said) = &transcript.moments[0].heard else {
            panic!("expected what was said");
        };
        assert!(said.ends_with("end") && said.chars().count() == 8_000);
        transcript.hear(&HarnessEvent::ToolStarted(call(
            "b",
            ToolStatus::Running,
            &"b".repeat(9_000),
        )));
        let Heard::Tool(tool) = &transcript.moments[1].heard else {
            panic!("expected a tool call");
        };
        assert_eq!(tool.output.chars().count(), 8_000);
    }
}
