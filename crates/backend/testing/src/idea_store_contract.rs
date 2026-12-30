use plumage_backend_app::{ChatStore, IdeaStore, UpdateError};
use plumage_kernel::{
    Idea, IdeaHost, IdeaLevel, IdeaSource, IdeaText, Project, ProjectId, Title, Told, TrackerName,
    UnixMillis, WorkId,
};

pub use crate::item_store_contract::Breach;
use crate::item_store_contract::{ensure, must};

fn valid<T, E: std::fmt::Debug>(result: Result<T, E>) -> Result<T, Breach> {
    must(result, "fixture values are valid")
}

async fn project<S: ChatStore>(store: &S, id: &str) -> Result<ProjectId, Breach> {
    let id = valid(ProjectId::parse(id))?;
    must(
        store
            .add_project(&Project {
                id: id.clone(),
                title: valid(Title::parse("Idea project"))?,
                created_at: UnixMillis::new(1),
                suspended: None,
            })
            .await,
        "a project is added",
    )?;
    Ok(id)
}

fn source(project: &ProjectId) -> Result<IdeaSource, Breach> {
    Ok(IdeaSource {
        project: project.clone(),
        host: IdeaHost::GitLab,
        owner: valid(TrackerName::parse_namespace("moon/tools"))?,
        repo: valid(TrackerName::parse("shop"))?,
        people: vec![
            valid(TrackerName::parse("ada"))?,
            valid(TrackerName::parse("bo"))?,
        ],
        connected_at: UnixMillis::new(1_000),
    })
}

fn idea(project: &ProjectId, number: u64) -> Idea {
    Idea {
        project: project.clone(),
        number,
        level: IdeaLevel::WorkItOut,
        level_at: UnixMillis::new(1_000),
        vouched: None,
        held: true,
        sent: false,
        work: None,
        told: Told::Nothing,
        blocked_by: Vec::new(),
    }
}

async fn keeps_a_source_for_a_known_project_only<S: IdeaStore + ChatStore>(
    store: &S,
) -> Result<(), Breach> {
    let shop = project(store, "idea-shop").await?;
    let ghost = valid(ProjectId::parse("idea-ghost"))?;
    let check = "a source is kept for a known project only, with its tag";

    ensure(
        !must(store.keep_idea_source(&source(&ghost)?).await, check)?,
        check,
        "ghost",
    )?;
    let expected = IdeaSource {
        host: IdeaHost::Linear,
        owner: valid(TrackerName::parse("eng"))?,
        repo: valid(TrackerName::parse("all"))?,
        ..source(&shop)?
    };
    ensure(
        must(store.keep_idea_source(&expected).await, check)?,
        check,
        "shop",
    )?;
    must(store.keep_idea_tag(&shop, Some("\"v1\"")).await, check)?;
    let sources = must(store.idea_sources().await, check)?;
    ensure(
        sources
            .iter()
            .any(|(kept, tag)| kept == &expected && tag.as_deref() == Some("\"v1\"")),
        check,
        &sources,
    )
}

async fn swaps_an_idea_only_from_what_it_was<S: IdeaStore + ChatStore>(
    store: &S,
) -> Result<(), Breach> {
    let shop = project(store, "idea-swaps").await?;
    must(
        store.keep_idea_source(&source(&shop)?).await,
        "a source is kept",
    )?;
    let check = "an idea is swapped only from exactly what it was";
    let first = idea(&shop, 2);
    let full = Idea {
        level: IdeaLevel::BuildIt,
        level_at: UnixMillis::new(2_000),
        vouched: Some(IdeaText {
            title: "Dark mode".into(),
            body: "Add one,\nplease.".into(),
        }),
        held: false,
        sent: true,
        work: Some(valid(WorkId::parse("idea-2"))?),
        told: Told::NeedsPerson,
        blocked_by: vec![1, 5],
        ..first.clone()
    };

    must(store.swap_idea(None, &first).await, check)?;
    ensure(
        matches!(store.swap_idea(None, &first).await, Err(UpdateError::Stale)),
        check,
        "new twice",
    )?;
    ensure(
        matches!(
            store.swap_idea(Some(&full), &full).await,
            Err(UpdateError::Stale)
        ),
        check,
        "from what it was not",
    )?;
    must(store.swap_idea(Some(&first), &full).await, check)?;
    must(store.swap_idea(None, &idea(&shop, 1)).await, check)?;
    let kept = must(store.ideas(&shop).await, check)?;
    ensure(kept == vec![idea(&shop, 1), full], check, &kept)
}

async fn forgets_ideas_when_connected_again_or_dropped<S: IdeaStore + ChatStore>(
    store: &S,
) -> Result<(), Breach> {
    let shop = project(store, "idea-forgets").await?;
    let check = "ideas are forgotten when the source is made again or dropped";
    must(store.keep_idea_source(&source(&shop)?).await, check)?;
    must(store.swap_idea(None, &idea(&shop, 1)).await, check)?;
    must(store.keep_idea_tag(&shop, Some("tag")).await, check)?;

    must(store.keep_idea_source(&source(&shop)?).await, check)?;
    ensure(
        must(store.ideas(&shop).await, check)?.is_empty(),
        check,
        "after connecting again",
    )?;
    let tagged = must(store.idea_sources().await, check)?
        .into_iter()
        .any(|(kept, tag)| kept.project == shop && tag.is_some());
    ensure(!tagged, check, "the tag")?;
    must(store.swap_idea(None, &idea(&shop, 3)).await, check)?;
    ensure(
        must(store.drop_idea_source(&shop).await, check)?,
        check,
        "drop",
    )?;
    ensure(
        !must(store.drop_idea_source(&shop).await, check)?,
        check,
        "drop twice",
    )?;
    ensure(
        must(store.ideas(&shop).await, check)?.is_empty(),
        check,
        "after dropping",
    )
}

async fn forgets_ideas_when_the_project_is_removed<S: IdeaStore + ChatStore>(
    store: &S,
) -> Result<(), Breach> {
    let shop = project(store, "idea-removed").await?;
    let check = "ideas are forgotten when the project is removed";
    must(store.keep_idea_source(&source(&shop)?).await, check)?;
    must(store.swap_idea(None, &idea(&shop, 1)).await, check)?;

    must(store.remove_project(&shop).await, check)?;

    let left = must(store.idea_sources().await, check)?
        .into_iter()
        .any(|(kept, _)| kept.project == shop);
    ensure(!left, check, "the source")?;
    ensure(
        must(store.ideas(&shop).await, check)?.is_empty(),
        check,
        "the ideas",
    )
}

pub async fn run<S: IdeaStore + ChatStore>(store: &S) -> Result<(), Breach> {
    keeps_a_source_for_a_known_project_only(store).await?;
    swaps_an_idea_only_from_what_it_was(store).await?;
    forgets_ideas_when_connected_again_or_dropped(store).await?;
    forgets_ideas_when_the_project_is_removed(store).await
}
