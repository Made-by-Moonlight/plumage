use plumage_backend_app::{
    Change, ChatStore, ChatWriteError, ItemStore, Revision, Stored, SuspensionWrite, UpdateError,
};
use plumage_backend_domain::{Item, Task};
use plumage_kernel::{
    ItemName, PastSuspension, PlumeName, Project, ProjectId, Suspension, Title, UnixMillis,
};

pub use crate::item_store_contract::Breach;
use crate::item_store_contract::{ensure, item, must};

const CHECK: &str =
    "puts one project aside, for each of its items and no other, and takes it up again";
const IDS: &str = "fixture ids are valid";

fn id(raw: &str) -> Result<ProjectId, Breach> {
    must(ProjectId::parse(raw), IDS)
}

async fn stored<S: ItemStore>(store: &S, raw: &str) -> Result<Stored, Breach> {
    let name = must(ItemName::parse(raw), IDS)?;
    let found = must(store.get(&name).await, CHECK)?;
    ensure(found.is_some(), CHECK, &found)?;
    found.map_or_else(|| must(Err::<Stored, _>("no item"), CHECK), Ok)
}

fn aside() -> Result<Suspension, Breach> {
    Ok(Suspension {
        by: must(PlumeName::parse("tawny"), IDS)?,
        at: UnixMillis::new(5),
        ends_sessions: false,
    })
}

pub async fn puts_a_project_aside_and_takes_it_up_again<S: ItemStore + ChatStore>(
    store: &S,
) -> Result<(), Breach> {
    for raw in ["finch", "heron"] {
        let project = Project {
            id: id(raw)?,
            title: must(Title::parse(raw), IDS)?,
            created_at: UnixMillis::new(1),
            suspended: None,
        };
        must(store.add_project(&project).await, CHECK)?;
        let mut own: Item = item(&format!("{raw}-item"), Task::Work, UnixMillis::new(2))?;
        own.links.project = Some(project.id);
        must(store.insert(&own).await, CHECK)?;
    }
    begins(store).await?;
    is_read_with_each_item(store).await?;
    ends(store).await?;
    keeps_what_ended(store).await
}

async fn begins<S: ItemStore + ChatStore>(store: &S) -> Result<(), Breach> {
    let begin = SuspensionWrite::Begin(aside()?);
    let nowhere = store
        .write_suspension(&id("nowhere")?, None, &begin, &[])
        .await;
    ensure(
        matches!(nowhere, Err(ChatWriteError::UnknownProject)),
        CHECK,
        &nowhere,
    )?;
    let finch = id("finch")?;
    let read_before = stored(store, "finch-item").await?;
    must(
        store.write_suspension(&finch, None, &begin, &[]).await,
        CHECK,
    )?;
    let twice = store.write_suspension(&finch, None, &begin, &[]).await;
    ensure(matches!(twice, Err(ChatWriteError::Changed)), CHECK, &twice)?;
    let late = store.update(&read_before.item, read_before.revision).await;
    ensure(matches!(late, Err(UpdateError::Stale)), CHECK, &late)
}

async fn is_read_with_each_item<S: ItemStore + ChatStore>(store: &S) -> Result<(), Breach> {
    let aside = Some(aside()?);
    let seen = stored(store, "finch-item").await?;
    ensure(seen.item.suspended == aside, CHECK, &seen)?;
    must(store.update(&seen.item, seen.revision).await, CHECK)?;
    let other = stored(store, "heron-item").await?;
    ensure(
        other.item.suspended.is_none() && other.revision == Revision::FIRST,
        CHECK,
        &other,
    )?;
    let listed = must(store.list().await, CHECK)?;
    let of_items: Vec<bool> = listed
        .iter()
        .map(|one| one.item.suspended.is_some())
        .collect();
    ensure(of_items == [true, false], CHECK, &of_items)?;
    let detail = must(store.detail(&seen.item.name).await, CHECK)?;
    ensure(
        detail
            .as_ref()
            .is_some_and(|detail| detail.item.suspended == aside),
        CHECK,
        &detail,
    )
}

async fn ends<S: ItemStore + ChatStore>(store: &S) -> Result<(), Breach> {
    let finch = id("finch")?;
    must(
        store
            .write_suspension(&finch, Some(&aside()?), &SuspensionWrite::EndSessions, &[])
            .await,
        CHECK,
    )?;
    let ending = Suspension {
        ends_sessions: true,
        ..aside()?
    };
    let projects = must(store.projects().await, CHECK)?;
    let of_projects: Vec<Option<Suspension>> =
        projects.into_iter().map(|one| one.suspended).collect();
    ensure(
        of_projects == [Some(ending.clone()), None],
        CHECK,
        &of_projects,
    )?;

    let held = stored(store, "finch-item").await?;
    let allowed = Item {
        needs_person: true,
        ..held.item.clone()
    };
    let take_up = SuspensionWrite::TakeUp {
        by: ending.by.clone(),
        at: UnixMillis::new(9),
    };
    let stale = Change::to(allowed.clone(), Some(Revision::FIRST));
    let refused = store
        .write_suspension(&finch, Some(&ending), &take_up, &[stale])
        .await;
    ensure(
        matches!(refused, Err(ChatWriteError::Changed)),
        CHECK,
        &refused,
    )?;
    let still = must(store.suspensions(&finch).await, CHECK)?;
    ensure(still.iter().all(|past| past.ended.is_none()), CHECK, &still)?;
    let change = Change::to(allowed, Some(held.revision));
    must(
        store
            .write_suspension(&finch, Some(&ending), &take_up, &[change])
            .await,
        CHECK,
    )?;
    let after = stored(store, "finch-item").await?;
    ensure(
        after.item.suspended.is_none() && after.item.needs_person,
        CHECK,
        &after,
    )
}

async fn keeps_what_ended<S: ItemStore + ChatStore>(store: &S) -> Result<(), Breach> {
    let finch = id("finch")?;
    let ended = Suspension {
        ends_sessions: true,
        ..aside()?
    };
    let again = Suspension {
        at: UnixMillis::new(12),
        ..aside()?
    };
    must(
        store
            .write_suspension(&finch, None, &SuspensionWrite::Begin(again.clone()), &[])
            .await,
        CHECK,
    )?;
    let all = must(store.suspensions(&finch).await, CHECK)?;
    let expected = [
        PastSuspension {
            ended: Some((ended.by.clone(), UnixMillis::new(9))),
            suspension: ended,
        },
        PastSuspension {
            suspension: again,
            ended: None,
        },
    ];
    ensure(all == expected, CHECK, &all)?;
    let others = must(store.suspensions(&id("heron")?).await, CHECK)?;
    ensure(others.is_empty(), CHECK, &others)?;

    must(store.remove_project(&finch).await, CHECK)?;
    let freed = stored(store, "finch-item").await?;
    ensure(
        freed.item.suspended.is_none() && freed.item.links.project.is_none(),
        CHECK,
        &freed,
    )
}
