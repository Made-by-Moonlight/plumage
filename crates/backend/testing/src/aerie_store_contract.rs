use plumage_backend_app::{AerieStore, ChatStore};
use plumage_kernel::{AerieAct, AerieKind, Line, Project, ProjectId, Title, UnixMillis};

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
                title: valid(Title::parse("Aerie project"))?,
                created_at: UnixMillis::new(1),
                suspended: None,
            })
            .await,
        "adds a project",
    )?;
    Ok(id)
}

fn act(kind: AerieKind, at: i64, did: &str) -> Result<AerieAct, Breach> {
    Ok(AerieAct {
        kind,
        at: UnixMillis::new(at),
        woken_by: valid(Line::parse("a plume asked a question"))?,
        did: valid(Line::parse(did))?,
        why: valid(Line::parse("the spec says so"))?,
    })
}

async fn keeps_acts_newest_first_per_project<S: AerieStore + ChatStore>(
    store: &S,
) -> Result<(), Breach> {
    let one = project(store, "aerie-one").await?;
    let other = project(store, "aerie-other").await?;
    for (at, did) in [
        (10, "answered first"),
        (20, "answered second"),
        (30, "answered third"),
    ] {
        let kept = must(
            store
                .record_aerie_act(&one, &act(AerieKind::AnswerQuestions, at, did)?)
                .await,
            "records an act",
        )?;
        ensure(kept, "an act of an allowed kind is kept", ())?;
    }
    must(
        store
            .record_aerie_act(&other, &act(AerieKind::PutFixesOnBoard, 40, "added a fix")?)
            .await,
        "records an act of another project",
    )?;
    let newest = must(store.aerie_acts(&one, 2).await, "reads the newest two")?;
    ensure(
        newest
            == vec![
                act(AerieKind::AnswerQuestions, 30, "answered third")?,
                act(AerieKind::AnswerQuestions, 20, "answered second")?,
            ],
        "gives the newest first, at most the number asked, and none of another project",
        (),
    )
}

async fn refuses_an_act_of_a_kind_turned_off_and_allows_it_again<S: AerieStore + ChatStore>(
    store: &S,
) -> Result<(), Breach> {
    let id = project(store, "aerie-switched").await?;
    ensure(
        must(store.aerie_switches(&id).await, "reads the switches")?
            .off()
            .is_empty(),
        "a project starts with nothing turned off",
        (),
    )?;
    must(
        store
            .set_aerie_allowed(&id, AerieKind::GetStuckWorkGoing, false)
            .await,
        "turns a kind off",
    )?;
    must(
        store
            .set_aerie_allowed(&id, AerieKind::GetStuckWorkGoing, false)
            .await,
        "turns it off again",
    )?;
    let switches = must(store.aerie_switches(&id).await, "reads the switches")?;
    ensure(
        switches.off() == [AerieKind::GetStuckWorkGoing],
        "only that kind is off, once",
        (),
    )?;
    let refused = must(
        store
            .record_aerie_act(&id, &act(AerieKind::GetStuckWorkGoing, 50, "restarted")?)
            .await,
        "tries to record it",
    )?;
    ensure(!refused, "an act of a kind turned off is not kept", ())?;
    let kept = must(
        store
            .record_aerie_act(&id, &act(AerieKind::AnswerQuestions, 51, "answered")?)
            .await,
        "records another kind",
    )?;
    ensure(kept, "the other kinds are still kept", ())?;
    must(
        store
            .set_aerie_allowed(&id, AerieKind::GetStuckWorkGoing, true)
            .await,
        "allows it again",
    )?;
    let back = must(
        store
            .record_aerie_act(&id, &act(AerieKind::GetStuckWorkGoing, 52, "restarted")?)
            .await,
        "records it once allowed",
    )?;
    ensure(back, "the kind is kept once it is allowed again", ())?;
    let acts = must(store.aerie_acts(&id, 10).await, "reads the acts")?;
    ensure(acts.len() == 2, "the refused act was never kept", ())
}

pub async fn run<S: AerieStore + ChatStore>(store: &S) -> Result<(), Breach> {
    keeps_acts_newest_first_per_project(store).await?;
    refuses_an_act_of_a_kind_turned_off_and_allows_it_again(store).await
}
