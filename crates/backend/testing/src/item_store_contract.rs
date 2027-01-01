use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Debug;
use std::future::{Future, poll_fn};
use std::pin::pin;
use std::task::Poll;
use std::time::Duration;

use plumage_backend_app::{
    Change, Detail, InsertError, ItemStore, Revision, Stored, TakeError, UpdateError, WorkAsked,
};
use plumage_backend_domain::{
    Asking, Brief, CheckRun, CheckRuns, Checked, Claim, Completion, Item, ItemState, Lease, Links,
    Listing, Noted, PauseLimit, ProgressEntry, ProgressNote, Question, Statement, StatusReport,
    Taking, Task, Term, WorkResult, taking,
};
use plumage_kernel::{
    AnswerText, BranchName, CheckCommand, CheckOutput, Choice, Choices, CommitId, DecisionId,
    DesignWait, ItemName, Line, MergeWait, Outcome, Phase, PlumeName, ProjectId, Prose, QuestionId,
    QuestionText, Remark, RepoName, Tag, TextError, Title, UnixMillis, Verdict, VerifyWhen,
};
use plumage_kernel::{
    Craft, FieldChange, Finding, IssueRef, ItemEdit, ItemField, PointResult, Results,
    SmallDifference,
};

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("item store contract `{check}` broken: {detail}")]
pub struct Breach {
    pub check: &'static str,
    pub detail: String,
}

pub(crate) fn ensure(holds: bool, check: &'static str, detail: impl Debug) -> Result<(), Breach> {
    if holds {
        Ok(())
    } else {
        Err(Breach {
            check,
            detail: format!("{detail:?}"),
        })
    }
}

pub(crate) fn must<T, E: Debug>(result: Result<T, E>, check: &'static str) -> Result<T, Breach> {
    result.map_err(|error| Breach {
        check,
        detail: format!("{error:?}"),
    })
}

const LEASE: Lease = Lease {
    ttl: Duration::from_secs(60),
};

fn name(raw: &str) -> Result<ItemName, Breach> {
    must(ItemName::parse(raw), "fixture names are valid")
}

fn plume(raw: &str) -> Result<PlumeName, Breach> {
    must(PlumeName::parse(raw), "fixture names are valid")
}

fn text<T>(result: Result<T, TextError>) -> Result<T, Breach> {
    must(result, "fixture text is valid")
}

fn commit() -> Result<CommitId, Breach> {
    must(
        CommitId::parse(&"a1".repeat(20)),
        "fixture commits are valid",
    )
}

fn brief() -> Result<Brief, Breach> {
    let line = |raw| text(Line::parse(raw));
    Ok(Brief {
        outcome: Some(text(Outcome::parse("No token lives longer than a day."))?),
        why: Some(text(Prose::parse("Tokens leak.\n\nShort lives limit it."))?),
        repo: Some(text(RepoName::parse("made-by-moonlight/plumage"))?),
        base_commit: Some(commit()?),
        paths: vec![line("crates/auth src")?, line("docs/auth.md")?],
        out_of_scope: vec![line("The login page, and its copy")?],
        checks: vec![
            text(CheckCommand::parse("just check"))?,
            text(CheckCommand::parse("just test && echo 'fine'"))?,
        ],
        judge: vec![line("Old tokens stop working")?],
        reads: [
            text(RepoName::parse("made-by-moonlight/design"))?,
            text(RepoName::parse("docs"))?,
        ]
        .into(),
        verify: VerifyWhen::AfterMerge {
            reason: line("The install trial only runs on main")?,
        },
        hold_for_approval: true,
    })
}

fn links() -> Result<Links, Breach> {
    Ok(Links {
        parent: Some(name("alpha")?),
        needs: [name("alpha")?, name("beta")?].into(),
        reworks: Some(name("beta")?),
        decision: Some(text(Line::parse("Decision 12: short-lived tokens"))?),
        decided_in: Some(must(
            DecisionId::parse("tokens-d12"),
            "fixture ids are valid",
        )?),
        issues: issue_refs()?,
        project: Some(must(ProjectId::parse("shop"), "fixture ids are valid")?),
        design: Some(DesignWait {
            project: must(ProjectId::parse("shop"), "fixture ids are valid")?,
            name: text(Line::parse("checkout"))?,
        }),
    })
}

pub(crate) fn issue_refs() -> Result<BTreeSet<IssueRef>, Breach> {
    [
        "https://github.com/acme/widgets/issues/42",
        "https://gitlab.com/acme/tools/widgets/-/issues/7",
        "https://linear.app/acme/issue/ENG-123",
    ]
    .into_iter()
    .map(|raw| must(IssueRef::parse(raw), "fixture issue links are valid"))
    .collect()
}

fn entry(done: &str, at: i64) -> Result<ProgressEntry, Breach> {
    Ok(ProgressEntry {
        by: plume("tawny")?,
        at: UnixMillis::new(at),
        note: ProgressNote {
            done: text(Prose::parse(done))?,
            learned: None,
            left: None,
            branch: None,
            commit: None,
        },
    })
}

fn checked() -> Result<Checked, Breach> {
    let run = |command, passed, output: Option<&str>| -> Result<CheckRun, Breach> {
        Ok(CheckRun {
            command: text(CheckCommand::parse(command))?,
            passed,
            output: match output {
                Some(raw) => Some(text(CheckOutput::parse(raw))?),
                None => None,
            },
        })
    };
    let runs = vec![
        run("just test && echo 'fine'", true, None)?,
        run(
            "just check",
            false,
            Some("just check\n\t\"broken\" \\ \u{1f989}"),
        )?,
    ];
    Ok(Checked {
        at: UnixMillis::new(30),
        runs: must(CheckRuns::new(runs), "fixture runs are valid")?,
    })
}

pub(crate) fn item(raw_name: &str, task: Task, at: UnixMillis) -> Result<Item, Breach> {
    let tags = ["auth", "sessions"]
        .into_iter()
        .map(Tag::parse)
        .collect::<Result<BTreeSet<_>, _>>();
    let item = Item::new(
        name(raw_name)?,
        must(
            Title::parse("Rotate plume tokens daily"),
            "fixture titles are valid",
        )?,
        task,
        must(tags, "fixture tags are valid")?,
        Brief {
            outcome: Some(text(Outcome::parse("Tokens rotate daily."))?),
            ..Brief::default()
        },
        Links::default(),
        at,
    );
    must(item, "fixture items are valid")
}

async fn read_back<S: ItemStore>(
    store: &S,
    item: &Item,
    check: &'static str,
) -> Result<Stored, Breach> {
    let stored = must(store.get(&item.name).await, check)?;
    ensure(
        stored.as_ref().is_some_and(|s| &s.item == item),
        check,
        (&stored, item),
    )?;
    stored.ok_or(Breach {
        check,
        detail: "item missing".to_owned(),
    })
}

async fn detail_of<S: ItemStore>(
    store: &S,
    item: &Item,
    check: &'static str,
) -> Result<Detail, Breach> {
    must(store.detail(&item.name).await, check)?.ok_or(Breach {
        check,
        detail: "item missing".to_owned(),
    })
}

fn with_result(item: &Item, result: &WorkResult, at: Revision) -> Change {
    Change {
        result: Some(result.clone()),
        ..Change::to(item.clone(), Some(at))
    }
}

async fn replaces_results<S: ItemStore>(
    store: &S,
    item: &Item,
    handed_in: &WorkResult,
    from: Revision,
) -> Result<Revision, Breach> {
    let mut at = from;
    let result = WorkResult {
        checked: Some(checked()?),
        ..handed_in.clone()
    };
    let empty = WorkResult {
        checked: Some(Checked {
            at: UnixMillis::new(31),
            runs: CheckRuns::default(),
        }),
        ..handed_in.clone()
    };
    let found = |point, passed| -> Result<PointResult, Breach> {
        Ok(PointResult {
            point,
            finding: if passed {
                Finding::Passed
            } else {
                Finding::Failed {
                    wrong: text(Prose::parse("Nothing is printed."))?,
                    to_do: text(Prose::parse("Print the table."))?,
                }
            },
        })
    };
    let judged = |points, other: Option<&str>| -> Result<WorkResult, Breach> {
        let other = other.map(|raw| text(Prose::parse(raw))).transpose()?;
        Ok(WorkResult {
            results: Some(must(Results::new(points, other), "fixture results")?),
            ..handed_in.clone()
        })
    };
    let by_points = judged(
        vec![found(1, true)?, found(2, false)?],
        Some("Docs are stale."),
    )?;
    let all_passed = judged(vec![found(1, true)?], None)?;
    let with_small = WorkResult {
        results: Some(
            must(Results::new(vec![found(1, true)?], None), "fixture results")?.with_small(vec![
                SmallDifference {
                    screen: text(Line::parse("Under way"))?,
                    what: text(Prose::parse("The gap is 8, not 12."))?,
                },
                SmallDifference {
                    screen: text(Line::parse("Planned"))?,
                    what: text(Prose::parse("The title is grey, not black."))?,
                },
            ]),
        ),
        ..handed_in.clone()
    };
    let nothing_to_say = judged(Vec::new(), None)?;
    for recorded in [
        &result,
        handed_in,
        &empty,
        &by_points,
        &with_small,
        &all_passed,
        &nothing_to_say,
        &by_points,
        handed_in,
        &result,
    ] {
        let check = "replaces the result";
        must(store.apply(&[with_result(item, recorded, at)]).await, check)?;
        let detail = detail_of(store, item, check).await?;
        ensure(detail.result.as_ref() == Some(recorded), check, &detail)?;
        at = at.next();
    }
    Ok(at)
}

async fn keeps_the_last_status<S: ItemStore>(
    store: &S,
    item: &Item,
    from: Revision,
) -> Result<(StatusReport, StatusReport), Breach> {
    let said = |phase, line: &str, issue: Option<&str>, at| -> Result<StatusReport, Breach> {
        Ok(StatusReport {
            by: plume("tawny")?,
            at: UnixMillis::new(at),
            phase,
            line: text(Line::parse(line))?,
            issue: issue.map(|raw| text(Line::parse(raw))).transpose()?,
        })
    };
    let last = said(
        Phase::Stuck,
        "Waiting on a fixture.",
        Some("Fixture is gone."),
        30,
    )?;
    for (status, revision) in [
        (said(Phase::Reading, "Reading the job.", None, 20)?, from),
        (last.clone(), from.next()),
    ] {
        must(
            store
                .apply(&[Change {
                    status: Some(status),
                    ..Change::to(item.clone(), Some(revision))
                }])
                .await,
            "keeps a status",
        )?;
    }
    let seen = said(Phase::Building, "Editing a file.", None, 40)?;
    must(
        store
            .apply(&[Change {
                observed: Some(seen.clone()),
                ..Change::to(item.clone(), Some(from.next().next()))
            }])
            .await,
        "keeps what the roost saw",
    )?;
    Ok((last, seen))
}

async fn keeps_history<S: ItemStore>(store: &S) -> Result<(), Breach> {
    let missing = must(store.detail(&name("missing")?).await, "has no missing item")?;
    ensure(missing.is_none(), "has no missing item", &missing)?;

    let gamma = Item {
        brief: brief()?,
        links: links()?,
        ..item("gamma", Task::Work, UnixMillis::new(7))?
    };
    must(store.insert(&gamma).await, "inserts")?;
    read_back(store, &gamma, "keeps the brief and links").await?;
    let fresh = detail_of(store, &gamma, "reads a new item in full").await?;
    let untouched = Detail {
        item: gamma.clone(),
        progress: Vec::new(),
        status: None,
        observed: None,
        result: None,
        questions: Vec::new(),
        edits: Vec::new(),
    };
    ensure(fresh == untouched, "reads a new item in full", &fresh)?;

    let second = Revision::FIRST.next();
    let third = second.next();
    let first_entry = entry("Wrote the job.", 9)?;
    let mut last_entry = entry("Wired it up.\nTests pass.", 8)?;
    last_entry.note.learned = Some(text(Prose::parse("The clock is injected."))?);
    last_entry.note.left = Some(text(Prose::parse("Update the docs."))?);
    last_entry.note.branch = Some(text(BranchName::parse("plume/gamma"))?);
    last_entry.note.commit = Some(commit()?);
    let with_entry = |entry: &ProgressEntry, at| Change {
        progress: Some(entry.clone()),
        ..Change::to(gamma.clone(), Some(at))
    };
    let append = "appends progress";
    let first_change = with_entry(&first_entry, Revision::FIRST);
    must(
        store.apply(std::slice::from_ref(&first_change)).await,
        append,
    )?;
    let stale = store.apply(&[first_change]).await;
    ensure(
        matches!(stale, Err(UpdateError::Stale)),
        "refuses progress at an old revision",
        &stale,
    )?;
    must(
        store.apply(&[with_entry(&last_entry, second)]).await,
        append,
    )?;

    let handed_in = WorkResult {
        by: Some(plume("tawny")?),
        summary: text(Prose::parse("Tokens now rotate."))?,
        final_commit: Some(commit()?),
        checked: None,
        results: None,
    };
    let result = WorkResult {
        checked: Some(checked()?),
        ..handed_in.clone()
    };
    let stale = store.apply(&[with_result(&gamma, &result, second)]).await;
    ensure(
        matches!(stale, Err(UpdateError::Stale)),
        "refuses a result at an old revision",
        &stale,
    )?;
    let at = replaces_results(store, &gamma, &handed_in, third).await?;
    let (at_0, at_1_234) = (UnixMillis::new(0), UnixMillis::new(1_234));
    let released = Item {
        tags: BTreeSet::new(),
        given_up_by: [(plume("snowy")?, at_0), (plume("tawny")?, at_1_234)].into(),
        built_by: [plume("barn")?, plume("tawny")?].into(),
        held_back_by: [(plume("barn")?, UnixMillis::new(77))].into(),
        needs_person: true,
        to_explain: None,
        ..gamma
    };
    must(
        store.update(&released, at).await,
        "updates at the expected revision",
    )?;

    let (last_status, last_observed) =
        Box::pin(keeps_the_last_status(store, &released, at.next())).await?;
    let full = detail_of(store, &released, "keeps progress and the result").await?;
    let expected = Detail {
        item: released,
        progress: vec![first_entry, last_entry],
        status: Some(last_status),
        observed: Some(last_observed),
        result: Some(result),
        questions: Vec::new(),
        edits: Vec::new(),
    };
    ensure(
        full == expected,
        "keeps progress in order, the result and who gave up, across updates",
        &full,
    )
}

async fn applies_all_or_nothing<S: ItemStore>(store: &S) -> Result<(), Breach> {
    let built = item("built", Task::Work, UnixMillis::new(0))?;
    must(store.insert(&built).await, "inserts")?;
    let closed = Item {
        state: ItemState::Done(Completion {
            craft: Some(must(Craft::parse("codex", None, None), "fixture craft")?),
            by: plume("tawny")?,
            at: UnixMillis::new(1),
            verdict: None,
        }),
        ..built.clone()
    };
    let result = WorkResult {
        by: Some(plume("tawny")?),
        summary: text(Prose::parse("Built it."))?,
        final_commit: Some(commit()?),
        checked: Some(checked()?),
        results: None,
    };
    let close = |at| Change {
        progress: None,
        result: Some(result.clone()),
        ..Change::to(closed.clone(), Some(at))
    };
    let verify = item(
        "verify-built",
        Task::Verify(name("built")?),
        UnixMillis::new(1),
    )?;
    let opened = Change {
        progress: Some(entry("Opened it.", 1)?),
        ..Change::to(verify.clone(), None)
    };

    let taken_name = Change::to(item("alpha", Task::Work, UnixMillis::new(0))?, None);
    let gone = Change::to(
        item("never-inserted", Task::Work, UnixMillis::new(0))?,
        Some(Revision::FIRST),
    );
    let second = Revision::FIRST.next();
    for changes in [
        vec![opened.clone(), close(second)],
        vec![close(Revision::FIRST), opened.clone(), taken_name],
        vec![close(Revision::FIRST), opened.clone(), gone],
    ] {
        let refused = store.apply(&changes).await;
        let check = "makes none of the changes when one cannot be made";
        ensure(matches!(refused, Err(UpdateError::Stale)), check, &refused)?;
        let stored = read_back(store, &built, check).await?;
        ensure(stored.revision == Revision::FIRST, check, stored.revision)?;
        let detail = detail_of(store, &built, check).await?;
        ensure(detail.result.is_none(), check, &detail)?;
        let absent = must(store.get(&verify.name).await, check)?;
        ensure(absent.is_none(), check, &absent)?;
    }

    let check = "two who finish one item at once do it once";
    let (one, two) = (
        [opened.clone(), close(Revision::FIRST)],
        [close(Revision::FIRST), opened],
    );
    let outcomes = both(store.apply(&one), store.apply(&two)).await;
    ensure(
        matches!(
            outcomes,
            (Ok(()), Err(UpdateError::Stale)) | (Err(UpdateError::Stale), Ok(()))
        ),
        check,
        &outcomes,
    )?;
    let stored = read_back(store, &closed, check).await?;
    ensure(stored.revision == second, check, stored.revision)?;
    let detail = detail_of(store, &closed, check).await?;
    ensure(detail.result.as_ref() == Some(&result), check, &detail)?;
    let stored = read_back(store, &verify, check).await?;
    ensure(stored.revision == Revision::FIRST, check, stored.revision)?;
    let detail = detail_of(store, &verify, check).await?;
    ensure(detail.progress.len() == 1, check, &detail)
}

async fn taken<S: ItemStore>(
    store: &S,
    item: &str,
    by: &str,
    now: i64,
) -> Result<(Item, Revision), Breach> {
    let check = "fixture take";
    let stored = must(store.get(&name(item)?).await, check)?.ok_or(Breach {
        check,
        detail: "item missing".to_owned(),
    })?;
    let claimed = stored.item.claim(&plume(by)?, UnixMillis::new(now), LEASE);
    Ok((must(claimed, check)?, stored.revision))
}

async fn takes_one_item_per_plume<S: ItemStore>(store: &S) -> Result<(), Breach> {
    for raw in ["race-one", "race-two"] {
        let item = item(raw, Task::Work, UnixMillis::new(0))?;
        must(store.insert(&item).await, "inserts")?;
    }
    let barn = plume("barn")?;
    let start = UnixMillis::new(1000);
    let (one, revision) = taken(store, "race-one", "barn", start.get()).await?;
    must(
        store.take(&one, &barn, start, revision).await,
        "takes an open item",
    )?;
    let stored = read_back(store, &one, "keeps a taken item").await?;
    ensure(
        stored.revision == revision.next(),
        "taking moves to the next revision",
        stored.revision,
    )?;

    let last_live = start.plus(Duration::from_millis(59_999));
    let (two, revision) = taken(store, "race-two", "barn", last_live.get()).await?;
    let second = store.take(&two, &barn, last_live, revision).await;
    ensure(
        matches!(second, Err(TakeError::AlreadyHolding)),
        "refuses a second item to a plume with a live claim",
        &second,
    )?;

    let lapsed = start.plus(LEASE.ttl);
    let (two, revision) = taken(store, "race-two", "barn", lapsed.get()).await?;
    let stale = store.take(&two, &barn, lapsed, revision.next()).await;
    ensure(
        matches!(stale, Err(TakeError::Stale)),
        "refuses to take at another revision",
        &stale,
    )?;
    must(
        store.take(&two, &barn, lapsed, revision).await,
        "a lapsed claim does not count as holding",
    )?;
    read_back(store, &two, "keeps a taken item")
        .await
        .map(|_| ())
}

pub(crate) async fn both<A: Future, B: Future>(a: A, b: B) -> (A::Output, B::Output) {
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

async fn keeps_pauses<S: ItemStore>(store: &S) -> Result<(), Breach> {
    let limit = PauseLimit::default();
    let barn = plume("barn")?;
    let start = UnixMillis::new(100_000);
    let (held, revision) = taken(store, "race-two", "barn", start.get()).await?;
    must(
        store.update(&held, revision).await,
        "updates at the expected revision",
    )?;
    let paused_at = start.plus(LEASE.ttl / 2);
    let paused = must(held.pause(&barn, paused_at, limit), "fixture pause")?;
    must(
        store.update(&paused, revision.next()).await,
        "updates at the expected revision",
    )?;
    read_back(
        store,
        &paused,
        "keeps since when and until when a claim is paused",
    )
    .await?;

    let last = UnixMillis::new(paused_at.plus(limit.most).get() - 1);
    let (other, other_revision) = taken(store, "race-one", "barn", last.get()).await?;
    let second = store.take(&other, &barn, last, other_revision).await;
    ensure(
        matches!(second, Err(TakeError::AlreadyHolding)),
        "a paused claim counts as holding until its limit",
        &second,
    )?;

    let waiting = must(paused.await_checks(&barn, last, limit), "fixture wait")?;
    must(
        store.update(&waiting, revision.next().next()).await,
        "updates at the expected revision",
    )?;
    read_back(store, &waiting, "keeps that a claim waits for checks").await?;
    let (other, other_revision) = taken(store, "race-one", "barn", last.get()).await?;
    must(
        store.take(&other, &barn, last, other_revision).await,
        "handed in work that waits for its checks does not count as holding",
    )?;
    must(
        store.update(&paused, revision.next().next().next()).await,
        "updates at the expected revision",
    )?;
    reopen_one(store, "race-one").await?;

    let over = paused_at.plus(limit.most);
    let (other, other_revision) = taken(store, "race-one", "barn", over.get()).await?;
    must(
        store.take(&other, &barn, over, other_revision).await,
        "a pause past its limit does not count as holding",
    )?;

    let renewed = must(paused.renew(&barn, last, LEASE), "fixture renewal")?;
    must(
        store
            .update(&renewed, revision.next().next().next().next())
            .await,
        "updates at the expected revision",
    )?;
    read_back(store, &renewed, "forgets a pause that was ended")
        .await
        .map(|_| ())
}

const RACES: usize = 25;

async fn reopen<S: ItemStore>(store: &S) -> Result<(), Breach> {
    for raw in ["race-one", "race-two"] {
        reopen_one(store, raw).await?;
    }
    Ok(())
}

async fn reopen_one<S: ItemStore>(store: &S, raw: &str) -> Result<(), Breach> {
    let check = "fixture reopening";
    let stored = must(store.get(&name(raw)?).await, check)?.ok_or(Breach {
        check,
        detail: "item missing".to_owned(),
    })?;
    let open = Item {
        state: ItemState::Open,
        ..stored.item
    };
    must(store.update(&open, stored.revision).await, check)
}

async fn settles_races<S: ItemStore>(store: &S) -> Result<(), Breach> {
    let (barn, snowy) = (plume("barn")?, plume("snowy")?);
    let now = UnixMillis::new(1000);
    for _ in 0..RACES {
        reopen(store).await?;
        let (first, first_revision) = taken(store, "race-one", "barn", now.get()).await?;
        let (second, second_revision) = taken(store, "race-two", "barn", now.get()).await?;
        let outcomes = both(
            store.take(&first, &barn, now, first_revision),
            store.take(&second, &barn, now, second_revision),
        )
        .await;
        ensure(
            matches!(
                outcomes,
                (Ok(()), Err(TakeError::AlreadyHolding)) | (Err(TakeError::AlreadyHolding), Ok(()))
            ),
            "one plume taking two items at once gets one",
            &outcomes,
        )?;

        reopen(store).await?;
        let (barns, revision) = taken(store, "race-one", "barn", now.get()).await?;
        let (snowys, _) = taken(store, "race-one", "snowy", now.get()).await?;
        let outcomes = both(
            store.take(&barns, &barn, now, revision),
            store.take(&snowys, &snowy, now, revision),
        )
        .await;
        ensure(
            matches!(
                outcomes,
                (Ok(()), Err(TakeError::Stale)) | (Err(TakeError::Stale), Ok(()))
            ),
            "two plumes taking one item at once get it once",
            &outcomes,
        )?;
    }
    Ok(())
}

pub async fn reads_claims_from_before_pauses<S: ItemStore>(store: &S) -> Result<(), Breach> {
    let check = "reads claims from before pauses";
    let held = must(store.get(&name("old-claim")?).await, check)?.ok_or(Breach {
        check,
        detail: "item missing".to_owned(),
    })?;
    let expected = ItemState::Claimed(Claim {
        craft: None,
        plume: plume("tawny")?,
        claimed_at: UnixMillis::new(10),
        renewed_at: UnixMillis::new(20),
        term: Term::Leased {
            expires_at: UnixMillis::new(30),
        },
        failed_tries: 0,
    });
    ensure(held.item.state == expected, check, &held)?;
    let paused = must(
        held.item
            .pause(&plume("tawny")?, UnixMillis::new(25), PauseLimit::default()),
        "fixture pause",
    )?;
    must(store.update(&paused, held.revision).await, check)?;
    read_back(store, &paused, "pauses claims from before pauses")
        .await
        .map(|_| ())
}

pub const BEFORE_TIME_WAS_KEPT: [&str; 2] = [
    "INSERT INTO items (name, title, tags, outcome, added_at, state, plume, done_at, claimed_before, \
     revision) VALUES ('old-timed', 'Rotate tokens', '', 'They rotate.', 5, 'done', 'tawny', 90000, \
     TRUE, 3), ('old-untimed', 'Cache reads', '', 'Reads hit.', 6, 'done', 'tawny', 80000, TRUE, 3), \
     ('old-fresh', 'Warm cache', '', 'It starts warm.', 7, 'open', NULL, NULL, FALSE, 1)",
    "INSERT INTO item_usage (item, plume, session, started_at, harness) \
     VALUES ('old-timed', 'tawny', 's1', 70000, 'claude'), ('old-timed', 'tawny', 's2', 75000, 'claude')",
];

pub async fn reads_finished_work_from_before_time_was_kept<S: ItemStore>(
    store: &S,
) -> Result<(), Breach> {
    let check = "reads finished work from before time was kept";
    let timed = stored_item(store, "old-timed", check).await?;
    ensure(
        timed.first_claimed_at == Some(UnixMillis::new(70_000)) && timed.worked.is_none(),
        check,
        &timed,
    )?;
    let got = taking(&[&timed], UnixMillis::new(1_000_000));
    ensure(
        got == Some(Taking {
            started_at: UnixMillis::new(70_000),
            total: Duration::from_secs(20),
            split: None,
        }),
        check,
        got,
    )?;
    let untimed = stored_item(store, "old-untimed", check).await?;
    ensure(
        untimed.first_claimed_at.is_none() && untimed.worked.is_none(),
        check,
        &untimed,
    )?;
    ensure(
        taking(&[&untimed], UnixMillis::new(1_000_000)).is_none(),
        check,
        &untimed,
    )?;
    let fresh = stored_item(store, "old-fresh", check).await?;
    ensure(fresh.worked == Some(Duration::ZERO), check, &fresh)
}

async fn stored_item<S: ItemStore>(
    store: &S,
    raw: &str,
    check: &'static str,
) -> Result<Item, Breach> {
    must(store.get(&name(raw)?).await, check)?
        .map(|stored| stored.item)
        .ok_or(Breach {
            check,
            detail: "item missing".to_owned(),
        })
}

pub async fn reads_submissions_from_before_verdicts<S: ItemStore>(store: &S) -> Result<(), Breach> {
    let check = "reads submissions from before verdicts";
    let expected = |raw: &str| -> Result<WorkResult, Breach> {
        Ok(WorkResult {
            by: None,
            summary: text(Prose::parse(raw))?,
            final_commit: Some(commit()?),
            checked: None,
            results: None,
        })
    };
    for (raw, summary) in [("old-claim", "Done."), ("old-verify", "PASS. All good.")] {
        let stored = must(store.get(&name(raw)?).await, check)?.ok_or(Breach {
            check,
            detail: "item missing".to_owned(),
        })?;
        ensure(
            stored.item.built_by.is_empty() && !stored.item.needs_person,
            check,
            &stored,
        )?;
        let detail = detail_of(store, &stored.item, check).await?;
        ensure(detail.result == Some(expected(summary)?), check, &detail)?;
        match &stored.item.state {
            ItemState::Done(done) => ensure(done.verdict.is_none(), check, &stored)?,
            ItemState::Claimed(claim) => ensure(claim.failed_tries == 0, check, &stored)?,
            ItemState::Open | ItemState::Waiting(_) => ensure(false, check, &stored)?,
        }
        must(store.update(&stored.item, stored.revision).await, check)?;
        read_back(store, &stored.item, check).await?;
    }
    Ok(())
}

pub async fn reads_branches_from_before_git_rules<S: ItemStore>(store: &S) -> Result<(), Breach> {
    let check = "reads branches from before git rules";
    let old_work = must(store.get(&name("old-work")?).await, check)?.ok_or(Breach {
        check,
        detail: "item missing".to_owned(),
    })?;
    let detail = detail_of(store, &old_work.item, check).await?;
    let branches: Vec<Option<&str>> = detail
        .progress
        .iter()
        .map(|entry| entry.note.branch.as_ref().map(BranchName::as_str))
        .collect();
    ensure(branches == [None, Some("plume/gamma")], check, &detail)
}

pub async fn knows_which_items_from_before_curation_were_claimed<S: ItemStore>(
    store: &S,
) -> Result<(), Breach> {
    let check = "items from before curation were claimed if anything shows it";
    let listed = must(store.list().await, check)?;
    let claimed: Vec<(&str, bool)> = listed
        .iter()
        .map(|stored| (stored.item.name.as_str(), stored.item.claimed_before))
        .collect();
    ensure(
        claimed
            == [
                ("given-back", true),
                ("never-claimed", false),
                ("old-claim", true),
            ],
        check,
        &claimed,
    )?;
    let ok = listed.iter().all(|stored| stored.item.withdrawn.is_none());
    ensure(ok, "items from before curation are not withdrawn", &listed)?;
    let given_back = listed
        .iter()
        .find(|stored| stored.item.name.as_str() == "given-back")
        .map(|stored| stored.item.given_up_by.clone());
    ensure(
        given_back == Some([(plume("tawny")?, UnixMillis::new(0))].into()),
        "a give-up from before give-ups lapsed reads as given up at the start of time",
        &given_back,
    )
}

pub async fn reads_items_from_before_briefs<S: ItemStore>(store: &S) -> Result<(), Breach> {
    let check = "reads items from before briefs";
    let listed = must(store.list().await, check)?;
    ensure(listed.len() == 2, check, &listed)?;

    for stored in listed {
        let detail = detail_of(store, &stored.item, check).await?;
        let bare = Detail {
            item: Item {
                brief: Brief::default(),
                links: Links::default(),
                given_up_by: BTreeMap::new(),
                held_back_by: BTreeMap::new(),
                ..stored.item.clone()
            },
            progress: Vec::new(),
            status: None,
            observed: None,
            result: None,
            questions: Vec::new(),
            edits: Vec::new(),
        };
        ensure(detail == bare, check, &detail)?;
    }

    let verify = must(store.get(&name("verify-old-work")?).await, check)?.ok_or(Breach {
        check,
        detail: "item missing".to_owned(),
    })?;
    let claimed = must(
        verify
            .item
            .claim(&plume("snowy")?, UnixMillis::new(10), LEASE),
        "fixture claim",
    )?;
    must(store.update(&claimed, verify.revision).await, check)?;
    read_back(store, &claimed, "claims items from before briefs").await?;
    Ok(())
}

async fn keeps_verdicts<S: ItemStore>(store: &S) -> Result<(), Breach> {
    let verify = item(
        "verify-beta",
        Task::Verify(name("beta")?),
        UnixMillis::new(1),
    )?;
    must(store.insert(&verify).await, "inserts")?;
    read_back(store, &verify, "keeps what a verification verifies").await?;
    let mut at = Revision::FIRST;
    for verdict in [None, Some(Verdict::Pass), Some(Verdict::Fail)] {
        let done = Item {
            state: ItemState::Done(Completion {
                craft: None,
                by: plume("snowy")?,
                at: UnixMillis::new(3),
                verdict,
            }),
            ..verify.clone()
        };
        must(
            store.update(&done, at).await,
            "updates at the expected revision",
        )?;
        read_back(store, &done, "keeps a completion and its verdict").await?;
        at = at.next();
    }
    Ok(())
}

async fn notes_where_work_was_asked_for<S: ItemStore>(store: &S) -> Result<(), Breach> {
    let check = "keeps when work was last asked for in each repo, ordered by repo";
    let asked = |repo: &str, at: i64| -> Result<WorkAsked, Breach> {
        Ok(WorkAsked {
            repo: text(RepoName::parse(repo))?,
            at: UnixMillis::new(at),
        })
    };
    must(
        store
            .asked_for_work(&[asked("plumage", 5)?, asked("design", 5)?])
            .await,
        check,
    )?;
    must(store.asked_for_work(&[asked("plumage", 9)?]).await, check)?;
    must(store.asked_for_work(&[]).await, check)?;
    let seen = must(store.work_asked().await, check)?;
    ensure(
        seen == [asked("design", 5)?, asked("plumage", 9)?],
        check,
        &seen,
    )
}

async fn keeps_merge_waits<S: ItemStore>(store: &S) -> Result<(), Breach> {
    let check = "keeps what work waits for a person to merge";
    let plain = item("unmerged", Task::Work, UnixMillis::new(5))?;
    must(store.insert(&plain).await, check)?;
    let waiting = Item {
        merge_wait: Some(Box::new(MergeWait {
            why: text(Line::parse("it changes guarded files: Cargo.toml"))?,
            pull_request: text(Line::parse("https://example.test/pull/7"))?,
            gate: Some(plumage_kernel::GateKind::YourApproval),
        })),
        ..plain
    };
    must(store.update(&waiting, Revision::FIRST).await, check)?;
    let stored = read_back(store, &waiting, check).await?;
    let settled = Item {
        merge_wait: None,
        suspended: None,
        ..waiting
    };
    must(store.update(&settled, stored.revision).await, check)?;
    read_back(store, &settled, check).await.map(|_| ())
}

pub async fn run<S: ItemStore>(store: &S) -> Result<(), Breach> {
    notes_where_work_was_asked_for(store).await?;
    let missing = must(store.get(&name("missing")?).await, "starts empty")?;
    ensure(missing.is_none(), "starts empty", &missing)?;

    let alpha = item("alpha", Task::Work, UnixMillis::new(5))?;
    must(store.insert(&alpha).await, "inserts")?;
    let stored = read_back(store, &alpha, "inserts and reads back").await?;
    ensure(
        stored.revision == Revision::FIRST,
        "new items start at the first revision",
        stored.revision,
    )?;

    let duplicate = store
        .insert(&item("alpha", Task::Work, UnixMillis::new(6))?)
        .await;
    ensure(
        matches!(duplicate, Err(InsertError::AlreadyExists)),
        "refuses duplicate names",
        &duplicate,
    )?;

    let beta = item("beta", Task::Work, UnixMillis::new(0))?;
    must(store.insert(&beta).await, "inserts")?;
    let mut claimed = must(
        beta.claim(&plume("tawny")?, UnixMillis::new(10), LEASE),
        "fixture claim",
    )?;
    if let ItemState::Claimed(claim) = &mut claimed.state {
        claim.failed_tries = 2;
        claim.craft = Some(must(
            Craft::parse("claude", Some("opus"), Some("high")),
            "fixture craft",
        )?);
    }
    must(
        store.update(&claimed, Revision::FIRST).await,
        "updates at the expected revision",
    )?;
    let again = store.update(&claimed, Revision::FIRST).await;
    ensure(
        matches!(again, Err(UpdateError::Stale)),
        "refuses an update at an old revision",
        &again,
    )?;
    let ghost = store
        .update(
            &item("never-inserted", Task::Work, UnixMillis::new(0))?,
            Revision::FIRST,
        )
        .await;
    ensure(
        matches!(ghost, Err(UpdateError::Stale)),
        "refuses an update to a missing item",
        &ghost,
    )?;
    let stored = read_back(store, &claimed, "keeps a claim").await?;
    ensure(
        stored.revision == Revision::FIRST.next(),
        "updates move to the next revision",
        stored.revision,
    )?;

    keeps_verdicts(store).await?;
    keeps_merge_waits(store).await?;
    keeps_history(store).await?;
    Box::pin(applies_all_or_nothing(store)).await?;
    takes_one_item_per_plume(store).await?;
    keeps_pauses(store).await?;
    Box::pin(keeps_questions(store)).await?;
    Box::pin(settles_races(store)).await?;
    Box::pin(withdraws_edits_and_deletes(store)).await?;

    let listed = must(store.list().await, "lists")?;
    let names: Vec<&str> = listed.iter().map(|s| s.item.name.as_str()).collect();
    ensure(
        names
            == [
                "alpha",
                "beta",
                "built",
                "gamma",
                "race-one",
                "race-two",
                "unmerged",
                "verify-beta",
                "verify-built",
            ],
        "lists every item in name order",
        names,
    )
}

fn edit(by: &str, at: i64, was: &[&str]) -> Result<ItemEdit, Breach> {
    Ok(ItemEdit {
        by: plume(by)?,
        at: UnixMillis::new(at),
        changes: vec![
            FieldChange {
                field: ItemField::Checks,
                was: was.iter().map(|one| (*one).to_owned()).collect(),
            },
            FieldChange {
                field: ItemField::Outcome,
                was: vec!["Tokens rotate \"daily\".\n".to_owned()],
            },
            FieldChange {
                field: ItemField::Tags,
                was: Vec::new(),
            },
            FieldChange {
                field: ItemField::Repo,
                was: vec!["plumage".to_owned()],
            },
            FieldChange {
                field: ItemField::Level,
                was: vec!["standard".to_owned()],
            },
            FieldChange {
                field: ItemField::Priority,
                was: vec!["ordinary".to_owned()],
            },
            FieldChange {
                field: ItemField::HoldForApproval,
                was: vec!["not held".to_owned()],
            },
            FieldChange {
                field: ItemField::Project,
                was: vec!["shop".to_owned()],
            },
        ],
    })
}

async fn changes_nothing_if_a_deleted_item_moved_on<S: ItemStore>(
    store: &S,
    hidden: &Item,
    at: Revision,
) -> Result<(), Breach> {
    let check = "deletes nothing if one item moved on";
    let stale = store
        .delete(
            &[],
            &[
                (name("epsilon")?, Revision::FIRST.next().next()),
                (name("zeta")?, Revision::FIRST),
            ],
        )
        .await;
    ensure(matches!(stale, Err(UpdateError::Stale)), check, &stale)?;
    let check = "changes nothing if a deleted item moved on";
    let change = Change::to(hidden.removed_from_board(), Some(at));
    let moved_on = store
        .delete(
            &[change],
            &[(name("epsilon")?, Revision::FIRST.next().next().next())],
        )
        .await;
    ensure(
        matches!(moved_on, Err(UpdateError::Stale)),
        check,
        &moved_on,
    )?;
    let still = must(store.get(&hidden.name).await, check)?;
    ensure(
        still.is_some_and(|found| found.item.listing == Listing::Listed),
        check,
        hidden,
    )
}

async fn withdraws_edits_and_deletes<S: ItemStore>(store: &S) -> Result<(), Breach> {
    let (epsilon, zeta) = (
        item("epsilon", Task::Work, UnixMillis::new(1))?
            .at_level(plumage_kernel::ItemLevel::Light)
            .at_priority(true),
        Item {
            level: plumage_kernel::ItemLevel::Deep,
            links: Links {
                needs: [name("epsilon")?].into(),
                ..Links::default()
            },
            ..item("zeta", Task::Work, UnixMillis::new(2))?
        },
    );
    must(store.insert(&epsilon).await, "inserts")?;
    must(store.insert(&zeta).await, "inserts")?;
    read_back(store, &epsilon, "keeps light level and priority").await?;
    read_back(store, &zeta, "keeps deep level").await?;
    let reason = text(Remark::parse(
        "Its checks cannot run on this machine.\nSee #87.",
    ))?;
    let withdrawn = must(
        epsilon.withdraw_item(&plume("kit")?, UnixMillis::new(3), &reason),
        "fixture withdrawal",
    )?;
    must(
        store.update(&withdrawn, Revision::FIRST).await,
        "updates at the expected revision",
    )?;
    read_back(
        store,
        &withdrawn,
        "keeps who withdrew an item, when and why",
    )
    .await?;
    let removed = withdrawn.removed_from_board();
    must(
        store.update(&removed, Revision::FIRST.next()).await,
        "updates at the expected revision",
    )?;
    read_back(store, &removed, "keeps an item removed from the board").await?;

    let edits = [
        edit("kit", 4, &["just test", "just check"])?,
        edit("barn", 5, &[])?,
    ];
    let mut at = Revision::FIRST;
    for one in &edits {
        let change = Change {
            edit: Some(one.clone()),
            ..Change::to(zeta.clone(), Some(at))
        };
        must(store.apply(&[change]).await, "records an edit")?;
        at = at.next();
    }
    let detail = detail_of(store, &zeta, "keeps edits in order").await?;
    ensure(detail.edits == edits, "keeps edits in order", &detail)?;

    changes_nothing_if_a_deleted_item_moved_on(store, &zeta, at).await?;
    read_back(store, &removed, "deletes nothing if one item moved on").await?;
    let check = "deletes items with their edits";
    must(
        store
            .delete(
                &[],
                &[
                    (name("epsilon")?, Revision::FIRST.next().next()),
                    (name("zeta")?, at),
                ],
            )
            .await,
        check,
    )?;
    for gone in [&epsilon, &zeta] {
        let found = must(store.detail(&gone.name).await, check)?;
        ensure(found.is_none(), check, &found)?;
    }
    must(store.insert(&zeta).await, "a deleted name is free")?;
    let detail = detail_of(store, &zeta, "a new item has no old edits").await?;
    ensure(
        detail.edits.is_empty(),
        "a new item has no old edits",
        &detail,
    )?;
    must(
        store.delete(&[], &[(name("zeta")?, Revision::FIRST)]).await,
        check,
    )
}

fn statement(asked: &str) -> Result<Statement, Breach> {
    let choice = |picked, leads_to| -> Result<Choice, Breach> {
        Ok(Choice {
            text: text(Line::parse(picked))?,
            leads_to: text(Line::parse(leads_to))?,
        })
    };
    let choices = vec![
        choice("Daily, at \"night\"", "One more job a day.")?,
        choice("Weekly", "Tokens live longer.")?,
    ];
    Ok(Statement {
        question: text(QuestionText::parse_stored(asked))?,
        why_it_matters: text(Prose::parse("It sets how long\na token lives."))?,
        facts: text(Prose::parse("Both fit the outcome."))?,
        choices: must(Choices::new(choices), "fixture choices are valid")?,
    })
}

fn asking(asked: &str) -> Result<Asking, Breach> {
    Ok(Asking {
        statement: statement(asked)?,
        so_far: None,
        branch: Some(text(BranchName::parse("plume/delta"))?),
        commit: Some(commit()?),
    })
}

fn noting(noted: &Noted, at: Revision) -> Change {
    Change {
        progress: Some(noted.entry.clone()),
        question: Some(noted.question.clone()),
        ..Change::to(noted.item.clone(), Some(at))
    }
}

struct Exchange<'a, S> {
    store: &'a S,
    item: Item,
    at: Revision,
    now: i64,
    log: Vec<ProgressEntry>,
    questions: Vec<Question>,
}

impl<'a, S: ItemStore> Exchange<'a, S> {
    async fn on(store: &'a S, stored: Stored) -> Result<Self, Breach> {
        let detail = detail_of(store, &stored.item, "reads a held item").await?;
        Ok(Self {
            store,
            at: stored.revision,
            now: 1_000,
            log: detail.progress,
            questions: detail.questions,
            item: Item {
                state: ItemState::Open,
                ..stored.item
            },
        })
    }

    async fn claim(&mut self) -> Result<(), Breach> {
        self.now += 1;
        let now = UnixMillis::new(self.now);
        let held = self.item.claim(&plume("tawny")?, now, LEASE);
        self.item = must(held, "fixture claim")?;
        let check = "claiming leaves questions alone";
        must(self.store.update(&self.item, self.at).await, check)?;
        self.at = self.at.next();
        self.reads_back(check).await
    }

    async fn reads_back(&self, check: &'static str) -> Result<(), Breach> {
        read_back(self.store, &self.item, check).await?;
        let listed = must(self.store.list().await, check)?;
        ensure(
            listed.iter().any(|stored| stored.item == self.item),
            check,
            &listed,
        )?;
        let detail = detail_of(self.store, &self.item, check).await?;
        ensure(
            detail.questions == self.questions && detail.progress == self.log,
            check,
            &detail,
        )
    }

    async fn turn<E: std::fmt::Debug>(
        &mut self,
        check: &'static str,
        take: impl FnOnce(&Item, UnixMillis) -> Result<Noted, E>,
    ) -> Result<(), Breach> {
        self.now += 1;
        let noted = must(take(&self.item, UnixMillis::new(self.now)), "fixture turn")?;
        let lost = self.store.apply(&[noting(&noted, self.at.next())]).await;
        ensure(
            matches!(lost, Err(UpdateError::Stale)),
            "refuses a turn at an old revision",
            &lost,
        )?;
        self.reads_back("keeps nothing of a refused turn").await?;

        must(self.store.apply(&[noting(&noted, self.at)]).await, check)?;
        self.at = self.at.next();
        self.questions.retain(|known| known.id != noted.question.id);
        self.questions.push(noted.question.clone());
        self.log.push(noted.entry);
        self.item = noted.item;
        self.reads_back(check).await?;
        let known = must(self.store.question(&noted.question.id).await, check)?;
        ensure(known.as_ref() == Some(&noted.question), check, &known)
    }

    fn open(&self) -> Result<Question, Breach> {
        self.item.open_question().cloned().ok_or(Breach {
            check: "fixture question is open",
            detail: format!("{:?}", self.item),
        })
    }

    async fn latest(&self, check: &'static str, expected: &[&Question]) -> Result<(), Breach> {
        let latest = must(self.store.questions(1).await, check)?;
        ensure(latest.iter().eq(expected.iter().copied()), check, &latest)
    }
}

async fn asks_and_answers<S: ItemStore>(store: &S, held: Stored) -> Result<(), Breach> {
    let (tawny, barn) = (plume("tawny")?, plume("barn")?);
    let missing = text(Remark::parse("How long do they live\nnow?"))?;
    let reason = text(Remark::parse("RULES.md says weekly."))?;
    let answer = text(AnswerText::parse("Daily.\nAt night."))?;
    let first = asking("Daily?\nOr weekly?")?;
    let clearer = asking("How often should a token change?")?;

    let mut exchange = Exchange::on(store, held).await?;
    exchange.claim().await?;
    let asked = |item: &Item, now| item.ask(&tawny, now, &first, 0);
    exchange.turn("a question holds the item", asked).await?;
    let open = exchange.open()?;
    let unclear = |item: &Item, now| item.want_more(&open, &barn, now, Some(&missing));
    let check = "the item can be had to explain its question";
    exchange.turn(check, unclear).await?;
    exchange.claim().await?;
    let explained = |item: &Item, now| item.ask(&tawny, now, &clearer, 1);
    let check = "an explanation holds the item again";
    exchange.turn(check, explained).await?;
    let open = exchange.open()?;
    exchange.latest("lists an open question", &[&open]).await?;
    let answered = |item: &Item, now| item.answer(&open, &barn, now, &answer);
    exchange.turn("an answer opens the item", answered).await?;
    let settled = exchange.questions.clone();

    exchange.claim().await?;
    let asked = |item: &Item, now| item.ask(&tawny, now, &first, 1);
    exchange
        .turn("an item can have more questions", asked)
        .await?;
    let open = exchange.open()?;
    let both: Vec<&Question> = [&open].into_iter().chain(&settled).collect();
    exchange.latest("lists open questions first", &both).await?;
    let unclear = |item: &Item, now| item.want_more(&open, &barn, now, None);
    exchange
        .turn("nobody has to say what is missing", unclear)
        .await?;
    exchange.claim().await?;
    let open = exchange.open()?;
    let withdrawn = |item: &Item, now| item.withdraw(&open, &tawny, now, &reason);
    let check = "a plume that withdraws its question keeps the item";
    exchange.turn(check, withdrawn).await?;
    let last: Vec<&Question> = exchange.questions.iter().skip(1).collect();
    exchange
        .latest("lists the last settled first", &last)
        .await?;

    let check = "has no unknown question";
    let unknown = QuestionId::of(&exchange.item.name, 9);
    let unknown = must(store.question(&unknown).await, check)?;
    ensure(unknown.is_none(), check, &unknown)
}

async fn keeps_questions<S: ItemStore>(store: &S) -> Result<(), Breach> {
    let check = "reads a held item";
    let held = must(store.get(&name("beta")?).await, check)?.ok_or(Breach {
        check,
        detail: "item missing".to_owned(),
    })?;
    asks_and_answers(store, held).await
}

pub async fn asks_about_items_from_before_questions<S: ItemStore>(store: &S) -> Result<(), Breach> {
    let check = "reads items from before questions";
    let held = must(store.get(&name("old-claim")?).await, check)?.ok_or(Breach {
        check,
        detail: "item missing".to_owned(),
    })?;
    let detail = detail_of(store, &held.item, check).await?;
    ensure(
        detail.questions.is_empty()
            && detail.progress.len() == 1
            && matches!(held.item.state, ItemState::Claimed(_)),
        check,
        &detail,
    )?;
    asks_and_answers(store, held).await
}

pub async fn reads_items_from_before_levels<S: ItemStore>(store: &S) -> Result<(), Breach> {
    let check = "reads items from before levels as standard";
    let stored = must(store.get(&name("old-claim")?).await, check)?.ok_or(Breach {
        check,
        detail: "item missing".to_owned(),
    })?;
    ensure(
        stored.item.level == plumage_kernel::ItemLevel::Standard,
        check,
        stored.item.level,
    )
}
