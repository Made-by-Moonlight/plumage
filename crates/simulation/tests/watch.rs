#[cfg(test)]
mod watch {
    use std::net::SocketAddr;
    use std::time::Duration;

    use plumage_backend_domain::{ClaimLimits, DefaultChecks, Lease, PauseLimit};
    use plumage_backend_testing::{FixedClock, InMemoryItemStore};
    use plumage_client_api::GrpcBoardApi;
    use plumage_client_app::{BoardApi, BoardChanges, Draft};
    use plumage_client_domain::{Brief, Links};
    use plumage_kernel::{Outcome, Title, UnixMillis};
    use tokio::runtime::Runtime;
    use tokio::time::timeout;
    use tonic::transport::server::TcpIncoming;

    const PATIENCE: Duration = Duration::from_secs(20);

    struct Server(Option<Runtime>);

    impl Server {
        fn stop(mut self) {
            self.0.take().unwrap().shutdown_background();
        }
    }

    impl Drop for Server {
        fn drop(&mut self) {
            if let Some(runtime) = self.0.take() {
                runtime.shutdown_background();
            }
        }
    }

    fn start(address: SocketAddr) -> (Server, SocketAddr) {
        let server = Runtime::new().unwrap();
        let incoming = {
            let _inside = server.enter();
            TcpIncoming::bind(address).unwrap()
        };
        let bound = incoming.local_addr().unwrap();
        server.spawn(async move {
            plumage_server::serve(
                incoming,
                InMemoryItemStore::new(),
                FixedClock::at(UnixMillis::new(1_000_000)),
                plumage_server::UnconfiguredTracker,
                ClaimLimits {
                    lease: Lease {
                        ttl: Duration::from_secs(60),
                    },
                    pause: PauseLimit::default(),
                },
                DefaultChecks::default(),
            )
            .await
            .unwrap();
        });
        (Server(Some(server)), bound)
    }

    fn draft(name: &str) -> Draft {
        Draft {
            name: name.parse().unwrap(),
            title: Title::parse("Something to do").unwrap(),
            verifies: None,
            tags: Vec::new(),
            brief: Brief {
                outcome: Some(Outcome::parse("It is done.").unwrap()),
                ..Brief::default()
            },
            links: Links::default(),
            level: plumage_kernel::ItemLevel::Standard,
        }
    }

    async fn heard(changes: &mut impl BoardChanges) -> bool {
        timeout(PATIENCE, changes.next()).await.unwrap().is_ok()
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_change_is_heard_without_asking() {
        let (_server, bound) = start("127.0.0.1:0".parse().unwrap());
        let api = GrpcBoardApi::new(&format!("http://{bound}")).unwrap();
        let mut changes = api.watch();
        assert!(heard(&mut changes).await);

        let quiet = timeout(Duration::from_millis(300), changes.next()).await;
        assert!(quiet.is_err());

        api.add(&draft("first-thing")).await.unwrap();
        assert!(heard(&mut changes).await);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn reading_the_board_is_not_a_change() {
        let (_server, bound) = start("127.0.0.1:0".parse().unwrap());
        let api = GrpcBoardApi::new(&format!("http://{bound}")).unwrap();
        let mut changes = api.watch();
        assert!(heard(&mut changes).await);

        api.snapshot().await.unwrap();

        let quiet = timeout(Duration::from_millis(300), changes.next()).await;
        assert!(quiet.is_err());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn the_stream_is_picked_up_again_after_the_server_restarts() {
        let (server, bound) = start("127.0.0.1:0".parse().unwrap());
        let api = GrpcBoardApi::new(&format!("http://{bound}")).unwrap();
        let mut changes = api.watch();
        assert!(heard(&mut changes).await);

        server.stop();
        assert!(!heard(&mut changes).await);

        let (_restarted, _) = start(bound);
        let mut attempts = 0;
        while !heard(&mut changes).await {
            attempts += 1;
            assert!(attempts < 20);
        }
        api.add(&draft("after-restart")).await.unwrap();
        assert!(heard(&mut changes).await);
    }
}
