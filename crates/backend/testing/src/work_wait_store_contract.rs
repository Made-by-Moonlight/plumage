use plumage_backend_app::{ChatStore, ChatWriteError, UpdateError, WorkWaitStore};
use plumage_kernel::{
    Project, ProjectId, Title, UnixMillis, Work, WorkId, WorkRef, WorkState, WorkWait,
};

pub use crate::item_store_contract::Breach;
use crate::item_store_contract::{ensure, must};

fn valid<T, E: std::fmt::Debug>(result: Result<T, E>) -> Result<T, Breach> {
    must(result, "fixture values are valid")
}

async fn add_work<S: ChatStore>(
    store: &S,
    project: &ProjectId,
    work: &WorkId,
    check: &'static str,
) -> Result<WorkRef, Breach> {
    let known = must(store.projects().await, check)?;
    if known.iter().all(|held| &held.id != project) {
        must(
            store
                .add_project(&Project {
                    id: project.clone(),
                    title: valid(Title::parse("Wait project"))?,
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
                label: valid(Title::parse("Wait work"))?,
                state: WorkState::Open,
                waiting: None,
                archived: false,
                awaited: None,
            })
            .await,
        check,
    )?;
    Ok(WorkRef::new(project, work))
}

async fn feature<S: ChatStore>(
    store: &S,
    project: &str,
    work: &str,
    check: &'static str,
) -> Result<WorkRef, Breach> {
    add_work(
        store,
        &valid(ProjectId::parse(project))?,
        &valid(WorkId::parse(work))?,
        check,
    )
    .await
}

fn wait(work: &WorkRef, needs: &WorkRef) -> WorkWait {
    WorkWait {
        work: work.clone(),
        needs: needs.clone(),
    }
}

async fn keeps_links_across_projects_and_takes_them_away<S: WorkWaitStore + ChatStore>(
    store: &S,
) -> Result<(), Breach> {
    let check = "keeps links between features of one project or two, once each";
    let cart = feature(store, "wait-shop", "cart", check).await?;
    let pay = feature(store, "wait-shop", "pay", check).await?;
    let login = feature(store, "wait-accounts", "login", check).await?;

    must(store.add_work_wait(&wait(&cart, &login), &[]).await, check)?;
    let held = must(store.work_waits().await, check)?;
    ensure(held == [wait(&cart, &login)], check, &held)?;
    must(store.add_work_wait(&wait(&pay, &cart), &held).await, check)?;
    let held = must(store.work_waits().await, check)?;
    must(store.add_work_wait(&wait(&pay, &cart), &held).await, check)?;
    let mut held = must(store.work_waits().await, check)?;
    held.sort();
    let mut expected = vec![wait(&cart, &login), wait(&pay, &cart)];
    expected.sort();
    ensure(held == expected, check, &held)?;

    let gone = must(store.remove_work_wait(&wait(&pay, &cart)).await, check)?;
    let again = must(store.remove_work_wait(&wait(&pay, &cart)).await, check)?;
    ensure(gone && !again, check, (gone, again))?;
    let left = must(store.work_waits().await, check)?;
    ensure(left == [wait(&cart, &login)], check, &left)
}

async fn refuses_a_link_when_the_links_changed_since_they_were_read<
    S: WorkWaitStore + ChatStore,
>(
    store: &S,
) -> Result<(), Breach> {
    let check = "is stale when the links kept are not the ones checked against";
    let first = feature(store, "stale-links", "first", check).await?;
    let second = feature(store, "stale-links", "second", check).await?;
    let third = feature(store, "stale-links", "third", check).await?;
    let before = must(store.work_waits().await, check)?;
    must(
        store.add_work_wait(&wait(&first, &second), &before).await,
        check,
    )?;
    let stale = store.add_work_wait(&wait(&second, &third), &before).await;
    ensure(matches!(stale, Err(UpdateError::Stale)), check, &stale)?;
    let held = must(store.work_waits().await, check)?;
    ensure(!held.contains(&wait(&second, &third)), check, &held)
}

async fn follows_its_work_through_join_refile_and_removal<S: WorkWaitStore + ChatStore>(
    store: &S,
) -> Result<(), Breach> {
    let check = "moves links with their work when work is joined or refiled and drops them with it";
    let from = feature(store, "move-links", "from-work", check).await?;
    let into = feature(store, "move-links", "into-work", check).await?;
    let other = feature(store, "move-links-other", "other-work", check).await?;
    let held = must(store.work_waits().await, check)?;
    must(
        store.add_work_wait(&wait(&from, &other), &held).await,
        check,
    )?;
    let held = must(store.work_waits().await, check)?;
    must(store.add_work_wait(&wait(&into, &from), &held).await, check)?;

    must(
        store.join_work(&from.project, &from.work, &into.work).await,
        check,
    )?;
    let joined = must(store.work_waits().await, check)?;
    ensure(
        joined.contains(&wait(&into, &other))
            && joined
                .iter()
                .all(|link| link.work != from && link.needs != from)
            && joined.iter().all(|link| link.work != link.needs),
        check,
        &joined,
    )?;

    let renamed_id = valid(WorkId::parse("renamed-work"))?;
    must(
        store
            .refile_work(
                &into.project,
                &into.work,
                &Work {
                    id: renamed_id.clone(),
                    project: into.project.clone(),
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
    let renamed = WorkRef::new(&into.project, &renamed_id);
    let refiled = must(store.work_waits().await, check)?;
    ensure(
        refiled.contains(&wait(&renamed, &other))
            && refiled
                .iter()
                .all(|link| link.work != into && link.needs != into),
        check,
        &refiled,
    )?;

    must(
        store.remove_work(&renamed.project, &renamed.work).await,
        check,
    )?;
    let without = must(store.work_waits().await, check)?;
    ensure(
        without
            .iter()
            .all(|link| link.work != renamed && link.needs != renamed),
        check,
        &without,
    )?;

    let held = must(store.work_waits().await, check)?;
    let kept = feature(store, "move-links", "kept-work", check).await?;
    must(
        store.add_work_wait(&wait(&kept, &other), &held).await,
        check,
    )?;
    must(store.remove_project(&other.project).await, check)?;
    let last = must(store.work_waits().await, check)?;
    ensure(
        last.iter()
            .all(|link| link.work.project != other.project && link.needs.project != other.project),
        check,
        &last,
    )
}

async fn refuses_a_join_that_would_make_a_loop_and_changes_nothing<S: WorkWaitStore + ChatStore>(
    store: &S,
) -> Result<(), Breach> {
    let check =
        "refuses to join features that wait on each other through another, changing nothing";
    let cart = feature(store, "loop-shop", "cart", check).await?;
    let pay = feature(store, "loop-shop", "pay", check).await?;
    let login = feature(store, "loop-accounts", "login", check).await?;
    let held = must(store.work_waits().await, check)?;
    must(store.add_work_wait(&wait(&pay, &login), &held).await, check)?;
    let held = must(store.work_waits().await, check)?;
    must(
        store.add_work_wait(&wait(&login, &cart), &held).await,
        check,
    )?;
    let before = must(store.work_waits().await, check)?;

    let refused = store.join_work(&cart.project, &cart.work, &pay.work).await;
    ensure(
        matches!(refused, Err(ChatWriteError::Changed)),
        check,
        &refused,
    )?;
    let after = must(store.work_waits().await, check)?;
    ensure(after == before, check, &after)?;
    let work = must(store.project_work(&cart.project).await, check)?;
    ensure(
        work.iter().any(|stored| stored.id == cart.work),
        check,
        &work,
    )
}

pub async fn run<S: WorkWaitStore + ChatStore>(store: &S) -> Result<(), Breach> {
    keeps_links_across_projects_and_takes_them_away(store).await?;
    refuses_a_link_when_the_links_changed_since_they_were_read(store).await?;
    refuses_a_join_that_would_make_a_loop_and_changes_nothing(store).await?;
    follows_its_work_through_join_refile_and_removal(store).await
}
