#[cfg(test)]
mod project_api {
    use std::time::Duration;

    use futures_executor::block_on;
    use plumage_client_app::{ProjectApi, ProjectApiError, Proposing};
    use plumage_client_testing::{FakeClock, FakeProjectApi};
    use plumage_kernel::{
        PlumeName, Project, ProjectId, Prose, Title, UnixMillis, Work, WorkId, WorkState,
    };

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
            })
            .with_work(open("alpha"))
            .with_work(open("beta"));
        (clock, api)
    }

    #[test]
    fn nothing_is_taken_while_nobody_waits() {
        let (_, api) = served();
        assert!(
            block_on(api.take_chat_reply(&plume("designer")))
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
        ))
        .unwrap();
        clock.set(UnixMillis::new(2_000));
        block_on(api.say_in_project(
            &project(),
            Some(&work("alpha")),
            &plume("sam"),
            &prose("second"),
        ))
        .unwrap();
        let brief = block_on(api.take_chat_reply(&plume("designer")))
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
        ))
        .unwrap();
        block_on(api.take_chat_reply(&plume("one")))
            .unwrap()
            .unwrap();
        assert!(
            block_on(api.take_chat_reply(&plume("two")))
                .unwrap()
                .is_none()
        );
        clock.set(UnixMillis::new(1_000).plus(LEASE));
        let taken = block_on(api.take_chat_reply(&plume("two")))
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
        ))
        .unwrap();
        block_on(api.take_chat_reply(&plume("one")))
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
        let taken = block_on(api.take_chat_reply(&plume("two")))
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
        ))
        .unwrap();
        block_on(api.take_chat_reply(&plume("one")))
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
            block_on(api.take_chat_reply(&plume("one")))
                .unwrap()
                .is_none()
        );
        let view = block_on(api.read_project(&project(), Some(&work("alpha")), false)).unwrap();
        assert_eq!(view.messages.len(), 2);
    }

    #[test]
    fn keeping_or_answering_without_the_hold_is_refused() {
        let (_, api) = served();
        block_on(api.say_in_project(
            &project(),
            Some(&work("alpha")),
            &plume("sam"),
            &prose("hi"),
        ))
        .unwrap();
        let kept = block_on(api.keep_chat_reply(&project(), &work("alpha"), &plume("one"), false));
        assert!(matches!(kept, Err(ProjectApiError::NotHeld { by: None })));
        block_on(api.take_chat_reply(&plume("one")))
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
        ))
        .unwrap();
        let brief = block_on(api.read_work_brief(&project(), &work("alpha"))).unwrap();
        assert_eq!(brief.work.id, work("alpha"));
        assert!(
            block_on(api.take_chat_reply(&plume("one")))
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
}
