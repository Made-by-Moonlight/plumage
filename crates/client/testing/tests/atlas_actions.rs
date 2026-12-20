#[cfg(test)]
mod atlas_actions {
    use std::collections::BTreeSet;

    use futures_executor::block_on;
    use plumage_client_app::{
        AtlasActions, BoardActions, BoardApiError, DesignActions, DesignApiError, Draft,
        LoadClustersError, LoadFocusError, LoadLineageError, NewThread,
    };
    use plumage_client_domain::{Brief, Links};
    use plumage_client_testing::{FakeBoardApi, FakeClock, FakeDesignApi, InjectedFault};
    use plumage_kernel::{
        Fault, ItemName, Outcome, PlumeName, PlumePresence, PlumeRole, Ruling, Tag, Title,
        UnixMillis,
    };

    const NOW: UnixMillis = UnixMillis::new(1_000_000);

    fn name(raw: &str) -> ItemName {
        ItemName::parse(raw).unwrap()
    }

    fn tag(raw: &str) -> Tag {
        Tag::parse(raw).unwrap()
    }

    fn tawny() -> PlumeName {
        PlumeName::parse("tawny").unwrap()
    }

    fn fault() -> Fault {
        Fault::new(InjectedFault)
    }

    fn draft(raw: &str, tags: &[&str], links: Links) -> Draft {
        Draft {
            name: name(raw),
            title: Title::parse("Rotate plume tokens daily").unwrap(),
            verifies: None,
            level: plumage_kernel::ItemLevel::Standard,
            tags: tags.iter().map(|raw| tag(raw)).collect(),
            brief: Brief {
                outcome: Some(Outcome::parse("No token lives longer than a day.").unwrap()),
                ..Brief::default()
            },
            links,
        }
    }

    fn seen(tags: &[&str], asked_at: UnixMillis) -> PlumePresence {
        PlumePresence {
            craft: None,
            plume: tawny(),
            role: PlumeRole::Builder,
            repos: BTreeSet::default(),
            tags: tags.iter().map(|raw| tag(raw)).collect(),
            asked_at,
        }
    }

    struct Atlas {
        board: FakeBoardApi,
        design: FakeDesignApi,
    }

    impl Atlas {
        fn new() -> Self {
            let clock = FakeClock::at(NOW);
            Self {
                board: FakeBoardApi::leasing(&clock, std::time::Duration::from_secs(600)),
                design: FakeDesignApi::new(&clock),
            }
        }

        fn add(&self, raw: &str, tags: &[&str]) {
            block_on(BoardActions { api: &self.board }.add(&draft(raw, tags, Links::default())))
                .unwrap();
        }

        fn actions(&self) -> AtlasActions<'_, FakeBoardApi, FakeDesignApi> {
            AtlasActions {
                board: &self.board,
                design: &self.design,
            }
        }
    }

    fn areas(atlas: &Atlas) -> Vec<(String, usize)> {
        block_on(atlas.actions().clusters())
            .unwrap()
            .graph
            .areas
            .iter()
            .map(|area| (area.tag.to_string(), area.items))
            .collect()
    }

    #[test]
    fn clusters_group_the_boards_items_by_tag() {
        let atlas = Atlas::new();
        atlas.add("a", &["auth", "ui"]);
        atlas.add("b", &["ui"]);
        assert_eq!(
            areas(&atlas),
            [("auth".to_owned(), 1), ("ui".to_owned(), 2)]
        );
    }

    #[test]
    fn clusters_show_the_plumes_present_and_say_they_are_known() {
        let atlas = Atlas::new();
        atlas.add("a", &["auth"]);
        atlas.board.note_plume(seen(&["auth"], NOW));
        let clusters = block_on(atlas.actions().clusters()).unwrap();
        assert!(clusters.plumes_known);
        assert_eq!(clusters.graph.areas[0].plumes, [tawny()]);
    }

    #[test]
    fn plumes_that_are_known_but_gone_quiet_are_not_unavailable() {
        let atlas = Atlas::new();
        atlas.add("a", &["auth"]);
        atlas
            .board
            .note_plume(seen(&["auth"], UnixMillis::new(NOW.get() - 600_000)));
        let clusters = block_on(atlas.actions().clusters()).unwrap();
        assert!(clusters.plumes_known);
        assert_eq!(clusters.graph.areas[0].plumes, Vec::new());
    }

    #[test]
    fn plumes_are_unavailable_only_when_presence_cannot_be_fetched() {
        let atlas = Atlas::new();
        atlas.add("a", &["auth"]);
        atlas.board.note_plume(seen(&["auth"], NOW));
        atlas.board.lose_plumes(true);
        let clusters = block_on(atlas.actions().clusters()).unwrap();
        assert!(!clusters.plumes_known);
        assert_eq!(clusters.graph.areas[0].items, 1);
        assert_eq!(clusters.graph.areas[0].plumes, Vec::new());
        atlas.board.lose_plumes(false);
        assert!(block_on(atlas.actions().clusters()).unwrap().plumes_known);
    }

    #[test]
    fn a_failing_board_fails_the_clusters() {
        let atlas = Atlas::new();
        atlas.board.fail_next(BoardApiError::Unreachable(fault()));
        assert!(matches!(
            block_on(atlas.actions().clusters()),
            Err(LoadClustersError::ServerUnreachable(_))
        ));
        atlas.board.fail_next(BoardApiError::BoardUnavailable);
        assert!(matches!(
            block_on(atlas.actions().clusters()),
            Err(LoadClustersError::BoardUnavailable)
        ));
        atlas.board.fail_next(BoardApiError::BadResponse(fault()));
        assert!(matches!(
            block_on(atlas.actions().clusters()),
            Err(LoadClustersError::ServerMisbehaved(Some(_)))
        ));
        atlas.board.fail_next(BoardApiError::Contended);
        assert!(matches!(
            block_on(atlas.actions().clusters()),
            Err(LoadClustersError::ServerMisbehaved(None))
        ));
    }

    #[test]
    fn focus_shows_an_area_with_neighbours_two_steps_out() {
        let atlas = Atlas::new();
        atlas.add("a", &["one", "two"]);
        atlas.add("b", &["two", "three"]);
        atlas.add("c", &["three", "four"]);
        atlas.add("d", &["four", "five"]);
        atlas.board.note_plume(seen(&["two"], NOW));
        let focus = block_on(atlas.actions().focus(&tag("two"))).unwrap();
        assert!(focus.plumes_known);
        assert_eq!(focus.focus.area.plumes, [tawny()]);
        let reached: Vec<(String, usize)> = focus
            .focus
            .neighbours
            .iter()
            .map(|neighbour| (neighbour.area.tag.to_string(), neighbour.steps))
            .collect();
        assert_eq!(
            reached,
            [
                ("one".to_owned(), 1),
                ("three".to_owned(), 1),
                ("four".to_owned(), 2)
            ]
        );
    }

    #[test]
    fn focus_marks_plumes_unavailable_when_presence_is_lost() {
        let atlas = Atlas::new();
        atlas.add("a", &["one"]);
        atlas.board.lose_plumes(true);
        let focus = block_on(atlas.actions().focus(&tag("one"))).unwrap();
        assert!(!focus.plumes_known);
    }

    #[test]
    fn focus_on_a_tag_nothing_carries_is_refused() {
        let atlas = Atlas::new();
        atlas.add("a", &["one"]);
        match block_on(atlas.actions().focus(&tag("missing"))) {
            Err(LoadFocusError::UnknownArea(unknown)) => assert_eq!(unknown, tag("missing")),
            other => panic!("expected an unknown area, got {other:?}"),
        }
    }

    #[test]
    fn a_failing_board_fails_the_focus() {
        let atlas = Atlas::new();
        atlas.board.fail_next(BoardApiError::Unreachable(fault()));
        assert!(matches!(
            block_on(atlas.actions().focus(&tag("one"))),
            Err(LoadFocusError::ServerUnreachable(_))
        ));
        atlas.board.fail_next(BoardApiError::BoardUnavailable);
        assert!(matches!(
            block_on(atlas.actions().focus(&tag("one"))),
            Err(LoadFocusError::BoardUnavailable)
        ));
        atlas.board.fail_next(BoardApiError::BadResponse(fault()));
        assert!(matches!(
            block_on(atlas.actions().focus(&tag("one"))),
            Err(LoadFocusError::ServerMisbehaved(Some(_)))
        ));
    }

    fn decided(atlas: &Atlas) -> plumage_kernel::Decision {
        let designing = DesignActions { api: &atlas.design };
        let thread = block_on(designing.start(&NewThread {
            reads: Vec::new(),
            title: Some(Title::parse("Token lives").unwrap()),
            tags: Vec::new(),
            repo: None,
            by: tawny(),
            first: None,
            follows: Vec::new(),
        }))
        .unwrap();
        block_on(designing.decide(
            &thread.id,
            &tawny(),
            &Ruling {
                decided: "Tokens live a day.".parse().unwrap(),
                why: "A leak lasts no longer.".parse().unwrap(),
                considered: Vec::new(),
            },
        ))
        .unwrap()
    }

    #[test]
    fn lineage_joins_decisions_to_the_work_carrying_them_out() {
        let atlas = Atlas::new();
        atlas.add("rotate", &[]);
        atlas.add("unrelated", &[]);
        let decision = decided(&atlas);
        atlas.board.carry_out(&name("rotate"), &decision);
        let lineage = block_on(atlas.actions().lineage()).unwrap();
        assert_eq!(lineage.decisions.len(), 1);
        assert_eq!(lineage.decisions[0].id, decision.id);
        assert_eq!(lineage.decisions[0].work, [name("rotate")]);
        assert_eq!(lineage.work.len(), 2);
    }

    #[test]
    fn lineage_keeps_a_decision_no_work_carries_out() {
        let atlas = Atlas::new();
        let decision = decided(&atlas);
        let lineage = block_on(atlas.actions().lineage()).unwrap();
        assert_eq!(lineage.decisions.len(), 1);
        assert_eq!(lineage.decisions[0].id, decision.id);
        assert_eq!(lineage.decisions[0].work, Vec::new());
        assert_eq!(lineage.work, Vec::new());
    }

    #[test]
    fn a_failing_server_fails_the_lineage() {
        let atlas = Atlas::new();
        atlas.board.fail_next(BoardApiError::Unreachable(fault()));
        assert!(matches!(
            block_on(atlas.actions().lineage()),
            Err(LoadLineageError::ServerUnreachable(_))
        ));
        atlas.board.fail_next(BoardApiError::BoardUnavailable);
        assert!(matches!(
            block_on(atlas.actions().lineage()),
            Err(LoadLineageError::BoardUnavailable)
        ));
        atlas.board.fail_next(BoardApiError::BadResponse(fault()));
        assert!(matches!(
            block_on(atlas.actions().lineage()),
            Err(LoadLineageError::ServerMisbehaved(Some(_)))
        ));
        atlas.design.fail_next(DesignApiError::Unreachable(fault()));
        assert!(matches!(
            block_on(atlas.actions().lineage()),
            Err(LoadLineageError::ServerUnreachable(_))
        ));
        atlas.design.fail_next(DesignApiError::BoardUnavailable);
        assert!(matches!(
            block_on(atlas.actions().lineage()),
            Err(LoadLineageError::BoardUnavailable)
        ));
        atlas.design.fail_next(DesignApiError::BadResponse(fault()));
        assert!(matches!(
            block_on(atlas.actions().lineage()),
            Err(LoadLineageError::ServerMisbehaved(Some(_)))
        ));
        atlas.design.fail_next(DesignApiError::Contended);
        assert!(matches!(
            block_on(atlas.actions().lineage()),
            Err(LoadLineageError::ServerMisbehaved(None))
        ));
    }

    #[test]
    fn a_detail_that_fails_fails_the_lineage() {
        let atlas = Atlas::new();
        atlas.add("a", &[]);
        atlas.board.fail_after(1, BoardApiError::BoardUnavailable);
        assert!(matches!(
            block_on(atlas.actions().lineage()),
            Err(LoadLineageError::BoardUnavailable)
        ));
    }
}
