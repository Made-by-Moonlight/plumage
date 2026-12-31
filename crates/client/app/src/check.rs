use std::future::Future;
use std::iter::Peekable;
use std::path::PathBuf;
use std::str::Chars;
use std::sync::Arc;
use std::time::Duration;

use plumage_client_domain::CheckRun;
use plumage_kernel::{CheckCommand, CheckOutput, Fault};

use crate::{SandboxError, SaveRecordError, SessionWitness, StopSessionError, Toolchain};

/// How many characters the server keeps of what all checks of an item printed.
const MOST_PRINTED: usize = 100_000;
const LEFT_OUT: &str = "[what came before this is left out]\n";

/// One of an item's checks, to be run on submitted work.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckOrder {
    /// Run by a shell, with no input.
    pub command: CheckCommand,
    /// The absolute directory to run it in.
    pub folder: PathBuf,
    /// How long it may take.
    pub limit: Duration,
    /// Put in front of the `PATH` it gets.
    pub toolchain: Toolchain,
}

/// How a check came to its end.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckEnd {
    Exited(i32),
    /// Something sent it a signal.
    Killed,
    /// It was still running at its limit and was ended.
    TimedOut,
}

/// A check that ran. It passed if it exited with 0.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckOutcome {
    pub end: CheckEnd,
    /// The end of what it wrote to its output and error output, in the order it wrote it.
    pub printed: Vec<u8>,
}

/// A check did not run to an end, which says nothing about the work. Nothing it started is left
/// running, unless the variant says so.
#[derive(Debug, thiserror::Error)]
pub enum RunCheckError {
    #[error("{} is not an absolute path to a directory", .0.display())]
    BadFolder(PathBuf),
    /// Also the answer when a check failed and the disk is full afterwards.
    #[error("only {} MB of disk space is left", left / 1_000_000)]
    NoSpace { left: u64 },
    #[error("the check could not be started")]
    CannotLaunch(#[source] Fault),
    /// Starting it without the sandbox would give it more reach than the policy allows.
    #[error("the check could not be confined")]
    LimitNotApplied(#[source] SandboxError),
    /// It could not have been found again after a crash.
    #[error("the check could not be written down")]
    NotRecorded(#[source] SaveRecordError),
    #[error("the check could not be ended")]
    NotEnded(#[source] StopSessionError),
}

/// Tells whether a program is one that checks can run on this machine.
pub trait ProgramFinder: Send + Sync + std::fmt::Debug {
    /// Whether `program`, a bare name, is found where a check looks for programs.
    fn finds(&self, program: &str) -> bool;
}

/// Runs checks on this machine, as the user. Implemented in `client/adapters/acp`, which ends
/// processes the same way for sessions and checks.
pub trait CheckRunner: Send + Sync {
    /// Finds programs where checks run with this toolchain will look for them.
    fn programs(&self, toolchain: &Toolchain) -> Arc<dyn ProgramFinder>;

    /// Runs one check, and returns once it and everything it started are gone. If this is
    /// dropped, all of it is killed. What the witness wrote down is ended after a crash with
    /// [`Harnesses::end_traced`](crate::Harnesses::end_traced).
    fn run(
        &self,
        order: &CheckOrder,
        witness: Arc<dyn SessionWitness>,
    ) -> impl Future<Output = Result<CheckOutcome, RunCheckError>> + Send;
}

impl CheckOutcome {
    /// The result to report for one of so many checks, which share what the server keeps.
    pub(crate) fn into_run(self, order: &CheckOrder, checks: usize) -> CheckRun {
        let most = MOST_PRINTED / checks.max(1);
        let note = match self.end {
            CheckEnd::Exited(0) => None,
            CheckEnd::Exited(code) => Some(format!("[it exited with {code}]")),
            CheckEnd::Killed => Some("[it was ended by a signal]".to_owned()),
            CheckEnd::TimedOut => Some(format!(
                "[Plumage ended it, because it was still running after {:?}]",
                order.limit
            )),
        };
        let printed = readable(&self.printed);
        let printed = printed.trim();
        let text = match note {
            None => last_of(printed, most),
            Some(note) => {
                let room = most.saturating_sub(note.chars().count() + 1);
                let text = format!("{}\n{note}", last_of(printed, room));
                last_of(text.trim(), most)
            }
        };
        let mut run = CheckRun {
            command: order.command.clone(),
            passed: self.end == CheckEnd::Exited(0),
            output: None,
        };
        if let Ok(output) = CheckOutput::parse(&text) {
            run.output = Some(output);
        }
        run
    }
}

/// At most so many characters from the end of the text, saying so if some are missing.
pub(crate) fn last_of(text: &str, most: usize) -> String {
    let length = text.chars().count();
    if length <= most {
        return text.to_owned();
    }
    let note = LEFT_OUT.chars().count();
    if note >= most {
        return text.chars().skip(length - most).collect();
    }
    let kept = text.chars().skip(length - (most - note));
    LEFT_OUT.chars().chain(kept).collect()
}

/// What a person would have seen in a terminal, without colours and other control characters.
fn readable(printed: &[u8]) -> String {
    let text = String::from_utf8_lossy(printed);
    let mut plain = String::with_capacity(text.len());
    let mut rest = text.chars().peekable();
    while let Some(next) = rest.next() {
        match next {
            '\u{1b}' => skip_escape(&mut rest),
            '\u{9b}' => skip_sequence(&mut rest),
            '\n' | '\t' | '\r' => plain.push(next),
            other if other.is_control() => {}
            other => plain.push(other),
        }
    }
    let lines: Vec<&str> = plain.split('\n').map(as_left_on_screen).collect();
    lines.join("\n")
}

/// Progress bars write one line over and over. Only the last of it counts.
fn as_left_on_screen(line: &str) -> &str {
    let line = line.trim_end_matches('\r');
    line.rsplit('\r').next().unwrap_or(line)
}

fn skip_escape(rest: &mut Peekable<Chars<'_>>) {
    match rest.next_if(|next| *next != '\n') {
        Some('[') => skip_sequence(rest),
        Some(']' | 'P' | 'X' | '^' | '_') => skip_string(rest),
        Some(' '..='/') => {
            while rest.next_if(|next| matches!(next, ' '..='/')).is_some() {}
            rest.next_if(|next| *next != '\n');
        }
        Some(_) | None => {}
    }
}

fn skip_sequence(rest: &mut Peekable<Chars<'_>>) {
    while rest.next_if(|next| matches!(next, ' '..='?')).is_some() {}
    rest.next_if(|next| matches!(next, '@'..='~'));
}

fn skip_string(rest: &mut Peekable<Chars<'_>>) {
    while let Some(next) = rest.next_if(|next| *next != '\n') {
        match next {
            '\u{7}' | '\u{9c}' => return,
            '\u{1b}' => {
                rest.next_if_eq(&'\\');
                return;
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::time::Duration;

    use plumage_kernel::CheckCommand;

    use super::{CheckEnd, CheckOrder, CheckOutcome, LEFT_OUT, MOST_PRINTED, last_of, readable};
    use crate::Toolchain;

    fn order() -> CheckOrder {
        CheckOrder {
            command: CheckCommand::parse("just test").unwrap(),
            folder: PathBuf::from("/checks"),
            limit: Duration::from_mins(1),
            toolchain: Toolchain::default(),
        }
    }

    fn output(end: CheckEnd, printed: &[u8], checks: usize) -> Option<String> {
        let printed = printed.to_vec();
        let run = CheckOutcome { end, printed }.into_run(&order(), checks);
        assert_eq!(run.passed, end == CheckEnd::Exited(0));
        run.output.map(|output| output.to_string())
    }

    #[test]
    fn terminal_codes_and_control_characters_are_gone() {
        for (printed, plain) in [
            ("\u{1b}[1;31merror\u{1b}[0m: bad", "error: bad"),
            ("\u{1b}]0;title\u{7}x", "x"),
            ("\u{1b}]8;;http://a\u{1b}\\link\u{1b}]8;;\u{1b}\\", "link"),
            ("\u{1b}(Bx\u{1b}7y\u{1b}=z", "xyz"),
            ("\u{9b}31mred", "red"),
            ("a\u{0}b\u{8}c\u{7f}\td", "abc\td"),
            (" 1%\r50%\r100%\r\ndone\r\n", "100%\ndone\n"),
            ("cut \u{1b}", "cut "),
            ("cut \u{1b}]0;open\nnext", "cut \nnext"),
            ("cut \u{1b}[3\nnext", "cut \nnext"),
        ] {
            assert_eq!(readable(printed.as_bytes()), plain, "{printed:?}");
        }
        assert_eq!(readable(b"\xff\xfeok"), "\u{fffd}\u{fffd}ok");
    }

    #[test]
    fn the_server_takes_any_output_at_its_limit() {
        let noise: Vec<u8> = (0..2_000_000_u32).map(|n| (n % 251) as u8).collect();
        for checks in [1, 2, 7, 5_000, MOST_PRINTED * 2] {
            for end in [CheckEnd::Exited(0), CheckEnd::Exited(1), CheckEnd::TimedOut] {
                let kept = output(end, &noise, checks).map_or(0, |text| text.chars().count());
                assert!(kept * checks <= MOST_PRINTED, "{kept} for {checks} checks");
            }
        }
    }

    #[test]
    fn the_end_is_kept_and_says_how_it_went() {
        let long = format!("start{}end", "x".repeat(MOST_PRINTED));
        let kept = output(CheckEnd::Exited(1), long.as_bytes(), 1).unwrap();
        assert!(kept.starts_with(LEFT_OUT) && kept.ends_with("xend\n[it exited with 1]"));
        assert_eq!(kept.chars().count(), MOST_PRINTED);
        assert_eq!(output(CheckEnd::Exited(0), b" \n\x1b[0m", 1), None);
        assert_eq!(
            output(CheckEnd::TimedOut, b"", 1).unwrap(),
            "[Plumage ended it, because it was still running after 60s]"
        );
        assert_eq!(
            output(CheckEnd::Killed, b"half", 1).unwrap(),
            "half\n[it was ended by a signal]"
        );
        assert_eq!(last_of("éééé", 2), "éé");
        assert_eq!(last_of("short", 5), "short");
    }
}
