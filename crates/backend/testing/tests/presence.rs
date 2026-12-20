#[cfg(test)]
mod presence {
    use std::collections::BTreeSet;
    use std::time::Duration;

    use futures_executor::block_on;
    use plumage_backend_app::{AssignItem, ListPlumes, ListPlumesError, TakeReply};
    use plumage_backend_domain::{Assignee, Lease};
    use plumage_backend_testing::{FixedClock, InMemoryItemStore};
    use plumage_kernel::{PlumeName, PlumeRole, RepoName, Tag, UnixMillis};

    const LEASE: Lease = Lease {
        ttl: Duration::from_secs(60),
    };

    fn tags(raw: &[&str]) -> BTreeSet<Tag> {
        raw.iter().map(|tag| Tag::parse(tag).unwrap()).collect()
    }

    #[test]
    fn a_builder_and_a_designer_are_listed_with_their_tags_and_last_ask() {
        let store = InMemoryItemStore::new();
        let clock = FixedClock::at(UnixMillis::new(1_000));
        let repos: BTreeSet<RepoName> = [RepoName::parse("plumage").unwrap()].into();
        let assign = AssignItem {
            store: &store,
            clock: &clock,
            lease: LEASE,
        };
        let assignee = Assignee {
            craft: None,
            plume: PlumeName::parse("wren").unwrap(),
            repos: repos.clone(),
            tags: tags(&["auth"]),
            explains_questions: false,
        };
        assert!(block_on(assign.run(&assignee)).unwrap().is_none());
        clock.advance(Duration::from_secs(2));
        let take = TakeReply {
            store: &store,
            clock: &clock,
            lease: &LEASE,
        };
        let barn = PlumeName::parse("barn").unwrap();
        assert!(
            block_on(take.run(&barn, &repos, &tags(&["ui"])))
                .unwrap()
                .is_none()
        );

        let listed = block_on(ListPlumes { store: &store }.run()).unwrap();

        let seen: Vec<_> = listed
            .iter()
            .map(|it| {
                (
                    it.plume.as_str(),
                    it.role,
                    it.tags.clone(),
                    it.asked_at.get(),
                )
            })
            .collect();
        assert_eq!(
            seen,
            [
                ("barn", PlumeRole::Designer, tags(&["ui"]), 3_000),
                ("wren", PlumeRole::Builder, tags(&["auth"]), 1_000),
            ]
        );
    }

    #[test]
    fn listing_fails_when_the_store_is_unavailable() {
        let store = InMemoryItemStore::new();
        store.set_unavailable(true);
        let listed = block_on(ListPlumes { store: &store }.run());
        assert!(matches!(listed, Err(ListPlumesError::Unavailable(_))));
    }
}
