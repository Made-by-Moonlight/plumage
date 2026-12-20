use futures_executor::block_on;
use plumage_backend_app::{BrainStore, BrainStoreError, Freshness};
use plumage_backend_testing::brain_store_contract::{self, edit, entry, name};
use plumage_backend_testing::{FixedClock, InMemoryBrainStore};
use plumage_kernel::UnixMillis;

fn store() -> InMemoryBrainStore<FixedClock> {
    InMemoryBrainStore::new(FixedClock::at(UnixMillis::new(5_000)))
}

#[test]
fn the_fake_keeps_the_brain_store_contract() {
    assert_eq!(block_on(brain_store_contract::run(&store())), Ok(()));
}

#[test]
fn an_unreachable_remote_fails_writes_and_syncs_but_not_reads() {
    let store = store();
    let page = name("page").unwrap();
    block_on(store.write(&edit(&page, None, entry("kept").unwrap()).unwrap())).unwrap();
    store.set_unreachable(true);
    assert!(matches!(
        block_on(store.sync()),
        Err(BrainStoreError::Unreachable(_))
    ));
    assert!(matches!(
        block_on(store.write(&edit(&page, None, entry("lost").unwrap()).unwrap())),
        Err(BrainStoreError::Unreachable(_))
    ));
    let brain = block_on(store.brain()).unwrap();
    assert_eq!(brain.entries.len(), 1);
    assert_eq!(brain.freshness, Freshness::Synced(UnixMillis::new(5_000)));
}

#[test]
fn a_brain_never_synced_says_so() {
    assert_eq!(
        block_on(store().brain()).unwrap().freshness,
        Freshness::NeverSynced
    );
}
