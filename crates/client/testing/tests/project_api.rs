#[cfg(test)]
mod project_api {
    use std::time::Duration;

    use futures_executor::block_on;
    use plumage_client_app::{Assignee, ProjectApi, ProjectApiError, Proposing};
    use plumage_client_testing::{FakeClock, FakeProjectApi};
    use std::collections::BTreeSet;

    use plumage_kernel::{
        DraftItem, ItemName, Outcome, PlumeName, Project, ProjectId, Prose, RepoName, Ruling,
        Title, UnixMillis, Work, WorkId, WorkState,
    };

    #[test]
    fn a_suspended_project_keeps_who_suspended_it_until_it_is_taken_up_again() {
        let clock = FakeClock::at(UnixMillis::new(5));
        let api = FakeProjectApi::new(&clock, LEASE);
        let (finch, ana) = (
            block_on(api.start_project(&Title::parse("Finch").unwrap())),
            plume("ana"),
        );
        let finch = finch.unwrap().id;
        let first = block_on(api.suspend_project(&finch, &ana, false)).unwrap();
        assert!(first.began);
        let again = block_on(api.suspend_project(&finch, &plume("kit"), true)).unwrap();
        assert!(!again.began && again.suspension.ends_sessions);
        assert_eq!(again.suspension.by, ana);
        let ended = block_on(api.unsuspend_project(&finch, &ana)).unwrap();
        assert_eq!(ended, Some(again.suspension));
        assert_eq!(block_on(api.unsuspend_project(&finch, &ana)).unwrap(), None);
        assert!(matches!(
            block_on(api.suspend_project(&project(), &ana, false)),
            Err(ProjectApiError::UnknownProject)
        ));
    }

    const LEASE: Duration = Duration::from_mins(5);

    fn project() -> ProjectId {
        ProjectId::parse("plumage").unwrap()
    }

    fn work(raw: &str) -> WorkId {
        WorkId::parse(raw).unwrap()
    }

    fn plume(raw: &str) -> PlumeName {
        PlumeName::parse(raw).unwrap()
    }

    fn designer(raw: &str) -> Assignee {
        Assignee {
            plume: plume(raw),
            repos: Vec::new(),
            tags: Vec::new(),
            craft: None,
        }
    }

    fn prose(raw: &str) -> Prose {
        Prose::parse(raw).unwrap()
    }

    fn open(raw: &str) -> Work {
        Work {
            id: work(raw),
            project: project(),
            label: Title::parse(raw).unwrap(),
            state: WorkState::Open,
            waiting: None,
            archived: false,
            awaited: None,
        }
    }

    fn served() -> (FakeClock, FakeProjectApi) {
        let clock = FakeClock::at(UnixMillis::new(1_000));
        let api = FakeProjectApi::new(&clock, LEASE)
            .with_project(Project {
                id: project(),
                title: Title::parse("Plumage").unwrap(),
                created_at: UnixMillis::new(0),
                suspended: None,
            })
            .with_work(open("alpha"))
            .with_work(open("beta"));
        (clock, api)
    }

    #[test]
    fn nothing_is_taken_while_nobody_waits() {
        let (_, api) = served();
        assert!(
            block_on(api.take_chat_reply(&designer("designer")))
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn the_work_that_waited_longest_is_taken_with_a_line_for_the_other() {
        let (clock, api) = served();
        block_on(api.say_in_project(
            &project(),
            Some(&work("beta")),
            &plume("sam"),
            &prose("first"),
            &[],
        ))
        .unwrap();
        clock.set(UnixMillis::new(2_000));
        block_on(api.say_in_project(
            &project(),
            Some(&work("alpha")),
            &plume("sam"),
            &prose("second"),
            &[],
        ))
        .unwrap();
        let brief = block_on(api.take_chat_reply(&designer("designer")))
            .unwrap()
            .unwrap();
        assert_eq!(brief.work.id, work("beta"));
        assert_eq!(brief.messages.len(), 1);
        assert_eq!(brief.others.len(), 1);
        assert_eq!(brief.others[0].id, work("alpha"));
    }

    #[test]
    fn another_designer_takes_the_other_work_while_the_lease_runs_and_this_one_after() {
        let (clock, api) = served();
        block_on(api.say_in_project(
            &project(),
            Some(&work("alpha")),
            &plume("sam"),
            &prose("hi"),
            &[],
        ))
        .unwrap();
        block_on(api.take_chat_reply(&designer("one")))
            .unwrap()
            .unwrap();
        assert!(
            block_on(api.take_chat_reply(&designer("two")))
                .unwrap()
                .is_none()
        );
        clock.set(UnixMillis::new(1_000).plus(LEASE));
        let taken = block_on(api.take_chat_reply(&designer("two")))
            .unwrap()
            .unwrap();
        assert_eq!(taken.work.id, work("alpha"));
    }

    #[test]
    fn keeping_renews_the_lease_and_letting_go_frees_the_work() {
        let (clock, api) = served();
        block_on(api.say_in_project(
            &project(),
            Some(&work("alpha")),
            &plume("sam"),
            &prose("hi"),
            &[],
        ))
        .unwrap();
        block_on(api.take_chat_reply(&designer("one")))
            .unwrap()
            .unwrap();
        clock.set(UnixMillis::new(1_000).plus(LEASE / 2));
        block_on(api.keep_chat_reply(&project(), &work("alpha"), &plume("one"), false)).unwrap();
        let until = api
            .work(&project(), &work("alpha"))
            .and_then(|found| found.awaited)
            .and_then(|awaited| awaited.hold)
            .map(|hold| hold.until);
        assert_eq!(
            until,
            Some(UnixMillis::new(1_000).plus(LEASE / 2).plus(LEASE))
        );
        block_on(api.keep_chat_reply(&project(), &work("alpha"), &plume("one"), true)).unwrap();
        let taken = block_on(api.take_chat_reply(&designer("two")))
            .unwrap()
            .unwrap();
        assert_eq!(taken.work.id, work("alpha"));
    }

    #[test]
    fn answering_files_the_message_and_clears_the_wait() {
        let (clock, api) = served();
        block_on(api.say_in_project(
            &project(),
            Some(&work("alpha")),
            &plume("sam"),
            &prose("hi"),
            &[],
        ))
        .unwrap();
        block_on(api.take_chat_reply(&designer("one")))
            .unwrap()
            .unwrap();
        clock.set(UnixMillis::new(3_000));
        let message = block_on(api.answer_chat_reply(
            &project(),
            &work("alpha"),
            &plume("one"),
            &prose("hello"),
            None,
            &Proposing::default(),
        ))
        .unwrap();
        assert_eq!(message.by, plume("one"));
        assert_eq!(api.work(&project(), &work("alpha")).unwrap().awaited, None);
        assert!(
            block_on(api.take_chat_reply(&designer("one")))
                .unwrap()
                .is_none()
        );
        let view = block_on(api.read_project(&project(), Some(&work("alpha")), false)).unwrap();
        assert_eq!(view.messages.len(), 2);
    }

    #[test]
    fn a_settling_answer_keeps_what_the_builder_was_told_unless_settling_is_refused() {
        let (_clock, api) = served();
        let settling = plumage_kernel::Settling {
            item: plumage_kernel::ItemName::parse("idle-tickets").unwrap(),
            decided: plumage_kernel::Line::parse("Both kinds give a reason").unwrap(),
            told: prose("Both give a reason, because one sat silent for days."),
            lines: Vec::new(),
        };
        let answered = |text: &str| {
            block_on(api.say_in_project(
                &project(),
                Some(&work("alpha")),
                &plume("sam"),
                &prose("Both."),
                &[],
            ))
            .unwrap();
            block_on(api.take_chat_reply(&designer("one")))
                .unwrap()
                .unwrap();
            block_on(api.answer_chat_reply(
                &project(),
                &work("alpha"),
                &plume("one"),
                &prose(text),
                None,
                &Proposing {
                    settling: Some(settling.clone()),
                    ..Proposing::default()
                },
            ))
        };

        let kept = answered("wren is carrying on.").unwrap();
        assert_eq!(
            kept.told.map(|told| told.decided),
            Some(settling.decided.clone())
        );
        api.refuse_settling("a person did not write last");
        assert!(matches!(
            answered("Again."),
            Err(ProjectApiError::NotSettled(why)) if why == "a person did not write last"
        ));
        assert_eq!(api.settled().len(), 1);
    }

    #[test]
    fn keeping_or_answering_without_the_hold_is_refused() {
        let (_, api) = served();
        block_on(api.say_in_project(
            &project(),
            Some(&work("alpha")),
            &plume("sam"),
            &prose("hi"),
            &[],
        ))
        .unwrap();
        let kept = block_on(api.keep_chat_reply(&project(), &work("alpha"), &plume("one"), false));
        assert!(matches!(kept, Err(ProjectApiError::NotHeld { by: None })));
        block_on(api.take_chat_reply(&designer("one")))
            .unwrap()
            .unwrap();
        let answered = block_on(api.answer_chat_reply(
            &project(),
            &work("alpha"),
            &plume("two"),
            &prose("no"),
            None,
            &Proposing::default(),
        ));
        match answered {
            Err(ProjectApiError::NotHeld { by }) => assert_eq!(by, Some(plume("one"))),
            other => panic!("expected NotHeld, got {other:?}"),
        }
    }

    #[test]
    fn a_brief_is_read_without_taking_and_unknowns_are_named() {
        let (_, api) = served();
        block_on(api.say_in_project(
            &project(),
            Some(&work("alpha")),
            &plume("sam"),
            &prose("hi"),
            &[],
        ))
        .unwrap();
        let brief = block_on(api.read_work_brief(&project(), &work("alpha"))).unwrap();
        assert_eq!(brief.work.id, work("alpha"));
        assert!(
            block_on(api.take_chat_reply(&designer("one")))
                .unwrap()
                .is_some()
        );
        let unknown_work = block_on(api.read_work_brief(&project(), &work("gamma")));
        assert!(matches!(unknown_work, Err(ProjectApiError::UnknownWork)));
        let other = ProjectId::parse("elsewhere").unwrap();
        let unknown_project = block_on(api.read_work_brief(&other, &work("alpha")));
        assert!(matches!(
            unknown_project,
            Err(ProjectApiError::UnknownProject)
        ));
    }

    fn proposing(repo: Option<&str>) -> Proposing {
        Proposing {
            ruling: Some(Ruling {
                decided: "Plant in May.".parse().unwrap(),
                why: prose("Frost."),
                considered: Vec::new(),
            }),
            drafts: vec![DraftItem {
                name: ItemName::parse("plant").unwrap(),
                title: Title::parse("Plant").unwrap(),
                decision: "alpha-d0".parse().unwrap(),
                tags: BTreeSet::new(),
                outcome: Outcome::parse("Planted.").unwrap(),
                why: None,
                repo: repo.map(|raw| RepoName::parse(raw).unwrap()),
                checks: Vec::new(),
                paths: Vec::new(),
                out_of_scope: Vec::new(),
                judge: Vec::new(),
                reads: BTreeSet::new(),
                needs: BTreeSet::new(),
                issues: BTreeSet::new(),
                priority: false,
            }],
            settling: None,
        }
    }

    fn held_and_answered(
        api: &FakeProjectApi,
        proposing: &Proposing,
    ) -> Result<(), ProjectApiError> {
        block_on(api.say_in_project(
            &project(),
            Some(&work("alpha")),
            &plume("sam"),
            &prose("hi"),
            &[],
        ))
        .unwrap();
        block_on(api.take_chat_reply(&designer("one")))
            .unwrap()
            .unwrap();
        block_on(api.answer_chat_reply(
            &project(),
            &work("alpha"),
            &plume("one"),
            &prose("ok"),
            None,
            proposing,
        ))
        .map(|_| ())
    }

    #[test]
    fn a_proposal_is_accepted_once_and_discarded_never_after() {
        let (_, api) = served();
        held_and_answered(&api, &proposing(Some("garden"))).unwrap();
        let view = block_on(api.read_project(&project(), Some(&work("alpha")), false)).unwrap();
        let proposal = view.ideas[0].proposals[0].clone();
        assert_eq!(proposal.drafts[0].decision.to_string(), "alpha-d1");
        let accepted =
            block_on(api.accept_chat_proposal(&project(), &proposal.id, &plume("sam"))).unwrap();
        assert_eq!(accepted.items, vec![ItemName::parse("plant").unwrap()]);
        let again =
            block_on(api.accept_chat_proposal(&project(), &proposal.id, &plume("sam"))).unwrap();
        assert_eq!(again.items.len(), 0);
        let discarded =
            block_on(api.discard_chat_proposal(&project(), &proposal.id, &plume("sam")));
        assert!(matches!(
            discarded,
            Err(ProjectApiError::ProposalHandled { accepted: true, .. })
        ));
    }

    #[test]
    fn a_discarded_proposal_cannot_be_accepted_and_unknowns_are_named() {
        let (_, api) = served();
        held_and_answered(&api, &proposing(Some("garden"))).unwrap();
        let view = block_on(api.read_project(&project(), Some(&work("alpha")), false)).unwrap();
        let id = view.ideas[0].proposals[0].id.clone();
        block_on(api.discard_chat_proposal(&project(), &id, &plume("sam"))).unwrap();
        let accepted = block_on(api.accept_chat_proposal(&project(), &id, &plume("sam")));
        assert!(matches!(
            accepted,
            Err(ProjectApiError::ProposalHandled {
                accepted: false,
                ..
            })
        ));
        let missing = "alpha-p9".parse().unwrap();
        let none = block_on(api.accept_chat_proposal(&project(), &missing, &plume("sam")));
        assert!(matches!(none, Err(ProjectApiError::ProposalNotFound)));
        let elsewhere = "gamma-p1".parse().unwrap();
        let unknown = block_on(api.accept_chat_proposal(&project(), &elsewhere, &plume("sam")));
        assert!(matches!(unknown, Err(ProjectApiError::UnknownWork)));
    }

    #[test]
    fn a_draft_without_a_repo_or_a_known_decision_is_refused() {
        let (_, api) = served();
        let no_repo = held_and_answered(&api, &proposing(None));
        assert!(matches!(no_repo, Err(ProjectApiError::ProposalRefused(_))));
        let mut unknown = proposing(Some("garden"));
        unknown.ruling = None;
        let refused = held_and_answered(&api, &unknown);
        assert!(matches!(refused, Err(ProjectApiError::ProposalRefused(_))));
        let mut twice = proposing(Some("garden"));
        twice.drafts.push(twice.drafts[0].clone());
        let refused = held_and_answered(&api, &twice);
        assert!(matches!(refused, Err(ProjectApiError::ProposalRefused(_))));
    }

    #[test]
    fn saying_it_was_built_differently_again_gives_back_the_note_already_kept() {
        use plumage_kernel::{Line, QuestionId, Settlement, SpecCause};
        let (_, api) = served();
        let item = ItemName::parse("alpha-build").unwrap();
        let line = block_on(api.write_spec_line(
            &project(),
            &work("alpha"),
            &plume("aerie"),
            &Line::parse("Tokens live a day").unwrap(),
            &SpecCause::FailedCheck(item.clone()),
        ))
        .unwrap();
        let settled = Settlement::Asked(QuestionId::of(&item, 1));
        let say = |how: &str| {
            block_on(api.report_built_differently(
                &project(),
                &item,
                &plume("tawny"),
                &line.id,
                &Line::parse(how).unwrap(),
                &settled,
            ))
            .unwrap()
        };
        let first = say("Tokens live an hour");
        let again = say("Tokens live a week");
        assert_eq!(again, first);
        let kept = block_on(api.read_spec(&project(), &work("alpha"))).unwrap();
        assert_eq!(kept.built_differently, vec![first]);
    }

    #[test]
    fn features_waits_are_kept_read_and_taken_away_and_a_loop_is_refused() {
        use plumage_kernel::{WorkRef, WorkWait};
        let (_, api) = served();
        let feature = |raw: &str| WorkRef::new(&project(), &work(raw));
        let wait = |work: &str, needs: &str| WorkWait {
            work: feature(work),
            needs: feature(needs),
        };
        block_on(api.add_work_wait(&wait("alpha", "beta"))).unwrap();
        block_on(api.add_work_wait(&wait("alpha", "beta"))).unwrap();

        let alpha = block_on(api.read_work_waits(&feature("alpha"))).unwrap();
        assert_eq!(alpha.needs.len(), 1);
        assert_eq!(alpha.needs[0].work, feature("beta"));
        assert_eq!(alpha.needed_by.len(), 0);
        let beta = block_on(api.read_work_waits(&feature("beta"))).unwrap();
        assert_eq!(beta.needed_by[0].work, feature("alpha"));

        let refused = block_on(api.add_work_wait(&wait("beta", "alpha")));
        assert!(
            matches!(refused, Err(ProjectApiError::WorkWaitLoop(_))),
            "{refused:?}"
        );
        let joined = block_on(api.join_work(&project(), &work("beta"), &work("alpha")));
        assert!(joined.is_ok(), "{joined:?}");
        let unknown = block_on(api.read_work_waits(&feature("beta")));
        assert!(matches!(unknown, Err(ProjectApiError::UnknownWork)));
    }

    #[test]
    fn joining_features_that_wait_through_another_is_refused_and_a_missing_link_cannot_be_taken_away()
     {
        use plumage_kernel::{WorkRef, WorkWait};
        let (_, api) = served();
        let api = api.with_work(open("gamma"));
        let wait = |work: &str, needs: &str| WorkWait {
            work: WorkRef::new(&project(), &self::work(work)),
            needs: WorkRef::new(&project(), &self::work(needs)),
        };
        block_on(api.add_work_wait(&wait("alpha", "gamma"))).unwrap();
        block_on(api.add_work_wait(&wait("gamma", "beta"))).unwrap();

        let refused = block_on(api.join_work(&project(), &work("beta"), &work("alpha")));
        assert!(
            matches!(refused, Err(ProjectApiError::WorkWaitLoop(_))),
            "{refused:?}"
        );
        let missing = block_on(api.remove_work_wait(&wait("beta", "alpha")));
        assert!(matches!(missing, Err(ProjectApiError::InvalidFields(_))));
        block_on(api.remove_work_wait(&wait("gamma", "beta"))).unwrap();
        block_on(api.join_work(&project(), &work("beta"), &work("alpha"))).unwrap();
    }
}
