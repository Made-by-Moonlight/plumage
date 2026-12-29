use plumage_backend_app::{SpecStore, UpdateError};
use plumage_kernel::{
    DecisionId, ItemName, Line, PlumeName, QuestionId, SpecCause, SpecLine, SpecLineId,
    SpecWording, UnixMillis, WorkId,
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
    let work = valid(WorkId::parse("tokens"))?;
    let other = valid(WorkId::parse("sessions"))?;
    let item = valid(ItemName::parse("tokens-build"))?;
    must(store.add_spec_line(&line(&work, 2, "Second")?).await, check)?;
    must(store.add_spec_line(&line(&work, 1, "First")?).await, check)?;
    must(store.add_spec_line(&line(&other, 1, "Other")?).await, check)?;
    let answered = SpecCause::Answered(QuestionId::of(&item, 1));
    let failed = SpecCause::FailedCheck(item);
    let id = SpecLineId::of(&work, 1);
    must(
        store
            .add_spec_rewrite(&id, 0, &wording("First, as answered", 20, answered)?)
            .await,
        check,
    )?;
    must(
        store
            .add_spec_rewrite(&id, 1, &wording("First, as built", 30, failed)?)
            .await,
        check,
    )?;
    let found = must(store.spec(&work).await, check)?;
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
    let none = must(store.spec(&valid(WorkId::parse("nothing"))?).await, check)?;
    ensure(none.is_empty(), check, &none)
}

async fn refuses_a_line_that_exists_and_a_rewrite_of_a_line_that_moved<S: SpecStore>(
    store: &S,
) -> Result<(), Breach> {
    let check = "refuses a taken line id and a rewrite after a different number of wordings";
    let work = valid(WorkId::parse("stale"))?;
    let first = line(&work, 1, "Once")?;
    must(store.add_spec_line(&first).await, check)?;
    ensure(
        matches!(store.add_spec_line(&first).await, Err(UpdateError::Stale)),
        check,
        "expected a stale refusal",
    )?;
    let cause = SpecCause::Agreed(DecisionId::of(&work, 1));
    let again = wording("Twice", 20, cause)?;
    ensure(
        matches!(
            store.add_spec_rewrite(&first.id, 1, &again).await,
            Err(UpdateError::Stale)
        ),
        check,
        "expected a stale refusal",
    )?;
    let missing = SpecLineId::of(&work, 9);
    ensure(
        matches!(
            store.add_spec_rewrite(&missing, 0, &again).await,
            Err(UpdateError::Stale)
        ),
        check,
        "expected a stale refusal",
    )?;
    must(store.add_spec_rewrite(&first.id, 0, &again).await, check)?;
    ensure(
        matches!(
            store.add_spec_rewrite(&first.id, 0, &again).await,
            Err(UpdateError::Stale)
        ),
        check,
        "expected a stale refusal",
    )
}

pub async fn run<S: SpecStore>(store: &S) -> Result<(), Breach> {
    keeps_lines_apart_with_every_wording_oldest_first(store).await?;
    refuses_a_line_that_exists_and_a_rewrite_of_a_line_that_moved(store).await
}
