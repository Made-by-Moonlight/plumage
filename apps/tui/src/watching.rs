use std::collections::BTreeMap;

use plumage_client_app::{Heard, ToolCall, ToolStatus, Transcript};

#[derive(Debug, Default)]
pub struct Following {
    shown: BTreeMap<u64, usize>,
    line_open: bool,
}

fn tool_lines(call: &ToolCall) -> Vec<String> {
    let mut lines = vec![format!("$ {}", call.title)];
    lines.extend(call.output.lines().map(|line| format!("  | {line}")));
    match call.status {
        ToolStatus::Pending | ToolStatus::Running => {}
        ToolStatus::Succeeded => lines.push("  -> succeeded".to_owned()),
        ToolStatus::Failed => lines.push("  -> failed".to_owned()),
    }
    lines
}

impl Following {
    pub fn show(&mut self, transcript: &Transcript) -> String {
        let mut out = String::new();
        for moment in &transcript.moments {
            let before = self.shown.get(&moment.serial).copied().unwrap_or(0);
            match &moment.heard {
                Heard::Said(said) => {
                    let more: String = said.chars().skip(before).collect();
                    if more.is_empty() {
                        continue;
                    }
                    if self.line_open && before == 0 {
                        out.push('\n');
                    }
                    out.push_str(&more);
                    self.line_open = !more.ends_with('\n');
                    self.shown.insert(moment.serial, said.chars().count());
                }
                Heard::Thought(thought) => {
                    let more: String = thought.chars().skip(before).collect();
                    if more.is_empty() {
                        continue;
                    }
                    if self.line_open && before == 0 {
                        out.push('\n');
                    }
                    if before == 0 {
                        out.push_str("(thinking) ");
                    }
                    out.push_str(&more);
                    self.line_open = !more.ends_with('\n');
                    self.shown.insert(moment.serial, thought.chars().count());
                }
                Heard::Tool(call) => {
                    let lines = tool_lines(call);
                    if lines.len() <= before {
                        continue;
                    }
                    if self.line_open {
                        out.push('\n');
                        self.line_open = false;
                    }
                    for line in lines.iter().skip(before) {
                        out.push_str(line);
                        out.push('\n');
                    }
                    self.shown.insert(moment.serial, lines.len());
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use plumage_client_app::{HarnessEvent, ToolCall, ToolKind, ToolStatus, Transcript};
    use plumage_kernel::UnixMillis;

    use super::Following;

    fn call(status: ToolStatus, output: &str) -> ToolCall {
        ToolCall {
            id: "1".to_owned(),
            title: "just test".to_owned(),
            kind: ToolKind::Execute,
            status,
            output: output.to_owned(),
        }
    }

    #[test]
    fn shows_only_what_is_new_each_time() {
        let mut transcript = Transcript::default();
        let mut following = Following::default();
        transcript.hear(
            &HarnessEvent::Text("Running the ".to_owned()),
            UnixMillis::new(0),
        );
        assert_eq!(following.show(&transcript), "Running the ");
        transcript.hear(&HarnessEvent::Text("tests.".to_owned()), UnixMillis::new(0));
        transcript.hear(
            &HarnessEvent::ToolStarted(call(ToolStatus::Running, "")),
            UnixMillis::new(0),
        );
        insta::assert_snapshot!(following.show(&transcript), @r"
        tests.
        $ just test
        ");
        let update = call(ToolStatus::Running, "ok a\nok b");
        transcript.hear(&HarnessEvent::ToolUpdated(update), UnixMillis::new(0));
        insta::assert_snapshot!(following.show(&transcript), @r"
          | ok a
          | ok b
        ");
        let done = call(ToolStatus::Failed, "ok a\nok b");
        transcript.hear(&HarnessEvent::ToolUpdated(done), UnixMillis::new(0));
        insta::assert_snapshot!(following.show(&transcript), @"  -> failed");
        assert_eq!(following.show(&transcript), "");
    }

    #[test]
    fn thoughts_are_marked_as_thinking() {
        let mut transcript = Transcript::default();
        let mut following = Following::default();
        transcript.hear(&HarnessEvent::Text("Hello.".to_owned()), UnixMillis::new(0));
        transcript.hear(
            &HarnessEvent::Thought("Maybe ".to_owned()),
            UnixMillis::new(0),
        );
        assert_eq!(following.show(&transcript), "Hello.\n(thinking) Maybe ");
        transcript.hear(&HarnessEvent::Thought("so.".to_owned()), UnixMillis::new(0));
        assert_eq!(following.show(&transcript), "so.");
        transcript.hear(&HarnessEvent::Text("Hello.".to_owned()), UnixMillis::new(0));
        assert_eq!(following.show(&transcript), "\nHello.");
    }
}
