#[cfg(test)]
mod work_waits {
    use futures_executor::block_on;
    use plumage_backend_app::{
        AddWorkWait, AddWorkWaitError, ChatStore, ReadWorkWaits, ReadWorkWaitsError,
        RemoveWorkWait, RemoveWorkWaitError, WorkWaitStore,
    };
    use plumage_backend_testing::{InMemoryItemStore, work_wait_store_contract};
    use plumage_kernel::{
        Project, ProjectId, Title, UnixMillis, Work, WorkId, WorkRef, WorkState, WorkWait,
    };

    fn stocked(features: &[(&str, &str, &str)]) -> InMemoryItemStore {
        let store = InMemoryItemStore::new();
        for (project, work, label) in features {
            let project = ProjectId::parse(project).unwrap();
            if block_on(store.projects())
                .unwrap()
                .iter()
                .all(|held| held.id != project)
            {
                block_on(store.add_project(&Project {
                    id: project.clone(),
                    title: Title::parse(&project.to_string()).unwrap(),
                    created_at: UnixMillis::new(1),
                }))
                .unwrap();
            }
            block_on(store.add_work(&Work {
                id: WorkId::parse(work).unwrap(),
                project,
                label: Title::parse(label).unwrap(),
                state: WorkState::Open,
                waiting: None,
                archived: false,
                awaited: None,
            }))
            .unwrap();
        }
        store
    }

    fn feature(project: &str, work: &str) -> WorkRef {
        WorkRef::new(
            &ProjectId::parse(project).unwrap(),
            &WorkId::parse(work).unwrap(),
        )
    }

    fn wait(work: WorkRef, needs: WorkRef) -> WorkWait {
        WorkWait { work, needs }
    }

    fn shops() -> InMemoryItemStore {
        stocked(&[
            ("shop", "cart", "Shopping cart"),
            ("shop", "pay", "Paying"),
            ("accounts", "login", "Logging in"),
        ])
    }

    #[test]
    fn the_in_memory_store_keeps_the_work_wait_store_contract() {
        let store = InMemoryItemStore::new();
        assert_eq!(block_on(work_wait_store_contract::run(&store)), Ok(()));
    }

    #[test]
    fn a_feature_can_wait_on_one_of_another_project_and_both_sides_read_it() {
        let store = shops();
        let cart = feature("shop", "cart");
        let login = feature("accounts", "login");
        block_on(AddWorkWait { store: &store }.run(&wait(cart.clone(), login.clone()))).unwrap();
        block_on(AddWorkWait { store: &store }.run(&wait(cart.clone(), login.clone()))).unwrap();

        let reading = ReadWorkWaits { store: &store };
        let cart_waits = block_on(reading.run(&cart)).unwrap();
        let waits_on: Vec<_> = cart_waits.needs.iter().map(|named| &named.work).collect();
        assert_eq!(waits_on, [&login]);
        assert_eq!(
            cart_waits.needs.first().map(|named| named.label.as_str()),
            Some("Logging in")
        );
        assert_eq!(cart_waits.needed_by.len(), 0);
        let login_waits = block_on(reading.run(&login)).unwrap();
        let freed: Vec<_> = login_waits
            .needed_by
            .iter()
            .map(|named| named.label.as_str())
            .collect();
        assert_eq!(freed, ["Shopping cart"]);
        assert_eq!(block_on(store.work_waits()).unwrap().len(), 1);
    }

    #[test]
    fn a_loop_through_two_projects_is_refused_with_the_features_named() {
        let store = shops();
        let cart = feature("shop", "cart");
        let pay = feature("shop", "pay");
        let login = feature("accounts", "login");
        let adding = AddWorkWait { store: &store };
        block_on(adding.run(&wait(cart.clone(), login.clone()))).unwrap();
        block_on(adding.run(&wait(login.clone(), pay.clone()))).unwrap();

        let refused = block_on(adding.run(&wait(pay.clone(), cart.clone()))).unwrap_err();
        let AddWorkWaitError::Loop { chain } = &refused else {
            panic!("expected a loop, got {refused:?}");
        };
        let labels: Vec<_> = chain.iter().map(|named| named.label.as_str()).collect();
        assert_eq!(labels, ["Paying", "Shopping cart", "Logging in", "Paying"]);
        let message = refused.to_string();
        assert!(
            message.contains("Paying (shop)")
                && message.contains("Shopping cart (shop)")
                && message.contains("Logging in (accounts)"),
            "{message}"
        );
        assert_eq!(block_on(store.work_waits()).unwrap().len(), 2);
    }

    #[test]
    fn a_feature_cannot_wait_on_itself() {
        let store = shops();
        let cart = feature("shop", "cart");
        let refused = block_on(AddWorkWait { store: &store }.run(&wait(cart.clone(), cart)));
        assert!(
            matches!(&refused, Err(AddWorkWaitError::OnItself(named)) if named.label == "Shopping cart"),
            "{refused:?}"
        );
    }

    #[test]
    fn a_link_to_a_feature_that_does_not_exist_is_refused() {
        let store = shops();
        let missing = feature("shop", "nothing");
        let refused = block_on(
            AddWorkWait { store: &store }.run(&wait(feature("shop", "cart"), missing.clone())),
        );
        assert!(
            matches!(&refused, Err(AddWorkWaitError::UnknownWork(named)) if *named == missing),
            "{refused:?}"
        );
        let unknown_project = feature("elsewhere", "cart");
        let refused = block_on(
            AddWorkWait { store: &store }
                .run(&wait(unknown_project.clone(), feature("shop", "cart"))),
        );
        assert!(
            matches!(&refused, Err(AddWorkWaitError::UnknownWork(named)) if *named == unknown_project),
            "{refused:?}"
        );
        let read = block_on(ReadWorkWaits { store: &store }.run(&missing));
        assert!(
            matches!(&read, Err(ReadWorkWaitsError::UnknownWork(named)) if *named == missing),
            "{read:?}"
        );
    }

    #[test]
    fn taking_a_link_away_lets_the_loop_be_closed_the_other_way() {
        let store = shops();
        let cart = feature("shop", "cart");
        let pay = feature("shop", "pay");
        let adding = AddWorkWait { store: &store };
        block_on(adding.run(&wait(cart.clone(), pay.clone()))).unwrap();
        assert!(block_on(adding.run(&wait(pay.clone(), cart.clone()))).is_err());

        let removing = RemoveWorkWait { store: &store };
        block_on(removing.run(&wait(cart.clone(), pay.clone()))).unwrap();
        let missing = block_on(removing.run(&wait(cart.clone(), pay.clone())));
        assert!(
            matches!(&missing, Err(RemoveWorkWaitError::NoSuchLink(work, needs)) if *work == cart && *needs == pay),
            "{missing:?}"
        );
        block_on(adding.run(&wait(pay, cart))).unwrap();
    }

    #[test]
    fn a_store_that_keeps_changing_underneath_gives_up_with_contended() {
        let store = shops();
        store.lose_next_updates(10);
        let refused = block_on(
            AddWorkWait { store: &store }
                .run(&wait(feature("shop", "cart"), feature("shop", "pay"))),
        );
        assert!(
            matches!(refused, Err(AddWorkWaitError::Contended)),
            "{refused:?}"
        );
    }

    #[test]
    fn an_unavailable_board_is_reported_by_each_use_case() {
        let store = shops();
        let link = wait(feature("shop", "cart"), feature("shop", "pay"));
        store.set_unavailable(true);
        assert!(matches!(
            block_on(AddWorkWait { store: &store }.run(&link)),
            Err(AddWorkWaitError::Unavailable(_))
        ));
        assert!(matches!(
            block_on(RemoveWorkWait { store: &store }.run(&link)),
            Err(RemoveWorkWaitError::Unavailable(_))
        ));
        assert!(matches!(
            block_on(ReadWorkWaits { store: &store }.run(&link.work)),
            Err(ReadWorkWaitsError::Unavailable(_))
        ));
    }
}
