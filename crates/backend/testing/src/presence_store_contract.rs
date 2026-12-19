use std::collections::BTreeSet;

use plumage_backend_app::PresenceStore;
use plumage_kernel::{PlumeName, PlumePresence, PlumeRole, RepoName, Tag, UnixMillis};

pub use crate::item_store_contract::Breach;
use crate::item_store_contract::{ensure, must};

fn valid<T, E: std::fmt::Debug>(result: Result<T, E>) -> Result<T, Breach> {
    must(result, "fixture values are valid")
}

fn presence(name: &str, role: PlumeRole, tags: &[&str], at: i64) -> Result<PlumePresence, Breach> {
    let tags = tags.iter().map(|tag| valid(Tag::parse(tag)));
    Ok(PlumePresence {
        plume: valid(PlumeName::parse(name))?,
        role,
        repos: [valid(RepoName::parse("made-by-moonlight/plumage"))?].into(),
        tags: tags.collect::<Result<BTreeSet<_>, _>>()?,
        asked_at: UnixMillis::new(at),
    })
}

async fn keeps_the_last_ask_of_each_plume<S: PresenceStore>(store: &S) -> Result<(), Breach> {
    let check = "keeps the last ask of each plume with its role and tags, ordered by name";
    let asks = [
        presence("wren", PlumeRole::Builder, &["auth", "ui"], 5)?,
        presence("barn", PlumeRole::Designer, &[], 6)?,
        presence("wren", PlumeRole::Builder, &["ui"], 9)?,
    ];
    for ask in &asks {
        must(store.note_plume(ask).await, check)?;
    }
    let plumes = must(store.plumes().await, check)?;
    let expected = [
        presence("barn", PlumeRole::Designer, &[], 6)?,
        presence("wren", PlumeRole::Builder, &["ui"], 9)?,
    ];
    ensure(plumes == expected, check, &plumes)
}

pub async fn run<S: PresenceStore>(store: &S) -> Result<(), Breach> {
    keeps_the_last_ask_of_each_plume(store).await
}
