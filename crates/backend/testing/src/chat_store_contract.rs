use std::collections::BTreeSet;

use plumage_backend_app::{ChatStore, ChatWriteError, IdeasWrite, ItemStore};
use plumage_backend_domain::Task;
use plumage_kernel::{
    Awaited, ChatImage, ChatMessage, ChatProposal, CheckCommand, Decision, DecisionId, Design,
    DesignPreview, DraftItem, Gate, GateChange, GateKind, GateRecord, Handled, ItemName, Line,
    MergeGates, Micros, Outcome, PlumeName, Preview, PreviewFailure, Previewed, Project, ProjectId,
    Prose, QuestionId, Recorded, ReplyHold, RepoName, Ruling, SentItem, SignOff, Title,
    ToldBuilder, UnixMillis, Work, WorkId, WorkIdeas, WorkState,
};

pub use crate::item_store_contract::Breach;
use crate::item_store_contract::{ensure, item, must};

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
        suspended: None,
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
        images: Vec::new(),
        told: None,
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

async fn keeps_what_the_builder_was_told<S: ChatStore>(store: &S) -> Result<(), Breach> {
    let check = "keeps what a settling answer told the builder, and nothing on other messages";
    let plumage = project_id("told")?;
    must(store.add_project(&project("told", 1)?).await, check)?;
    must(store.add_work(&work("told", "tickets")?).await, check)?;
    let settled = ChatMessage {
        told: Some(ToldBuilder {
            decided: valid(Line::parse("Both kinds of ticket give a reason"))?,
            told: valid(Prose::parse(
                "Both give a reason, because one sat silent for days.",
            ))?,
        }),
        ..said("tickets", 2, "wren is carrying on.")?
    };
    must(
        store
            .file_message(&plumage, &said("tickets", 1, "Yes, both.")?)
            .await,
        check,
    )?;
    must(store.file_message(&plumage, &settled).await, check)?;

    let kept = must(store.chat_messages(&plumage, None).await, check)?;
    ensure(
        kept.first().is_some_and(|plain| plain.told.is_none()) && kept.get(1) == Some(&settled),
        check,
        &kept,
    )?;
    must(store.remove_project(&plumage).await, check)
}

async fn keeps_pictures_with_their_message<S: ChatStore>(store: &S) -> Result<(), Breach> {
    let check = "keeps the pictures of a message in order and drops them with it";
    let plumage = project_id("pictures")?;
    must(store.add_project(&project("pictures", 1)?).await, check)?;
    must(store.add_work(&work("pictures", "shots")?).await, check)?;
    must(store.add_work(&work("pictures", "other")?).await, check)?;
    let png = b"\x89PNG\r\n\x1a\n one".to_vec();
    let gif = b"GIF89a two".to_vec();
    let pictures = vec![
        valid(ChatImage::parse("first.png", png))?,
        valid(ChatImage::parse("second.gif", gif))?,
    ];
    let with = ChatMessage {
        images: pictures,
        ..said("shots", 2, "look")?
    };
    must(
        store
            .file_message(&plumage, &said("other", 1, "plain")?)
            .await,
        check,
    )?;
    must(store.file_message(&plumage, &with).await, check)?;

    let whole = must(store.chat_messages(&plumage, None).await, check)?;
    ensure(
        whole.first().is_some_and(|plain| plain.images.is_empty()) && whole.get(1) == Some(&with),
        check,
        &whole,
    )?;
    let only = must(
        store
            .chat_messages(&plumage, Some(&work_id("shots")?))
            .await,
        check,
    )?;
    ensure(only == vec![with.clone()], check, &only)?;
    let elsewhere = must(
        store
            .chat_messages(&plumage, Some(&work_id("other")?))
            .await,
        check,
    )?;
    ensure(
        elsewhere.iter().all(|m| m.images.is_empty()),
        check,
        &elsewhere,
    )?;

    must(store.remove_work(&plumage, &work_id("shots")?).await, check)?;
    must(store.add_work(&work("pictures", "shots")?).await, check)?;
    let gone = must(store.chat_messages(&plumage, None).await, check)?;
    ensure(gone.iter().all(|m| m.images.is_empty()), check, &gone)?;
    must(store.remove_project(&plumage).await, check)
}

async fn keeps_every_version_of_a_design<S: ChatStore>(store: &S) -> Result<(), Breach> {
    let check =
        "keeps each version of a design unchanged, per project, and drops them with the project";
    let sketchy = project_id("sketchy")?;
    must(store.add_project(&project("sketchy", 1)?).await, check)?;
    must(store.add_project(&project("clean", 1)?).await, check)?;
    must(store.add_work(&work("sketchy", "draw")?).await, check)?;
    let login = valid(Line::parse("login"))?;
    let page = |html: &str| valid(Design::parse(&login, html));
    let (one, two) = (page("<p>one</p>")?, page("<p>two</p>")?);
    let other = valid(Design::parse(&valid(Line::parse("home"))?, "<p>home</p>"))?;

    let first = must(
        store
            .file_designed_message(&sketchy, &said("draw", 2, "a")?, &[one.clone(), other])
            .await,
        check,
    )?;
    let second = must(
        store
            .file_designed_message(&sketchy, &said("draw", 3, "b")?, std::slice::from_ref(&two))
            .await,
        check,
    )?;
    ensure(
        first.iter().map(|made| made.version).collect::<Vec<_>>() == [1, 1]
            && second.iter().map(|made| made.version).collect::<Vec<_>>() == [2],
        check,
        (&first, &second),
    )?;

    let latest = must(store.design(&sketchy, &login, None).await, check)?;
    ensure(
        latest
            .as_ref()
            .map(|kept| (kept.version.version, kept.html.as_str()))
            == Some((2, "<p>two</p>")),
        check,
        &latest,
    )?;
    let earlier = must(store.design(&sketchy, &login, Some(1)).await, check)?;
    ensure(
        earlier.as_ref().map(|kept| kept.html.as_str()) == Some("<p>one</p>"),
        check,
        &earlier,
    )?;
    let missing = must(store.design(&sketchy, &login, Some(3)).await, check)?;
    ensure(missing.is_none(), check, &missing)?;
    let listed = must(store.designs(&sketchy).await, check)?;
    let names: Vec<_> = listed
        .iter()
        .map(|made| (made.name.as_str(), made.version))
        .collect();
    ensure(
        names == [("home", 1), ("login", 1), ("login", 2)]
            && listed.iter().all(|made| made.by.as_str() == "heron"),
        check,
        &listed,
    )?;
    let elsewhere = must(store.designs(&project_id("clean")?).await, check)?;
    ensure(elsewhere.is_empty(), check, &elsewhere)?;

    let lost = store
        .file_designed_message(&sketchy, &said("nowhere", 4, "c")?, &[one])
        .await;
    ensure(
        matches!(lost, Err(ChatWriteError::UnknownWork)),
        check,
        &lost,
    )?;
    let still = must(store.designs(&sketchy).await, check)?;
    ensure(still.len() == 3, check, &still)?;

    must(store.remove_project(&sketchy).await, check)?;
    let gone = must(store.designs(&sketchy).await, check)?;
    ensure(gone.is_empty(), check, &gone)?;
    must(store.remove_project(&project_id("clean")?).await, check)
}

async fn keeps_the_gates_of_a_project_with_each_change<S: ChatStore>(
    store: &S,
) -> Result<(), Breach> {
    let check = "starts a project with the standard gates, keeps changed gates and who changed them, refuses a change made on stale gates, and drops them with the project";
    let gated = project_id("gated")?;
    let other = project_id("ungated")?;
    ensure(
        must(store.merge_gates(&gated).await, check)?.is_none(),
        check,
        "gates of a project that is not there",
    )?;
    must(store.add_project(&project("gated", 1)?).await, check)?;
    must(store.add_project(&project("ungated", 1)?).await, check)?;
    let standard = MergeGates::standard();
    let start = must(store.merge_gates(&gated).await, check)?;
    ensure(start.as_ref() == Some(&standard), check, &start)?;

    let without = valid(standard.changed(GateChange::Remove(GateKind::DesignSignOff)))?;
    let record = GateRecord::of(
        &GateChange::Remove(GateKind::DesignSignOff),
        valid(PlumeName::parse("sam"))?,
        UnixMillis::new(9),
    );
    must(
        store
            .change_merge_gates(&gated, &standard, &without, &record)
            .await,
        check,
    )?;
    let kept = must(store.merge_gates(&gated).await, check)?;
    ensure(kept.as_ref() == Some(&without), check, &kept)?;
    let untouched = must(store.merge_gates(&other).await, check)?;
    ensure(untouched.as_ref() == Some(&standard), check, &untouched)?;
    let changes = must(store.merge_gate_changes(&gated).await, check)?;
    ensure(changes == vec![record.clone()], check, &changes)?;

    let added = GateChange::Add {
        gate: Gate::RunCommand(valid(CheckCommand::parse("just test: all"))?),
        place: Some(4),
    };
    let with_command = valid(without.changed(added.clone()))?;
    let with_limit = valid(with_command.changed(GateChange::Add {
        gate: Gate::CostLimit(Micros(2_500_000)),
        place: None,
    }))?;
    let added_record = GateRecord::of(&added, valid(PlumeName::parse("sam"))?, UnixMillis::new(10));
    must(
        store
            .change_merge_gates(&gated, &without, &with_limit, &added_record)
            .await,
        check,
    )?;
    let kept_with_settings = must(store.merge_gates(&gated).await, check)?;
    ensure(
        kept_with_settings.as_ref() == Some(&with_limit),
        check,
        &kept_with_settings,
    )?;
    must(
        store
            .change_merge_gates(&gated, &with_limit, &without, &record)
            .await,
        check,
    )?;

    let stale = store
        .change_merge_gates(&gated, &standard, &standard, &record)
        .await;
    ensure(matches!(stale, Err(ChatWriteError::Changed)), check, &stale)?;
    let missing = store
        .change_merge_gates(&project_id("nowhere")?, &standard, &without, &record)
        .await;
    ensure(
        matches!(missing, Err(ChatWriteError::UnknownProject)),
        check,
        &missing,
    )?;
    must(store.remove_project(&gated).await, check)?;
    let gone = must(store.merge_gate_changes(&gated).await, check)?;
    ensure(gone.is_empty(), check, &gone)?;
    must(store.remove_project(&other).await, check)
}

async fn keeps_one_sign_off_for_each_design<S: ChatStore>(store: &S) -> Result<(), Breach> {
    let check = "keeps the sign-off of a design version, replaces it, refuses a missing version, and drops it with the project";
    let signed = project_id("signed")?;
    must(store.add_project(&project("signed", 1)?).await, check)?;
    must(store.add_work(&work("signed", "draw")?).await, check)?;
    let login = valid(Line::parse("login"))?;
    let page = valid(Design::parse(&login, "<p>one</p>"))?;
    must(
        store
            .file_designed_message(&signed, &said("draw", 2, "a")?, &[page.clone(), page])
            .await,
        check,
    )?;
    let none = must(store.sign_offs(&signed).await, check)?;
    ensure(none.is_empty(), check, &none)?;

    let first = SignOff {
        name: login.clone(),
        version: 1,
        by: valid(PlumeName::parse("sam"))?,
        at: UnixMillis::new(5),
    };
    must(store.sign_off(&signed, &first).await, check)?;
    let listed = must(store.sign_offs(&signed).await, check)?;
    ensure(listed == [first.clone()], check, &listed)?;

    let second = SignOff {
        version: 2,
        at: UnixMillis::new(6),
        ..first.clone()
    };
    must(store.sign_off(&signed, &second).await, check)?;
    let replaced = must(store.sign_offs(&signed).await, check)?;
    ensure(replaced == [second.clone()], check, &replaced)?;

    let lost = store
        .sign_off(
            &signed,
            &SignOff {
                version: 3,
                ..first
            },
        )
        .await;
    ensure(
        matches!(lost, Err(ChatWriteError::UnknownWork)),
        check,
        &lost,
    )?;

    must(store.remove_project(&signed).await, check)?;
    let gone = must(store.sign_offs(&signed).await, check)?;
    ensure(gone.is_empty(), check, &gone)
}

async fn keeps_a_preview_for_each_version_of_a_design<S: ChatStore>(
    store: &S,
) -> Result<(), Breach> {
    let check = "keeps the picture or the failure of a design version, replaces it, and drops it with the project";
    let drawn = project_id("drawn")?;
    must(store.add_project(&project("drawn", 1)?).await, check)?;
    must(store.add_work(&work("drawn", "draw")?).await, check)?;
    let login = valid(Line::parse("login"))?;
    let page = valid(Design::parse(&login, "<p>one</p>"))?;
    must(
        store
            .file_designed_message(&drawn, &said("draw", 2, "a")?, &[page.clone(), page])
            .await,
        check,
    )?;
    let none = must(store.previewed(&drawn).await, check)?;
    ensure(none.is_empty(), check, &none)?;

    let mut bytes = b"\x89PNG\r\n\x1a\n".to_vec();
    bytes.extend_from_slice(&[7, 8, 9]);
    let picture = DesignPreview {
        name: login.clone(),
        version: 1,
        preview: Preview::Picture(valid(ChatImage::parse("login", bytes))?),
    };
    let failure = DesignPreview {
        name: login.clone(),
        version: 2,
        preview: Preview::Failed(PreviewFailure::new(&drawn, &login, 2, "no browser")),
    };
    must(store.keep_preview(&drawn, &picture).await, check)?;
    must(store.keep_preview(&drawn, &failure).await, check)?;
    let listed = must(store.previewed(&drawn).await, check)?;
    ensure(
        listed
            == [
                Previewed {
                    name: login.clone(),
                    version: 1,
                },
                Previewed {
                    name: login.clone(),
                    version: 2,
                },
            ],
        check,
        &listed,
    )?;
    let first = must(store.preview(&drawn, &login, 1).await, check)?;
    ensure(first.as_ref() == Some(&picture), check, &first)?;
    let second = must(store.preview(&drawn, &login, 2).await, check)?;
    ensure(second.as_ref() == Some(&failure), check, &second)?;

    let redrawn = DesignPreview {
        name: login.clone(),
        version: 2,
        preview: picture.preview.clone(),
    };
    must(store.keep_preview(&drawn, &redrawn).await, check)?;
    let replaced = must(store.preview(&drawn, &login, 2).await, check)?;
    ensure(replaced.as_ref() == Some(&redrawn), check, &replaced)?;
    let kept = must(store.previewed(&drawn).await, check)?;
    ensure(kept.len() == 2, check, &kept)?;

    let lost = store
        .keep_preview(
            &drawn,
            &DesignPreview {
                version: 3,
                ..picture.clone()
            },
        )
        .await;
    ensure(
        matches!(lost, Err(ChatWriteError::UnknownWork)),
        check,
        &lost,
    )?;
    let missing = must(store.preview(&drawn, &login, 3).await, check)?;
    ensure(missing.is_none(), check, &missing)?;

    must(store.remove_project(&drawn).await, check)?;
    let gone = must(store.previewed(&drawn).await, check)?;
    ensure(gone.is_empty(), check, &gone)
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
    must(store.refile_work(&plumage, &loose.id, &named).await, check)?;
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
    let taken = store.refile_work(&plumage, &again.id, &store_work).await;
    ensure(matches!(taken, Err(ChatWriteError::Changed)), check, &taken)?;
    let kept = must(store.chat_messages(&plumage, Some(&again.id)).await, check)?;
    ensure(texts(&kept) == ["about the store"], check, &kept)?;
    let untouched = must(
        store.chat_messages(&plumage, Some(&store_work.id)).await,
        check,
    )?;
    ensure(texts(&untouched) == ["before"], check, &untouched)?;

    let gone = store.refile_work(&plumage, &loose.id, &named).await;
    ensure(
        matches!(gone, Err(ChatWriteError::UnknownWork)),
        check,
        &gone,
    )?;
    must(store.remove_project(&plumage).await, check)
}

fn proposal_of(ideas: &WorkIdeas, ruled: bool, names: &[&str]) -> Result<ChatProposal, Breach> {
    let decision = ideas.next_decision();
    let drafts = names
        .iter()
        .map(|raw| {
            Ok(DraftItem {
                name: valid(ItemName::parse(raw))?,
                title: valid(Title::parse("Keep proposals"))?,
                decision: decision.clone(),
                tags: BTreeSet::new(),
                outcome: valid(Outcome::parse("Proposals survive a restart."))?,
                why: None,
                repo: Some(valid(RepoName::parse("plumage"))?),
                checks: Vec::new(),
                paths: Vec::new(),
                out_of_scope: Vec::new(),
                judge: vec![valid(Line::parse("Images show in the chat"))?],
                reads: BTreeSet::new(),
                needs: BTreeSet::new(),
                issues: BTreeSet::new(),
                priority: false,
            })
        })
        .collect::<Result<Vec<_>, Breach>>()?;
    Ok(ChatProposal {
        id: ideas.next_proposal(),
        by: valid(PlumeName::parse("wren"))?,
        at: UnixMillis::new(3),
        ruling: if ruled {
            Some(Ruling {
                decided: valid(Line::parse("Keep them in the work"))?,
                why: valid(Prose::parse("The chat is where they are agreed."))?,
                considered: vec![valid(Line::parse("Separate pages"))?],
            })
        } else {
            None
        },
        drafts,
        handled: None,
    })
}

fn handled(accepted: bool, at: i64) -> Result<Handled, Breach> {
    Ok(Handled {
        by: valid(PlumeName::parse("ethan"))?,
        at: UnixMillis::new(at),
        accepted,
    })
}

async fn proposes_in_the_order_it_expects<S: ChatStore>(
    store: &S,
) -> Result<(WorkIdeas, ChatProposal, ChatProposal), Breach> {
    let check = "keeps proposals in the order made, and refuses one out of turn";
    let plumage = project_id("plumage")?;
    let ideas_work = work_id("ideas")?;
    must(store.add_project(&project("plumage", 1)?).await, check)?;
    must(store.add_work(&work("plumage", "ideas")?).await, check)?;
    must(store.add_work(&work("plumage", "other")?).await, check)?;

    let none = must(store.work_ideas(&plumage).await, check)?;
    ensure(none.is_empty(), check, &none)?;

    let mut ideas = WorkIdeas::none(&ideas_work);
    let first = proposal_of(&ideas, true, &["keep-one", "keep-two"])?;
    let propose = IdeasWrite::Propose(first.clone());
    must(
        store
            .write_ideas(&plumage, &ideas_work, &propose, &[])
            .await,
        check,
    )?;
    let again = store
        .write_ideas(&plumage, &ideas_work, &propose, &[])
        .await;
    ensure(matches!(again, Err(ChatWriteError::Changed)), check, &again)?;
    let lost = store
        .write_ideas(&plumage, &work_id("missing")?, &propose, &[])
        .await;
    ensure(
        matches!(lost, Err(ChatWriteError::UnknownWork)),
        check,
        &lost,
    )?;
    ideas.proposals.push(first.clone());
    let read = must(store.work_ideas(&plumage).await, check)?;
    ensure(read == vec![ideas.clone()], check, &read)?;

    let second = proposal_of(&ideas, false, &["keep-three"])?;
    must(
        store
            .write_ideas(
                &plumage,
                &ideas_work,
                &IdeasWrite::Propose(second.clone()),
                &[],
            )
            .await,
        check,
    )?;
    ideas.proposals.push(second.clone());
    let read = must(store.work_ideas(&plumage).await, check)?;
    ensure(read == vec![ideas.clone()], check, &read)?;
    Ok((ideas, first, second))
}

async fn takes_or_puts_aside_a_proposal_once_and_drops_it_with_the_work<S: ChatStore>(
    store: &S,
    (ideas, first, second): (WorkIdeas, ChatProposal, ChatProposal),
) -> Result<(), Breach> {
    let check = "takes or puts a proposal aside once, and drops it with the work";
    let plumage = project_id("plumage")?;
    let ideas_work = ideas.work.clone();
    let ruling = must(
        first.ruling.clone().ok_or("the proposal has a ruling"),
        check,
    )?;
    let by = valid(PlumeName::parse("ethan"))?;
    let decision = Decision {
        id: ideas.next_decision(),
        answers: None,
        first: Recorded {
            by: by.clone(),
            at: UnixMillis::new(5),
            ruling,
        },
        edits: Vec::new(),
    };
    let carried = |draft: &DraftItem| SentItem {
        draft: DraftItem {
            decision: decision.id.clone(),
            ..draft.clone()
        },
        by: by.clone(),
        at: UnixMillis::new(5),
    };
    let sent: Vec<SentItem> = first.drafts.iter().rev().map(carried).collect();
    let accept = IdeasWrite::Accept {
        proposal: first.id.clone(),
        decision: Some(decision.clone()),
        sent: sent.clone(),
        handled: handled(true, 5)?,
    };
    must(
        store.write_ideas(&plumage, &ideas_work, &accept, &[]).await,
        check,
    )?;
    let twice = store.write_ideas(&plumage, &ideas_work, &accept, &[]).await;
    ensure(matches!(twice, Err(ChatWriteError::Changed)), check, &twice)?;
    let discard = IdeasWrite::Discard {
        proposal: second.id.clone(),
        handled: handled(false, 6)?,
    };
    must(
        store
            .write_ideas(&plumage, &ideas_work, &discard, &[])
            .await,
        check,
    )?;
    let after = store
        .write_ideas(&plumage, &ideas_work, &discard, &[])
        .await;
    ensure(matches!(after, Err(ChatWriteError::Changed)), check, &after)?;

    let expected = WorkIdeas {
        work: ideas_work.clone(),
        decisions: vec![decision.clone()],
        proposals: vec![
            ChatProposal {
                drafts: first
                    .drafts
                    .iter()
                    .map(|draft| carried(draft).draft)
                    .collect(),
                handled: Some(handled(true, 5)?),
                ..first
            },
            ChatProposal {
                handled: Some(handled(false, 6)?),
                ..second
            },
        ],
        sent,
    };
    let read = must(store.work_ideas(&plumage).await, check)?;
    ensure(read == vec![expected], check, &read)?;

    must(store.remove_work(&plumage, &ideas_work).await, check)?;
    let left = must(store.work_ideas(&plumage).await, check)?;
    ensure(left.is_empty(), check, &left)?;
    must(store.remove_project(&plumage).await, check)
}

async fn settles_one_decision_and_leaves_one_proposal<S: ChatStore>(
    store: &S,
    project: &ProjectId,
    work: &WorkId,
    sent_name: &str,
    open_name: &str,
) -> Result<(), Breach> {
    let check = "gives a piece of work a decision with an item and a proposal not yet handled";
    let first = proposal_of(&WorkIdeas::none(work), true, &[sent_name])?;
    must(
        store
            .write_ideas(project, work, &IdeasWrite::Propose(first.clone()), &[])
            .await,
        check,
    )?;
    let by = valid(PlumeName::parse("ethan"))?;
    let decision = Decision {
        id: DecisionId::of(work, 1),
        answers: None,
        first: Recorded {
            by: by.clone(),
            at: UnixMillis::new(5),
            ruling: must(first.ruling.clone().ok_or("a ruling"), check)?,
        },
        edits: Vec::new(),
    };
    let sent: Vec<SentItem> = first
        .drafts
        .iter()
        .map(|draft| SentItem {
            draft: draft.clone(),
            by: by.clone(),
            at: UnixMillis::new(5),
        })
        .collect();
    let accept = IdeasWrite::Accept {
        proposal: first.id.clone(),
        decision: Some(decision.clone()),
        sent,
        handled: handled(true, 5)?,
    };
    must(store.write_ideas(project, work, &accept, &[]).await, check)?;
    let read = must(store.work_ideas(project).await, check)?;
    let ideas = must(
        read.iter()
            .find(|ideas| &ideas.work == work)
            .ok_or("the work has ideas"),
        check,
    )?;
    let second = proposal_of(ideas, true, &[open_name])?;
    must(
        store
            .write_ideas(project, work, &IdeasWrite::Propose(second), &[])
            .await,
        check,
    )
}

async fn joins_work_into_the_work_that_is_kept<S: ChatStore + ItemStore>(
    store: &S,
) -> Result<(), Breach> {
    let (south_decision, linked) = joins_two_stocked_works(store).await?;
    finds_all_of_it_in_the_kept_work(store, &south_decision, &linked).await
}

async fn joins_two_stocked_works<S: ChatStore + ItemStore>(
    store: &S,
) -> Result<(Recorded, ItemName), Breach> {
    let check = "joins work into other work with all it holds, in time order";
    let plumage = project_id("plumage")?;
    must(store.add_project(&project("plumage", 1)?).await, check)?;
    let north = work_id("north")?;
    let south = work_id("south")?;
    must(store.add_work(&work("plumage", "north")?).await, check)?;
    must(store.add_work(&work("plumage", "south")?).await, check)?;
    for (under, at, text) in [
        ("north", 10, "north first"),
        ("south", 20, "south first"),
        ("north", 30, "north second"),
        ("south", 40, "south second"),
    ] {
        must(
            store.file_message(&plumage, &said(under, at, text)?).await,
            check,
        )?;
    }
    settles_one_decision_and_leaves_one_proposal(
        store,
        &plumage,
        &north,
        "north-sent",
        "north-open",
    )
    .await?;
    settles_one_decision_and_leaves_one_proposal(
        store,
        &plumage,
        &south,
        "south-sent",
        "south-open",
    )
    .await?;
    let before = must(store.work_ideas(&plumage).await, check)?;
    let south_decision = must(
        before
            .iter()
            .find(|ideas| ideas.work == south)
            .and_then(|ideas| ideas.decisions.first())
            .ok_or("south has a decision"),
        check,
    )?
    .first
    .clone();

    let mut carried = item("south-sent", Task::Work, UnixMillis::new(6))?;
    carried.links.decided_in = Some(DecisionId::of(&south, 1));
    must(store.insert(&carried).await, check)?;

    let nowhere = store
        .join_work(&plumage, &south, &work_id("nowhere")?)
        .await;
    ensure(
        matches!(nowhere, Err(ChatWriteError::UnknownWork)),
        check,
        &nowhere,
    )?;
    must(store.join_work(&plumage, &south, &north).await, check)?;
    Ok((south_decision, carried.name))
}

async fn finds_all_of_it_in_the_kept_work<S: ChatStore + ItemStore>(
    store: &S,
    south_decision: &Recorded,
    linked: &ItemName,
) -> Result<(), Breach> {
    let check = "joins work into other work with all it holds, in time order";
    let plumage = project_id("plumage")?;
    let north = work_id("north")?;
    let south = work_id("south")?;
    let found = must(store.project_work(&plumage).await, check)?;
    let ids: Vec<&str> = found.iter().map(|stored| stored.id.as_str()).collect();
    ensure(ids == ["north"], check, &ids)?;
    let moved = must(store.chat_messages(&plumage, Some(&north)).await, check)?;
    ensure(
        texts(&moved) == ["north first", "south first", "north second", "south second"],
        check,
        &moved,
    )?;
    let gone = must(store.chat_messages(&plumage, Some(&south)).await, check)?;
    ensure(gone.is_empty(), check, &gone)?;

    let read = must(store.work_ideas(&plumage).await, check)?;
    ensure(read.len() == 1, check, &read)?;
    let joined = must(read.first().ok_or("the kept work has ideas"), check)?;
    let decisions: Vec<String> = joined
        .decisions
        .iter()
        .map(|it| it.id.to_string())
        .collect();
    ensure(decisions == ["north-d1", "north-d2"], check, &decisions)?;
    let proposals: Vec<String> = joined
        .proposals
        .iter()
        .map(|it| it.id.to_string())
        .collect();
    ensure(
        proposals == ["north-p1", "north-p2", "north-p3", "north-p4"],
        check,
        &proposals,
    )?;
    let handled: Vec<bool> = joined
        .proposals
        .iter()
        .map(|it| it.handled.is_some())
        .collect();
    ensure(handled == [true, false, true, false], check, &handled)?;
    let sent: Vec<(&str, String)> = joined
        .sent
        .iter()
        .map(|it| (it.draft.name.as_str(), it.draft.decision.to_string()))
        .collect();
    ensure(
        sent == [
            ("north-sent", "north-d1".to_owned()),
            ("south-sent", "north-d2".to_owned()),
        ],
        check,
        &sent,
    )?;
    let waiting_drafts: Vec<(&str, String)> = joined
        .proposals
        .iter()
        .skip(2)
        .filter(|it| it.handled.is_none())
        .flat_map(|it| &it.drafts)
        .map(|draft| (draft.name.as_str(), draft.decision.to_string()))
        .collect();
    ensure(
        waiting_drafts == [("south-open", "north-d3".to_owned())],
        check,
        &waiting_drafts,
    )?;
    let kept_decision = must(joined.decisions.get(1).ok_or("a second decision"), check)?;
    ensure(&kept_decision.first == south_decision, check, kept_decision)?;
    let linked = must(store.get(linked).await, check)?;
    let link = linked.and_then(|stored| stored.item.links.decided_in);
    ensure(link == Some(DecisionId::of(&north, 2)), check, &link)?;
    must(store.remove_project(&plumage).await, check)
}

pub async fn run<S: ChatStore + ItemStore>(store: &S) -> Result<(), Breach> {
    keeps_projects_apart(store).await?;
    keeps_work_in_the_order_it_was_added(store).await?;
    files_messages_under_work(store).await?;
    keeps_pictures_with_their_message(store).await?;
    keeps_what_the_builder_was_told(store).await?;
    keeps_every_version_of_a_design(store).await?;
    keeps_a_preview_for_each_version_of_a_design(store).await?;
    keeps_one_sign_off_for_each_design(store).await?;
    keeps_the_gates_of_a_project_with_each_change(store).await?;
    archives_work_and_brings_it_back(store).await?;
    removes_work_with_its_messages(store).await?;
    removes_a_project_with_all_of_it(store).await?;
    swaps_the_designer_wait_only_from_what_it_was(store).await?;
    refiles_unfiled_work_under_its_work(store).await?;
    joins_work_into_the_work_that_is_kept(store).await?;
    let proposed = proposes_in_the_order_it_expects(store).await?;
    takes_or_puts_aside_a_proposal_once_and_drops_it_with_the_work(store, proposed).await
}
