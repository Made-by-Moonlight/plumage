#[cfg(test)]
mod board_actions {
    use std::collections::BTreeSet;
    use std::time::Duration;

    use futures_executor::block_on;
    use plumage_client_app::{
        ActOnClaimError, AddItemError, AllowItemError, AnswerQuestionError, AskQuestionError,
        Asking, AssignItemError, Assignee, BoardActions, BoardApiError, ClaimAction,
        ClaimItemError, DeleteItemsError, Draft, EditItemError, ItemChanges, JudgeItemError,
        Judgement, ListPlumesError, ListPricesError, ListQuestionsError, LoadBoardError,
        OfferAgainError, OpenReworkError, PriceChange, PriceTextError, ProgressNote,
        ReportChecksError, ReportMergeError, ReportStatusError, RequestContextError,
        SaveProgressError, SetPriceError, ShowItemError, SplitItemError, Splitting, StatusSaid,
        Submission, SubmitItemError, VerifyAgainError, WithdrawItemError, WithdrawQuestionError,
    };
    use plumage_client_domain::{Brief, CardState, ColumnKind, Links};
    use plumage_client_testing::{FakeBoardApi, FakeClock, InjectedFault};
    use plumage_kernel::{
        CheckCommand, CheckOutput, Choices, CommitId, Fault, ItemName, Line, Micros, Outcome,
        Phase, PlumeName, PlumePresence, PlumeRole, Prose, QuestionId, ReleaseReason, Remark,
        RepoName, ReworkReason, Statement, StatusSource, Tag, Title, UnixMillis, Verdict,
        VerifyAgainReason,
    };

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
            level: plumage_kernel::ItemLevel::Standard,
            tags: Vec::new(),
            brief: Brief {
                outcome: Some(Outcome::parse("No token lives longer than a day.").unwrap()),
                ..Brief::default()
            },
            links: Links::default(),
        }
    }

    fn fault() -> Fault {
        Fault::new(InjectedFault)
    }

    fn question_id() -> QuestionId {
        QuestionId::of(&name("x"), 1)
    }

    fn statement(asked: &str) -> Statement {
        Statement {
            question: asked.parse().unwrap(),
            why_it_matters: "Every page starts with it.".parse().unwrap(),
            facts: "README.md uses both.".parse().unwrap(),
            choices: Choices::default(),
        }
    }

    fn asking() -> Asking {
        Asking {
            statement: statement("Hello or hi?"),
            explains: None,
            so_far: None,
            branch: None,
            commit: None,
        }
    }

    fn every_api_error() -> Vec<BoardApiError> {
        vec![
            BoardApiError::NotFound,
            BoardApiError::AlreadyExists,
            BoardApiError::UnknownVerifiedItem,
            BoardApiError::VerifiesAVerification,
            BoardApiError::MissingOutcome,
            BoardApiError::UnknownLinkedItem(name("x")),
            BoardApiError::ClaimedByOther { by: tawny() },
            BoardApiError::ItemDone,
            BoardApiError::NeedsPerson,
            BoardApiError::MissingVerdict,
            BoardApiError::VerdictOnWork,
            BoardApiError::MissingCommit,
            BoardApiError::WorkNotBuilt,
            BoardApiError::OtherCommit,
            BoardApiError::ChecksOnVerification,
            BoardApiError::NotSubmitted,
            BoardApiError::ChecksDiffer,
            BoardApiError::NotClaimed,
            BoardApiError::LeaseExpired,
            BoardApiError::Contended,
            BoardApiError::InvalidFields(vec!["name".to_owned()]),
            BoardApiError::BoardUnavailable,
            BoardApiError::Unreachable(fault()),
            BoardApiError::BadResponse(fault()),
            BoardApiError::AwaitsAnswer {
                question: question_id(),
            },
            BoardApiError::QuestionNotFound,
            BoardApiError::AlreadyAnswered { by: tawny() },
            BoardApiError::QuestionWithdrawn { by: tawny() },
            BoardApiError::ContextAlreadyWanted { by: tawny() },
            BoardApiError::QuestionOpen {
                question: question_id(),
            },
        ]
    }

    fn curation_api_errors() -> Vec<BoardApiError> {
        vec![
            BoardApiError::Withdrawn { by: tawny() },
            BoardApiError::Suspended { by: tawny() },
            BoardApiError::NeedsItself,
            BoardApiError::UnknownProject,
            BoardApiError::BoundElsewhere {
                item: name("x"),
                project: "finch".parse().unwrap(),
            },
            BoardApiError::OutcomeOnVerification,
            BoardApiError::HasHistory { item: name("x") },
            BoardApiError::NeededBy {
                item: name("x"),
                by: vec![name("y")],
            },
        ]
    }

    fn all_api_errors() -> Vec<BoardApiError> {
        every_api_error()
            .into_iter()
            .chain(curation_api_errors())
            .collect()
    }

    fn kit() -> PlumeName {
        PlumeName::parse("kit").unwrap()
    }

    fn reason() -> Remark {
        "Its checks cannot run on the roost.".parse().unwrap()
    }

    #[test]
    fn a_person_withdraws_edits_and_deletes_items_nobody_holds() {
        let api = FakeBoardApi::new(UnixMillis::new(0));
        let actions = BoardActions { api: &api };
        for raw in ["first", "second", "third"] {
            block_on(actions.add(&draft(raw))).unwrap();
        }
        let changes = ItemChanges {
            checks: Some(vec![CheckCommand::parse("just check").unwrap()]),
            needs: Some(vec![name("first")]),
            ..ItemChanges::default()
        };
        let edited = block_on(actions.edit(&name("second"), &kit(), &changes)).unwrap();
        let edit = edited.edit.unwrap();
        assert_eq!(edit.by, kit());
        assert_eq!(edit.changes.len(), 2);
        let again = block_on(actions.edit(&name("second"), &kit(), &changes)).unwrap();
        assert_eq!(again.edit, None);
        assert!(matches!(
            block_on(actions.delete(&[name("first")])),
            Err(DeleteItemsError::NeededBy { item, by }) if item == name("first") && by == [name("second")]
        ));

        let withdrawn = block_on(actions.withdraw(&name("third"), &kit(), &reason())).unwrap();
        assert_eq!(withdrawn.withdrawn.unwrap().reason, reason());
        assert!(matches!(
            block_on(actions.claim(&name("third"), &tawny())),
            Err(ClaimItemError::Withdrawn { by }) if by == kit()
        ));
        assert!(matches!(
            block_on(actions.edit(&name("third"), &kit(), &changes)),
            Err(EditItemError::Withdrawn { .. })
        ));

        block_on(actions.claim(&name("first"), &tawny())).unwrap();
        assert!(matches!(
            block_on(actions.withdraw(&name("first"), &kit(), &reason())),
            Err(WithdrawItemError::HeldBy { by }) if by == tawny()
        ));
        assert!(matches!(
            block_on(actions.edit(&name("first"), &kit(), &changes)),
            Err(EditItemError::HeldBy { .. })
        ));
        assert!(matches!(
            block_on(actions.delete(&[name("first"), name("second")])),
            Err(DeleteItemsError::HasHistory { item }) if item == name("first")
        ));
        block_on(actions.delete(&[name("second"), name("third")])).unwrap();
        let left = block_on(actions.load()).unwrap().card_count();
        assert_eq!(left, 1);
    }

    #[test]
    fn verifying_again_maps_every_api_error() {
        let api = FakeBoardApi::new(UnixMillis::new(0));
        let actions = BoardActions { api: &api };
        let at = CommitId::parse(&"c".repeat(40)).unwrap();
        let mut placed = Vec::new();
        let verifying = [BoardApiError::NotVerified, BoardApiError::VerifiedTooOften];
        for error in verifying.into_iter().chain(all_api_errors()) {
            api.fail_next(error);
            let reason = VerifyAgainReason::DiffChanged;
            match block_on(actions.verify_again(&name("x"), &at, reason, &kit())) {
                Err(VerifyAgainError::NotFound) => placed.push("not found"),
                Err(VerifyAgainError::NotVerified) => placed.push("not verified"),
                Err(VerifyAgainError::TooOften) => placed.push("too often"),
                Err(VerifyAgainError::Contended) => placed.push("contended"),
                Err(VerifyAgainError::InvalidFields(_)) => placed.push("invalid"),
                Err(VerifyAgainError::BoardUnavailable) => placed.push("unavailable"),
                Err(VerifyAgainError::ServerUnreachable(_)) => placed.push("unreachable"),
                Err(VerifyAgainError::ServerMisbehaved(Some(_))) => placed.push("bad response"),
                Err(VerifyAgainError::ServerMisbehaved(None)) => {}
                Ok(_) => placed.push("ok"),
            }
        }
        assert_eq!(
            placed,
            [
                "not verified",
                "too often",
                "not found",
                "contended",
                "invalid",
                "unavailable",
                "unreachable",
                "bad response"
            ]
        );
    }

    #[test]
    fn opening_a_rework_maps_every_api_error() {
        let api = FakeBoardApi::new(UnixMillis::new(0));
        let actions = BoardActions { api: &api };
        let at = CommitId::parse(&"c".repeat(40)).unwrap();
        let why = Prose::parse("The checks failed.").unwrap();
        let mut placed = Vec::new();
        let reworking = [BoardApiError::NotVerified, BoardApiError::VerifiedTooOften];
        for error in reworking.into_iter().chain(all_api_errors()) {
            api.fail_next(error);
            let reason = ReworkReason::CiFailed;
            match block_on(actions.open_rework(&name("x"), &at, reason, &why, &kit())) {
                Err(OpenReworkError::NotFound) => placed.push("not found"),
                Err(OpenReworkError::NotVerified) => placed.push("not verified"),
                Err(OpenReworkError::TooOften) => placed.push("too often"),
                Err(OpenReworkError::Contended) => placed.push("contended"),
                Err(OpenReworkError::InvalidFields(_)) => placed.push("invalid"),
                Err(OpenReworkError::BoardUnavailable) => placed.push("unavailable"),
                Err(OpenReworkError::ServerUnreachable(_)) => placed.push("unreachable"),
                Err(OpenReworkError::ServerMisbehaved(Some(_))) => placed.push("bad response"),
                Err(OpenReworkError::ServerMisbehaved(None)) => {}
                Ok(_) => placed.push("ok"),
            }
        }
        assert_eq!(
            placed,
            [
                "not verified",
                "too often",
                "not found",
                "contended",
                "invalid",
                "unavailable",
                "unreachable",
                "bad response"
            ]
        );
    }

    #[test]
    fn reporting_a_merge_wait_maps_every_api_error() {
        let api = FakeBoardApi::new(UnixMillis::new(0));
        let actions = BoardActions { api: &api };
        let mut placed = Vec::new();
        for error in [BoardApiError::NotVerified]
            .into_iter()
            .chain(all_api_errors())
        {
            api.fail_next(error);
            match block_on(actions.report_merge(&name("x"), None)) {
                Err(ReportMergeError::NotFound) => placed.push("not found"),
                Err(ReportMergeError::NotDoneWork) => placed.push("not done"),
                Err(ReportMergeError::Contended) => placed.push("contended"),
                Err(ReportMergeError::InvalidFields(_)) => placed.push("invalid"),
                Err(ReportMergeError::BoardUnavailable) => placed.push("unavailable"),
                Err(ReportMergeError::ServerUnreachable(_)) => placed.push("unreachable"),
                Err(ReportMergeError::ServerMisbehaved(Some(_))) => placed.push("bad response"),
                Err(ReportMergeError::ServerMisbehaved(None)) => {}
                Ok(()) => placed.push("ok"),
            }
        }
        assert_eq!(
            placed,
            [
                "not done",
                "not found",
                "contended",
                "invalid",
                "unavailable",
                "unreachable",
                "bad response"
            ]
        );
    }

    #[test]
    fn withdrawing_an_item_maps_every_api_error() {
        let api = FakeBoardApi::new(UnixMillis::new(0));
        let actions = BoardActions { api: &api };
        let mut placed = Vec::new();
        for error in all_api_errors() {
            api.fail_next(error);
            match block_on(actions.withdraw(&name("x"), &kit(), &reason())) {
                Err(WithdrawItemError::NotFound) => placed.push("not found"),
                Err(WithdrawItemError::HeldBy { .. }) => placed.push("held"),
                Err(WithdrawItemError::AwaitsAnswer { .. }) => placed.push("awaits an answer"),
                Err(WithdrawItemError::AlreadyDone) => placed.push("done"),
                Err(WithdrawItemError::Contended) => placed.push("contended"),
                Err(WithdrawItemError::InvalidFields(_)) => placed.push("invalid"),
                Err(WithdrawItemError::BoardUnavailable) => placed.push("unavailable"),
                Err(WithdrawItemError::ServerUnreachable(_)) => placed.push("unreachable"),
                Err(WithdrawItemError::ServerMisbehaved(Some(_))) => placed.push("bad response"),
                Err(WithdrawItemError::ServerMisbehaved(None)) => {}
                Ok(_) => placed.push("ok"),
            }
        }
        assert_eq!(
            placed,
            [
                "not found",
                "held",
                "done",
                "contended",
                "invalid",
                "unavailable",
                "unreachable",
                "bad response",
                "awaits an answer"
            ]
        );
    }

    #[test]
    fn editing_maps_every_api_error() {
        let api = FakeBoardApi::new(UnixMillis::new(0));
        let actions = BoardActions { api: &api };
        let mut placed = Vec::new();
        for error in all_api_errors() {
            api.fail_next(error);
            match block_on(actions.edit(&name("x"), &kit(), &ItemChanges::default())) {
                Err(EditItemError::NotFound) => placed.push("not found"),
                Err(EditItemError::HeldBy { .. }) => placed.push("held"),
                Err(EditItemError::AwaitsAnswer { .. }) => placed.push("awaits an answer"),
                Err(EditItemError::AlreadyDone) => placed.push("done"),
                Err(EditItemError::Withdrawn { .. }) => placed.push("withdrawn"),
                Err(EditItemError::NeedsItself) => placed.push("needs itself"),
                Err(EditItemError::UnknownNeed(_)) => placed.push("unknown need"),
                Err(EditItemError::UnknownProject) => placed.push("unknown project"),
                Err(EditItemError::ChecksOnVerification) => placed.push("checks"),
                Err(EditItemError::OutcomeOnVerification) => placed.push("outcome"),
                Err(EditItemError::Contended) => placed.push("contended"),
                Err(EditItemError::InvalidFields(_)) => placed.push("invalid"),
                Err(EditItemError::BoardUnavailable) => placed.push("unavailable"),
                Err(EditItemError::ServerUnreachable(_)) => placed.push("unreachable"),
                Err(EditItemError::ServerMisbehaved(Some(_))) => placed.push("bad response"),
                Err(EditItemError::ServerMisbehaved(None)) => {}
                Ok(_) => placed.push("ok"),
            }
        }
        assert_eq!(
            placed,
            [
                "not found",
                "unknown need",
                "held",
                "done",
                "checks",
                "contended",
                "invalid",
                "unavailable",
                "unreachable",
                "bad response",
                "awaits an answer",
                "withdrawn",
                "needs itself",
                "unknown project",
                "outcome"
            ]
        );
    }

    #[test]
    fn deleting_maps_every_api_error() {
        let api = FakeBoardApi::new(UnixMillis::new(0));
        let actions = BoardActions { api: &api };
        let mut placed = Vec::new();
        for error in all_api_errors() {
            api.fail_next(error);
            match block_on(actions.delete(&[name("x")])) {
                Err(DeleteItemsError::NotFound) => placed.push("not found"),
                Err(DeleteItemsError::HasHistory { .. }) => placed.push("history"),
                Err(DeleteItemsError::NeededBy { .. }) => placed.push("needed"),
                Err(DeleteItemsError::Contended) => placed.push("contended"),
                Err(DeleteItemsError::InvalidFields(_)) => placed.push("invalid"),
                Err(DeleteItemsError::BoardUnavailable) => placed.push("unavailable"),
                Err(DeleteItemsError::ServerUnreachable(_)) => placed.push("unreachable"),
                Err(DeleteItemsError::ServerMisbehaved(Some(_))) => placed.push("bad response"),
                Err(DeleteItemsError::ServerMisbehaved(None)) => {}
                Ok(()) => placed.push("ok"),
            }
        }
        assert_eq!(
            placed,
            [
                "not found",
                "contended",
                "invalid",
                "unavailable",
                "unreachable",
                "bad response",
                "history",
                "needed"
            ]
        );
    }

    #[test]
    fn the_older_reads_place_curation_errors_as_misplaced() {
        let api = FakeBoardApi::new(UnixMillis::new(0));
        let actions = BoardActions { api: &api };
        for error in curation_api_errors() {
            api.fail_next(error);
            assert!(matches!(
                block_on(actions.load()),
                Err(LoadBoardError::ServerMisbehaved(None))
            ));
        }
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
    fn shows_one_item_in_full() {
        let api = FakeBoardApi::new(UnixMillis::new(1000));
        let actions = BoardActions { api: &api };
        let draft = draft("x");
        block_on(actions.add(&draft)).unwrap();

        let item = block_on(actions.show(&name("x"))).unwrap();

        assert_eq!(item.card.name, draft.name);
        assert_eq!(item.brief, draft.brief);
        assert!(matches!(
            block_on(actions.show(&name("y"))),
            Err(ShowItemError::NotFound)
        ));
    }

    #[test]
    fn acts_on_claims() {
        let api = FakeBoardApi::new(UnixMillis::new(1000));
        let actions = BoardActions { api: &api };
        block_on(actions.add(&draft("x"))).unwrap();
        block_on(actions.claim(&name("x"), &tawny())).unwrap();

        let release = ClaimAction::Release(ReleaseReason::Split);
        let released = block_on(actions.act(&name("x"), &tawny(), release)).unwrap();

        assert_eq!(released.state, CardState::Open);
    }

    fn assignee() -> Assignee {
        Assignee {
            craft: None,
            plume: tawny(),
            repos: vec![RepoName::parse("plumage").unwrap()],
            tags: Vec::new(),
        }
    }

    #[test]
    fn assigns_an_item_or_finds_there_is_none() {
        let api = FakeBoardApi::new(UnixMillis::new(1000));
        let actions = BoardActions { api: &api };
        block_on(actions.add(&draft("elsewhere"))).unwrap();
        assert_eq!(block_on(actions.assign_item(&assignee())).unwrap(), None);

        let mut here = draft("here");
        here.brief.repo = Some(RepoName::parse("plumage").unwrap());
        block_on(actions.add(&here)).unwrap();
        let card = block_on(actions.assign_item(&assignee())).unwrap().unwrap();

        assert_eq!(card.card.name, here.name);
        assert_eq!(card.card.holder(), Some(&tawny()));
        assert_eq!(
            block_on(actions.assign_item(&assignee())).unwrap(),
            Some(card)
        );
    }

    #[test]
    fn assigning_an_item_maps_every_api_error() {
        let api = FakeBoardApi::new(UnixMillis::new(0));
        let actions = BoardActions { api: &api };
        let mut placed = Vec::new();
        for error in every_api_error() {
            api.fail_next(error);
            match block_on(actions.assign_item(&assignee())) {
                Err(AssignItemError::Contended) => placed.push("contended"),
                Err(AssignItemError::InvalidFields(_)) => placed.push("invalid"),
                Err(AssignItemError::ServerUnreachable(_)) => placed.push("unreachable"),
                Err(AssignItemError::BoardUnavailable) => placed.push("unavailable"),
                Err(AssignItemError::ServerMisbehaved(Some(_))) => placed.push("bad response"),
                Err(AssignItemError::ServerMisbehaved(None)) => {}
                Ok(_) => placed.push("ok"),
            }
        }
        assert_eq!(
            placed,
            [
                "contended",
                "invalid",
                "unavailable",
                "unreachable",
                "bad response"
            ]
        );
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
                "bad response",
                "misplaced",
                "misplaced",
                "misplaced",
                "misplaced",
                "misplaced",
                "misplaced"
            ]
        );
    }

    #[test]
    fn showing_maps_every_api_error() {
        let api = FakeBoardApi::new(UnixMillis::new(0));
        let actions = BoardActions { api: &api };
        let mut placed = Vec::new();
        for error in every_api_error() {
            api.fail_next(error);
            match block_on(actions.show(&name("x"))) {
                Err(ShowItemError::NotFound) => placed.push("not found"),
                Err(ShowItemError::InvalidFields(_)) => placed.push("invalid"),
                Err(ShowItemError::ServerUnreachable(_)) => placed.push("unreachable"),
                Err(ShowItemError::BoardUnavailable) => placed.push("unavailable"),
                Err(ShowItemError::ServerMisbehaved(Some(_))) => placed.push("bad response"),
                Err(ShowItemError::ServerMisbehaved(None)) => {}
                Ok(_) => placed.push("ok"),
            }
        }
        assert_eq!(
            placed,
            [
                "not found",
                "invalid",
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
        for error in every_api_error().into_iter().chain([
            BoardApiError::UnknownProject,
            BoardApiError::BoundElsewhere {
                item: name("x"),
                project: "finch".parse().unwrap(),
            },
        ]) {
            api.fail_next(error);
            seen.push(match block_on(actions.add(&draft("x"))) {
                Err(AddItemError::AlreadyExists) => "exists",
                Err(AddItemError::UnknownVerifiedItem) => "unknown verified",
                Err(AddItemError::VerifiesAVerification) => "verifies verification",
                Err(AddItemError::MissingOutcome) => "no outcome",
                Err(AddItemError::UnknownLinkedItem(_)) => "unknown link",
                Err(AddItemError::UnknownProject) => "unknown project",
                Err(AddItemError::BoundElsewhere { .. }) => "bound elsewhere",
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
                "no outcome",
                "unknown link",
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
                "misplaced",
                "misplaced",
                "misplaced",
                "invalid",
                "unavailable",
                "unreachable",
                "bad response",
                "misplaced",
                "misplaced",
                "misplaced",
                "misplaced",
                "misplaced",
                "misplaced",
                "unknown project",
                "bound elsewhere"
            ]
        );
    }

    #[test]
    fn a_claim_refused_for_a_suspended_project_names_who_suspended_it() {
        let api = FakeBoardApi::new(UnixMillis::new(0));
        let actions = BoardActions { api: &api };
        api.fail_next(BoardApiError::Suspended { by: kit() });
        assert!(matches!(
            block_on(actions.claim(&name("x"), &tawny())),
            Err(ClaimItemError::Suspended { by }) if by == kit()
        ));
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
                Err(ClaimItemError::NeedsPerson) => "needs a person",
                Err(ClaimItemError::AwaitsAnswer { .. }) => "awaits an answer",
                Err(ClaimItemError::Withdrawn { .. }) => "withdrawn",
                Err(ClaimItemError::Suspended { .. }) => "suspended",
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
                "misplaced",
                "misplaced",
                "held",
                "done",
                "needs a person",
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
                "contended",
                "invalid",
                "unavailable",
                "unreachable",
                "bad response",
                "awaits an answer",
                "misplaced",
                "misplaced",
                "misplaced",
                "misplaced",
                "misplaced"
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
                "misplaced",
                "misplaced",
                "held",
                "done",
                "misplaced",
                "misplaced",
                "misplaced",
                "misplaced",
                "misplaced",
                "misplaced",
                "misplaced",
                "misplaced",
                "misplaced",
                "not claimed",
                "expired",
                "contended",
                "invalid",
                "unavailable",
                "unreachable",
                "bad response",
                "misplaced",
                "misplaced",
                "misplaced",
                "misplaced",
                "misplaced",
                "misplaced"
            ]
        );
    }

    fn note() -> ProgressNote {
        ProgressNote {
            done: Prose::parse("Wrote the job.").unwrap(),
            learned: None,
            left: None,
            branch: None,
            commit: None,
        }
    }

    fn submission() -> Submission {
        Submission {
            summary: Prose::parse("Tokens now rotate.").unwrap(),
            final_commit: None,
        }
    }

    #[test]
    fn records_notes_and_a_submission_on_a_held_item() {
        let api = FakeBoardApi::new(UnixMillis::new(7));
        let actions = BoardActions { api: &api };
        let x = name("x");
        block_on(actions.add(&draft("x"))).unwrap();
        assert!(matches!(
            block_on(actions.save_progress(&x, &tawny(), &note())),
            Err(SaveProgressError::NotClaimed)
        ));
        block_on(actions.claim(&x, &tawny())).unwrap();
        block_on(actions.save_progress(&x, &tawny(), &note())).unwrap();
        block_on(actions.submit(&x, &tawny(), &submission())).unwrap();

        let read = block_on(actions.show(&x)).unwrap();
        assert_eq!(read.progress[0].at, UnixMillis::new(7));
        assert_eq!(read.result.unwrap().summary, submission().summary);
        assert!(matches!(read.card.state, CardState::Claimed { .. }));
    }

    #[test]
    fn saving_progress_maps_every_api_error() {
        let api = FakeBoardApi::new(UnixMillis::new(0));
        let actions = BoardActions { api: &api };
        let mut seen = Vec::new();
        for error in every_api_error() {
            api.fail_next(error);
            seen.push(
                match block_on(actions.save_progress(&name("x"), &tawny(), &note())) {
                    Err(SaveProgressError::NotFound) => "not found",
                    Err(SaveProgressError::NotClaimed) => "not claimed",
                    Err(SaveProgressError::ClaimedByOther { .. }) => "held",
                    Err(SaveProgressError::LeaseExpired) => "expired",
                    Err(SaveProgressError::AlreadyDone) => "done",
                    Err(SaveProgressError::Contended) => "contended",
                    Err(SaveProgressError::InvalidFields(_)) => "invalid",
                    Err(SaveProgressError::ServerUnreachable(_)) => "unreachable",
                    Err(SaveProgressError::BoardUnavailable) => "unavailable",
                    Err(SaveProgressError::ServerMisbehaved(Some(_))) => "bad response",
                    Err(SaveProgressError::ServerMisbehaved(None)) => "misplaced",
                    Ok(()) => "ok",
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
                "misplaced",
                "misplaced",
                "held",
                "done",
                "misplaced",
                "misplaced",
                "misplaced",
                "misplaced",
                "misplaced",
                "misplaced",
                "misplaced",
                "misplaced",
                "misplaced",
                "not claimed",
                "expired",
                "contended",
                "invalid",
                "unavailable",
                "unreachable",
                "bad response",
                "misplaced",
                "misplaced",
                "misplaced",
                "misplaced",
                "misplaced",
                "misplaced"
            ]
        );
    }

    fn said() -> StatusSaid {
        StatusSaid {
            source: StatusSource::Reported,
            phase: Phase::Building,
            line: Line::parse("Writing the job.").unwrap(),
            issue: None,
        }
    }

    #[test]
    fn a_status_is_kept_for_a_held_item_and_not_as_a_note() {
        let api = FakeBoardApi::new(UnixMillis::new(7));
        let actions = BoardActions { api: &api };
        let x = name("x");
        block_on(actions.add(&draft("x"))).unwrap();
        assert!(matches!(
            block_on(actions.report_status(&x, &tawny(), &said())),
            Err(ReportStatusError::NotClaimed)
        ));
        block_on(actions.claim(&x, &tawny())).unwrap();
        block_on(actions.report_status(&x, &tawny(), &said())).unwrap();

        assert_eq!(api.status_of(&x), Some(said()));
        assert_eq!(block_on(actions.show(&x)).unwrap().progress.len(), 0);
    }

    #[test]
    fn reporting_status_maps_every_api_error() {
        let api = FakeBoardApi::new(UnixMillis::new(0));
        let actions = BoardActions { api: &api };
        let mut seen = Vec::new();
        for error in every_api_error() {
            api.fail_next(error);
            seen.push(
                match block_on(actions.report_status(&name("x"), &tawny(), &said())) {
                    Err(ReportStatusError::NotFound) => "not found",
                    Err(ReportStatusError::NotClaimed) => "not claimed",
                    Err(ReportStatusError::ClaimedByOther { .. }) => "held",
                    Err(ReportStatusError::LeaseExpired) => "expired",
                    Err(ReportStatusError::AlreadyDone) => "done",
                    Err(ReportStatusError::Contended) => "contended",
                    Err(ReportStatusError::InvalidFields(_)) => "invalid",
                    Err(ReportStatusError::ServerUnreachable(_)) => "unreachable",
                    Err(ReportStatusError::BoardUnavailable) => "unavailable",
                    Err(ReportStatusError::ServerMisbehaved(Some(_))) => "bad response",
                    Err(ReportStatusError::ServerMisbehaved(None)) => "misplaced",
                    Ok(()) => "ok",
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
                "misplaced",
                "misplaced",
                "held",
                "done",
                "misplaced",
                "misplaced",
                "misplaced",
                "misplaced",
                "misplaced",
                "misplaced",
                "misplaced",
                "misplaced",
                "misplaced",
                "not claimed",
                "expired",
                "contended",
                "invalid",
                "unavailable",
                "unreachable",
                "bad response",
                "misplaced",
                "misplaced",
                "misplaced",
                "misplaced",
                "misplaced",
                "misplaced"
            ]
        );
    }

    #[test]
    fn submitting_maps_every_api_error() {
        let api = FakeBoardApi::new(UnixMillis::new(0));
        let actions = BoardActions { api: &api };
        let mut seen = Vec::new();
        for error in every_api_error() {
            api.fail_next(error);
            seen.push(
                match block_on(actions.submit(&name("x"), &tawny(), &submission())) {
                    Err(SubmitItemError::NotFound) => "not found",
                    Err(SubmitItemError::NotClaimed) => "not claimed",
                    Err(SubmitItemError::ClaimedByOther { .. }) => "held",
                    Err(SubmitItemError::LeaseExpired) => "expired",
                    Err(SubmitItemError::AlreadyDone) => "done",
                    Err(SubmitItemError::MissingVerdict) => "no verdict",
                    Err(SubmitItemError::MissingCommit) => "no commit",
                    Err(SubmitItemError::QuestionOpen { .. }) => "question open",
                    Err(SubmitItemError::Contended) => "contended",
                    Err(SubmitItemError::InvalidFields(_)) => "invalid",
                    Err(SubmitItemError::ServerUnreachable(_)) => "unreachable",
                    Err(SubmitItemError::BoardUnavailable) => "unavailable",
                    Err(SubmitItemError::ServerMisbehaved(Some(_))) => "bad response",
                    Err(SubmitItemError::ServerMisbehaved(None)) => "misplaced",
                    Ok(()) => "ok",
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
                "misplaced",
                "misplaced",
                "held",
                "done",
                "misplaced",
                "no verdict",
                "misplaced",
                "no commit",
                "misplaced",
                "misplaced",
                "misplaced",
                "misplaced",
                "misplaced",
                "not claimed",
                "expired",
                "contended",
                "invalid",
                "unavailable",
                "unreachable",
                "bad response",
                "misplaced",
                "misplaced",
                "misplaced",
                "misplaced",
                "misplaced",
                "question open"
            ]
        );
    }

    fn commit() -> CommitId {
        CommitId::parse(&"a1".repeat(20)).unwrap()
    }

    fn judgement(verdict: Verdict) -> Judgement {
        Judgement {
            verdict,
            reasons: Prose::parse("Old tokens still work.").unwrap(),
            commit: Some(commit()),
            results: None,
        }
    }

    #[test]
    fn judging_maps_every_api_error() {
        let api = FakeBoardApi::new(UnixMillis::new(0));
        let actions = BoardActions { api: &api };
        let mut placed = Vec::new();
        let refused = BoardApiError::ResultsRefused("no result for point 1".to_owned());
        for error in every_api_error().into_iter().chain([refused]) {
            api.fail_next(error);
            match block_on(actions.judge(&name("x"), &tawny(), &judgement(Verdict::Pass))) {
                Err(JudgeItemError::NotFound) => placed.push("not found"),
                Err(JudgeItemError::ClaimedByOther { .. }) => placed.push("held"),
                Err(JudgeItemError::AlreadyDone) => placed.push("done"),
                Err(JudgeItemError::VerdictOnWork) => placed.push("work"),
                Err(JudgeItemError::WorkNotBuilt) => placed.push("not built"),
                Err(JudgeItemError::OtherCommit) => placed.push("other commit"),
                Err(JudgeItemError::ResultsRefused(_)) => placed.push("results refused"),
                Err(JudgeItemError::NotClaimed) => placed.push("not claimed"),
                Err(JudgeItemError::LeaseExpired) => placed.push("expired"),
                Err(JudgeItemError::QuestionOpen { .. }) => placed.push("question open"),
                Err(JudgeItemError::Contended) => placed.push("contended"),
                Err(JudgeItemError::InvalidFields(_)) => placed.push("invalid"),
                Err(JudgeItemError::BoardUnavailable) => placed.push("unavailable"),
                Err(JudgeItemError::ServerUnreachable(_)) => placed.push("unreachable"),
                Err(JudgeItemError::ServerMisbehaved(Some(_))) => placed.push("bad response"),
                Err(JudgeItemError::ServerMisbehaved(None)) => {}
                Ok(_) => placed.push("ok"),
            }
        }
        assert_eq!(
            placed,
            [
                "not found",
                "held",
                "done",
                "work",
                "not built",
                "other commit",
                "not claimed",
                "expired",
                "contended",
                "invalid",
                "unavailable",
                "unreachable",
                "bad response",
                "question open",
                "results refused"
            ]
        );
    }

    #[test]
    fn reporting_checks_maps_every_api_error() {
        let api = FakeBoardApi::new(UnixMillis::new(0));
        let actions = BoardActions { api: &api };
        let mut placed = Vec::new();
        for error in every_api_error() {
            api.fail_next(error);
            match block_on(actions.report_checks(&name("x"), &tawny(), None, &[], None)) {
                Err(ReportChecksError::NotFound) => placed.push("not found"),
                Err(ReportChecksError::ClaimedByOther { .. }) => placed.push("held"),
                Err(ReportChecksError::AlreadyDone) => placed.push("done"),
                Err(ReportChecksError::OtherCommit) => placed.push("other commit"),
                Err(ReportChecksError::ChecksOnVerification) => placed.push("verification"),
                Err(ReportChecksError::NotSubmitted) => placed.push("not submitted"),
                Err(ReportChecksError::ChecksDiffer) => placed.push("differ"),
                Err(ReportChecksError::NotClaimed) => placed.push("not claimed"),
                Err(ReportChecksError::LeaseExpired) => placed.push("expired"),
                Err(ReportChecksError::Contended) => placed.push("contended"),
                Err(ReportChecksError::InvalidFields(_)) => placed.push("invalid"),
                Err(ReportChecksError::BoardUnavailable) => placed.push("unavailable"),
                Err(ReportChecksError::ServerUnreachable(_)) => placed.push("unreachable"),
                Err(ReportChecksError::ServerMisbehaved(Some(_))) => placed.push("bad response"),
                Err(ReportChecksError::ServerMisbehaved(None)) => {}
                Ok(_) => placed.push("ok"),
            }
        }
        assert_eq!(
            placed,
            [
                "not found",
                "held",
                "done",
                "other commit",
                "verification",
                "not submitted",
                "differ",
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

    #[test]
    fn offering_again_maps_every_api_error() {
        let api = FakeBoardApi::new(UnixMillis::new(0));
        let actions = BoardActions { api: &api };
        let mut placed = Vec::new();
        for error in every_api_error() {
            api.fail_next(error);
            match block_on(actions.offer_again(&tawny())) {
                Err(OfferAgainError::Contended) => placed.push("contended"),
                Err(OfferAgainError::InvalidFields(_)) => placed.push("invalid"),
                Err(OfferAgainError::BoardUnavailable) => placed.push("unavailable"),
                Err(OfferAgainError::ServerUnreachable(_)) => placed.push("unreachable"),
                Err(OfferAgainError::ServerMisbehaved(Some(_))) => placed.push("bad response"),
                Err(OfferAgainError::ServerMisbehaved(None)) => {}
                Ok(_) => placed.push("ok"),
            }
        }
        assert_eq!(
            placed,
            [
                "contended",
                "invalid",
                "unavailable",
                "unreachable",
                "bad response"
            ]
        );
        assert_eq!(block_on(actions.offer_again(&tawny())).unwrap(), []);
    }

    #[test]
    fn allowing_maps_every_api_error() {
        let api = FakeBoardApi::new(UnixMillis::new(0));
        let actions = BoardActions { api: &api };
        let mut placed = Vec::new();
        for error in every_api_error() {
            api.fail_next(error);
            match block_on(actions.allow(&name("x"))) {
                Err(AllowItemError::NotFound) => placed.push("not found"),
                Err(AllowItemError::AwaitsAnswer { .. }) => placed.push("awaits an answer"),
                Err(AllowItemError::Contended) => placed.push("contended"),
                Err(AllowItemError::InvalidFields(_)) => placed.push("invalid"),
                Err(AllowItemError::BoardUnavailable) => placed.push("unavailable"),
                Err(AllowItemError::ServerUnreachable(_)) => placed.push("unreachable"),
                Err(AllowItemError::ServerMisbehaved(Some(_))) => placed.push("bad response"),
                Err(AllowItemError::ServerMisbehaved(None)) => {}
                Ok(_) => placed.push("ok"),
            }
        }
        assert_eq!(
            placed,
            [
                "not found",
                "contended",
                "invalid",
                "unavailable",
                "unreachable",
                "bad response",
                "awaits an answer"
            ]
        );
    }

    #[test]
    fn a_verdict_closes_a_verification_and_a_failed_one_names_its_rework() {
        let api = FakeBoardApi::new(UnixMillis::new(0));
        let actions = BoardActions { api: &api };
        for (raw, verdict) in [("x", Verdict::Pass), ("y", Verdict::Fail)] {
            block_on(actions.add(&draft(raw))).unwrap();
            block_on(actions.claim(&name(raw), &tawny())).unwrap();
            let judged =
                block_on(actions.judge(&name(raw), &tawny(), &judgement(verdict))).unwrap();
            assert_eq!(judged.is_some(), verdict == Verdict::Fail);
            let card = block_on(actions.show(&name(raw))).unwrap().card;
            assert!(
                matches!(card.state, CardState::Done { verdict: Some(given), .. } if given == verdict)
            );
        }
    }

    #[test]
    fn a_person_reports_the_submitted_commit_and_every_check() {
        let api = FakeBoardApi::new(UnixMillis::new(9));
        let actions = BoardActions { api: &api };
        let x = name("x");
        let check = |raw: &str| CheckCommand::parse(raw).unwrap();
        let mut new = draft("x");
        new.brief.checks = vec![check("just check"), check("just test")];
        block_on(actions.add(&new)).unwrap();
        block_on(actions.claim(&x, &tawny())).unwrap();
        block_on(actions.submit(&x, &tawny(), &submission())).unwrap();
        let reported = |failed: &[CheckCommand]| {
            block_on(actions.submit(&x, &tawny(), &submission())).unwrap();
            let report = block_on(actions.report_checks_by_hand(&x, &tawny(), failed)).unwrap();
            let result = block_on(actions.show(&x)).unwrap().result.unwrap();
            let runs: Vec<(String, bool)> = result
                .checked
                .unwrap()
                .runs
                .into_iter()
                .inspect(|run| assert_eq!(run.output, Some(CheckOutput::by_hand())))
                .map(|run| (run.command.to_string(), run.passed))
                .collect();
            (report.passed, runs)
        };
        let run = |raw: &str, passed| (raw.to_owned(), passed);

        assert_eq!(
            reported(&[check("just test")]),
            (
                false,
                vec![run("just check", true), run("just test", false)]
            )
        );
        block_on(actions.submit(&x, &tawny(), &submission())).unwrap();
        let unknown = block_on(actions.report_checks_by_hand(&x, &tawny(), &[check("make")]));
        assert!(
            matches!(unknown, Err(ReportChecksError::ChecksDiffer)),
            "a check the item does not name is sent too, for the server to refuse"
        );
        assert_eq!(
            reported(&[]),
            (true, vec![run("just check", true), run("just test", true)])
        );
    }

    #[test]
    fn splitting_maps_every_api_error() {
        let api = FakeBoardApi::new(UnixMillis::new(0));
        let actions = BoardActions { api: &api };
        let splitting = Splitting {
            parts: vec![draft("one")],
            note: ProgressNote {
                done: Prose::parse("Cut it up.").unwrap(),
                learned: None,
                left: None,
                branch: None,
                commit: None,
            },
        };
        let mut placed = Vec::new();
        for error in all_api_errors()
            .into_iter()
            .chain([BoardApiError::SplitRefused("one needs checks".to_owned())])
        {
            api.fail_next(error);
            match block_on(actions.split(&name("x"), &tawny(), &splitting)) {
                Err(SplitItemError::NotFound) => placed.push("not found"),
                Err(SplitItemError::NotClaimed) => placed.push("not claimed"),
                Err(SplitItemError::ClaimedByOther { .. }) => placed.push("held"),
                Err(SplitItemError::LeaseExpired) => placed.push("lapsed"),
                Err(SplitItemError::AlreadyDone) => placed.push("done"),
                Err(SplitItemError::Refused(why)) => {
                    assert_eq!(why, "one needs checks");
                    placed.push("refused");
                }
                Err(SplitItemError::NameTaken) => placed.push("name taken"),
                Err(SplitItemError::UnknownLinkedItem(_)) => placed.push("unknown link"),
                Err(SplitItemError::Contended) => placed.push("contended"),
                Err(SplitItemError::InvalidFields(_)) => placed.push("invalid"),
                Err(SplitItemError::BoardUnavailable) => placed.push("unavailable"),
                Err(SplitItemError::ServerUnreachable(_)) => placed.push("unreachable"),
                Err(SplitItemError::ServerMisbehaved(Some(_))) => placed.push("bad response"),
                Err(SplitItemError::ServerMisbehaved(None)) => placed.push("misbehaved"),
                Ok(_) => placed.push("ok"),
            }
        }
        assert_eq!(placed.len(), all_api_errors().len() + 1);
        assert!(!placed.contains(&"ok"));
        for expected in [
            "not found",
            "held",
            "done",
            "name taken",
            "unknown link",
            "refused",
            "contended",
            "invalid",
            "unavailable",
            "unreachable",
            "bad response",
        ] {
            assert!(placed.contains(&expected), "{expected} in {placed:?}");
        }
    }

    #[test]
    fn asking_maps_every_api_error() {
        let api = FakeBoardApi::new(UnixMillis::new(0));
        let actions = BoardActions { api: &api };
        let mut placed = Vec::new();
        for error in every_api_error()
            .into_iter()
            .chain([BoardApiError::TooLong { max: 400 }])
        {
            api.fail_next(error);
            match block_on(actions.ask(&name("x"), &tawny(), &asking())) {
                Err(AskQuestionError::NotFound) => placed.push("not found"),
                Err(AskQuestionError::UnknownQuestion) => placed.push("no question"),
                Err(AskQuestionError::AlreadyAnswered { .. }) => placed.push("answered"),
                Err(AskQuestionError::Withdrawn { .. }) => placed.push("withdrawn"),
                Err(AskQuestionError::NotClaimed) => placed.push("not claimed"),
                Err(AskQuestionError::ClaimedByOther { .. }) => placed.push("held"),
                Err(AskQuestionError::LeaseExpired) => placed.push("lapsed"),
                Err(AskQuestionError::AlreadyDone) => placed.push("done"),
                Err(AskQuestionError::TooLong { max }) => {
                    assert_eq!(max, 400);
                    placed.push("too long");
                }
                Err(AskQuestionError::Contended) => placed.push("contended"),
                Err(AskQuestionError::InvalidFields(_)) => placed.push("invalid"),
                Err(AskQuestionError::BoardUnavailable) => placed.push("unavailable"),
                Err(AskQuestionError::ServerUnreachable(_)) => placed.push("unreachable"),
                Err(AskQuestionError::ServerMisbehaved(Some(_))) => placed.push("bad response"),
                Err(AskQuestionError::ServerMisbehaved(None)) => {}
                Ok(_) => placed.push("ok"),
            }
        }
        assert_eq!(
            placed,
            [
                "not found",
                "held",
                "done",
                "not claimed",
                "lapsed",
                "contended",
                "invalid",
                "unavailable",
                "unreachable",
                "bad response",
                "no question",
                "answered",
                "withdrawn",
                "too long",
            ]
        );
    }

    #[test]
    fn answering_maps_every_api_error() {
        let api = FakeBoardApi::new(UnixMillis::new(0));
        let actions = BoardActions { api: &api };
        let mut placed = Vec::new();
        for error in every_api_error() {
            api.fail_next(error);
            match block_on(actions.answer(&question_id(), &tawny(), &"Hello.".parse().unwrap())) {
                Err(AnswerQuestionError::NotFound) => placed.push("not found"),
                Err(AnswerQuestionError::AlreadyAnswered { .. }) => placed.push("answered"),
                Err(AnswerQuestionError::Withdrawn { .. }) => placed.push("withdrawn"),
                Err(AnswerQuestionError::Contended) => placed.push("contended"),
                Err(AnswerQuestionError::InvalidFields(_)) => placed.push("invalid"),
                Err(AnswerQuestionError::BoardUnavailable) => placed.push("unavailable"),
                Err(AnswerQuestionError::ServerUnreachable(_)) => placed.push("unreachable"),
                Err(AnswerQuestionError::ServerMisbehaved(Some(_))) => placed.push("bad response"),
                Err(AnswerQuestionError::ServerMisbehaved(None)) => {}
                Ok(_) => placed.push("ok"),
            }
        }
        assert_eq!(
            placed,
            [
                "contended",
                "invalid",
                "unavailable",
                "unreachable",
                "bad response",
                "not found",
                "answered",
                "withdrawn",
            ]
        );
    }

    #[test]
    fn asking_for_more_context_maps_every_api_error() {
        let api = FakeBoardApi::new(UnixMillis::new(0));
        let actions = BoardActions { api: &api };
        let mut placed = Vec::new();
        for error in every_api_error() {
            api.fail_next(error);
            match block_on(actions.request_context(&question_id(), &tawny(), None)) {
                Err(RequestContextError::NotFound) => placed.push("not found"),
                Err(RequestContextError::AlreadyAnswered { .. }) => placed.push("answered"),
                Err(RequestContextError::Withdrawn { .. }) => placed.push("withdrawn"),
                Err(RequestContextError::AlreadyWanted { .. }) => placed.push("wanted"),
                Err(RequestContextError::Contended) => placed.push("contended"),
                Err(RequestContextError::InvalidFields(_)) => placed.push("invalid"),
                Err(RequestContextError::BoardUnavailable) => placed.push("unavailable"),
                Err(RequestContextError::ServerUnreachable(_)) => placed.push("unreachable"),
                Err(RequestContextError::ServerMisbehaved(Some(_))) => placed.push("bad response"),
                Err(RequestContextError::ServerMisbehaved(None)) => {}
                Ok(_) => placed.push("ok"),
            }
        }
        assert_eq!(
            placed,
            [
                "contended",
                "invalid",
                "unavailable",
                "unreachable",
                "bad response",
                "not found",
                "answered",
                "withdrawn",
                "wanted",
            ]
        );
    }

    #[test]
    fn withdrawing_maps_every_api_error() {
        let api = FakeBoardApi::new(UnixMillis::new(0));
        let actions = BoardActions { api: &api };
        let mut placed = Vec::new();
        for error in every_api_error() {
            api.fail_next(error);
            match block_on(actions.withdraw_question(
                &question_id(),
                &tawny(),
                &"It is known.".parse().unwrap(),
            )) {
                Err(WithdrawQuestionError::NotFound) => placed.push("not found"),
                Err(WithdrawQuestionError::AlreadyAnswered { .. }) => placed.push("answered"),
                Err(WithdrawQuestionError::Withdrawn { .. }) => placed.push("withdrawn"),
                Err(WithdrawQuestionError::NotClaimed) => placed.push("not claimed"),
                Err(WithdrawQuestionError::ClaimedByOther { .. }) => placed.push("held"),
                Err(WithdrawQuestionError::LeaseExpired) => placed.push("lapsed"),
                Err(WithdrawQuestionError::Contended) => placed.push("contended"),
                Err(WithdrawQuestionError::InvalidFields(_)) => placed.push("invalid"),
                Err(WithdrawQuestionError::BoardUnavailable) => placed.push("unavailable"),
                Err(WithdrawQuestionError::ServerUnreachable(_)) => placed.push("unreachable"),
                Err(WithdrawQuestionError::ServerMisbehaved(Some(_))) => {
                    placed.push("bad response");
                }
                Err(WithdrawQuestionError::ServerMisbehaved(None)) => {}
                Ok(_) => placed.push("ok"),
            }
        }
        assert_eq!(
            placed,
            [
                "held",
                "not claimed",
                "lapsed",
                "contended",
                "invalid",
                "unavailable",
                "unreachable",
                "bad response",
                "not found",
                "answered",
                "withdrawn",
            ]
        );
    }

    #[test]
    fn listing_questions_maps_every_api_error() {
        let api = FakeBoardApi::new(UnixMillis::new(0));
        let actions = BoardActions { api: &api };
        let mut placed = Vec::new();
        for error in every_api_error() {
            api.fail_next(error);
            match block_on(actions.questions()) {
                Err(ListQuestionsError::BoardUnavailable) => placed.push("unavailable"),
                Err(ListQuestionsError::ServerUnreachable(_)) => placed.push("unreachable"),
                Err(ListQuestionsError::ServerMisbehaved(Some(_))) => placed.push("bad response"),
                Err(ListQuestionsError::ServerMisbehaved(None)) => {}
                Ok(_) => placed.push("ok"),
            }
        }
        assert_eq!(placed, ["unavailable", "unreachable", "bad response",]);
    }

    #[test]
    fn listing_plumes_maps_every_api_error() {
        let api = FakeBoardApi::new(UnixMillis::new(0));
        let actions = BoardActions { api: &api };
        let mut placed = Vec::new();
        for error in all_api_errors() {
            api.fail_next(error);
            match block_on(actions.plumes()) {
                Err(ListPlumesError::BoardUnavailable) => placed.push("unavailable"),
                Err(ListPlumesError::ServerUnreachable(_)) => placed.push("unreachable"),
                Err(ListPlumesError::ServerMisbehaved(Some(_))) => placed.push("bad response"),
                Err(ListPlumesError::ServerMisbehaved(None)) => {}
                Ok(_) => placed.push("ok"),
            }
        }
        assert_eq!(placed, ["unavailable", "unreachable", "bad response"]);
    }

    #[test]
    fn lists_plumes_ordered_by_name_as_they_ask_for_work() {
        let clock = FakeClock::at(UnixMillis::new(1000));
        let api = FakeBoardApi::leasing(&clock, Duration::from_secs(60));
        let actions = BoardActions { api: &api };
        let repo = RepoName::parse("plumage").unwrap();
        let auth = Tag::parse("auth").unwrap();
        let ui = Tag::parse("ui").unwrap();

        assert_eq!(block_on(actions.plumes()).unwrap(), []);

        block_on(actions.assign_item(&Assignee {
            craft: None,
            plume: PlumeName::parse("wren").unwrap(),
            repos: vec![repo.clone()],
            tags: vec![auth.clone()],
        }))
        .unwrap();

        clock.set(UnixMillis::new(2000));
        let codex = plumage_kernel::Craft::parse("codex", None, None).unwrap();
        api.note_plume(PlumePresence {
            craft: Some(codex.clone()),
            plume: PlumeName::parse("kite").unwrap(),
            role: PlumeRole::Designer,
            repos: BTreeSet::from([repo.clone()]),
            tags: BTreeSet::new(),
            asked_at: UnixMillis::new(2000),
        });

        assert_eq!(
            block_on(actions.plumes()).unwrap(),
            [
                PlumePresence {
                    craft: Some(codex),
                    plume: PlumeName::parse("kite").unwrap(),
                    role: PlumeRole::Designer,
                    repos: BTreeSet::from([repo.clone()]),
                    tags: BTreeSet::new(),
                    asked_at: UnixMillis::new(2000),
                },
                PlumePresence {
                    craft: None,
                    plume: PlumeName::parse("wren").unwrap(),
                    role: PlumeRole::Builder,
                    repos: BTreeSet::from([repo.clone()]),
                    tags: BTreeSet::from([auth]),
                    asked_at: UnixMillis::new(1000),
                },
            ]
        );

        let noted = PlumePresence {
            craft: None,
            plume: PlumeName::parse("kite").unwrap(),
            role: PlumeRole::Designer,
            repos: BTreeSet::from([repo]),
            tags: BTreeSet::from([ui]),
            asked_at: UnixMillis::new(3000),
        };
        api.note_plume(noted.clone());
        let listed = block_on(actions.plumes()).unwrap();
        assert_eq!(listed[0], noted);
    }

    #[test]
    fn a_question_waits_on_the_board_until_it_is_answered() {
        let api = FakeBoardApi::new(UnixMillis::new(1000));
        let actions = BoardActions { api: &api };
        block_on(actions.add(&draft("x"))).unwrap();
        block_on(actions.claim(&name("x"), &tawny())).unwrap();
        let asked = block_on(actions.ask(&name("x"), &tawny(), &asking())).unwrap();

        let view = block_on(actions.load()).unwrap();
        assert_eq!(view.waiting.cards[0].question(), Some(&asked));
        assert!(matches!(
            block_on(actions.claim(&name("x"), &tawny())),
            Err(ClaimItemError::AwaitsAnswer { question }) if question == asked.id
        ));
        let questions = block_on(actions.questions()).unwrap();
        assert_eq!((questions.open.len(), questions.settled.len()), (1, 0));

        block_on(actions.request_context(&asked.id, &tawny(), None)).unwrap();
        let questions = block_on(actions.questions()).unwrap();
        assert_eq!((questions.open.len(), questions.unclear.len()), (0, 1));
        let view = block_on(actions.load()).unwrap();
        assert_eq!((&view.waiting.cards[..], view.card_count()), (&[][..], 1));

        let answer = "Hello.".parse().unwrap();
        block_on(actions.answer(&asked.id, &tawny(), &answer)).unwrap();
        assert_eq!(block_on(actions.load()).unwrap().waiting.cards, []);
        let questions = block_on(actions.questions()).unwrap();
        assert_eq!((questions.open.len(), questions.settled.len()), (0, 1));
        block_on(actions.claim(&name("x"), &tawny())).unwrap();
    }

    fn sonnet() -> PriceChange {
        PriceChange {
            model: "claude-sonnet-5-5".to_owned(),
            input: Micros(2_000_000),
            output: Micros(10_000_000),
            cache_read: Some(Micros(100_000)),
            cache_write: None,
        }
    }

    #[test]
    fn a_price_set_is_listed_dated_when_it_was_set() {
        let api = FakeBoardApi::new(UnixMillis::new(42));
        let actions = BoardActions { api: &api };
        assert_eq!(block_on(actions.prices()).unwrap(), []);
        let kept = block_on(actions.set_price(&sonnet())).unwrap();
        assert_eq!(kept.set_at, UnixMillis::new(42));
        assert_eq!(kept.cache_write, None);
        assert_eq!(block_on(actions.prices()).unwrap(), [kept]);
    }

    #[test]
    fn listing_prices_maps_every_api_error() {
        let api = FakeBoardApi::new(UnixMillis::new(0));
        let actions = BoardActions { api: &api };
        let mut placed = Vec::new();
        for error in every_api_error() {
            api.fail_next(error);
            match block_on(actions.prices()) {
                Err(ListPricesError::InvalidFields(_)) => placed.push("invalid"),
                Err(ListPricesError::BoardUnavailable) => placed.push("unavailable"),
                Err(ListPricesError::ServerUnreachable(_)) => placed.push("unreachable"),
                Err(ListPricesError::ServerMisbehaved(Some(_))) => placed.push("bad response"),
                Err(ListPricesError::ServerMisbehaved(None)) => {}
                Ok(_) => placed.push("ok"),
            }
        }
        assert_eq!(
            placed,
            ["invalid", "unavailable", "unreachable", "bad response"]
        );
    }

    #[test]
    fn setting_a_price_maps_every_api_error() {
        let api = FakeBoardApi::new(UnixMillis::new(0));
        let actions = BoardActions { api: &api };
        let mut placed = Vec::new();
        for error in every_api_error() {
            api.fail_next(error);
            match block_on(actions.set_price(&sonnet())) {
                Err(SetPriceError::InvalidFields(_)) => placed.push("invalid"),
                Err(SetPriceError::BoardUnavailable) => placed.push("unavailable"),
                Err(SetPriceError::ServerUnreachable(_)) => placed.push("unreachable"),
                Err(SetPriceError::ServerMisbehaved(Some(_))) => placed.push("bad response"),
                Err(SetPriceError::ServerMisbehaved(None)) => {}
                Ok(_) => placed.push("ok"),
            }
        }
        assert_eq!(
            placed,
            ["invalid", "unavailable", "unreachable", "bad response"]
        );
    }

    #[test]
    fn a_typed_price_is_read_in_dollars_and_a_blank_cache_price_is_none() {
        let change = PriceChange::typed(" m ", "2", "$10.50", "", " ").unwrap();
        assert_eq!(change.model, "m");
        assert_eq!(change.input, Micros(2_000_000));
        assert_eq!(change.output, Micros(10_500_000));
        assert_eq!((change.cache_read, change.cache_write), (None, None));
        let cached = PriceChange::typed("m", "2", "10", "0.1", "2.5").unwrap();
        assert_eq!(cached.cache_read, Some(Micros(100_000)));
        assert_eq!(cached.cache_write, Some(Micros(2_500_000)));
    }

    #[test]
    fn a_typed_price_names_what_is_wrong_with_it() {
        assert_eq!(
            PriceChange::typed("  ", "2", "10", "", ""),
            Err(PriceTextError::Unnamed)
        );
        assert!(matches!(
            PriceChange::typed("m", "", "10", "", ""),
            Err(PriceTextError::Money { field: "input", .. })
        ));
        assert!(matches!(
            PriceChange::typed("m", "2", "ten", "", ""),
            Err(PriceTextError::Money {
                field: "output",
                ..
            })
        ));
        assert!(matches!(
            PriceChange::typed("m", "2", "10", "x", ""),
            Err(PriceTextError::Money {
                field: "cache read",
                ..
            })
        ));
    }
}
