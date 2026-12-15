use std::collections::BTreeSet;
use std::fmt::Debug;
use std::time::Duration;

use plumage_backend_app::{Detail, InsertError, ItemStore, Revision, Stored, UpdateError};
use plumage_backend_domain::{
    Brief, Item, Lease, Links, ProgressEntry, ProgressNote, Task, WorkResult,
};
use plumage_kernel::{
    BranchName, CheckCommand, CheckOutput, CommitId, ItemName, Line, Outcome, PlumeName, Prose,
    RepoName, Tag, TextError, Title, UnixMillis,
};

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("item store contract `{check}` broken: {detail}")]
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
    })
}

fn links() -> Result<Links, Breach> {
    Ok(Links {
        parent: Some(name("alpha")?),
        needs: [name("alpha")?, name("beta")?].into(),
        reworks: Some(name("beta")?),
        decision: Some(text(Line::parse("Decision 12: short-lived tokens"))?),
    })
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

fn item(raw_name: &str, task: Task, at: UnixMillis) -> Result<Item, Breach> {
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
        result: None,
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
    let append = "appends progress";
    must(
        store
            .append_progress(&gamma.name, &first_entry, Revision::FIRST)
            .await,
        append,
    )?;
    let stale = store
        .append_progress(&gamma.name, &first_entry, Revision::FIRST)
        .await;
    ensure(
        matches!(stale, Err(UpdateError::Stale)),
        "refuses progress at an old revision",
        &stale,
    )?;
    must(
        store
            .append_progress(&gamma.name, &last_entry, second)
            .await,
        append,
    )?;

    let result = WorkResult {
        summary: text(Prose::parse("Tokens now rotate."))?,
        final_commit: Some(commit()?),
        check_output: Some(text(CheckOutput::parse("just check\n\tok"))?),
    };
    let stale = store.record_result(&gamma.name, &result, second).await;
    ensure(
        matches!(stale, Err(UpdateError::Stale)),
        "refuses a result at an old revision",
        &stale,
    )?;
    must(
        store.record_result(&gamma.name, &result, third).await,
        "records a result",
    )?;
    let released = Item {
        tags: BTreeSet::new(),
        ..gamma
    };
    must(
        store.update(&released, third.next()).await,
        "updates at the expected revision",
    )?;

    let full = detail_of(store, &released, "keeps progress and the result").await?;
    let expected = Detail {
        item: released,
        progress: vec![first_entry, last_entry],
        result: Some(result),
    };
    ensure(
        full == expected,
        "keeps progress in order, and the result, across updates",
        &full,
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
                ..stored.item.clone()
            },
            progress: Vec::new(),
            result: None,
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
            .claim(&plume("snowy")?, UnixMillis::new(10), LEASE, None),
        "fixture claim",
    )?;
    must(store.update(&claimed, verify.revision).await, check)?;
    read_back(store, &claimed, "claims items from before briefs").await?;
    Ok(())
}

pub async fn run<S: ItemStore>(store: &S) -> Result<(), Breach> {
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
    let claimed = must(
        beta.claim(&plume("tawny")?, UnixMillis::new(10), LEASE, None),
        "fixture claim",
    )?;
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

    let verify = item(
        "verify-beta",
        Task::Verify(name("beta")?),
        UnixMillis::new(1),
    )?;
    must(store.insert(&verify).await, "inserts")?;
    read_back(store, &verify, "keeps what a verification verifies").await?;
    let snowy = plume("snowy")?;
    let done = must(
        verify.claim(&snowy, UnixMillis::new(2), LEASE, None),
        "fixture claim",
    )?;
    let done = must(
        done.complete(&snowy, UnixMillis::new(3)),
        "fixture completion",
    )?;
    must(
        store.update(&done, Revision::FIRST).await,
        "updates at the expected revision",
    )?;
    read_back(store, &done, "keeps a completion").await?;

    keeps_history(store).await?;

    let listed = must(store.list().await, "lists")?;
    let names: Vec<&str> = listed.iter().map(|s| s.item.name.as_str()).collect();
    ensure(
        names == ["alpha", "beta", "gamma", "verify-beta"],
        "lists every item in name order",
        names,
    )
}
