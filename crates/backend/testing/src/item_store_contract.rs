use std::collections::BTreeSet;
use std::fmt::Debug;
use std::time::Duration;

use plumage_backend_app::{InsertError, ItemStore, Revision, Stored, UpdateError};
use plumage_backend_domain::{Item, Lease, Task};
use plumage_kernel::{ItemName, PlumeName, Tag, Title, UnixMillis};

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

fn item(raw_name: &str, task: Task, at: UnixMillis) -> Result<Item, Breach> {
    let tags = ["auth", "sessions"]
        .into_iter()
        .map(Tag::parse)
        .collect::<Result<BTreeSet<_>, _>>();
    Ok(Item::new(
        name(raw_name)?,
        must(
            Title::parse("Rotate plume tokens daily"),
            "fixture titles are valid",
        )?,
        task,
        must(tags, "fixture tags are valid")?,
        at,
    ))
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

    let listed = must(store.list().await, "lists")?;
    let names: Vec<&str> = listed.iter().map(|s| s.item.name.as_str()).collect();
    ensure(
        names == ["alpha", "beta", "verify-beta"],
        "lists every item in name order",
        names,
    )
}
