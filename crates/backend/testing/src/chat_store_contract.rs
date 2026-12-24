use plumage_backend_app::{ChatStore, ChatWriteError};
use plumage_kernel::{
    Awaited, ChatMessage, PlumeName, Project, ProjectId, Prose, QuestionId, ReplyHold, Title,
    UnixMillis, Work, WorkId, WorkState,
};

pub use crate::item_store_contract::Breach;
use crate::item_store_contract::{ensure, must};

fn valid<T, E: std::fmt::Debug>(result: Result<T, E>) -> Result<T, Breach> {
    must(result, "fixture values are valid")
}

fn project_id(raw: &str) -> Result<ProjectId, Breach> {
    valid(ProjectId::parse(raw))
}

fn work_id(raw: &str) -> Result<WorkId, Breach> {
    valid(WorkId::parse(raw))
}

fn project(raw: &str, at: i64) -> Result<Project, Breach> {
    Ok(Project {
        id: project_id(raw)?,
        title: valid(Title::parse("Plumage, the whole of it"))?,
        created_at: UnixMillis::new(at),
    })
}

fn work(project: &str, raw: &str) -> Result<Work, Breach> {
    Ok(Work {
        id: work_id(raw)?,
        project: project_id(project)?,
        label: valid(Title::parse("Chat storage"))?,
        state: WorkState::Open,
        waiting: None,
        archived: false,
        awaited: None,
    })
}

fn said(work: &str, at: i64, text: &str) -> Result<ChatMessage, Breach> {
    Ok(ChatMessage {
        work: work_id(work)?,
        by: valid(PlumeName::parse("heron"))?,
        at: UnixMillis::new(at),
        text: valid(Prose::parse(text))?,
    })
}

fn texts(messages: &[ChatMessage]) -> Vec<&str> {
    messages
        .iter()
        .map(|message| message.text.as_str())
        .collect()
}

async fn keeps_projects_apart<S: ChatStore>(store: &S) -> Result<(), Breach> {
    let check = "lists projects by id, and refuses one it has";
    let none = must(store.projects().await, check)?;
    ensure(none.is_empty(), check, &none)?;

    let zeta = project("zeta", 5)?;
    let alpha = project("alpha", 6)?;
    must(store.add_project(&zeta).await, check)?;
    must(store.add_project(&alpha).await, check)?;
    let listed = must(store.projects().await, check)?;
    ensure(listed == vec![alpha.clone(), zeta], check, &listed)?;

    let again = store.add_project(&alpha).await;
    ensure(
        matches!(again, Err(ChatWriteError::AlreadyExists)),
        check,
        &again,
    )?;
    must(store.remove_project(&project_id("alpha")?).await, check)?;
    must(store.remove_project(&project_id("zeta")?).await, check)
}

async fn keeps_work_in_the_order_it_was_added<S: ChatStore>(store: &S) -> Result<(), Breach> {
    let check = "keeps work of a project in the order it was added, and replaces it";
    must(store.add_project(&project("plumage", 1)?).await, check)?;
    must(store.add_project(&project("other", 2)?).await, check)?;

    let second = work("plumage", "second")?;
    let first = work("plumage", "first")?;
    must(store.add_work(&second).await, check)?;
    must(store.add_work(&first).await, check)?;
    must(store.add_work(&work("other", "second")?).await, check)?;
    let found = must(store.project_work(&project_id("plumage")?).await, check)?;
    ensure(found == vec![second.clone(), first.clone()], check, &found)?;

    let again = store.add_work(&second).await;
    ensure(
        matches!(again, Err(ChatWriteError::AlreadyExists)),
        check,
        &again,
    )?;
    let lost = store.add_work(&work("missing", "third")?).await;
    ensure(
        matches!(lost, Err(ChatWriteError::UnknownProject)),
        check,
        &lost,
    )?;

    let waiting = Work {
        state: WorkState::Done,
        waiting: Some(valid(QuestionId::parse("q-1"))?),
        ..second
    };
    must(store.replace_work(&waiting).await, check)?;
    let found = must(store.project_work(&project_id("plumage")?).await, check)?;
    ensure(found == vec![waiting, first], check, &found)?;

    let unknown = store.replace_work(&work("plumage", "third")?).await;
    ensure(
        matches!(unknown, Err(ChatWriteError::UnknownWork)),
        check,
        &unknown,
    )?;
    let nothing = must(store.project_work(&project_id("missing")?).await, check)?;
    ensure(nothing.is_empty(), check, &nothing)
}

async fn files_messages_under_work<S: ChatStore>(store: &S) -> Result<(), Breach> {
    let check = "files messages under work and reads them oldest first, whole or by work";
    let plumage = project_id("plumage")?;
    must(
        store
            .file_message(&plumage, &said("second", 3, "one")?)
            .await,
        check,
    )?;
    must(
        store
            .file_message(&plumage, &said("first", 4, "two")?)
            .await,
        check,
    )?;
    must(
        store
            .file_message(&plumage, &said("second", 5, "three")?)
            .await,
        check,
    )?;
    must(
        store
            .file_message(&project_id("other")?, &said("second", 6, "elsewhere")?)
            .await,
        check,
    )?;

    let all = must(store.chat_messages(&plumage, None).await, check)?;
    ensure(texts(&all) == ["one", "two", "three"], check, &all)?;
    let only = must(
        store
            .chat_messages(&plumage, Some(&work_id("second")?))
            .await,
        check,
    )?;
    ensure(
        only == vec![said("second", 3, "one")?, said("second", 5, "three")?],
        check,
        &only,
    )?;

    let lost = store.file_message(&plumage, &said("third", 7, "x")?).await;
    ensure(
        matches!(lost, Err(ChatWriteError::UnknownWork)),
        check,
        &lost,
    )
}

async fn archives_work_and_brings_it_back<S: ChatStore>(store: &S) -> Result<(), Breach> {
    let check = "archives work all or none, keeps its messages and brings it back";
    let plumage = project_id("plumage")?;
    let both = [work_id("first")?, work_id("second")?];
    let before = must(store.project_work(&plumage).await, check)?;
    let messages = must(store.chat_messages(&plumage, None).await, check)?;

    let lost = store
        .set_archived(&plumage, &[work_id("first")?, work_id("third")?], true)
        .await;
    ensure(
        matches!(lost, Err(ChatWriteError::UnknownWork)),
        check,
        &lost,
    )?;
    let unchanged = must(store.project_work(&plumage).await, check)?;
    ensure(unchanged == before, check, &unchanged)?;

    must(store.set_archived(&plumage, &both, true).await, check)?;
    let away = must(store.project_work(&plumage).await, check)?;
    ensure(away.iter().all(|work| work.archived), check, &away)?;
    let kept = must(store.chat_messages(&plumage, None).await, check)?;
    ensure(kept == messages, check, &kept)?;
    let other = must(store.project_work(&project_id("other")?).await, check)?;
    ensure(other == vec![work("other", "second")?], check, &other)?;

    let replaced = Work {
        label: valid(Title::parse("Chat storage again"))?,
        ..work("plumage", "first")?
    };
    must(store.replace_work(&replaced).await, check)?;
    let still = must(store.project_work(&plumage).await, check)?;
    ensure(still.iter().all(|work| work.archived), check, &still)?;

    must(store.set_archived(&plumage, &both, false).await, check)?;
    let back = must(store.project_work(&plumage).await, check)?;
    ensure(back.iter().all(|work| !work.archived), check, &back)?;
    must(
        store
            .replace_work(&Work {
                label: valid(Title::parse("Chat storage"))?,
                ..work("plumage", "first")?
            })
            .await,
        check,
    )
}

async fn removes_work_with_its_messages<S: ChatStore>(store: &S) -> Result<(), Breach> {
    let check = "removes a piece of work with its messages and nothing else";
    let plumage = project_id("plumage")?;
    must(
        store.remove_work(&plumage, &work_id("second")?).await,
        check,
    )?;

    let found = must(store.project_work(&plumage).await, check)?;
    ensure(found == vec![work("plumage", "first")?], check, &found)?;
    let all = must(store.chat_messages(&plumage, None).await, check)?;
    ensure(texts(&all) == ["two"], check, &all)?;
    let other = must(store.project_work(&project_id("other")?).await, check)?;
    ensure(other == vec![work("other", "second")?], check, &other)?;

    let again = store.remove_work(&plumage, &work_id("second")?).await;
    ensure(
        matches!(again, Err(ChatWriteError::UnknownWork)),
        check,
        &again,
    )
}

async fn removes_a_project_with_all_of_it<S: ChatStore>(store: &S) -> Result<(), Breach> {
    let check = "removes a project with its work and messages and nothing else";
    let plumage = project_id("plumage")?;
    must(store.remove_project(&plumage).await, check)?;

    let found = must(store.projects().await, check)?;
    ensure(found == vec![project("other", 2)?], check, &found)?;
    let work = must(store.project_work(&plumage).await, check)?;
    ensure(work.is_empty(), check, &work)?;
    let messages = must(store.chat_messages(&plumage, None).await, check)?;
    ensure(messages.is_empty(), check, &messages)?;
    let other = must(
        store.chat_messages(&project_id("other")?, None).await,
        check,
    )?;
    ensure(texts(&other) == ["elsewhere"], check, &other)?;

    let again = store.remove_project(&plumage).await;
    ensure(
        matches!(again, Err(ChatWriteError::UnknownProject)),
        check,
        &again,
    )?;
    must(store.remove_project(&project_id("other")?).await, check)
}

async fn swaps_the_designer_wait_only_from_what_it_was<S: ChatStore>(
    store: &S,
) -> Result<(), Breach> {
    let check = "swaps what work waits for the designer only if it is as expected";
    let plumage = project_id("plumage")?;
    let id = work_id("first")?;
    must(store.add_project(&project("plumage", 1)?).await, check)?;
    must(store.add_work(&work("plumage", "first")?).await, check)?;

    let asked = Awaited {
        asked_at: UnixMillis::new(7),
        hold: None,
    };
    let held = Awaited {
        asked_at: UnixMillis::new(7),
        hold: Some(ReplyHold {
            by: valid(PlumeName::parse("wren"))?,
            since: UnixMillis::new(9),
            until: UnixMillis::new(19),
        }),
    };
    must(
        store.swap_awaited(&plumage, &id, None, Some(&asked)).await,
        check,
    )?;
    let stale = store.swap_awaited(&plumage, &id, None, Some(&held)).await;
    ensure(matches!(stale, Err(ChatWriteError::Changed)), check, &stale)?;
    must(
        store
            .swap_awaited(&plumage, &id, Some(&asked), Some(&held))
            .await,
        check,
    )?;
    let found = must(store.project_work(&plumage).await, check)?;
    ensure(
        found.first().and_then(|stored| stored.awaited.as_ref()) == Some(&held),
        check,
        &found,
    )?;

    let mut renamed = work("plumage", "first")?;
    renamed.label = valid(Title::parse("Renamed"))?;
    must(store.replace_work(&renamed).await, check)?;
    let found = must(store.project_work(&plumage).await, check)?;
    ensure(
        found.first().and_then(|stored| stored.awaited.as_ref()) == Some(&held),
        check,
        &found,
    )?;

    let wrong = store.swap_awaited(&plumage, &id, Some(&asked), None).await;
    ensure(matches!(wrong, Err(ChatWriteError::Changed)), check, &wrong)?;
    must(
        store.swap_awaited(&plumage, &id, Some(&held), None).await,
        check,
    )?;
    let found = must(store.project_work(&plumage).await, check)?;
    ensure(
        found.first().is_some_and(|stored| stored.awaited.is_none()),
        check,
        &found,
    )?;

    let unknown = store
        .swap_awaited(&plumage, &work_id("second")?, None, None)
        .await;
    ensure(
        matches!(unknown, Err(ChatWriteError::UnknownWork)),
        check,
        &unknown,
    )?;

    let mut waiting = work("plumage", "second")?;
    waiting.awaited = Some(held);
    must(store.add_work(&waiting).await, check)?;
    let found = must(store.project_work(&plumage).await, check)?;
    ensure(found.get(1) == Some(&waiting), check, &found)?;
    must(store.remove_project(&plumage).await, check)
}

async fn refiles_unfiled_work_under_its_work<S: ChatStore>(store: &S) -> Result<(), Breach> {
    let check = "files an unfiled message under new or open work, and drops the unfiled work";
    must(store.add_project(&project("plumage", 1)?).await, check)?;
    let plumage = project_id("plumage")?;
    let asked = Awaited {
        asked_at: UnixMillis::new(40),
        hold: Some(ReplyHold {
            by: valid(PlumeName::parse("wren"))?,
            since: UnixMillis::new(41),
            until: UnixMillis::new(90),
        }),
    };
    must(store.add_work(&work("plumage", "store")?).await, check)?;
    let mut loose = work("plumage", "unfiled-40")?;
    loose.awaited = Some(asked.clone());
    must(store.add_work(&loose).await, check)?;
    must(
        store
            .file_message(&plumage, &said("store", 30, "before")?)
            .await,
        check,
    )?;
    must(
        store
            .file_message(&plumage, &said("unfiled-40", 40, "new idea")?)
            .await,
        check,
    )?;

    let mut named = work("plumage", "new-idea")?;
    named.awaited = Some(asked.clone());
    must(
        store.refile_work(&plumage, &loose.id, &named, None).await,
        check,
    )?;
    let found = must(store.project_work(&plumage).await, check)?;
    let ids: Vec<&str> = found.iter().map(|stored| stored.id.as_str()).collect();
    ensure(ids == ["store", "new-idea"], check, &ids)?;
    ensure(found.get(1) == Some(&named), check, &found)?;
    let moved = must(store.chat_messages(&plumage, Some(&named.id)).await, check)?;
    ensure(texts(&moved) == ["new idea"], check, &moved)?;

    let mut again = work("plumage", "unfiled-50")?;
    again.awaited = Some(asked.clone());
    must(store.add_work(&again).await, check)?;
    must(
        store
            .file_message(&plumage, &said("unfiled-50", 50, "about the store")?)
            .await,
        check,
    )?;
    let mut store_work = work("plumage", "store")?;
    store_work.awaited = Some(asked.clone());
    let stale = store
        .refile_work(&plumage, &again.id, &store_work, Some(&asked))
        .await;
    ensure(matches!(stale, Err(ChatWriteError::Changed)), check, &stale)?;
    let kept = must(store.chat_messages(&plumage, Some(&again.id)).await, check)?;
    ensure(texts(&kept) == ["about the store"], check, &kept)?;
    must(
        store
            .refile_work(&plumage, &again.id, &store_work, None)
            .await,
        check,
    )?;
    let found = must(store.project_work(&plumage).await, check)?;
    ensure(
        found.first() == Some(&store_work) && found.len() == 2,
        check,
        &found,
    )?;
    let all = must(store.chat_messages(&plumage, None).await, check)?;
    ensure(
        texts(&all) == ["before", "new idea", "about the store"],
        check,
        &all,
    )?;
    let filed = must(
        store.chat_messages(&plumage, Some(&store_work.id)).await,
        check,
    )?;
    ensure(
        texts(&filed) == ["before", "about the store"],
        check,
        &filed,
    )?;

    let gone = store
        .refile_work(&plumage, &again.id, &store_work, None)
        .await;
    ensure(
        matches!(gone, Err(ChatWriteError::UnknownWork)),
        check,
        &gone,
    )?;
    must(store.remove_project(&plumage).await, check)
}

pub async fn starts_chats_empty<S: ChatStore>(store: &S) -> Result<(), Breach> {
    let check = "takes no design thread for a project";
    let projects = must(store.projects().await, check)?;
    ensure(projects.is_empty(), check, &projects)?;
    let work = must(store.project_work(&project_id("old-open")?).await, check)?;
    ensure(work.is_empty(), check, &work)?;
    let messages = must(
        store.chat_messages(&project_id("old-open")?, None).await,
        check,
    )?;
    ensure(messages.is_empty(), check, &messages)
}

pub async fn run<S: ChatStore>(store: &S) -> Result<(), Breach> {
    keeps_projects_apart(store).await?;
    keeps_work_in_the_order_it_was_added(store).await?;
    files_messages_under_work(store).await?;
    archives_work_and_brings_it_back(store).await?;
    removes_work_with_its_messages(store).await?;
    removes_a_project_with_all_of_it(store).await?;
    swaps_the_designer_wait_only_from_what_it_was(store).await?;
    refiles_unfiled_work_under_its_work(store).await
}
