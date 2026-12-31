use plumage_backend_app::{Author, BrainStore, Edit, Written};
use plumage_backend_domain::{Entry, EntryDraft, EntryKind, Field};
use plumage_kernel::{CommitId, EntryName, ItemName, Line, PlumeName, Prose, RepoName, Tag};

pub use crate::item_store_contract::Breach;
use crate::item_store_contract::{ensure, must};

fn valid<T, E: std::fmt::Debug>(result: Result<T, E>) -> Result<T, Breach> {
    must(result, "fixture values are valid")
}

pub fn name(raw: &str) -> Result<EntryName, Breach> {
    valid(EntryName::parse(raw))
}

pub fn entry(text: &str) -> Result<Entry, Breach> {
    valid(Entry::write(EntryDraft {
        kind: EntryKind::Decision,
        text: valid(Prose::parse(text))?,
        repos: vec![valid(RepoName::parse("made-by-moonlight/plumage"))?],
        paths: vec![valid(Line::parse("crates/backend"))?],
        tags: vec![valid(Tag::parse("auth"))?],
        links: vec![valid(Line::parse("token-store"))?],
        confirmed_by: Some(valid(CommitId::parse(&"a".repeat(40)))?),
    }))
}

pub fn edit(name: &EntryName, base: Option<&Entry>, entry: Entry) -> Result<Edit, Breach> {
    Ok(Edit {
        name: name.clone(),
        base: base.cloned(),
        entry,
        author: Author {
            plume: valid(PlumeName::parse("wren"))?,
            item: valid(ItemName::parse("brain-store"))?,
            model: valid(Line::parse("claude-sonnet-5-5"))?,
        },
    })
}

async fn write<S: BrainStore>(
    store: &S,
    edit: &Edit,
    check: &'static str,
) -> Result<Written, Breach> {
    must(store.write(edit).await, check)
}

async fn starts_empty<S: BrainStore>(store: &S) -> Result<(), Breach> {
    let check = "starts with no entries";
    let brain = must(store.brain().await, check)?;
    ensure(brain.entries.is_empty(), check, &brain)
}

async fn keeps_what_is_written_ordered_by_name<S: BrainStore>(store: &S) -> Result<(), Breach> {
    let check = "keeps what is written and lists it ordered by name";
    let (zebra, apple) = (name("zebra")?, name("apple")?);
    let (first, second) = (entry("Zebras stripe.")?, entry("Apples fall.")?);
    let written = write(store, &edit(&zebra, None, first.clone())?, check).await?;
    ensure(
        written.overlap.is_none() && written.entry == first,
        check,
        &written,
    )?;
    write(store, &edit(&apple, None, second.clone())?, check).await?;
    let brain = must(store.brain().await, check)?;
    let listed: Vec<_> = brain
        .entries
        .iter()
        .map(|kept| (kept.name.clone(), kept.entry.clone()))
        .collect();
    ensure(
        listed == [(apple, Ok(second)), (zebra, Ok(first))],
        check,
        &listed,
    )
}

async fn keeps_an_entry_that_no_commit_confirms<S: BrainStore>(store: &S) -> Result<(), Breach> {
    let check = "keeps an entry with no confirming commit as unconfirmed";
    let name = name("unconfirmed")?;
    let mut unconfirmed = entry("Nothing confirms this yet.")?;
    unconfirmed.confirmed_by = None;
    write(store, &edit(&name, None, unconfirmed.clone())?, check).await?;
    let brain = must(store.brain().await, check)?;
    let kept = brain
        .entries
        .iter()
        .find(|kept| kept.name == name)
        .map(|kept| kept.entry.clone());
    ensure(kept == Some(Ok(unconfirmed)), check, &kept)
}

async fn rebases_edits_that_do_not_overlap<S: BrainStore>(store: &S) -> Result<(), Breach> {
    let check = "rebases two edits of one entry that touch different fields";
    let page = name("rebase")?;
    let base = entry("Tokens rotate.")?;
    write(store, &edit(&page, None, base.clone())?, check).await?;
    let mut tagged = base.clone();
    tagged.tags.push(valid(Tag::parse("ui"))?);
    write(store, &edit(&page, Some(&base), tagged)?, check).await?;
    let mut reworded = base.clone();
    reworded.text = valid(Prose::parse("Tokens rotate weekly."))?;
    let written = write(store, &edit(&page, Some(&base), reworded)?, check).await?;
    ensure(
        written.overlap.is_none()
            && written.entry.text.as_str() == "Tokens rotate weekly."
            && written.entry.tags.len() == 2,
        check,
        &written,
    )?;
    let brain = must(store.brain().await, check)?;
    ensure(
        brain
            .entries
            .iter()
            .any(|kept| kept.name == page && kept.entry.as_ref() == Ok(&written.entry)),
        check,
        &brain,
    )
}

async fn keeps_both_wordings_when_edits_overlap<S: BrainStore>(store: &S) -> Result<(), Breach> {
    let check = "keeps both wordings of two edits that overlap and reports them";
    let page = name("overlap")?;
    let base = entry("Tokens rotate.")?;
    write(store, &edit(&page, None, base.clone())?, check).await?;
    write(
        store,
        &edit(&page, Some(&base), entry("Tokens rotate daily.")?)?,
        check,
    )
    .await?;
    let written = write(
        store,
        &edit(&page, Some(&base), entry("Tokens never rotate.")?)?,
        check,
    )
    .await?;
    let text = written.entry.text.as_str();
    let kept_both = text.contains("Tokens rotate daily.") && text.contains("Tokens never rotate.");
    let reported = written
        .overlap
        .as_ref()
        .is_some_and(|overlap| overlap.name == page && overlap.fields == [Field::Text]);
    ensure(kept_both && reported, check, &written)?;
    let brain = must(store.brain().await, check)?;
    ensure(
        brain
            .entries
            .iter()
            .any(|kept| kept.name == page && kept.entry.as_ref() == Ok(&written.entry)),
        check,
        &brain,
    )
}

async fn reconciles_a_second_creation<S: BrainStore>(store: &S) -> Result<(), Breach> {
    let check = "reconciles an entry created twice instead of replacing it";
    let page = name("twice")?;
    write(store, &edit(&page, None, entry("One way.")?)?, check).await?;
    let written = write(store, &edit(&page, None, entry("Another way.")?)?, check).await?;
    ensure(
        written.overlap.is_some()
            && written.entry.text.as_str().contains("One way.")
            && written.entry.text.as_str().contains("Another way."),
        check,
        &written,
    )
}

pub async fn run<S: BrainStore>(store: &S) -> Result<(), Breach> {
    starts_empty(store).await?;
    keeps_what_is_written_ordered_by_name(store).await?;
    keeps_an_entry_that_no_commit_confirms(store).await?;
    rebases_edits_that_do_not_overlap(store).await?;
    keeps_both_wordings_when_edits_overlap(store).await?;
    reconciles_a_second_creation(store).await
}
