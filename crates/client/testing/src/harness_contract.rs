use std::future::{Future, poll_fn};
use std::pin::pin;
use std::sync::{Arc, Mutex, PoisonError};
use std::task::Poll;

use plumage_client_app::{
    HarnessEvent, HarnessSession, Harnesses, KnownProcess, PromptError, SaveRecordError, SessionId,
    SessionLaunch, SessionMarker, SessionTrace, SessionWitness, StartSessionError, ToolCall,
    ToolKind, ToolStatus, TurnEnd,
};
use plumage_kernel::Fault;

pub use crate::contract::Breach;
use crate::contract::{ensure, must};
use crate::{FakeEnding, FakeTurn, InjectedFault};

pub const WORK: &str = "contract: use a tool, then say done";
pub const WAIT: &str = "contract: say waiting, then wait to be cancelled";
pub const CRASH: &str = "contract: exit in the middle of the turn";

fn tool(status: ToolStatus) -> ToolCall {
    ToolCall {
        id: "call-1".to_owned(),
        title: "contract tool".to_owned(),
        kind: ToolKind::Execute,
        status,
        output: String::new(),
    }
}

fn work_events() -> Vec<HarnessEvent> {
    vec![
        HarnessEvent::ToolStarted(tool(ToolStatus::Running)),
        HarnessEvent::ToolUpdated(tool(ToolStatus::Succeeded)),
        HarnessEvent::Text("done".to_owned()),
    ]
}

pub fn turns() -> Vec<(&'static str, FakeTurn)> {
    vec![
        (
            WORK,
            FakeTurn {
                events: work_events(),
                ending: FakeEnding::Ends(TurnEnd::Finished),
            },
        ),
        (
            WAIT,
            FakeTurn {
                events: vec![HarnessEvent::Text("waiting".to_owned())],
                ending: FakeEnding::WaitsForCancel,
            },
        ),
        (
            CRASH,
            FakeTurn {
                events: Vec::new(),
                ending: FakeEnding::Exits,
            },
        ),
    ]
}

pub async fn run<H: Harnesses>(harnesses: &H, launch: &SessionLaunch) -> Result<(), Breach> {
    let id = turns_run_one_at_a_time(harnesses, launch).await?;
    sessions_can_be_resumed(harnesses, launch, id).await?;
    a_crash_ends_the_turn(harnesses, launch).await?;
    stopping_ends_the_turn(harnesses, launch).await?;
    a_trace_is_enough_to_end_a_session(harnesses, launch).await?;
    a_session_that_cannot_be_written_down_does_not_run(harnesses, launch).await
}

#[derive(Debug, Default)]
struct Notebook {
    trace: Mutex<Option<SessionTrace>>,
    full_after: Option<usize>,
}

impl Notebook {
    fn trace(&self) -> Option<SessionTrace> {
        self.trace
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn write(&self, trace: SessionTrace) {
        *self.trace.lock().unwrap_or_else(PoisonError::into_inner) = Some(trace);
    }

    fn full(&self, writes: usize) -> Result<(), SaveRecordError> {
        match self.full_after {
            Some(limit) if writes >= limit => {
                Err(SaveRecordError::Unavailable(Fault::new(InjectedFault)))
            }
            Some(_) | None => Ok(()),
        }
    }
}

impl SessionWitness for Notebook {
    fn starting(&self, marker: &SessionMarker) -> Result<(), SaveRecordError> {
        self.full(0)?;
        self.write(SessionTrace {
            marker: marker.clone(),
            processes: Vec::new(),
        });
        Ok(())
    }

    fn running(&self, processes: &[KnownProcess]) -> Result<(), SaveRecordError> {
        self.full(1)?;
        if let Some(trace) = self.trace() {
            self.write(SessionTrace {
                processes: processes.to_vec(),
                ..trace
            });
        }
        Ok(())
    }
}

async fn a_trace_is_enough_to_end_a_session<H: Harnesses>(
    harnesses: &H,
    launch: &SessionLaunch,
) -> Result<(), Breach> {
    let mut traces = Vec::new();
    let mut sessions = Vec::new();
    for _ in 0..4 {
        let notebook = Arc::new(Notebook::default());
        let started = harnesses
            .start(launch, Arc::<Notebook>::clone(&notebook))
            .await;
        sessions.push(must(started, "a session starts")?);
        let trace = notebook.trace().filter(|trace| !trace.processes.is_empty());
        ensure(trace.is_some(), "a session is written down", &trace)?;
        traces.extend(trace);
    }
    let ([by_mark, by_process, reused, _], [first, second, third, _]) =
        (traces.as_mut_slice(), sessions.as_slice())
    else {
        return ensure(false, "four sessions were started", &traces);
    };
    by_mark.processes.clear();
    by_process.marker = SessionMarker::new("PLUMAGE_SESSION_UNKNOWN");
    reused.marker = SessionMarker::new("PLUMAGE_SESSION_UNKNOWN");
    for process in &mut reused.processes {
        process.started += 1;
    }
    for (trace, session) in [(&*by_mark, first), (&*by_process, second)] {
        must(harnesses.end_traced(trace).await, "a traced session ends")?;
        must(harnesses.end_traced(trace).await, "ending twice is fine")?;
        while session.next_event().await.is_some() {}
        let end = session.prompt(WORK).await;
        ensure(
            matches!(end, Err(PromptError::HarnessGone)),
            "a traced session is gone",
            &end,
        )?;
    }
    must(
        harnesses.end_traced(reused).await,
        "a trace of nothing that runs is fine",
    )?;
    let end = third.prompt(WORK).await;
    ensure(
        matches!(end, Ok(TurnEnd::Finished)),
        "a process with a reused number is left alone",
        &end,
    )?;
    for session in sessions {
        must(session.stop_now().await, "every session stops")?;
    }
    Ok(())
}

async fn a_session_that_cannot_be_written_down_does_not_run<H: Harnesses>(
    harnesses: &H,
    launch: &SessionLaunch,
) -> Result<(), Breach> {
    for writes in [0, 1] {
        let notebook = Arc::new(Notebook {
            full_after: Some(writes),
            ..Notebook::default()
        });
        let started = harnesses.start(launch, notebook).await;
        let started = started.map(|session| session.id().clone());
        ensure(
            matches!(started, Err(StartSessionError::NotRecorded(_))),
            "an unrecorded session is refused",
            &started,
        )?;
    }
    Ok(())
}

async fn turns_run_one_at_a_time<H: Harnesses>(
    harnesses: &H,
    launch: &SessionLaunch,
) -> Result<SessionId, Breach> {
    let session = must(
        harnesses.start(launch, Arc::new(())).await,
        "a session starts",
    )?;

    let end = session.prompt(WORK).await;
    ensure(
        matches!(end, Ok(TurnEnd::Finished)),
        "a turn finishes",
        &end,
    )?;
    for expected in work_events() {
        let event = session.next_event().await;
        ensure(
            event.as_ref() == Some(&expected),
            "events arrive in order",
            &event,
        )?;
    }

    let (end, second) = both(session.prompt(WAIT), async {
        session.next_event().await;
        let second = session.prompt(WORK).await;
        session.cancel();
        second
    })
    .await;
    ensure(
        matches!(second, Err(PromptError::TurnInProgress)),
        "one turn runs at a time",
        &second,
    )?;
    ensure(
        matches!(end, Ok(TurnEnd::Cancelled)),
        "a cancelled turn says so",
        &end,
    )?;

    session.cancel();
    let end = session.prompt(WORK).await;
    ensure(
        matches!(end, Ok(TurnEnd::Finished)),
        "a cancel between turns does nothing",
        &end,
    )?;

    must(session.stop().await, "a session stops")?;
    must(session.stop().await, "stopping twice is fine")?;
    let late = session.prompt(WORK).await;
    ensure(
        matches!(late, Err(PromptError::HarnessGone)),
        "a stopped session takes no prompts",
        &late,
    )?;
    while session.next_event().await.is_some() {}
    Ok(session.id().clone())
}

async fn sessions_can_be_resumed<H: Harnesses>(
    harnesses: &H,
    launch: &SessionLaunch,
    id: SessionId,
) -> Result<(), Breach> {
    let resuming = |id: SessionId| SessionLaunch {
        resume: Some(id),
        ..launch.clone()
    };
    let session = must(
        harnesses.start(&resuming(id.clone()), Arc::new(())).await,
        "a stopped session resumes",
    )?;
    ensure(
        session.id() == &id,
        "a resumed session keeps its id",
        session.id(),
    )?;
    must(session.stop_now().await, "a resumed session stops")?;

    let unknown = harnesses
        .start(&resuming(SessionId::new("never-started")), Arc::new(()))
        .await
        .map(|session| session.id().clone());
    ensure(
        matches!(unknown, Err(StartSessionError::Refused(_))),
        "an unknown session is refused",
        &unknown,
    )
}

async fn a_crash_ends_the_turn<H: Harnesses>(
    harnesses: &H,
    launch: &SessionLaunch,
) -> Result<(), Breach> {
    let session = must(
        harnesses.start(launch, Arc::new(())).await,
        "a session starts",
    )?;
    let end = session.prompt(CRASH).await;
    ensure(
        matches!(end, Err(PromptError::HarnessGone)),
        "a crash ends the turn",
        &end,
    )?;
    let event = session.next_event().await;
    ensure(event.is_none(), "events end after a crash", &event)?;
    must(session.stop().await, "a crashed session can be stopped")
}

async fn stopping_ends_the_turn<H: Harnesses>(
    harnesses: &H,
    launch: &SessionLaunch,
) -> Result<(), Breach> {
    let session = must(
        harnesses.start(launch, Arc::new(())).await,
        "a session starts",
    )?;
    let (end, stopped) = both(session.prompt(WAIT), async {
        session.next_event().await;
        session.stop_now().await
    })
    .await;
    must(stopped, "a busy session stops")?;
    ensure(
        matches!(end, Err(PromptError::HarnessGone)),
        "stopping ends the turn",
        &end,
    )
}

async fn both<A: Future, B: Future>(a: A, b: B) -> (A::Output, B::Output) {
    let (mut a, mut b) = (pin!(a), pin!(b));
    let (mut left, mut right) = (None, None);
    poll_fn(|context| {
        if left.is_none()
            && let Poll::Ready(output) = a.as_mut().poll(context)
        {
            left = Some(output);
        }
        if right.is_none()
            && let Poll::Ready(output) = b.as_mut().poll(context)
        {
            right = Some(output);
        }
        match (left.take(), right.take()) {
            (Some(a), Some(b)) => Poll::Ready((a, b)),
            (a, b) => {
                (left, right) = (a, b);
                Poll::Pending
            }
        }
    })
    .await
}
