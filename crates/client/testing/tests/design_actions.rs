#[cfg(test)]
mod design_actions {
    use futures_executor::block_on;
    use plumage_client_app::{
        AddProposedReposError, CloseThreadError, DecideQuestionError, DesignActions,
        DesignApiError, DiscardDraftError, DraftWorkError, EditDecisionError, LoadThreadsError,
        NewThread, ProposalAcceptance, ProposalActionError, RecordDecisionError, ReplacedDraft,
        RoostControl, SayInThreadError, SendDraftsError, StartThreadError, SwitchDesignAgentError,
        add_proposed_repos,
    };
    use plumage_client_domain::AskedQuestion;
    use plumage_client_testing::{FakeClock, FakeDesignApi, FakeRoostControl, InjectedFault};
    use plumage_kernel::{
        AnswerText, Choices, DecisionId, DraftItem, DraftLabels, Fault, Handled, ItemName, Line,
        Opening, Outcome, PlumeName, Proposal, ProposalId, ProposedRepo, Prose, Question,
        QuestionId, RepoName, Ruling, Statement, ThreadFiling, ThreadId, Title, UnixMillis,
    };

    fn ana() -> PlumeName {
        PlumeName::parse("ana").unwrap()
    }

    fn fault() -> Fault {
        Fault::new(InjectedFault)
    }

    fn item() -> ItemName {
        ItemName::parse("rotate").unwrap()
    }

    fn thread_id() -> ThreadId {
        ThreadId::parse("token-lives").unwrap()
    }

    fn decision_id() -> DecisionId {
        DecisionId::parse("token-lives-d1").unwrap()
    }

    fn question_id() -> QuestionId {
        QuestionId::of(&item(), 1)
    }

    fn prose() -> Prose {
        Prose::parse("A day seems long enough.").unwrap()
    }

    fn answer() -> AnswerText {
        AnswerText::parse("A day.").unwrap()
    }

    fn ruling() -> Ruling {
        Ruling {
            decided: "Tokens live a day.".parse().unwrap(),
            why: "A leak lasts no longer.".parse().unwrap(),
            considered: vec!["A week".parse().unwrap()],
        }
    }

    fn new_thread() -> NewThread {
        NewThread {
            reads: Vec::new(),
            title: Some(Title::parse("Token lives").unwrap()),
            tags: Vec::new(),
            repo: None,
            by: ana(),
            first: Some(prose()),
            follows: Vec::new(),
        }
    }

    fn drafted() -> DraftItem {
        DraftItem {
            name: item(),
            title: Title::parse("Rotate tokens daily").unwrap(),
            decision: decision_id(),
            tags: std::collections::BTreeSet::new(),
            outcome: Outcome::parse("No token lives longer than a day.").unwrap(),
            why: None,
            repo: None,
            checks: Vec::new(),
            paths: Vec::new(),
            out_of_scope: Vec::new(),
            reads: std::collections::BTreeSet::new(),
            needs: std::collections::BTreeSet::new(),
        }
    }

    fn asked() -> AskedQuestion {
        AskedQuestion {
            question: Question {
                id: question_id(),
                item: item(),
                opening: Opening {
                    by: PlumeName::parse("tawny").unwrap(),
                    at: UnixMillis::new(0),
                    statement: Statement {
                        question: "Which clock?".parse().unwrap(),
                        why_it_matters: "Rotation runs on it.".parse().unwrap(),
                        facts: "There are two.".parse().unwrap(),
                        choices: Choices::default(),
                    },
                },
                later: Vec::new(),
            },
            title: Title::parse("Rotate tokens daily").unwrap(),
            outcome: None,
            explainer: None,
        }
    }

    #[test]
    fn a_person_goes_from_a_new_thread_to_work_sent_to_the_board() {
        let api = FakeDesignApi::new(&FakeClock::at(UnixMillis::new(5)));
        let actions = DesignActions { api: &api };
        let thread = block_on(actions.start(&new_thread())).unwrap();
        assert_eq!(thread.id, thread_id());
        assert_eq!(thread.messages.len(), 1);
        assert!(thread.design_agent && !thread.untitled);
        let filing = ThreadFiling {
            tags: Some(["auth".parse().unwrap()].into()),
            ..ThreadFiling::default()
        };
        let filed = block_on(actions.file(&thread.id, &filing)).unwrap();
        assert_eq!(filed.tags.len(), 1);
        assert_eq!(filed.title, thread.title);
        block_on(actions.say(&thread.id, &ana(), &prose())).unwrap();
        let decision = block_on(actions.decide(&thread.id, &ana(), &ruling())).unwrap();
        assert_eq!(decision.id, decision_id());
        let edited = block_on(actions.edit(&decision.id, &ana(), &ruling())).unwrap();
        assert_eq!(edited.wordings().count(), 2);
        let with_draft = block_on(actions.draft(&thread.id, &drafted())).unwrap();
        assert_eq!(with_draft.drafts, [drafted()]);
        let sent = block_on(actions.send(&thread.id, &ana())).unwrap();
        assert_eq!(sent.items, [item()]);
        let again = block_on(actions.send(&thread.id, &ana())).unwrap();
        assert_eq!(again.items, []);
        assert!(matches!(
            block_on(actions.draft(&thread.id, &drafted())),
            Err(DraftWorkError::AlreadySent(_))
        ));
        let view = block_on(actions.load()).unwrap();
        assert_eq!(view.threads.len(), 1);
        assert!(
            view.thread("token-lives")
                .is_some_and(plumage_client_domain::ThreadView::is_open)
        );
    }

    #[test]
    fn a_thread_started_with_only_words_is_named_after_them() {
        let api = FakeDesignApi::default();
        let actions = DesignActions { api: &api };
        let thread = block_on(actions.start(&NewThread {
            title: None,
            ..new_thread()
        }))
        .unwrap();
        assert!(thread.untitled && thread.awaited.is_some());
        assert_eq!(thread.title.as_str(), prose().as_str());
    }

    #[test]
    fn a_question_from_a_thread_is_answered_there_as_a_decision() {
        let api = FakeDesignApi::default();
        let actions = DesignActions { api: &api };
        let thread = block_on(actions.start(&new_thread())).unwrap();
        api.asked_in(&thread.id, asked());
        assert_eq!(block_on(actions.load()).unwrap().waiting_questions(), 1);
        let decided =
            block_on(actions.decide_question(&question_id(), &ana(), &answer(), &ruling()))
                .unwrap();
        assert_eq!(decided.thread, thread.id);
        assert_eq!(decided.decision.answers, Some(question_id()));
        assert_eq!(block_on(actions.load()).unwrap().waiting_questions(), 0);
        assert!(matches!(
            block_on(actions.decide_question(&question_id(), &ana(), &answer(), &ruling())),
            Err(DecideQuestionError::AlreadyAnswered { .. })
        ));
        block_on(actions.close(&thread.id, &ana(), false)).unwrap();
        assert!(matches!(
            block_on(actions.say(&thread.id, &ana(), &prose())),
            Err(SayInThreadError::Closed { .. })
        ));
        block_on(actions.close(&thread.id, &ana(), true)).unwrap();
        assert!(block_on(actions.say(&thread.id, &ana(), &prose())).is_ok());
    }

    fn owl() -> PlumeName {
        PlumeName::parse("owl").unwrap()
    }

    fn proposal_id() -> ProposalId {
        ProposalId::parse("token-lives-p1").unwrap()
    }

    #[test]
    fn a_person_takes_what_a_designer_proposed_or_puts_it_aside() {
        let api = FakeDesignApi::new(&FakeClock::at(UnixMillis::new(5)));
        let actions = DesignActions { api: &api };
        let thread = block_on(actions.start(&new_thread())).unwrap();
        assert!(thread.awaited.is_some());
        let off = block_on(actions.switch_design_agent(&thread.id, false)).unwrap();
        assert!(!off.design_agent && off.awaited.is_none());
        block_on(actions.switch_design_agent(&thread.id, true)).unwrap();
        let first = api
            .proposed(&thread.id, &owl(), Some(ruling()), vec![drafted()])
            .unwrap();
        assert_eq!(first, proposal_id());
        let edited = Ruling {
            decided: "Tokens live an hour.".parse().unwrap(),
            ..ruling()
        };
        let labels = DraftLabels {
            name: item(),
            tags: ["security".parse().unwrap()].into(),
            repo: Some("design".parse().unwrap()),
            reads: ["notes".parse().unwrap()].into(),
        };
        let acceptance = ProposalAcceptance {
            edited: Some(edited.clone()),
            labels: vec![labels.clone()],
            ..accepting(ana())
        };
        let accepted = block_on(actions.accept_proposal(&first, &acceptance)).unwrap();
        assert_eq!(accepted.items, [item()]);
        let accepted = accepted.thread;
        assert_eq!(accepted.decisions.len(), 1);
        assert_eq!(accepted.decisions[0].latest().by, ana());
        assert_eq!(accepted.decisions[0].latest().ruling, edited);
        assert_eq!(accepted.drafts, [] as [plumage_kernel::DraftItem; 0]);
        assert_eq!(accepted.sent[0].draft.decision, decision_id());
        assert_eq!(accepted.sent[0].draft.tags, labels.tags);
        assert_eq!(accepted.sent[0].draft.repo, labels.repo);
        let came_from = block_on(actions.proposal_of(&item())).unwrap().unwrap();
        assert_eq!((came_from.id, came_from.by), (first.clone(), owl()));
        assert_eq!(
            block_on(actions.proposal_of(&"elsewhere".parse().unwrap())).unwrap(),
            None
        );
        assert!(matches!(
            block_on(actions.discard_proposal(&first, &PlumeName::parse("barn").unwrap())),
            Err(ProposalActionError::AlreadyHandled { accepted: true, .. })
        ));
        let second = api
            .proposed(&thread.id, &owl(), Some(ruling()), Vec::new())
            .unwrap();
        let aside = block_on(actions.discard_proposal(&second, &ana())).unwrap();
        assert_eq!(aside.decisions.len(), 1);
        assert!(matches!(
            block_on(actions.accept_proposal(&second, &accepting(owl()))),
            Err(ProposalActionError::OnlyProposes { .. })
        ));
    }

    fn accepting(by: PlumeName) -> ProposalAcceptance {
        ProposalAcceptance {
            by,
            edited: None,
            replace: false,
            labels: Vec::new(),
        }
    }

    #[test]
    fn repos_a_designer_proposed_are_added_only_once_the_proposal_is_accepted() {
        let api = FakeDesignApi::default();
        let actions = DesignActions { api: &api };
        let thread = block_on(actions.start(&new_thread())).unwrap();
        let proposal = api
            .proposed(&thread.id, &owl(), Some(ruling()), vec![drafted()])
            .unwrap();
        let billing = ProposedRepo {
            name: RepoName::parse("billing").unwrap(),
            remote: Line::parse("git@example.com:acme/billing.git").unwrap(),
        };
        let mut waiting = Proposal {
            repos: vec![billing.clone()],
            ..block_on(actions.load())
                .unwrap()
                .thread(thread.id.as_str())
                .unwrap()
                .thread
                .proposal(&proposal)
                .unwrap()
                .clone()
        };
        let roost = FakeRoostControl::default();
        assert_eq!(block_on(add_proposed_repos(&roost, &waiting)).unwrap(), []);
        assert_eq!(roost.orders(), [] as [&str; 0]);
        waiting.handled = Some(Handled {
            by: ana(),
            at: UnixMillis::new(1),
            accepted: true,
        });
        assert_eq!(
            block_on(add_proposed_repos(&roost, &waiting)).unwrap(),
            std::slice::from_ref(&billing.name)
        );
        let held = block_on(roost.status()).unwrap().repos;
        assert_eq!(held[0].remote.shown(), billing.remote.as_str());
        waiting.repos[0].remote = Line::parse("git@example.com:other/billing.git").unwrap();
        assert!(matches!(
            block_on(add_proposed_repos(&roost, &waiting)),
            Err(AddProposedReposError::NotAdded { repo, .. }) if repo == billing.name
        ));
    }

    #[test]
    fn accepting_over_drafts_of_another_decision_names_them_first() {
        let api = FakeDesignApi::new(&FakeClock::at(UnixMillis::new(5)));
        let actions = DesignActions { api: &api };
        let thread = block_on(actions.start(&new_thread())).unwrap();
        block_on(actions.decide(&thread.id, &ana(), &ruling())).unwrap();
        block_on(actions.draft(&thread.id, &drafted())).unwrap();
        let proposal = api
            .proposed(&thread.id, &owl(), Some(ruling()), vec![drafted()])
            .unwrap();
        let refused = block_on(actions.accept_proposal(&proposal, &accepting(ana())));
        let Err(ProposalActionError::Replaces(replaced)) = refused else {
            panic!("{refused:?}");
        };
        assert_eq!(
            replaced,
            [ReplacedDraft {
                name: item(),
                decision: decision_id()
            }]
        );
        assert_eq!(
            ProposalActionError::Replaces(replaced).to_string(),
            "accepting it replaces drafts of other decisions: rotate (token-lives-d1)"
        );
        let replacing = ProposalAcceptance {
            replace: true,
            ..accepting(ana())
        };
        let accepted = block_on(actions.accept_proposal(&proposal, &replacing)).unwrap();
        assert_eq!(accepted.thread.drafts, [] as [plumage_kernel::DraftItem; 0]);
        assert_eq!(
            accepted.thread.sent[0].draft.decision,
            DecisionId::parse("token-lives-d2").unwrap()
        );
    }

    #[test]
    fn a_designer_may_only_propose() {
        let api = FakeDesignApi::default();
        let actions = DesignActions { api: &api };
        let only = || DesignApiError::OnlyProposes { by: owl() };
        api.fail_next(only());
        assert!(matches!(
            block_on(actions.decide(&thread_id(), &owl(), &ruling())),
            Err(RecordDecisionError::OnlyProposes { .. })
        ));
        api.fail_next(only());
        assert!(matches!(
            block_on(actions.edit(&decision_id(), &owl(), &ruling())),
            Err(EditDecisionError::OnlyProposes { .. })
        ));
        api.fail_next(only());
        assert!(matches!(
            block_on(actions.send(&thread_id(), &owl())),
            Err(SendDraftsError::OnlyProposes { .. })
        ));
        api.fail_next(only());
        assert!(matches!(
            block_on(actions.decide_question(&question_id(), &owl(), &answer(), &ruling())),
            Err(DecideQuestionError::OnlyProposes { .. })
        ));
    }

    #[test]
    fn switch_design_agent_failures_are_named_for_the_person() {
        let api = FakeDesignApi::default();
        let actions = DesignActions { api: &api };
        let switch = || block_on(actions.switch_design_agent(&thread_id(), true));
        api.fail_next(DesignApiError::ThreadNotFound);
        assert!(matches!(switch(), Err(SwitchDesignAgentError::NotFound)));
        api.fail_next(DesignApiError::ThreadClosed { by: ana() });
        assert!(matches!(
            switch(),
            Err(SwitchDesignAgentError::Closed { .. })
        ));
        api.fail_next(DesignApiError::Contended);
        assert!(matches!(switch(), Err(SwitchDesignAgentError::Contended)));
        api.fail_next(DesignApiError::InvalidFields(vec!["id".to_owned()]));
        assert!(matches!(
            switch(),
            Err(SwitchDesignAgentError::InvalidFields(_))
        ));
        api.fail_next(DesignApiError::Unreachable(fault()));
        assert!(matches!(
            switch(),
            Err(SwitchDesignAgentError::ServerUnreachable(_))
        ));
        api.fail_next(DesignApiError::BoardUnavailable);
        assert!(matches!(
            switch(),
            Err(SwitchDesignAgentError::BoardUnavailable)
        ));
        api.fail_next(DesignApiError::BadResponse(fault()));
        assert!(matches!(
            switch(),
            Err(SwitchDesignAgentError::ServerMisbehaved(Some(_)))
        ));
        api.fail_next(DesignApiError::ProposalNotFound);
        assert!(matches!(
            switch(),
            Err(SwitchDesignAgentError::ServerMisbehaved(None))
        ));
    }

    #[test]
    fn proposal_failures_are_named_for_the_person() {
        let api = FakeDesignApi::default();
        let actions = DesignActions { api: &api };
        let acceptance = accepting(ana());
        let accept = || block_on(actions.accept_proposal(&proposal_id(), &acceptance));
        api.fail_next(DesignApiError::ProposalNotFound);
        assert!(matches!(accept(), Err(ProposalActionError::NotFound)));
        api.fail_next(DesignApiError::ThreadClosed { by: ana() });
        assert!(matches!(accept(), Err(ProposalActionError::Closed { .. })));
        api.fail_next(DesignApiError::ProposalHandled {
            by: ana(),
            accepted: false,
        });
        assert!(matches!(
            accept(),
            Err(ProposalActionError::AlreadyHandled {
                accepted: false,
                ..
            })
        ));
        api.fail_next(DesignApiError::NameTaken(item()));
        assert!(matches!(accept(), Err(ProposalActionError::NameTaken(_))));
        api.fail_next(DesignApiError::UnknownNeed(item()));
        assert!(matches!(accept(), Err(ProposalActionError::UnknownNeed(_))));
        api.fail_next(DesignApiError::NoChecks {
            item: item(),
            repo: "design".parse().unwrap(),
        });
        assert!(matches!(
            accept(),
            Err(ProposalActionError::NoChecks { .. })
        ));
        api.fail_next(DesignApiError::NoRepo(item()));
        assert!(matches!(accept(), Err(ProposalActionError::NoRepo(_))));
        api.fail_next(DesignApiError::ReplacesOtherDecision(Vec::new()));
        assert!(matches!(accept(), Err(ProposalActionError::Replaces(_))));
        api.fail_next(DesignApiError::Contended);
        assert!(matches!(accept(), Err(ProposalActionError::Contended)));
        api.fail_next(DesignApiError::InvalidFields(vec!["by".to_owned()]));
        assert!(matches!(
            accept(),
            Err(ProposalActionError::InvalidFields(_))
        ));
        api.fail_next(DesignApiError::Unreachable(fault()));
        assert!(matches!(
            accept(),
            Err(ProposalActionError::ServerUnreachable(_))
        ));
        api.fail_next(DesignApiError::BoardUnavailable);
        assert!(matches!(
            accept(),
            Err(ProposalActionError::BoardUnavailable)
        ));
        api.fail_next(DesignApiError::BadResponse(fault()));
        assert!(matches!(
            accept(),
            Err(ProposalActionError::ServerMisbehaved(Some(_)))
        ));
        api.fail_next(DesignApiError::DraftedTwice(item()));
        assert!(matches!(
            accept(),
            Err(ProposalActionError::ServerMisbehaved(None))
        ));
    }

    #[test]
    fn load_threads_failures_are_named_for_the_person() {
        let api = FakeDesignApi::default();
        let actions = DesignActions { api: &api };
        api.fail_next(DesignApiError::Unreachable(fault()));
        assert!(matches!(
            block_on(actions.load()),
            Err(LoadThreadsError::ServerUnreachable(_))
        ));
        api.fail_next(DesignApiError::BoardUnavailable);
        assert!(matches!(
            block_on(actions.load()),
            Err(LoadThreadsError::BoardUnavailable)
        ));
        api.fail_next(DesignApiError::BadResponse(fault()));
        assert!(matches!(
            block_on(actions.load()),
            Err(LoadThreadsError::ServerMisbehaved(Some(_)))
        ));
        for error in [
            DesignApiError::ThreadNotFound,
            DesignApiError::ThreadClosed { by: ana() },
            DesignApiError::DecisionNotFound,
            DesignApiError::UnknownDecision(decision_id()),
            DesignApiError::BigPicture,
            DesignApiError::DraftSent(item()),
            DesignApiError::DraftNotFound(item()),
            DesignApiError::NothingToSend,
            DesignApiError::NameTaken(item()),
            DesignApiError::UnknownNeed(item()),
            DesignApiError::QuestionNotFound,
            DesignApiError::NotFromAThread,
            DesignApiError::AlreadyAnswered { by: ana() },
            DesignApiError::QuestionWithdrawn { by: ana() },
            DesignApiError::Contended,
            DesignApiError::InvalidFields(vec!["by".to_owned()]),
        ] {
            api.fail_next(error);
            assert!(matches!(
                block_on(actions.load()),
                Err(LoadThreadsError::ServerMisbehaved(None))
            ));
        }
    }

    #[test]
    fn start_thread_failures_are_named_for_the_person() {
        let api = FakeDesignApi::default();
        let actions = DesignActions { api: &api };
        api.fail_next(DesignApiError::Contended);
        assert!(matches!(
            block_on(actions.start(&new_thread())),
            Err(StartThreadError::Contended)
        ));
        api.fail_next(DesignApiError::InvalidFields(vec!["by".to_owned()]));
        assert!(matches!(
            block_on(actions.start(&new_thread())),
            Err(StartThreadError::InvalidFields(_))
        ));
        api.fail_next(DesignApiError::Unreachable(fault()));
        assert!(matches!(
            block_on(actions.start(&new_thread())),
            Err(StartThreadError::ServerUnreachable(_))
        ));
        api.fail_next(DesignApiError::BoardUnavailable);
        assert!(matches!(
            block_on(actions.start(&new_thread())),
            Err(StartThreadError::BoardUnavailable)
        ));
        api.fail_next(DesignApiError::BadResponse(fault()));
        assert!(matches!(
            block_on(actions.start(&new_thread())),
            Err(StartThreadError::ServerMisbehaved(Some(_)))
        ));
        api.fail_next(DesignApiError::UnknownDecision(decision_id()));
        assert!(matches!(
            block_on(actions.start(&new_thread())),
            Err(StartThreadError::UnknownDecision(_))
        ));
        for error in [
            DesignApiError::ThreadNotFound,
            DesignApiError::ThreadClosed { by: ana() },
            DesignApiError::DecisionNotFound,
            DesignApiError::BigPicture,
            DesignApiError::DraftSent(item()),
            DesignApiError::DraftNotFound(item()),
            DesignApiError::NothingToSend,
            DesignApiError::NameTaken(item()),
            DesignApiError::UnknownNeed(item()),
            DesignApiError::QuestionNotFound,
            DesignApiError::NotFromAThread,
            DesignApiError::AlreadyAnswered { by: ana() },
            DesignApiError::QuestionWithdrawn { by: ana() },
        ] {
            api.fail_next(error);
            assert!(matches!(
                block_on(actions.start(&new_thread())),
                Err(StartThreadError::ServerMisbehaved(None))
            ));
        }
    }

    #[test]
    fn say_in_thread_failures_are_named_for_the_person() {
        let api = FakeDesignApi::default();
        let actions = DesignActions { api: &api };
        api.fail_next(DesignApiError::ThreadNotFound);
        assert!(matches!(
            block_on(actions.say(&thread_id(), &ana(), &prose())),
            Err(SayInThreadError::NotFound)
        ));
        api.fail_next(DesignApiError::ThreadClosed { by: ana() });
        assert!(matches!(
            block_on(actions.say(&thread_id(), &ana(), &prose())),
            Err(SayInThreadError::Closed { .. })
        ));
        api.fail_next(DesignApiError::Contended);
        assert!(matches!(
            block_on(actions.say(&thread_id(), &ana(), &prose())),
            Err(SayInThreadError::Contended)
        ));
        api.fail_next(DesignApiError::InvalidFields(vec!["by".to_owned()]));
        assert!(matches!(
            block_on(actions.say(&thread_id(), &ana(), &prose())),
            Err(SayInThreadError::InvalidFields(_))
        ));
        api.fail_next(DesignApiError::Unreachable(fault()));
        assert!(matches!(
            block_on(actions.say(&thread_id(), &ana(), &prose())),
            Err(SayInThreadError::ServerUnreachable(_))
        ));
        api.fail_next(DesignApiError::BoardUnavailable);
        assert!(matches!(
            block_on(actions.say(&thread_id(), &ana(), &prose())),
            Err(SayInThreadError::BoardUnavailable)
        ));
        api.fail_next(DesignApiError::BadResponse(fault()));
        assert!(matches!(
            block_on(actions.say(&thread_id(), &ana(), &prose())),
            Err(SayInThreadError::ServerMisbehaved(Some(_)))
        ));
        for error in [
            DesignApiError::DecisionNotFound,
            DesignApiError::UnknownDecision(decision_id()),
            DesignApiError::DraftSent(item()),
            DesignApiError::DraftNotFound(item()),
            DesignApiError::NothingToSend,
            DesignApiError::NameTaken(item()),
            DesignApiError::UnknownNeed(item()),
            DesignApiError::QuestionNotFound,
            DesignApiError::NotFromAThread,
            DesignApiError::AlreadyAnswered { by: ana() },
            DesignApiError::QuestionWithdrawn { by: ana() },
        ] {
            api.fail_next(error);
            assert!(matches!(
                block_on(actions.say(&thread_id(), &ana(), &prose())),
                Err(SayInThreadError::ServerMisbehaved(None))
            ));
        }
    }

    #[test]
    fn close_thread_failures_are_named_for_the_person() {
        let api = FakeDesignApi::default();
        let actions = DesignActions { api: &api };
        api.fail_next(DesignApiError::ThreadNotFound);
        assert!(matches!(
            block_on(actions.close(&thread_id(), &ana(), false)),
            Err(CloseThreadError::NotFound)
        ));
        api.fail_next(DesignApiError::Contended);
        assert!(matches!(
            block_on(actions.close(&thread_id(), &ana(), false)),
            Err(CloseThreadError::Contended)
        ));
        api.fail_next(DesignApiError::InvalidFields(vec!["by".to_owned()]));
        assert!(matches!(
            block_on(actions.close(&thread_id(), &ana(), false)),
            Err(CloseThreadError::InvalidFields(_))
        ));
        api.fail_next(DesignApiError::Unreachable(fault()));
        assert!(matches!(
            block_on(actions.close(&thread_id(), &ana(), false)),
            Err(CloseThreadError::ServerUnreachable(_))
        ));
        api.fail_next(DesignApiError::BoardUnavailable);
        assert!(matches!(
            block_on(actions.close(&thread_id(), &ana(), false)),
            Err(CloseThreadError::BoardUnavailable)
        ));
        api.fail_next(DesignApiError::BadResponse(fault()));
        assert!(matches!(
            block_on(actions.close(&thread_id(), &ana(), false)),
            Err(CloseThreadError::ServerMisbehaved(Some(_)))
        ));
        for error in [
            DesignApiError::ThreadClosed { by: ana() },
            DesignApiError::DecisionNotFound,
            DesignApiError::UnknownDecision(decision_id()),
            DesignApiError::DraftSent(item()),
            DesignApiError::DraftNotFound(item()),
            DesignApiError::NothingToSend,
            DesignApiError::NameTaken(item()),
            DesignApiError::UnknownNeed(item()),
            DesignApiError::QuestionNotFound,
            DesignApiError::NotFromAThread,
            DesignApiError::AlreadyAnswered { by: ana() },
            DesignApiError::QuestionWithdrawn { by: ana() },
        ] {
            api.fail_next(error);
            assert!(matches!(
                block_on(actions.close(&thread_id(), &ana(), false)),
                Err(CloseThreadError::ServerMisbehaved(None))
            ));
        }
    }

    #[test]
    fn record_decision_failures_are_named_for_the_person() {
        let api = FakeDesignApi::default();
        let actions = DesignActions { api: &api };
        api.fail_next(DesignApiError::ThreadNotFound);
        assert!(matches!(
            block_on(actions.decide(&thread_id(), &ana(), &ruling())),
            Err(RecordDecisionError::NotFound)
        ));
        api.fail_next(DesignApiError::ThreadClosed { by: ana() });
        assert!(matches!(
            block_on(actions.decide(&thread_id(), &ana(), &ruling())),
            Err(RecordDecisionError::Closed { .. })
        ));
        api.fail_next(DesignApiError::Contended);
        assert!(matches!(
            block_on(actions.decide(&thread_id(), &ana(), &ruling())),
            Err(RecordDecisionError::Contended)
        ));
        api.fail_next(DesignApiError::InvalidFields(vec!["by".to_owned()]));
        assert!(matches!(
            block_on(actions.decide(&thread_id(), &ana(), &ruling())),
            Err(RecordDecisionError::InvalidFields(_))
        ));
        api.fail_next(DesignApiError::Unreachable(fault()));
        assert!(matches!(
            block_on(actions.decide(&thread_id(), &ana(), &ruling())),
            Err(RecordDecisionError::ServerUnreachable(_))
        ));
        api.fail_next(DesignApiError::BoardUnavailable);
        assert!(matches!(
            block_on(actions.decide(&thread_id(), &ana(), &ruling())),
            Err(RecordDecisionError::BoardUnavailable)
        ));
        api.fail_next(DesignApiError::BadResponse(fault()));
        assert!(matches!(
            block_on(actions.decide(&thread_id(), &ana(), &ruling())),
            Err(RecordDecisionError::ServerMisbehaved(Some(_)))
        ));
        for error in [
            DesignApiError::DecisionNotFound,
            DesignApiError::UnknownDecision(decision_id()),
            DesignApiError::DraftSent(item()),
            DesignApiError::DraftNotFound(item()),
            DesignApiError::NothingToSend,
            DesignApiError::NameTaken(item()),
            DesignApiError::UnknownNeed(item()),
            DesignApiError::QuestionNotFound,
            DesignApiError::NotFromAThread,
            DesignApiError::AlreadyAnswered { by: ana() },
            DesignApiError::QuestionWithdrawn { by: ana() },
        ] {
            api.fail_next(error);
            assert!(matches!(
                block_on(actions.decide(&thread_id(), &ana(), &ruling())),
                Err(RecordDecisionError::ServerMisbehaved(None))
            ));
        }
    }

    #[test]
    fn edit_decision_failures_are_named_for_the_person() {
        let api = FakeDesignApi::default();
        let actions = DesignActions { api: &api };
        api.fail_next(DesignApiError::DecisionNotFound);
        assert!(matches!(
            block_on(actions.edit(&decision_id(), &ana(), &ruling())),
            Err(EditDecisionError::NotFound)
        ));
        api.fail_next(DesignApiError::Contended);
        assert!(matches!(
            block_on(actions.edit(&decision_id(), &ana(), &ruling())),
            Err(EditDecisionError::Contended)
        ));
        api.fail_next(DesignApiError::InvalidFields(vec!["by".to_owned()]));
        assert!(matches!(
            block_on(actions.edit(&decision_id(), &ana(), &ruling())),
            Err(EditDecisionError::InvalidFields(_))
        ));
        api.fail_next(DesignApiError::Unreachable(fault()));
        assert!(matches!(
            block_on(actions.edit(&decision_id(), &ana(), &ruling())),
            Err(EditDecisionError::ServerUnreachable(_))
        ));
        api.fail_next(DesignApiError::BoardUnavailable);
        assert!(matches!(
            block_on(actions.edit(&decision_id(), &ana(), &ruling())),
            Err(EditDecisionError::BoardUnavailable)
        ));
        api.fail_next(DesignApiError::BadResponse(fault()));
        assert!(matches!(
            block_on(actions.edit(&decision_id(), &ana(), &ruling())),
            Err(EditDecisionError::ServerMisbehaved(Some(_)))
        ));
        for error in [
            DesignApiError::ThreadNotFound,
            DesignApiError::ThreadClosed { by: ana() },
            DesignApiError::UnknownDecision(decision_id()),
            DesignApiError::DraftSent(item()),
            DesignApiError::DraftNotFound(item()),
            DesignApiError::NothingToSend,
            DesignApiError::NameTaken(item()),
            DesignApiError::UnknownNeed(item()),
            DesignApiError::QuestionNotFound,
            DesignApiError::NotFromAThread,
            DesignApiError::AlreadyAnswered { by: ana() },
            DesignApiError::QuestionWithdrawn { by: ana() },
        ] {
            api.fail_next(error);
            assert!(matches!(
                block_on(actions.edit(&decision_id(), &ana(), &ruling())),
                Err(EditDecisionError::ServerMisbehaved(None))
            ));
        }
    }

    #[test]
    fn draft_work_failures_are_named_for_the_person() {
        let api = FakeDesignApi::default();
        let actions = DesignActions { api: &api };
        api.fail_next(DesignApiError::ThreadNotFound);
        assert!(matches!(
            block_on(actions.draft(&thread_id(), &drafted())),
            Err(DraftWorkError::NotFound)
        ));
        api.fail_next(DesignApiError::ThreadClosed { by: ana() });
        assert!(matches!(
            block_on(actions.draft(&thread_id(), &drafted())),
            Err(DraftWorkError::Closed { .. })
        ));
        api.fail_next(DesignApiError::UnknownDecision(decision_id()));
        assert!(matches!(
            block_on(actions.draft(&thread_id(), &drafted())),
            Err(DraftWorkError::UnknownDecision(_))
        ));
        api.fail_next(DesignApiError::DraftSent(item()));
        assert!(matches!(
            block_on(actions.draft(&thread_id(), &drafted())),
            Err(DraftWorkError::AlreadySent(_))
        ));
        api.fail_next(DesignApiError::NameTaken(item()));
        assert!(matches!(
            block_on(actions.draft(&thread_id(), &drafted())),
            Err(DraftWorkError::NameTaken(_))
        ));
        api.fail_next(DesignApiError::UnknownNeed(item()));
        assert!(matches!(
            block_on(actions.draft(&thread_id(), &drafted())),
            Err(DraftWorkError::UnknownNeed(_))
        ));
        let big = block_on(actions.open_big_picture(&ana())).unwrap();
        assert!(matches!(
            block_on(actions.draft(&big.id, &drafted())),
            Err(DraftWorkError::BigPicture)
        ));
        api.fail_next(DesignApiError::Contended);
        assert!(matches!(
            block_on(actions.draft(&thread_id(), &drafted())),
            Err(DraftWorkError::Contended)
        ));
        api.fail_next(DesignApiError::InvalidFields(vec!["by".to_owned()]));
        assert!(matches!(
            block_on(actions.draft(&thread_id(), &drafted())),
            Err(DraftWorkError::InvalidFields(_))
        ));
        api.fail_next(DesignApiError::Unreachable(fault()));
        assert!(matches!(
            block_on(actions.draft(&thread_id(), &drafted())),
            Err(DraftWorkError::ServerUnreachable(_))
        ));
        api.fail_next(DesignApiError::BoardUnavailable);
        assert!(matches!(
            block_on(actions.draft(&thread_id(), &drafted())),
            Err(DraftWorkError::BoardUnavailable)
        ));
        api.fail_next(DesignApiError::BadResponse(fault()));
        assert!(matches!(
            block_on(actions.draft(&thread_id(), &drafted())),
            Err(DraftWorkError::ServerMisbehaved(Some(_)))
        ));
        for error in [
            DesignApiError::DecisionNotFound,
            DesignApiError::DraftNotFound(item()),
            DesignApiError::NothingToSend,
            DesignApiError::QuestionNotFound,
            DesignApiError::NotFromAThread,
            DesignApiError::AlreadyAnswered { by: ana() },
            DesignApiError::QuestionWithdrawn { by: ana() },
        ] {
            api.fail_next(error);
            assert!(matches!(
                block_on(actions.draft(&thread_id(), &drafted())),
                Err(DraftWorkError::ServerMisbehaved(None))
            ));
        }
    }

    #[test]
    fn discard_draft_failures_are_named_for_the_person() {
        let api = FakeDesignApi::default();
        let actions = DesignActions { api: &api };
        api.fail_next(DesignApiError::ThreadNotFound);
        assert!(matches!(
            block_on(actions.discard(&thread_id(), &item())),
            Err(DiscardDraftError::NotFound)
        ));
        api.fail_next(DesignApiError::ThreadClosed { by: ana() });
        assert!(matches!(
            block_on(actions.discard(&thread_id(), &item())),
            Err(DiscardDraftError::Closed { .. })
        ));
        api.fail_next(DesignApiError::DraftSent(item()));
        assert!(matches!(
            block_on(actions.discard(&thread_id(), &item())),
            Err(DiscardDraftError::AlreadySent(_))
        ));
        api.fail_next(DesignApiError::DraftNotFound(item()));
        assert!(matches!(
            block_on(actions.discard(&thread_id(), &item())),
            Err(DiscardDraftError::NoSuchDraft(_))
        ));
        api.fail_next(DesignApiError::Contended);
        assert!(matches!(
            block_on(actions.discard(&thread_id(), &item())),
            Err(DiscardDraftError::Contended)
        ));
        api.fail_next(DesignApiError::InvalidFields(vec!["by".to_owned()]));
        assert!(matches!(
            block_on(actions.discard(&thread_id(), &item())),
            Err(DiscardDraftError::InvalidFields(_))
        ));
        api.fail_next(DesignApiError::Unreachable(fault()));
        assert!(matches!(
            block_on(actions.discard(&thread_id(), &item())),
            Err(DiscardDraftError::ServerUnreachable(_))
        ));
        api.fail_next(DesignApiError::BoardUnavailable);
        assert!(matches!(
            block_on(actions.discard(&thread_id(), &item())),
            Err(DiscardDraftError::BoardUnavailable)
        ));
        api.fail_next(DesignApiError::BadResponse(fault()));
        assert!(matches!(
            block_on(actions.discard(&thread_id(), &item())),
            Err(DiscardDraftError::ServerMisbehaved(Some(_)))
        ));
        for error in [
            DesignApiError::DecisionNotFound,
            DesignApiError::UnknownDecision(decision_id()),
            DesignApiError::NothingToSend,
            DesignApiError::NameTaken(item()),
            DesignApiError::UnknownNeed(item()),
            DesignApiError::QuestionNotFound,
            DesignApiError::NotFromAThread,
            DesignApiError::AlreadyAnswered { by: ana() },
            DesignApiError::QuestionWithdrawn { by: ana() },
        ] {
            api.fail_next(error);
            assert!(matches!(
                block_on(actions.discard(&thread_id(), &item())),
                Err(DiscardDraftError::ServerMisbehaved(None))
            ));
        }
    }

    #[test]
    fn send_drafts_failures_are_named_for_the_person() {
        let api = FakeDesignApi::default();
        let actions = DesignActions { api: &api };
        api.fail_next(DesignApiError::ThreadNotFound);
        assert!(matches!(
            block_on(actions.send(&thread_id(), &ana())),
            Err(SendDraftsError::NotFound)
        ));
        api.fail_next(DesignApiError::ThreadClosed { by: ana() });
        assert!(matches!(
            block_on(actions.send(&thread_id(), &ana())),
            Err(SendDraftsError::Closed { .. })
        ));
        api.fail_next(DesignApiError::NothingToSend);
        assert!(matches!(
            block_on(actions.send(&thread_id(), &ana())),
            Err(SendDraftsError::NothingToSend)
        ));
        api.fail_next(DesignApiError::NameTaken(item()));
        assert!(matches!(
            block_on(actions.send(&thread_id(), &ana())),
            Err(SendDraftsError::NameTaken(_))
        ));
        api.fail_next(DesignApiError::UnknownNeed(item()));
        assert!(matches!(
            block_on(actions.send(&thread_id(), &ana())),
            Err(SendDraftsError::UnknownNeed(_))
        ));
        api.fail_next(DesignApiError::NoChecks {
            item: item(),
            repo: "ninox".parse().unwrap(),
        });
        assert!(matches!(
            block_on(actions.send(&thread_id(), &ana())),
            Err(SendDraftsError::NoChecks { item: named, repo }) if named == item() && repo.as_str() == "ninox"
        ));
        api.fail_next(DesignApiError::NoRepo(item()));
        assert!(matches!(
            block_on(actions.send(&thread_id(), &ana())),
            Err(SendDraftsError::NoRepo(named)) if named == item()
        ));
        api.fail_next(DesignApiError::Contended);
        assert!(matches!(
            block_on(actions.send(&thread_id(), &ana())),
            Err(SendDraftsError::Contended)
        ));
        api.fail_next(DesignApiError::InvalidFields(vec!["by".to_owned()]));
        assert!(matches!(
            block_on(actions.send(&thread_id(), &ana())),
            Err(SendDraftsError::InvalidFields(_))
        ));
        api.fail_next(DesignApiError::Unreachable(fault()));
        assert!(matches!(
            block_on(actions.send(&thread_id(), &ana())),
            Err(SendDraftsError::ServerUnreachable(_))
        ));
        api.fail_next(DesignApiError::BoardUnavailable);
        assert!(matches!(
            block_on(actions.send(&thread_id(), &ana())),
            Err(SendDraftsError::BoardUnavailable)
        ));
        api.fail_next(DesignApiError::BadResponse(fault()));
        assert!(matches!(
            block_on(actions.send(&thread_id(), &ana())),
            Err(SendDraftsError::ServerMisbehaved(Some(_)))
        ));
        for error in [
            DesignApiError::DecisionNotFound,
            DesignApiError::UnknownDecision(decision_id()),
            DesignApiError::DraftSent(item()),
            DesignApiError::DraftNotFound(item()),
            DesignApiError::QuestionNotFound,
            DesignApiError::NotFromAThread,
            DesignApiError::AlreadyAnswered { by: ana() },
            DesignApiError::QuestionWithdrawn { by: ana() },
        ] {
            api.fail_next(error);
            assert!(matches!(
                block_on(actions.send(&thread_id(), &ana())),
                Err(SendDraftsError::ServerMisbehaved(None))
            ));
        }
    }

    #[test]
    fn decide_question_failures_are_named_for_the_person() {
        let api = FakeDesignApi::default();
        let actions = DesignActions { api: &api };
        api.fail_next(DesignApiError::QuestionNotFound);
        assert!(matches!(
            block_on(actions.decide_question(&question_id(), &ana(), &answer(), &ruling())),
            Err(DecideQuestionError::NotFound)
        ));
        api.fail_next(DesignApiError::NotFromAThread);
        assert!(matches!(
            block_on(actions.decide_question(&question_id(), &ana(), &answer(), &ruling())),
            Err(DecideQuestionError::NotFromAThread)
        ));
        api.fail_next(DesignApiError::AlreadyAnswered { by: ana() });
        assert!(matches!(
            block_on(actions.decide_question(&question_id(), &ana(), &answer(), &ruling())),
            Err(DecideQuestionError::AlreadyAnswered { .. })
        ));
        api.fail_next(DesignApiError::QuestionWithdrawn { by: ana() });
        assert!(matches!(
            block_on(actions.decide_question(&question_id(), &ana(), &answer(), &ruling())),
            Err(DecideQuestionError::Withdrawn { .. })
        ));
        api.fail_next(DesignApiError::ThreadClosed { by: ana() });
        assert!(matches!(
            block_on(actions.decide_question(&question_id(), &ana(), &answer(), &ruling())),
            Err(DecideQuestionError::Closed { .. })
        ));
        api.fail_next(DesignApiError::Contended);
        assert!(matches!(
            block_on(actions.decide_question(&question_id(), &ana(), &answer(), &ruling())),
            Err(DecideQuestionError::Contended)
        ));
        api.fail_next(DesignApiError::InvalidFields(vec!["by".to_owned()]));
        assert!(matches!(
            block_on(actions.decide_question(&question_id(), &ana(), &answer(), &ruling())),
            Err(DecideQuestionError::InvalidFields(_))
        ));
        api.fail_next(DesignApiError::Unreachable(fault()));
        assert!(matches!(
            block_on(actions.decide_question(&question_id(), &ana(), &answer(), &ruling())),
            Err(DecideQuestionError::ServerUnreachable(_))
        ));
        api.fail_next(DesignApiError::BoardUnavailable);
        assert!(matches!(
            block_on(actions.decide_question(&question_id(), &ana(), &answer(), &ruling())),
            Err(DecideQuestionError::BoardUnavailable)
        ));
        api.fail_next(DesignApiError::BadResponse(fault()));
        assert!(matches!(
            block_on(actions.decide_question(&question_id(), &ana(), &answer(), &ruling())),
            Err(DecideQuestionError::ServerMisbehaved(Some(_)))
        ));
        for error in [
            DesignApiError::ThreadNotFound,
            DesignApiError::DecisionNotFound,
            DesignApiError::UnknownDecision(decision_id()),
            DesignApiError::DraftSent(item()),
            DesignApiError::DraftNotFound(item()),
            DesignApiError::NothingToSend,
            DesignApiError::NameTaken(item()),
            DesignApiError::UnknownNeed(item()),
        ] {
            api.fail_next(error);
            assert!(matches!(
                block_on(actions.decide_question(&question_id(), &ana(), &answer(), &ruling())),
                Err(DecideQuestionError::ServerMisbehaved(None))
            ));
        }
    }
}
