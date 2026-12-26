#[cfg(test)]
mod project {
    use std::time::Duration;

    use std::collections::BTreeSet;

    use plumage_backend_app::{
        AddItem, ChatStore, ClaimItem, NewItem, ReportChecks, Submission, SubmitItem,
    };
    use plumage_backend_domain::{
        Brief, CheckRuns, ClaimLimits, DefaultChecks, Lease, Links, PauseLimit, Task,
    };
    use plumage_backend_testing::{FixedClock, InMemoryItemStore};
    use plumage_client_api::GrpcBoardApi;
    use plumage_client_app::{Archival, ProjectApi, ProjectApiError};
    use plumage_kernel::{
        ChatImage, CommitId, ItemLevel, ItemName, Outcome, PlumeName, Project, ProjectId, Prose,
        RepoName, Title, UnixMillis, Work, WorkId, WorkState,
    };
    use tonic::transport::server::TcpIncoming;

    fn project() -> ProjectId {
        ProjectId::parse("plumage").unwrap()
    }

    fn work(raw: &str) -> WorkId {
        WorkId::parse(raw).unwrap()
    }

    fn wren() -> PlumeName {
        PlumeName::parse("wren").unwrap()
    }

    async fn merged(store: &InMemoryItemStore) {
        let clock = FixedClock::at(UnixMillis::new(5));
        let item = ItemName::parse("project-chat").unwrap();
        let commit = CommitId::parse(&"a".repeat(40)).unwrap();
        AddItem {
            store,
            clock: &clock,
            default_checks: &DefaultChecks::default(),
        }
        .run(NewItem {
            name: item.clone(),
            title: Title::parse("Project chat").unwrap(),
            task: Task::Work,
            level: ItemLevel::Standard,
            tags: BTreeSet::new(),
            brief: Brief {
                outcome: Some(Outcome::parse("It works.").unwrap()),
                repo: Some(RepoName::parse("made-by-moonlight/plumage").unwrap()),
                ..Brief::default()
            },
            links: Links::default(),
        })
        .await
        .unwrap();
        ClaimItem {
            store,
            clock: &clock,
            lease: Lease {
                ttl: Duration::from_secs(60),
            },
        }
        .run(&item, &wren())
        .await
        .unwrap();
        let submission = Submission {
            summary: prose("Done."),
            final_commit: Some(commit.clone()),
            verdict: None,
        };
        SubmitItem {
            store,
            clock: &clock,
        }
        .run(&item, &wren(), &submission)
        .await
        .unwrap();
        ReportChecks {
            store,
            clock: &clock,
        }
        .run(&item, &wren(), Some(&commit), &CheckRuns::default(), None)
        .await
        .unwrap();
    }

    fn serve(store: InMemoryItemStore) -> GrpcBoardApi {
        let incoming = TcpIncoming::bind("127.0.0.1:0".parse().unwrap()).unwrap();
        let api = GrpcBoardApi::new(&format!("http://{}", incoming.local_addr().unwrap())).unwrap();
        tokio::spawn(plumage_server::serve(
            incoming,
            store,
            FixedClock::at(UnixMillis::new(1_000_000)),
            plumage_server::UnconfiguredTracker,
            ClaimLimits {
                lease: Lease {
                    ttl: Duration::from_secs(60),
                },
                pause: PauseLimit::default(),
            },
            DefaultChecks::default(),
        ));
        api
    }

    async fn served() -> GrpcBoardApi {
        let store = InMemoryItemStore::new();
        store
            .add_project(&Project {
                id: project(),
                title: Title::parse("Plumage").unwrap(),
                created_at: UnixMillis::new(1),
            })
            .await
            .unwrap();
        for (raw, state) in [("store", WorkState::Open), ("tui", WorkState::Done)] {
            store
                .add_work(&Work {
                    id: work(raw),
                    project: project(),
                    label: Title::parse(raw).unwrap(),
                    state,
                    waiting: None,
                    archived: false,
                    awaited: None,
                })
                .await
                .unwrap();
        }
        merged(&store).await;
        serve(store)
    }

    fn prose(raw: &str) -> Prose {
        Prose::parse(raw).unwrap()
    }

    #[tokio::test]
    async fn saying_files_a_message_that_reading_returns_whole_or_by_work() {
        let api = served().await;
        api.say_in_project(
            &project(),
            Some(&work("store")),
            &wren(),
            &prose("one"),
            &[],
        )
        .await
        .unwrap();
        let said = api
            .say_in_project(&project(), Some(&work("tui")), &wren(), &prose("two"), &[])
            .await
            .unwrap();
        assert_eq!(said.at, UnixMillis::new(1_000_000));

        let whole = api.read_project(&project(), None, false).await.unwrap();
        assert_eq!(whole.project.title.as_str(), "Plumage");
        assert_eq!(whole.open.len(), 1);
        assert_eq!(whole.open[0].work.id, work("store"));
        assert_eq!(whole.messages.len(), 2);

        let only = api
            .read_project(&project(), Some(&work("tui")), false)
            .await
            .unwrap();
        assert_eq!(only.messages.len(), 1);
        assert_eq!(only.messages[0].text.to_string(), "two");
    }

    #[tokio::test]
    async fn a_picture_said_with_a_message_is_read_back_whole() {
        let api = served().await;
        let picture = ChatImage::parse("mockup.png", b"\x89PNG\r\n\x1a\n pixels".to_vec()).unwrap();
        let said = api
            .say_in_project(
                &project(),
                Some(&work("store")),
                &wren(),
                &prose("like this?"),
                std::slice::from_ref(&picture),
            )
            .await
            .unwrap();
        assert_eq!(said.images, vec![picture.clone()]);

        let read = api.read_project(&project(), None, false).await.unwrap();
        assert_eq!(read.messages[0].images, vec![picture]);
    }

    #[tokio::test]
    async fn pictures_past_four_mebibytes_travel_whole() {
        let api = served().await;
        let mut bytes = b"\x89PNG\r\n\x1a\n".to_vec();
        bytes.resize(ChatImage::MAX_BYTES, 7);
        let pictures: Vec<ChatImage> = (0..2)
            .map(|n| ChatImage::parse(&format!("big{n}.png"), bytes.clone()).unwrap())
            .collect();
        api.say_in_project(
            &project(),
            Some(&work("store")),
            &wren(),
            &prose("big ones"),
            &pictures,
        )
        .await
        .unwrap();

        let read = api.read_project(&project(), None, false).await.unwrap();
        assert_eq!(read.messages[0].images, pictures);
    }

    #[tokio::test]
    async fn unknown_projects_and_work_are_named() {
        let api = served().await;
        let other = ProjectId::parse("other").unwrap();
        assert!(matches!(
            api.read_project(&other, None, false).await,
            Err(ProjectApiError::UnknownProject)
        ));
        assert!(matches!(
            api.read_project(&project(), Some(&work("nothing")), false)
                .await,
            Err(ProjectApiError::UnknownWork)
        ));
        assert!(matches!(
            api.say_in_project(
                &project(),
                Some(&work("nothing")),
                &wren(),
                &prose("x"),
                &[]
            )
            .await,
            Err(ProjectApiError::UnknownWork)
        ));
    }

    #[tokio::test]
    async fn removing_work_and_then_the_project_deletes_them() {
        let api = served().await;
        api.say_in_project(
            &project(),
            Some(&work("store")),
            &wren(),
            &prose("one"),
            &[],
        )
        .await
        .unwrap();
        api.remove_work(&project(), &work("store")).await.unwrap();
        let view = api.read_project(&project(), None, false).await.unwrap();
        assert_eq!(view.open.len(), 0);
        assert_eq!(view.messages.len(), 0);

        api.remove_project(&project()).await.unwrap();
        assert!(matches!(
            api.read_project(&project(), None, false).await,
            Err(ProjectApiError::UnknownProject)
        ));
    }

    #[tokio::test]
    async fn archiving_work_over_the_wire_hides_it_and_restoring_brings_it_back() {
        let api = served().await;
        api.say_in_project(
            &project(),
            Some(&work("store")),
            &wren(),
            &prose("one"),
            &[],
        )
        .await
        .unwrap();

        let archived = api.archive_work(&project(), &[work("store")], false).await;
        assert_eq!(archived.unwrap(), Archival::Done);
        let hidden = api.read_project(&project(), None, false).await.unwrap();
        assert_eq!(hidden.open.len(), 0);
        assert_eq!(hidden.messages.len(), 0);
        let asked = api.read_project(&project(), None, true).await.unwrap();
        assert_eq!(asked.open.len(), 1);
        assert!(asked.open[0].work.archived);
        assert_eq!(asked.messages.len(), 1);
        assert_eq!(
            api.list_projects(false).await.unwrap().projects[0]
                .open
                .len(),
            0
        );
        assert_eq!(
            api.list_projects(true).await.unwrap().projects[0]
                .open
                .len(),
            1
        );
        assert!(matches!(
            api.say_in_project(
                &project(),
                Some(&work("store")),
                &wren(),
                &prose("two"),
                &[]
            )
            .await,
            Err(ProjectApiError::UnknownWork)
        ));
        assert!(matches!(
            api.archive_work(&project(), &[work("nothing")], false)
                .await,
            Err(ProjectApiError::UnknownWork)
        ));

        api.restore_work(&project(), &[work("store")])
            .await
            .unwrap();
        let back = api.read_project(&project(), None, false).await.unwrap();
        assert_eq!(back.open.len(), 1);
        assert_eq!(back.messages.len(), 1);
        assert!(matches!(
            api.restore_work(&project(), &[work("nothing")]).await,
            Err(ProjectApiError::UnknownWork)
        ));
    }

    #[tokio::test]
    async fn starting_a_project_adds_it_to_the_list_with_its_open_work() {
        let api = served().await;
        let started = api
            .start_project(&Title::parse("Second Project").unwrap())
            .await
            .unwrap();
        assert_eq!(started.id, ProjectId::parse("second-project").unwrap());

        let listed = api.list_projects(false).await.unwrap();
        let ids: Vec<String> = listed
            .projects
            .iter()
            .map(|listed| listed.project.id.to_string())
            .collect();
        assert_eq!(ids, ["plumage", "second-project"]);
        assert_eq!(listed.projects[0].open.len(), 1);
        assert_eq!(listed.projects[1].open.len(), 0);
    }

    #[tokio::test]
    async fn removing_without_merged_work_is_refused_and_removes_nothing() {
        let store = InMemoryItemStore::new();
        store
            .add_project(&Project {
                id: project(),
                title: Title::parse("Plumage").unwrap(),
                created_at: UnixMillis::new(1),
            })
            .await
            .unwrap();
        let api = serve(store);
        assert!(matches!(
            api.remove_project(&project()).await,
            Err(ProjectApiError::BrainRefused)
        ));
        assert_eq!(api.list_projects(false).await.unwrap().projects.len(), 1);
    }
}
