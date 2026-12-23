#[cfg(test)]
mod project {
    use std::time::Duration;

    use plumage_backend_app::ChatStore;
    use plumage_backend_domain::{ClaimLimits, DefaultChecks, Lease, PauseLimit};
    use plumage_backend_testing::{FixedClock, InMemoryItemStore};
    use plumage_client_api::GrpcBoardApi;
    use plumage_client_app::{BrainAuthor, Keeping, ProjectApi, ProjectApiError};
    use plumage_kernel::{
        CommitId, ItemName, Line, PlumeName, Project, ProjectId, Prose, RepoName, Title,
        UnixMillis, Work, WorkId, WorkState,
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

    fn keeping() -> Keeping {
        Keeping {
            repo: RepoName::parse("made-by-moonlight/plumage").unwrap(),
            commit: CommitId::parse(&"a".repeat(40)).unwrap(),
            author: BrainAuthor {
                plume: wren(),
                item: ItemName::parse("project-chat-protocol").unwrap(),
                model: Line::parse("claude").unwrap(),
            },
        }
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
                })
                .await
                .unwrap();
        }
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

    fn prose(raw: &str) -> Prose {
        Prose::parse(raw).unwrap()
    }

    #[tokio::test]
    async fn saying_files_a_message_that_reading_returns_whole_or_by_work() {
        let api = served().await;
        api.say_in_project(&project(), &work("store"), &wren(), &prose("one"))
            .await
            .unwrap();
        let said = api
            .say_in_project(&project(), &work("tui"), &wren(), &prose("two"))
            .await
            .unwrap();
        assert_eq!(said.at, UnixMillis::new(1_000_000));

        let whole = api.read_project(&project(), None).await.unwrap();
        assert_eq!(whole.project.title.as_str(), "Plumage");
        assert_eq!(whole.open.len(), 1);
        assert_eq!(whole.open[0].work.id, work("store"));
        assert_eq!(whole.messages.len(), 2);

        let only = api
            .read_project(&project(), Some(&work("tui")))
            .await
            .unwrap();
        assert_eq!(only.messages.len(), 1);
        assert_eq!(only.messages[0].text.to_string(), "two");
    }

    #[tokio::test]
    async fn unknown_projects_and_work_are_named() {
        let api = served().await;
        let other = ProjectId::parse("other").unwrap();
        assert!(matches!(
            api.read_project(&other, None).await,
            Err(ProjectApiError::UnknownProject)
        ));
        assert!(matches!(
            api.read_project(&project(), Some(&work("nothing"))).await,
            Err(ProjectApiError::UnknownWork)
        ));
        assert!(matches!(
            api.say_in_project(&project(), &work("nothing"), &wren(), &prose("x"))
                .await,
            Err(ProjectApiError::UnknownWork)
        ));
    }

    #[tokio::test]
    async fn removing_work_and_then_the_project_deletes_them() {
        let api = served().await;
        api.say_in_project(&project(), &work("store"), &wren(), &prose("one"))
            .await
            .unwrap();
        api.remove_work(&project(), &work("store"), &keeping())
            .await
            .unwrap();
        let view = api.read_project(&project(), None).await.unwrap();
        assert_eq!(view.open.len(), 0);
        assert_eq!(view.messages.len(), 0);

        api.remove_project(&project(), &keeping()).await.unwrap();
        assert!(matches!(
            api.read_project(&project(), None).await,
            Err(ProjectApiError::UnknownProject)
        ));
    }
}
