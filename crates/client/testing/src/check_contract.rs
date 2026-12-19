use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use plumage_client_app::{
    CheckEnd, CheckOrder, CheckOutcome, CheckRunner, KnownProcess, RunCheckError, SaveRecordError,
    SessionMarker, SessionWitness, Toolchain,
};
use plumage_kernel::{CheckCommand, Fault};

pub use crate::contract::Breach;
use crate::contract::{ensure, must};
use crate::{FakeCheck, InjectedFault};

pub struct Case {
    pub command: &'static str,
    pub end: CheckEnd,
    pub printed: &'static [u8],
}

const PASS: &str = "printf 'out\\n'; printf 'err\\n' >&2; printf 'last\\n'";

pub fn cases() -> Vec<Case> {
    let case = |command, end, printed| Case {
        command,
        end,
        printed,
    };
    vec![
        case(PASS, CheckEnd::Exited(0), b"out\nerr\nlast\n"),
        case("echo no; exit 3", CheckEnd::Exited(3), b"no\n"),
        case("no-such-tool 2>/dev/null", CheckEnd::Exited(127), b""),
        case("echo hm; kill -9 $$", CheckEnd::Killed, b"hm\n"),
        case("cat; echo end", CheckEnd::Exited(0), b"end\n"),
        case("printf 'a\\377\\000b'", CheckEnd::Exited(0), b"a\xff\0b"),
        case("echo a; sleep 600", CheckEnd::TimedOut, b"a\n"),
    ]
}

pub fn scripted() -> Vec<(&'static str, FakeCheck)> {
    cases()
        .into_iter()
        .map(|case| (case.command, FakeCheck::Ends(case.end, case.printed.into())))
        .collect()
}

#[derive(Debug, Default)]
struct Notebook {
    lines: Mutex<Vec<&'static str>>,
    full_after: Option<usize>,
}

impl Notebook {
    fn write(&self, line: &'static str) -> Result<(), SaveRecordError> {
        let mut lines = self.lines.lock().unwrap_or_else(PoisonError::into_inner);
        if self.full_after == Some(lines.len()) {
            return Err(SaveRecordError::Unavailable(Fault::new(InjectedFault)));
        }
        lines.push(line);
        Ok(())
    }

    fn lines(&self) -> Vec<&'static str> {
        let lines = self.lines.lock().unwrap_or_else(PoisonError::into_inner);
        lines.clone()
    }
}

impl SessionWitness for Notebook {
    fn starting(&self, _marker: &SessionMarker) -> Result<(), SaveRecordError> {
        self.write("starting")
    }

    fn running(&self, _processes: &[KnownProcess]) -> Result<(), SaveRecordError> {
        self.write("running")
    }
}

fn order(command: &str, folder: &Path, limit: Duration) -> Result<CheckOrder, Breach> {
    Ok(CheckOrder {
        command: must(CheckCommand::parse(command), "a command is valid")?,
        folder: folder.to_owned(),
        limit,
        toolchain: Toolchain::default(),
    })
}

pub async fn run<C: CheckRunner>(checks: &C, folder: &Path, limit: Duration) -> Result<(), Breach> {
    for case in cases() {
        let outcome = checks
            .run(&order(case.command, folder, limit)?, Arc::new(()))
            .await;
        let expected = CheckOutcome {
            end: case.end,
            printed: case.printed.to_vec(),
        };
        ensure(
            matches!(&outcome, Ok(outcome) if *outcome == expected),
            case.command,
            &outcome,
        )?;
    }

    let notebook = Arc::new(Notebook::default());
    let pass = order(PASS, folder, limit)?;
    must(
        checks
            .run(&pass, Arc::<Notebook>::clone(&notebook))
            .await
            .map(drop),
        "a check runs",
    )?;
    let lines = notebook.lines();
    ensure(
        lines.starts_with(&["starting", "running"]),
        "a check is written down before and after it starts",
        &lines,
    )?;
    for full_after in [0, 1] {
        let full = Notebook {
            full_after: Some(full_after),
            ..Notebook::default()
        };
        let refused = checks.run(&pass, Arc::new(full)).await;
        ensure(
            matches!(refused, Err(RunCheckError::NotRecorded(_))),
            "a check that cannot be written down does not run",
            &refused,
        )?;
    }

    let nowhere = order(PASS, &PathBuf::from("nowhere"), limit)?;
    let refused = checks.run(&nowhere, Arc::new(())).await;
    ensure(
        matches!(&refused, Err(RunCheckError::BadFolder(folder)) if *folder == nowhere.folder),
        "a folder has to be absolute",
        &refused,
    )
}
