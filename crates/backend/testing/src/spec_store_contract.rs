use plumage_backend_app::{ChatStore, IdeasWrite, SpecStore, UpdateError};
use plumage_kernel::{
    BuiltDifferently, ChatProposal, Decision, DecisionId, Handled, ItemName, Line, PlumeName,
    Project, ProjectId, ProposalId, Prose, QuestionId, Recorded, Ruling, Settlement, SpecCause,
    SpecLine, SpecLineId, SpecWording, Title, UnixMillis, Work, WorkId, WorkState,
};

pub use crate::item_store_contract::Breach;
use crate::item_store_contract::{ensure, must};

fn valid<T, E: std::fmt::Debug>(result: Result<T, E>) -> Result<T, Breach> {
    must(result, "fixture values are valid")
}

fn wording(text: &str, at: i64, cause: SpecCause) -> Result<SpecWording, Breach> {
    Ok(SpecWording {
        by: valid(PlumeName::parse("aerie"))?,
        at: UnixMillis::new(at),
        text: valid(Line::parse(text))?,
        cause,
    })
}

fn line(work: &WorkId, number: u32, text: &str) -> Result<SpecLine, Breach> {
    let cause = SpecCause::Agreed(DecisionId::of(work, 1));
    Ok(SpecLine {
        id: SpecLineId::of(work, number),
        first: wording(text, 10, cause)?,
        rewrites: Vec::new(),
    })
}

async fn keeps_lines_apart_with_every_wording_oldest_first<S: SpecStore>(
    store: &S,
) -> Result<(), Breach> {
    let check = "keeps each work's lines apart, each with every wording and cause, oldest first";
    let project = valid(ProjectId::parse("plumage"))?;
    let work = valid(WorkId::parse("tokens"))?;
    let other = valid(WorkId::parse("sessions"))?;
    let item = valid(ItemName::parse("tokens-build"))?;
    must(
        store
            .add_spec_line(&project, &line(&work, 2, "Second")?)
            .await,
        check,
    )?;
    must(
        store
            .add_spec_line(&project, &line(&work, 1, "First")?)
            .await,
        check,
    )?;
    must(
        store
            .add_spec_line(&project, &line(&other, 1, "Other")?)
            .await,
        check,
    )?;
    let answered = SpecCause::Answered(QuestionId::of(&item, 1));
    let failed = SpecCause::FailedCheck(item);
    let id = SpecLineId::of(&work, 1);
    must(
        store
            .add_spec_rewrite(
                &project,
                &id,
                0,
                &wording("First, as answered", 20, answered)?,
            )
            .await,
        check,
    )?;
    must(
        store
            .add_spec_rewrite(&project, &id, 1, &wording("First, as built", 30, failed)?)
            .await,
        check,
    )?;
    let found = must(store.spec(&project, &work).await, check)?;
    let rewritten = found.first();
    ensure(
        found.len() == 2
            && found.iter().map(|line| line.id.number()).eq([1, 2])
            && rewritten.is_some_and(|line| {
                line.first.text.as_str() == "First"
                    && line.rewrites.len() == 2
                    && line.latest().text.as_str() == "First, as built"
                    && matches!(
                        line.rewrites.first().map(|w| &w.cause),
                        Some(SpecCause::Answered(_))
                    )
                    && matches!(
                        line.rewrites.get(1).map(|w| &w.cause),
                        Some(SpecCause::FailedCheck(_))
                    )
            }),
        check,
        &found,
    )?;
    let none = must(
        store
            .spec(&project, &valid(WorkId::parse("nothing"))?)
            .await,
        check,
    )?;
    ensure(none.is_empty(), check, &none)
}

async fn keeps_projects_apart_that_share_a_work_id<S: SpecStore>(store: &S) -> Result<(), Breach> {
    let check = "keeps the spec of a work id apart in each project";
    let ours = valid(ProjectId::parse("ours"))?;
    let theirs = valid(ProjectId::parse("theirs"))?;
    let work = valid(WorkId::parse("general"))?;
    must(
        store.add_spec_line(&ours, &line(&work, 1, "Ours")?).await,
        check,
    )?;
    must(
        store
            .add_spec_line(&theirs, &line(&work, 1, "Theirs")?)
            .await,
        check,
    )?;
    let found = must(store.spec(&ours, &work).await, check)?;
    ensure(
        found.len() == 1
            && found
                .first()
                .is_some_and(|line| line.first.text.as_str() == "Ours"),
        check,
        &found,
    )
}

async fn refuses_a_line_that_exists_and_a_rewrite_of_a_line_that_moved<S: SpecStore>(
    store: &S,
) -> Result<(), Breach> {
    let check = "refuses a taken line id and a rewrite after a different number of wordings";
    let project = valid(ProjectId::parse("plumage"))?;
    let work = valid(WorkId::parse("stale"))?;
    let first = line(&work, 1, "Once")?;
    must(store.add_spec_line(&project, &first).await, check)?;
    ensure(
        matches!(
            store.add_spec_line(&project, &first).await,
            Err(UpdateError::Stale)
        ),
        check,
        "expected a stale refusal",
    )?;
    let cause = SpecCause::Agreed(DecisionId::of(&work, 1));
    let again = wording("Twice", 20, cause)?;
    ensure(
        matches!(
            store.add_spec_rewrite(&project, &first.id, 1, &again).await,
            Err(UpdateError::Stale)
        ),
        check,
        "expected a stale refusal",
    )?;
    let missing = SpecLineId::of(&work, 9);
    ensure(
        matches!(
            store.add_spec_rewrite(&project, &missing, 0, &again).await,
            Err(UpdateError::Stale)
        ),
        check,
        "expected a stale refusal",
    )?;
    must(
        store.add_spec_rewrite(&project, &first.id, 0, &again).await,
        check,
    )?;
    ensure(
        matches!(
            store.add_spec_rewrite(&project, &first.id, 0, &again).await,
            Err(UpdateError::Stale)
        ),
        check,
        "expected a stale refusal",
    )
}

async fn keeps_what_was_built_differently_once_per_item_and_line<S: SpecStore>(
    store: &S,
) -> Result<(), Breach> {
    let check = "keeps one built-differently note per item and line, apart in each project";
    let project = valid(ProjectId::parse("plumage"))?;
    let other = valid(ProjectId::parse("elsewhere"))?;
    let work = valid(WorkId::parse("differs"))?;
    let item = valid(ItemName::parse("differs-build"))?;
    let note = |at: i64, how: &str| -> Result<BuiltDifferently, Breach> {
        Ok(BuiltDifferently {
            line: SpecLineId::of(&work, 1),
            item: item.clone(),
            by: valid(PlumeName::parse("tawny"))?,
            at: UnixMillis::new(at),
            how: valid(Line::parse(how))?,
            settled: Settlement::Asked(QuestionId::of(&item, 1)),
        })
    };
    must(
        store
            .add_built_differently(&project, &note(5, "As a list")?)
            .await,
        check,
    )?;
    ensure(
        matches!(
            store
                .add_built_differently(&project, &note(6, "As a table")?)
                .await,
            Err(UpdateError::Stale)
        ),
        check,
        "expected a stale refusal",
    )?;
    let found = must(store.built_differently(&project, &work).await, check)?;
    ensure(
        found.len() == 1
            && found
                .first()
                .is_some_and(|kept| kept.how.as_str() == "As a list"),
        check,
        &found,
    )?;
    let elsewhere = must(store.built_differently(&other, &work).await, check)?;
    ensure(elsewhere.is_empty(), check, &elsewhere)
}

async fn add_work<S: ChatStore>(
    store: &S,
    project: &ProjectId,
    work: &WorkId,
    check: &'static str,
) -> Result<(), Breach> {
    let known = must(store.projects().await, check)?;
    if known.iter().all(|held| &held.id != project) {
        must(
            store
                .add_project(&Project {
                    id: project.clone(),
                    title: valid(Title::parse("Spec project"))?,
                    created_at: UnixMillis::new(1),
                    suspended: None,
                })
                .await,
            check,
        )?;
    }
    must(
        store
            .add_work(&Work {
                id: work.clone(),
                project: project.clone(),
                label: valid(Title::parse("Spec work"))?,
                state: WorkState::Open,
                waiting: None,
                archived: false,
                awaited: None,
            })
            .await,
        check,
    )
}

async fn decide<S: ChatStore>(
    store: &S,
    project: &ProjectId,
    work: &WorkId,
    check: &'static str,
) -> Result<(), Breach> {
    let ruling = Ruling {
        decided: valid(Line::parse("Decided"))?,
        why: valid(Prose::parse("Because."))?,
        considered: Vec::new(),
    };
    let by = valid(PlumeName::parse("aerie"))?;
    let at = UnixMillis::new(5);
    let proposal = ProposalId::of(work, 1);
    must(
        store
            .write_ideas(
                project,
                work,
                &IdeasWrite::Propose(ChatProposal {
                    id: proposal.clone(),
                    by: by.clone(),
                    at,
                    ruling: Some(ruling.clone()),
                    drafts: Vec::new(),
                    handled: None,
                }),
                &[],
            )
            .await,
        check,
    )?;
    must(
        store
            .write_ideas(
                project,
                work,
                &IdeasWrite::Accept {
                    proposal,
                    decision: Some(Decision {
                        id: DecisionId::of(work, 1),
                        answers: None,
                        first: Recorded {
                            by: by.clone(),
                            at,
                            ruling,
                        },
                        edits: Vec::new(),
                    }),
                    sent: Vec::new(),
                    handled: Handled {
                        by,
                        at,
                        accepted: true,
                    },
                },
                &[],
            )
            .await,
        check,
    )
}

async fn built_note(
    store: &impl SpecStore,
    project: &ProjectId,
    line: &SpecLineId,
    check: &'static str,
) -> Result<(), Breach> {
    let item = valid(ItemName::parse("spec-build"))?;
    must(
        store
            .add_built_differently(
                project,
                &BuiltDifferently {
                    line: line.clone(),
                    item,
                    by: valid(PlumeName::parse("tawny"))?,
                    at: UnixMillis::new(9),
                    how: valid(Line::parse("Another way"))?,
                    settled: Settlement::Agreed(DecisionId::of(line.work(), 1)),
                },
            )
            .await,
        check,
    )
}

async fn refiled_under_a_new_id<S: SpecStore + ChatStore>(
    store: &S,
    project: &ProjectId,
    check: &'static str,
) -> Result<WorkId, Breach> {
    let unfiled = valid(WorkId::parse("unfiled-work"))?;
    let renamed = valid(WorkId::parse("renamed-work"))?;
    add_work(store, project, &unfiled, check).await?;
    must(
        store
            .add_spec_line(project, &line(&unfiled, 1, "Moved")?)
            .await,
        check,
    )?;
    let answered = SpecCause::Answered(QuestionId::of(&valid(ItemName::parse("tokens-build"))?, 1));
    must(
        store
            .add_spec_rewrite(
                project,
                &SpecLineId::of(&unfiled, 1),
                0,
                &wording("Moved, as answered", 20, answered.clone())?,
            )
            .await,
        check,
    )?;
    built_note(store, project, &SpecLineId::of(&unfiled, 1), check).await?;
    must(
        store
            .refile_work(
                project,
                &unfiled,
                &Work {
                    id: renamed.clone(),
                    project: project.clone(),
                    label: valid(Title::parse("Renamed"))?,
                    state: WorkState::Open,
                    waiting: None,
                    archived: false,
                    awaited: None,
                },
            )
            .await,
        check,
    )?;
    let refiled = must(store.spec(project, &renamed).await, check)?;
    let refiled_notes = must(store.built_differently(project, &renamed).await, check)?;
    let stale = must(store.spec(project, &unfiled).await, check)?;
    let rebased = Settlement::Agreed(DecisionId::of(&renamed, 1));
    let causes: Vec<&SpecCause> = refiled
        .iter()
        .flat_map(SpecLine::wordings)
        .map(|wording| &wording.cause)
        .collect();
    ensure(
        refiled.len() == 1
            && refiled
                .iter()
                .all(|line| line.id == SpecLineId::of(&renamed, 1))
            && causes == [&SpecCause::Agreed(DecisionId::of(&renamed, 1)), &answered]
            && refiled_notes.len() == 1
            && refiled_notes
                .iter()
                .all(|note| note.line == SpecLineId::of(&renamed, 1) && note.settled == rebased)
            && stale.is_empty(),
        check,
        &refiled,
    )?;

    Ok(renamed)
}

async fn follows_its_work_through_join_refile_and_removal<S: SpecStore + ChatStore>(
    store: &S,
) -> Result<(), Breach> {
    let check =
        "moves a spec with its work when work is joined or refiled and drops it with the work";
    let project = valid(ProjectId::parse("lifecycle"))?;
    let from = valid(WorkId::parse("from-work"))?;
    let into = valid(WorkId::parse("into-work"))?;
    add_work(store, &project, &from, check).await?;
    add_work(store, &project, &into, check).await?;
    decide(store, &project, &into, check).await?;
    decide(store, &project, &from, check).await?;
    must(
        store
            .add_spec_line(&project, &line(&into, 1, "Kept")?)
            .await,
        check,
    )?;
    must(
        store
            .add_spec_line(&project, &line(&from, 1, "Joined")?)
            .await,
        check,
    )?;
    built_note(store, &project, &SpecLineId::of(&from, 1), check).await?;

    must(store.join_work(&project, &from, &into).await, check)?;
    let joined = must(store.spec(&project, &into).await, check)?;
    let causes: Vec<SpecCause> = joined.iter().map(|held| held.first.cause.clone()).collect();
    ensure(
        joined.iter().map(|held| held.id.number()).eq([1, 2])
            && joined
                .get(1)
                .is_some_and(|held| held.first.text.as_str() == "Joined")
            && causes.get(1) == Some(&SpecCause::Agreed(DecisionId::of(&into, 2))),
        check,
        &joined,
    )?;
    let noted = must(store.built_differently(&project, &into).await, check)?;
    ensure(
        noted.len() == 1
            && noted.first().is_some_and(|note| {
                note.line == SpecLineId::of(&into, 2)
                    && note.settled == Settlement::Agreed(DecisionId::of(&into, 2))
            }),
        check,
        &noted,
    )?;
    let left = must(store.spec(&project, &from).await, check)?;
    ensure(left.is_empty(), check, &left)?;

    let renamed = refiled_under_a_new_id(store, &project, check).await?;
    must(store.remove_work(&project, &renamed).await, check)?;
    add_work(store, &project, &renamed, check).await?;
    let removed = must(store.spec(&project, &renamed).await, check)?;
    let removed_notes = must(store.built_differently(&project, &renamed).await, check)?;
    ensure(
        removed.is_empty() && removed_notes.is_empty(),
        check,
        &removed,
    )?;

    must(
        store
            .add_spec_line(&project, &line(&renamed, 1, "Again")?)
            .await,
        check,
    )?;
    built_note(store, &project, &SpecLineId::of(&renamed, 1), check).await?;
    must(store.remove_project(&project).await, check)?;
    add_work(store, &project, &renamed, check).await?;
    let gone = must(store.spec(&project, &renamed).await, check)?;
    let gone_notes = must(store.built_differently(&project, &renamed).await, check)?;
    ensure(gone.is_empty() && gone_notes.is_empty(), check, &gone)
}

pub async fn run<S: SpecStore + ChatStore>(store: &S) -> Result<(), Breach> {
    keeps_lines_apart_with_every_wording_oldest_first(store).await?;
    keeps_projects_apart_that_share_a_work_id(store).await?;
    keeps_what_was_built_differently_once_per_item_and_line(store).await?;
    follows_its_work_through_join_refile_and_removal(store).await?;
    refuses_a_line_that_exists_and_a_rewrite_of_a_line_that_moved(store).await
}
