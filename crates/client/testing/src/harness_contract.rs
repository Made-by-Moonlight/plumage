use std::fmt::Debug;
use std::future::{Future, poll_fn};
use std::pin::pin;
use std::task::Poll;

use plumage_client_app::{
    HarnessEvent, HarnessSession, Harnesses, PromptError, SessionId, SessionLaunch,
    StartSessionError, ToolCall, ToolKind, ToolStatus, TurnEnd,
};

use crate::{FakeEnding, FakeTurn};

pub const WORK: &str = "contract: use a tool, then say done";
pub const WAIT: &str = "contract: say waiting, then wait to be cancelled";
pub const CRASH: &str = "contract: exit in the middle of the turn";

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("harness contract `{check}` broken: {detail}")]
pub struct Breach {
    pub check: &'static str,
    pub detail: String,
}

fn ensure(holds: bool, check: &'static str, detail: impl Debug) -> Result<(), Breach> {
    if holds {
        Ok(())
    } else {
        Err(Breach {
            check,
            detail: format!("{detail:?}"),
        })
    }
}

fn must<T, E: Debug>(result: Result<T, E>, check: &'static str) -> Result<T, Breach> {
    result.map_err(|error| Breach {
        check,
        detail: format!("{error:?}"),
    })
}

fn tool(status: ToolStatus) -> ToolCall {
    ToolCall {
        id: "call-1".to_owned(),
        title: "contract tool".to_owned(),
        kind: ToolKind::Execute,
        status,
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
    stopping_ends_the_turn(harnesses, launch).await
}

async fn turns_run_one_at_a_time<H: Harnesses>(
    harnesses: &H,
    launch: &SessionLaunch,
) -> Result<SessionId, Breach> {
    let session = must(harnesses.start(launch).await, "a session starts")?;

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
        harnesses.start(&resuming(id.clone())).await,
        "a stopped session resumes",
    )?;
    ensure(
        session.id() == &id,
        "a resumed session keeps its id",
        session.id(),
    )?;
    must(session.stop_now().await, "a resumed session stops")?;

    let unknown = harnesses
        .start(&resuming(SessionId::new("never-started")))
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
    let session = must(harnesses.start(launch).await, "a session starts")?;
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
    let session = must(harnesses.start(launch).await, "a session starts")?;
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
