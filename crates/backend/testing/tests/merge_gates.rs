#[cfg(test)]
mod merge_gates {
    use std::collections::BTreeSet;

    use futures_executor::block_on;
    use plumage_backend_app::{
        ChangeMergeGates, ChangeMergeGatesError, ChatStore, ItemMergeGates, ItemStore,
        PresenceStore, ReadMergeGates, ReadMergeGatesError,
    };
    use plumage_backend_domain::{Brief, Item, Links, Task};
    use plumage_backend_testing::{FixedClock, InMemoryItemStore};
    use plumage_kernel::{
        Approval, CheckCommand, Gate, GateChange, GateError, GateKind, ItemName, Micros, Outcome,
        PlumeName, PlumePresence, PlumeRole, Project, ProjectId, Title, UnixMillis,
    };

    fn project(raw: &str) -> ProjectId {
        ProjectId::parse(raw).unwrap()
    }

    fn person(raw: &str) -> PlumeName {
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
            plume: person("kite"),
            role: PlumeRole::Builder,
            repos: BTreeSet::new(),
            tags: BTreeSet::new(),
            asked_at: UnixMillis::new(5),
            craft: None,
        }))
        .unwrap();
        store
    }

    fn change(
        store: &InMemoryItemStore,
        id: &str,
        change: GateChange,
        by: &str,
    ) -> Result<plumage_backend_app::ProjectGates, ChangeMergeGatesError> {
        block_on(
            ChangeMergeGates {
                store,
                clock: &FixedClock::at(UnixMillis::new(42)),
            }
            .run(&project(id), change, &person(by)),
        )
    }

    fn read(
        store: &InMemoryItemStore,
        id: &str,
    ) -> Result<plumage_backend_app::ProjectGates, ReadMergeGatesError> {
        block_on(ReadMergeGates { store }.run(&project(id)))
    }

    #[test]
    fn a_new_project_starts_with_the_five_gates_and_no_changes() {
        let store = stocked();
        let read = read(&store, "careful").unwrap();
        assert_eq!(read.gates.in_order(), GateKind::ALL);
        assert_eq!(read.changes, []);
    }

    #[test]
    fn two_projects_keep_their_own_gates() {
        let store = stocked();
        change(
            &store,
            "easygoing",
            GateChange::Remove(GateKind::YourApproval),
            "sam",
        )
        .unwrap();
        assert!(
            read(&store, "careful")
                .unwrap()
                .gates
                .has(GateKind::YourApproval)
        );
        assert!(
            !read(&store, "easygoing")
                .unwrap()
                .gates
                .has(GateKind::YourApproval)
        );
    }

    #[test]
    fn each_change_is_kept_with_who_made_it_and_when() {
        let store = stocked();
        change(
            &store,
            "careful",
            GateChange::Remove(GateKind::DesignSignOff),
            "sam",
        )
        .unwrap();
        let after = change(
            &store,
            "careful",
            GateChange::Add {
                gate: Gate::DesignSignOff,
                place: Some(4),
            },
            "wren-for-sam",
        )
        .unwrap();
        let who: Vec<(String, i64, String)> = after
            .changes
            .iter()
            .map(|record| {
                (
                    record.by.to_string(),
                    record.at.get(),
                    record.what.as_str().to_owned(),
                )
            })
            .collect();
        assert_eq!(
            who,
            [
                ("sam".into(), 42, "removed Design sign-off".into()),
                (
                    "wren-for-sam".into(),
                    42,
                    "added Design sign-off at place 4".into()
                ),
            ]
        );
        assert_eq!(after.gates.in_order()[3], GateKind::DesignSignOff);
    }

    #[test]
    fn a_project_adds_changes_orders_and_removes_gates_with_settings() {
        let store = stocked();
        let command = |text: &str| Gate::RunCommand(CheckCommand::parse(text).unwrap());
        change(
            &store,
            "careful",
            GateChange::Add {
                gate: command("just test"),
                place: Some(4),
            },
            "sam",
        )
        .unwrap();
        change(
            &store,
            "careful",
            GateChange::Add {
                gate: Gate::CostLimit(Micros(5_000_000)),
                place: None,
            },
            "sam",
        )
        .unwrap();
        change(
            &store,
            "careful",
            GateChange::Set(command("just check")),
            "sam",
        )
        .unwrap();
        let ordered = change(
            &store,
            "careful",
            GateChange::Move {
                gate: GateKind::CostLimit,
                place: 4,
            },
            "sam",
        )
        .unwrap();
        assert_eq!(
            ordered.gates.gates()[3..5],
            [Gate::CostLimit(Micros(5_000_000)), command("just check")]
        );
        let shown: Vec<&str> = ordered
            .changes
            .iter()
            .map(|record| record.what.as_str())
            .collect();
        assert_eq!(
            shown,
            [
                "added Run a command (just test) at place 4",
                "added Cost limit ($5.00) last",
                "set Run a command (just check)",
                "moved Cost limit to place 4"
            ]
        );
        let removed = change(
            &store,
            "careful",
            GateChange::Remove(GateKind::RunCommand),
            "sam",
        )
        .unwrap();
        assert!(!removed.gates.has(GateKind::RunCommand));
        assert!(
            read(&store, "easygoing")
                .unwrap()
                .gates
                .gates()
                .iter()
                .all(|gate| !gate.kind().takes_setting())
        );
    }

    #[test]
    fn the_first_three_gates_and_repeats_are_refused_and_nothing_is_kept() {
        let store = stocked();
        assert!(matches!(
            change(
                &store,
                "careful",
                GateChange::Remove(GateKind::ChecksAreGreen),
                "sam"
            ),
            Err(ChangeMergeGatesError::Refused(GateError::Fixed(_)))
        ));
        assert!(matches!(
            change(
                &store,
                "careful",
                GateChange::Add {
                    gate: Gate::YourApproval(Approval::ProtectedFiles),
                    place: None
                },
                "sam"
            ),
            Err(ChangeMergeGatesError::Refused(GateError::AlreadyThere(_)))
        ));
        assert_eq!(read(&store, "careful").unwrap().changes, []);
    }

    #[test]
    fn a_plume_is_refused_and_the_designer_acting_for_a_person_is_not() {
        let store = stocked();
        assert!(matches!(
            change(
                &store,
                "careful",
                GateChange::Remove(GateKind::YourApproval),
                "kite"
            ),
            Err(ChangeMergeGatesError::NotAPersonOrDesigner { .. })
        ));
        assert!(
            change(
                &store,
                "careful",
                GateChange::Remove(GateKind::YourApproval),
                "wren-for-sam"
            )
            .is_ok()
        );
    }

    #[test]
    fn an_unknown_project_is_refused() {
        let store = stocked();
        assert!(matches!(
            change(
                &store,
                "nowhere",
                GateChange::Remove(GateKind::YourApproval),
                "sam"
            ),
            Err(ChangeMergeGatesError::UnknownProject)
        ));
        assert!(matches!(
            read(&store, "nowhere"),
            Err(ReadMergeGatesError::UnknownProject)
        ));
    }

    #[test]
    fn a_change_made_on_gates_that_moved_on_is_contended() {
        let store = stocked();
        let before = read(&store, "careful").unwrap().gates;
        change(
            &store,
            "careful",
            GateChange::Remove(GateKind::YourApproval),
            "sam",
        )
        .unwrap();
        let record = plumage_kernel::GateRecord::of(
            &GateChange::Remove(GateKind::DesignSignOff),
            person("sam"),
            UnixMillis::new(1),
        );
        let stale =
            block_on(store.change_merge_gates(&project("careful"), &before, &before, &record));
        assert!(matches!(
            stale,
            Err(plumage_backend_app::ChatWriteError::Changed)
        ));
        assert!(
            ChangeMergeGatesError::Contended
                .to_string()
                .contains("try again")
        );
    }

    fn put_on_the_board(store: &InMemoryItemStore, raw: &str, of: Option<&str>) {
        put_held_on_the_board(store, raw, of, false);
    }

    fn put_held_on_the_board(
        store: &InMemoryItemStore,
        raw: &str,
        of: Option<&str>,
        hold_for_approval: bool,
    ) {
        let item = Item::new(
            ItemName::parse(raw).unwrap(),
            Title::parse("Rotate tokens").unwrap(),
            Task::Work,
            BTreeSet::new(),
            Brief {
                outcome: Some(Outcome::parse("Done.").unwrap()),
                hold_for_approval,
                ..Brief::default()
            },
            Links {
                project: of.map(project),
                ..Links::default()
            },
            UnixMillis::new(4),
        )
        .unwrap();
        block_on(store.insert(&item)).unwrap();
    }

    fn gates_of(store: &InMemoryItemStore, raw: &str) -> Vec<GateKind> {
        block_on(ItemMergeGates { store }.run(&ItemName::parse(raw).unwrap()))
            .unwrap()
            .in_order()
    }

    #[test]
    fn an_item_has_the_gates_of_the_project_it_belongs_to_and_other_work_the_standard_ones() {
        let store = stocked();
        put_on_the_board(&store, "rotate", Some("careful"));
        put_on_the_board(&store, "loose", None);
        change(
            &store,
            "careful",
            GateChange::Remove(GateKind::YourApproval),
            "sam",
        )
        .unwrap();
        assert!(!gates_of(&store, "rotate").contains(&GateKind::YourApproval));
        assert_eq!(gates_of(&store, "loose"), GateKind::ALL);
        assert_eq!(gates_of(&store, "unheard-of"), GateKind::ALL);
    }

    fn approval_of(store: &InMemoryItemStore, raw: &str) -> Option<Approval> {
        block_on(ItemMergeGates { store }.run(&ItemName::parse(raw).unwrap()))
            .unwrap()
            .gates()
            .iter()
            .find_map(|gate| match gate {
                Gate::YourApproval(approval) => Some(*approval),
                Gate::FitsOnMain
                | Gate::ChecksAreGreen
                | Gate::MatchesItsSpec
                | Gate::DesignSignOff
                | Gate::RunCommand(_)
                | Gate::CostLimit(_) => None,
            })
    }

    #[test]
    fn your_approval_is_set_to_everything_kept_and_set_back_per_project() {
        let store = stocked();
        put_on_the_board(&store, "rotate", Some("careful"));
        put_on_the_board(&store, "other", Some("easygoing"));
        assert_eq!(
            approval_of(&store, "rotate"),
            Some(Approval::ProtectedFiles)
        );
        let set = change(
            &store,
            "careful",
            GateChange::Set(Gate::YourApproval(Approval::Everything)),
            "sam",
        )
        .unwrap();
        assert_eq!(set.gates.gates()[4].text(), "your-approval:everything");
        assert_eq!(
            set.changes[0].what.as_str(),
            "set Your approval (everything)"
        );
        assert_eq!(read(&store, "careful").unwrap().gates, set.gates);
        assert_eq!(approval_of(&store, "rotate"), Some(Approval::Everything));
        assert_eq!(approval_of(&store, "other"), Some(Approval::ProtectedFiles));
        assert!(matches!(
            change(
                &store,
                "careful",
                GateChange::Set(Gate::YourApproval(Approval::Everything)),
                "sam"
            ),
            Err(ChangeMergeGatesError::Refused(GateError::AlreadyThere(
                GateKind::YourApproval
            )))
        ));
        change(
            &store,
            "careful",
            GateChange::Set(Gate::YourApproval(Approval::ProtectedFiles)),
            "sam",
        )
        .unwrap();
        assert_eq!(
            approval_of(&store, "rotate"),
            Some(Approval::ProtectedFiles)
        );
    }

    #[test]
    fn your_approval_can_be_added_back_holding_everything() {
        let store = stocked();
        change(
            &store,
            "careful",
            GateChange::Remove(GateKind::YourApproval),
            "sam",
        )
        .unwrap();
        let added = change(
            &store,
            "careful",
            GateChange::Add {
                gate: Gate::YourApproval(Approval::Everything),
                place: None,
            },
            "sam",
        )
        .unwrap();
        assert_eq!(added.gates.gates()[4].label(), "Your approval (everything)");
    }

    #[test]
    fn one_piece_held_for_approval_holds_everything_whatever_its_project_says() {
        let store = stocked();
        put_held_on_the_board(&store, "rotate", Some("careful"), true);
        put_held_on_the_board(&store, "loose", None, true);
        put_held_on_the_board(&store, "plain", Some("careful"), false);
        change(
            &store,
            "careful",
            GateChange::Remove(GateKind::YourApproval),
            "sam",
        )
        .unwrap();
        assert_eq!(approval_of(&store, "rotate"), Some(Approval::Everything));
        assert_eq!(
            gates_of(&store, "rotate").last(),
            Some(&GateKind::YourApproval)
        );
        assert_eq!(approval_of(&store, "loose"), Some(Approval::Everything));
        assert_eq!(approval_of(&store, "plain"), None);
    }

    #[test]
    fn says_so_when_the_store_is_unavailable() {
        let store = stocked();
        store.set_unavailable(true);
        assert!(matches!(
            change(
                &store,
                "careful",
                GateChange::Remove(GateKind::YourApproval),
                "sam"
            ),
            Err(ChangeMergeGatesError::Unavailable(_))
        ));
        assert!(matches!(
            read(&store, "careful"),
            Err(ReadMergeGatesError::Unavailable(_))
        ));
    }
}
