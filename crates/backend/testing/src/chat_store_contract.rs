use plumage_backend_app::{ChatStore, ChatWriteError};
use plumage_kernel::{
    ChatMessage, PlumeName, Project, ProjectId, Prose, QuestionId, Title, UnixMillis, Work, WorkId,
    WorkState,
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

pub async fn reads_chats_from_before_projects<S: ChatStore>(store: &S) -> Result<(), Breach> {
    let check = "turns design threads into projects with one piece of work each";
    let projects = must(store.projects().await, check)?;
    let ids: Vec<&str> = projects.iter().map(|project| project.id.as_str()).collect();
    ensure(ids == ["old-closed", "old-open"], check, &ids)?;
    ensure(
        projects
            .iter()
            .map(|project| project.created_at.get())
            .collect::<Vec<_>>()
            == [3, 4],
        check,
        &projects,
    )?;
    ensure(
        projects
            .iter()
            .all(|project| project.title.as_str() == "Old thread"),
        check,
        &projects,
    )?;

    let open = must(store.project_work(&project_id("old-open")?).await, check)?;
    let closed = must(store.project_work(&project_id("old-closed")?).await, check)?;
    let states = [
        open.iter()
            .map(|work| (work.id.as_str(), work.state))
            .collect::<Vec<_>>(),
        closed
            .iter()
            .map(|work| (work.id.as_str(), work.state))
            .collect::<Vec<_>>(),
    ];
    ensure(
        states
            == [
                vec![("old-open", WorkState::Open)],
                vec![("old-closed", WorkState::Done)],
            ],
        check,
        &states,
    )?;
    ensure(
        open.iter()
            .chain(&closed)
            .all(|work| work.label.as_str() == "Old thread" && work.waiting.is_none()),
        check,
        (&open, &closed),
    )?;

    let messages = must(
        store.chat_messages(&project_id("old-open")?, None).await,
        check,
    )?;
    ensure(
        messages
            == vec![
                said("old-open", 5, "first words")?,
                said("old-open", 6, "reply")?,
            ],
        check,
        &messages,
    )
}

pub async fn run<S: ChatStore>(store: &S) -> Result<(), Breach> {
    keeps_projects_apart(store).await?;
    keeps_work_in_the_order_it_was_added(store).await?;
    files_messages_under_work(store).await?;
    removes_work_with_its_messages(store).await?;
    removes_a_project_with_all_of_it(store).await
}
