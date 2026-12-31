#[cfg(test)]
mod aerie {
    use std::collections::BTreeSet;

    use futures_executor::block_on;
    use plumage_backend_app::{
        AerieLook, PresenceStore, ReadAerie, ReadAerieError, RecordAerieAct, RecordAerieActError,
        SetAerieAllowed, SetAerieAllowedError, SetAerieLimit, SetAerieLimitError,
    };
    use plumage_backend_testing::InMemoryItemStore;
    use plumage_kernel::{
        AerieAct, AerieKind, Line, MOST_AERIE_ACTS, PlumeName, PlumePresence, PlumeRole, Project,
        ProjectId, Title, UnixMillis,
    };

    use plumage_backend_app::ChatStore;

    fn project(raw: &str) -> ProjectId {
        ProjectId::parse(raw).unwrap()
    }

    fn name(raw: &str) -> PlumeName {
        PlumeName::parse(raw).unwrap()
    }

    fn stocked() -> InMemoryItemStore {
        let store = InMemoryItemStore::new();
        for id in ["careful", "easygoing"] {
            block_on(store.add_project(&Project {
                id: project(id),
                title: Title::parse("A project").unwrap(),
                created_at: UnixMillis::new(1),
                suspended: None,
            }))
            .unwrap();
        }
        block_on(store.note_plume(&PlumePresence {
            plume: name("kite"),
            role: PlumeRole::Builder,
            repos: BTreeSet::new(),
            tags: BTreeSet::new(),
            asked_at: UnixMillis::new(5),
            craft: None,
        }))
        .unwrap();
        store
    }

    fn act(kind: AerieKind, at: i64) -> AerieAct {
        AerieAct {
            kind,
            at: UnixMillis::new(at),
            woken_by: Line::parse("kite asked how long a token lasts").unwrap(),
            did: Line::parse("answered: an hour").unwrap(),
            why: Line::parse("the spec says tokens last an hour").unwrap(),
        }
    }

    fn record(
        store: &InMemoryItemStore,
        id: &str,
        act: &AerieAct,
    ) -> Result<(), RecordAerieActError> {
        block_on(RecordAerieAct { store }.run(&project(id), act))
    }

    fn read(store: &InMemoryItemStore, id: &str) -> Result<AerieLook, ReadAerieError> {
        block_on(ReadAerie { store }.run(&project(id)))
    }

    fn set(
        store: &InMemoryItemStore,
        id: &str,
        kind: AerieKind,
        allowed: bool,
        by: &str,
    ) -> Result<plumage_kernel::AerieSwitches, SetAerieAllowedError> {
        block_on(SetAerieAllowed { store }.run(&project(id), kind, allowed, &name(by)))
    }

    #[test]
    fn what_aerie_did_is_listed_newest_first_with_its_cause_and_reason() {
        let store = stocked();
        record(&store, "careful", &act(AerieKind::AnswerQuestions, 10)).unwrap();
        record(&store, "careful", &act(AerieKind::PutFixesOnBoard, 20)).unwrap();
        record(&store, "easygoing", &act(AerieKind::GetStuckWorkGoing, 30)).unwrap();
        let look = read(&store, "careful").unwrap();
        assert_eq!(
            look.acts,
            vec![
                act(AerieKind::PutFixesOnBoard, 20),
                act(AerieKind::AnswerQuestions, 10)
            ]
        );
        assert_eq!(
            look.acts[0].woken_by.as_str(),
            "kite asked how long a token lasts"
        );
        assert_eq!(look.switches.off(), []);
    }

    #[test]
    fn only_the_newest_acts_are_listed() {
        let store = stocked();
        for at in 0..=i64::try_from(MOST_AERIE_ACTS).unwrap() {
            record(&store, "careful", &act(AerieKind::AnswerQuestions, at)).unwrap();
        }
        let look = read(&store, "careful").unwrap();
        assert_eq!(look.acts.len(), MOST_AERIE_ACTS);
        assert_eq!(look.acts.last().unwrap().at, UnixMillis::new(1));
    }

    #[test]
    fn a_kind_turned_off_for_one_project_is_refused_there_and_only_there() {
        let store = stocked();
        let switches = set(&store, "careful", AerieKind::AnswerQuestions, false, "sam").unwrap();
        assert!(!switches.allows(AerieKind::AnswerQuestions));
        assert!(matches!(
            record(&store, "careful", &act(AerieKind::AnswerQuestions, 10)),
            Err(RecordAerieActError::TurnedOff(AerieKind::AnswerQuestions))
        ));
        record(&store, "careful", &act(AerieKind::PutFixesOnBoard, 11)).unwrap();
        record(&store, "easygoing", &act(AerieKind::AnswerQuestions, 12)).unwrap();
        let look = read(&store, "careful").unwrap();
        assert_eq!(look.switches.off(), [AerieKind::AnswerQuestions]);
        assert_eq!(look.acts.len(), 1);
    }

    #[test]
    fn a_kind_turned_off_is_allowed_again() {
        let store = stocked();
        set(
            &store,
            "careful",
            AerieKind::GetStuckWorkGoing,
            false,
            "sam",
        )
        .unwrap();
        let again = set(&store, "careful", AerieKind::GetStuckWorkGoing, true, "sam").unwrap();
        assert_eq!(again.off(), []);
        record(&store, "careful", &act(AerieKind::GetStuckWorkGoing, 10)).unwrap();
    }

    #[test]
    fn a_plume_and_the_designer_cannot_change_what_aerie_may_do() {
        let store = stocked();
        for by in ["kite", "wren-for-sam"] {
            assert!(matches!(
                set(&store, "careful", AerieKind::AnswerQuestions, false, by),
                Err(SetAerieAllowedError::NotAPerson { .. })
            ));
        }
        assert_eq!(read(&store, "careful").unwrap().switches.off(), []);
    }

    fn limit(
        store: &InMemoryItemStore,
        id: &str,
        wakes_a_day: u32,
        by: &str,
    ) -> Result<u32, SetAerieLimitError> {
        block_on(SetAerieLimit { store }.run(&project(id), wakes_a_day, &name(by)))
    }

    #[test]
    fn a_person_sets_how_often_aerie_is_woken_for_one_project_and_a_plume_cannot() {
        let store = stocked();
        assert_eq!(limit(&store, "careful", 2, "sam").unwrap(), 2);
        assert_eq!(limit(&store, "careful", 0, "sam").unwrap(), 0);
        for by in ["kite", "wren-for-sam"] {
            assert!(matches!(
                limit(&store, "careful", 50, by),
                Err(SetAerieLimitError::NotAPerson { .. })
            ));
        }
        assert_eq!(
            block_on(plumage_backend_app::AerieStore::aerie_limit(
                &store,
                &project("careful")
            ))
            .unwrap(),
            0
        );
        assert_eq!(
            block_on(plumage_backend_app::AerieStore::aerie_limit(
                &store,
                &project("easygoing")
            ))
            .unwrap(),
            plumage_kernel::DEFAULT_WAKES_A_DAY
        );
    }

    #[test]
    fn a_limit_for_an_unknown_project_or_an_unavailable_store_is_refused() {
        let store = stocked();
        assert!(matches!(
            limit(&store, "nowhere", 1, "sam"),
            Err(SetAerieLimitError::UnknownProject)
        ));
        store.set_unavailable(true);
        assert!(matches!(
            limit(&store, "careful", 1, "sam"),
            Err(SetAerieLimitError::Unavailable(_))
        ));
    }

    #[test]
    fn an_unknown_project_is_refused() {
        let store = stocked();
        assert!(matches!(
            read(&store, "nowhere"),
            Err(ReadAerieError::UnknownProject)
        ));
        assert!(matches!(
            set(&store, "nowhere", AerieKind::AnswerQuestions, false, "sam"),
            Err(SetAerieAllowedError::UnknownProject)
        ));
        assert!(matches!(
            record(&store, "nowhere", &act(AerieKind::AnswerQuestions, 1)),
            Err(RecordAerieActError::UnknownProject)
        ));
    }

    #[test]
    fn an_unavailable_store_is_reported() {
        let store = stocked();
        store.set_unavailable(true);
        assert!(matches!(
            read(&store, "careful"),
            Err(ReadAerieError::Unavailable(_))
        ));
        assert!(matches!(
            set(&store, "careful", AerieKind::AnswerQuestions, false, "sam"),
            Err(SetAerieAllowedError::Unavailable(_))
        ));
        assert!(matches!(
            record(&store, "careful", &act(AerieKind::AnswerQuestions, 1)),
            Err(RecordAerieActError::Unavailable(_))
        ));
    }
}
