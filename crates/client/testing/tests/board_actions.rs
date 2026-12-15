#[cfg(test)]
mod board_actions {
    use futures_executor::block_on;
    use plumage_client_app::{
        ActOnClaimError, AddItemError, BoardActions, BoardApiError, ClaimAction, ClaimItemError,
        Draft, LoadBoardError,
    };
    use plumage_client_domain::{CardState, ColumnKind};
    use plumage_client_testing::{FakeBoardApi, InjectedFault};
    use plumage_kernel::{Fault, ItemName, PlumeName, Title, UnixMillis};

    fn name(raw: &str) -> ItemName {
        ItemName::parse(raw).unwrap()
    }

    fn tawny() -> PlumeName {
        PlumeName::parse("tawny").unwrap()
    }

    fn draft(raw: &str) -> Draft {
        Draft {
            name: name(raw),
            title: Title::parse("Rotate plume tokens daily").unwrap(),
            verifies: None,
            tags: Vec::new(),
        }
    }

    fn fault() -> Fault {
        Fault::new(InjectedFault)
    }

    fn every_api_error() -> Vec<BoardApiError> {
        vec![
            BoardApiError::NotFound,
            BoardApiError::AlreadyExists,
            BoardApiError::UnknownVerifiedItem,
            BoardApiError::VerifiesAVerification,
            BoardApiError::ClaimedByOther { by: tawny() },
            BoardApiError::ItemDone,
            BoardApiError::OwnWork,
            BoardApiError::NotClaimed,
            BoardApiError::LeaseExpired,
            BoardApiError::Contended,
            BoardApiError::InvalidFields(vec!["name".to_owned()]),
            BoardApiError::BoardUnavailable,
            BoardApiError::Unreachable(fault()),
            BoardApiError::BadResponse(fault()),
        ]
    }

    #[test]
    fn loads_the_board_into_columns() {
        let api = FakeBoardApi::new(UnixMillis::new(1000));
        let actions = BoardActions { api: &api };
        block_on(actions.add(&draft("open-one"))).unwrap();
        block_on(actions.add(&draft("held"))).unwrap();
        block_on(actions.claim(&name("held"), &tawny())).unwrap();

        let view = block_on(actions.load()).unwrap();

        assert_eq!(view.columns[0].kind, ColumnKind::InProgress);
        assert_eq!(view.columns[0].cards[0].name, name("held"));
        assert_eq!(view.columns[1].cards[0].name, name("open-one"));
    }

    #[test]
    fn acts_on_claims() {
        let api = FakeBoardApi::new(UnixMillis::new(1000));
        let actions = BoardActions { api: &api };
        block_on(actions.add(&draft("x"))).unwrap();
        block_on(actions.claim(&name("x"), &tawny())).unwrap();

        let done = block_on(actions.act(&name("x"), &tawny(), ClaimAction::Complete)).unwrap();

        assert!(matches!(done.state, CardState::Done { .. }));
    }

    #[test]
    fn loading_maps_every_api_error() {
        let api = FakeBoardApi::new(UnixMillis::new(0));
        let actions = BoardActions { api: &api };
        let mut seen = Vec::new();
        for error in every_api_error() {
            api.fail_next(error);
            seen.push(match block_on(actions.load()) {
                Err(LoadBoardError::ServerUnreachable(_)) => "unreachable",
                Err(LoadBoardError::BoardUnavailable) => "unavailable",
                Err(LoadBoardError::ServerMisbehaved(Some(_))) => "bad response",
                Err(LoadBoardError::ServerMisbehaved(None)) => "misplaced",
                Ok(_) => "ok",
            });
        }
        assert_eq!(
            seen,
            [
                "misplaced",
                "misplaced",
                "misplaced",
                "misplaced",
                "misplaced",
                "misplaced",
                "misplaced",
                "misplaced",
                "misplaced",
                "misplaced",
                "misplaced",
                "unavailable",
                "unreachable",
                "bad response"
            ]
        );
    }

    #[test]
    fn adding_maps_every_api_error() {
        let api = FakeBoardApi::new(UnixMillis::new(0));
        let actions = BoardActions { api: &api };
        let mut seen = Vec::new();
        for error in every_api_error() {
            api.fail_next(error);
            seen.push(match block_on(actions.add(&draft("x"))) {
                Err(AddItemError::AlreadyExists) => "exists",
                Err(AddItemError::UnknownVerifiedItem) => "unknown verified",
                Err(AddItemError::VerifiesAVerification) => "verifies verification",
                Err(AddItemError::InvalidFields(_)) => "invalid",
                Err(AddItemError::ServerUnreachable(_)) => "unreachable",
                Err(AddItemError::BoardUnavailable) => "unavailable",
                Err(AddItemError::ServerMisbehaved(Some(_))) => "bad response",
                Err(AddItemError::ServerMisbehaved(None)) => "misplaced",
                Ok(_) => "ok",
            });
        }
        assert_eq!(
            seen,
            [
                "misplaced",
                "exists",
                "unknown verified",
                "verifies verification",
                "misplaced",
                "misplaced",
                "misplaced",
                "misplaced",
                "misplaced",
                "misplaced",
                "invalid",
                "unavailable",
                "unreachable",
                "bad response"
            ]
        );
    }

    #[test]
    fn claiming_maps_every_api_error() {
        let api = FakeBoardApi::new(UnixMillis::new(0));
        let actions = BoardActions { api: &api };
        let mut seen = Vec::new();
        for error in every_api_error() {
            api.fail_next(error);
            seen.push(match block_on(actions.claim(&name("x"), &tawny())) {
                Err(ClaimItemError::NotFound) => "not found",
                Err(ClaimItemError::ClaimedByOther { .. }) => "held",
                Err(ClaimItemError::AlreadyDone) => "done",
                Err(ClaimItemError::OwnWork) => "own work",
                Err(ClaimItemError::Contended) => "contended",
                Err(ClaimItemError::InvalidFields(_)) => "invalid",
                Err(ClaimItemError::ServerUnreachable(_)) => "unreachable",
                Err(ClaimItemError::BoardUnavailable) => "unavailable",
                Err(ClaimItemError::ServerMisbehaved(Some(_))) => "bad response",
                Err(ClaimItemError::ServerMisbehaved(None)) => "misplaced",
                Ok(_) => "ok",
            });
        }
        assert_eq!(
            seen,
            [
                "not found",
                "misplaced",
                "misplaced",
                "misplaced",
                "held",
                "done",
                "own work",
                "misplaced",
                "misplaced",
                "contended",
                "invalid",
                "unavailable",
                "unreachable",
                "bad response"
            ]
        );
    }

    #[test]
    fn acting_maps_every_api_error() {
        let api = FakeBoardApi::new(UnixMillis::new(0));
        let actions = BoardActions { api: &api };
        let mut seen = Vec::new();
        for error in every_api_error() {
            api.fail_next(error);
            seen.push(
                match block_on(actions.act(&name("x"), &tawny(), ClaimAction::Renew)) {
                    Err(ActOnClaimError::NotFound) => "not found",
                    Err(ActOnClaimError::NotClaimed) => "not claimed",
                    Err(ActOnClaimError::ClaimedByOther { .. }) => "held",
                    Err(ActOnClaimError::LeaseExpired) => "expired",
                    Err(ActOnClaimError::AlreadyDone) => "done",
                    Err(ActOnClaimError::Contended) => "contended",
                    Err(ActOnClaimError::InvalidFields(_)) => "invalid",
                    Err(ActOnClaimError::ServerUnreachable(_)) => "unreachable",
                    Err(ActOnClaimError::BoardUnavailable) => "unavailable",
                    Err(ActOnClaimError::ServerMisbehaved(Some(_))) => "bad response",
                    Err(ActOnClaimError::ServerMisbehaved(None)) => "misplaced",
                    Ok(_) => "ok",
                },
            );
        }
        assert_eq!(
            seen,
            [
                "not found",
                "misplaced",
                "misplaced",
                "misplaced",
                "held",
                "done",
                "misplaced",
                "not claimed",
                "expired",
                "contended",
                "invalid",
                "unavailable",
                "unreachable",
                "bad response"
            ]
        );
    }
}
