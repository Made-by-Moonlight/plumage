#[cfg(test)]
mod reach {
    use std::future::{Future, ready};
    use std::time::Duration;

    use futures_executor::block_on;
    use plumage_client_app::{
        Clock, LookForMissedError, MissedRelease, NewestRelease, NewestReleaseError, Packages,
        PackagesError, REACH_GRACE, REACH_LOOK, Release, UpdateWatch, look_for_missed,
        missed_release,
    };
    use plumage_client_testing::{
        FakeBoardApi, FakeClock, FakePackages, FakeReleases, FakeRoostControl, FakeServices,
    };
    use plumage_kernel::UnixMillis;

    const PUBLISHED: i64 = 10_000_000;

    fn published() -> UnixMillis {
        UnixMillis::new(PUBLISHED)
    }

    fn after(duration: Duration) -> FakeClock {
        FakeClock::at(published().plus(duration))
    }

    fn packages_at(version: &str) -> (FakePackages, FakeServices) {
        let roost = FakeRoostControl::default();
        let board = FakeBoardApi::default();
        let services = FakeServices::running(&roost, &board);
        (FakePackages::at(version, &services), services)
    }

    fn releases_with(version: &str) -> FakeReleases {
        let releases = FakeReleases::default();
        releases.publish(version, published());
        releases
    }

    #[test]
    fn a_missed_release_is_said_once_per_version_and_gone_once_homebrew_has_it() {
        block_on(async {
            let (packages, _services) = packages_at("0.8.2");
            let releases = releases_with("0.9.0");
            let watch = UpdateWatch::default();

            let early = after(Duration::from_mins(29));
            let missed = look_for_missed(&packages, &releases, &early).await.unwrap();
            assert_eq!(missed, None);
            assert!(!watch.reached(missed));
            assert_eq!(watch.line(), None);

            let later = after(REACH_GRACE);
            let missed = look_for_missed(&packages, &releases, &later).await.unwrap();
            assert_eq!(
                missed,
                Some(MissedRelease {
                    version: "0.9.0".to_owned(),
                    homebrew: "0.8.2".to_owned(),
                })
            );
            assert!(watch.reached(missed.clone()), "the first look says it");
            assert_eq!(
                watch.line().as_deref(),
                Some("Plumage 0.9.0 is out, but Homebrew only has 0.8.2")
            );

            let again = look_for_missed(&packages, &releases, &after(REACH_GRACE * 2))
                .await
                .unwrap();
            assert!(
                !watch.reached(again),
                "a look that finds it again does not say it again"
            );
            assert!(watch.line().is_some(), "the menu keeps saying it");

            packages.offer("0.9.0");
            let caught_up = look_for_missed(&packages, &releases, &after(REACH_GRACE * 3))
                .await
                .unwrap();
            assert_eq!(caught_up, None);
            assert!(!watch.reached(caught_up));
            assert_eq!(watch.line(), None, "gone once Homebrew has the version");
        });
    }

    #[test]
    fn a_missed_release_is_said_again_for_a_later_version() {
        block_on(async {
            let (packages, _services) = packages_at("0.8.2");
            let releases = releases_with("0.9.0");
            let watch = UpdateWatch::default();
            let later = after(REACH_GRACE);
            let first = look_for_missed(&packages, &releases, &later).await.unwrap();
            assert!(watch.reached(first));

            packages.offer("0.9.0");
            let caught_up = look_for_missed(&packages, &releases, &later).await.unwrap();
            assert!(!watch.reached(caught_up));

            packages.offer("0.8.2");
            releases.publish("0.9.1", published());
            let next = look_for_missed(&packages, &releases, &later).await.unwrap();
            assert!(watch.reached(next), "a new version missed is said");
        });
    }

    #[test]
    fn not_reaching_github_is_not_a_missed_release() {
        block_on(async {
            let (packages, _services) = packages_at("0.8.2");
            let releases = releases_with("0.9.0");
            releases.unreachable();
            let watch = UpdateWatch::default();

            let found = look_for_missed(&packages, &releases, &after(REACH_GRACE * 2)).await;
            assert!(matches!(
                found,
                Err(LookForMissedError::Newest(NewestReleaseError::Unavailable(
                    _
                )))
            ));
            assert!(!watch.reached(None));
            assert_eq!(watch.line(), None);
        });
    }

    #[test]
    fn no_release_on_github_is_not_a_missed_release() {
        block_on(async {
            let (packages, _services) = packages_at("0.8.2");
            let releases = FakeReleases::default();
            let found = look_for_missed(&packages, &releases, &after(REACH_GRACE * 2)).await;
            assert_eq!(found.unwrap(), None);
        });
    }

    #[test]
    fn homebrew_failing_to_say_its_version_is_not_a_missed_release() {
        block_on(async {
            struct Refusing;

            impl Packages for Refusing {
                type Before = ();

                fn newer(
                    &self,
                ) -> impl Future<Output = Result<Option<Release>, PackagesError>> + Send
                {
                    ready(Ok(None))
                }

                fn offered(
                    &self,
                ) -> impl Future<Output = Result<Option<String>, PackagesError>> + Send
                {
                    ready(Err(PackagesError::Refused("brew update failed".to_owned())))
                }

                fn before(&self) -> impl Future<Output = Result<(), PackagesError>> + Send {
                    ready(Ok(()))
                }

                fn install(
                    &self,
                    _release: &Release,
                ) -> impl Future<Output = Result<(), PackagesError>> + Send {
                    ready(Ok(()))
                }

                fn clean_up(
                    &self,
                    _before: &(),
                ) -> impl Future<Output = Result<(), PackagesError>> + Send {
                    ready(Ok(()))
                }

                fn roll_back(
                    &self,
                    _before: &(),
                ) -> impl Future<Output = Result<(), PackagesError>> + Send {
                    ready(Ok(()))
                }
            }

            let releases = releases_with("0.9.0");
            let found = look_for_missed(&Refusing, &releases, &after(REACH_GRACE * 2)).await;
            assert!(matches!(
                found,
                Err(LookForMissedError::Packages(PackagesError::Refused(_)))
            ));
        });
    }

    #[test]
    fn a_release_already_said_is_not_said_again_after_github_blips() {
        block_on(async {
            let (packages, _services) = packages_at("0.8.2");
            let releases = releases_with("0.9.0");
            let watch = UpdateWatch::default();
            let later = after(REACH_GRACE);
            let first = look_for_missed(&packages, &releases, &later).await.unwrap();
            assert!(watch.reached(first));

            releases.unreachable();
            let blip = look_for_missed(&packages, &releases, &later).await;
            assert!(blip.is_err());
            watch.unknown();
            assert_eq!(
                watch.line(),
                None,
                "an unknown look is not a missed release"
            );

            releases.reachable();
            let back = look_for_missed(&packages, &releases, &later).await.unwrap();
            assert!(!watch.reached(back), "the same version is not said twice");
            assert!(watch.line().is_some(), "the menu shows it again");
        });
    }

    #[test]
    fn only_a_newer_dotted_version_out_for_the_grace_is_missed() {
        let release = NewestRelease {
            version: "0.9.0".to_owned(),
            at: published(),
        };
        let now = after(REACH_GRACE);
        let now = now.now();
        assert!(missed_release(&release, "0.8.2", now).is_some());
        assert_eq!(missed_release(&release, "0.9.0", now), None);
        assert_eq!(
            missed_release(&release, "0.9.1", now),
            None,
            "Homebrew is ahead"
        );
        assert_eq!(missed_release(&release, "0.8.2", published()), None);
        let unreadable = NewestRelease {
            version: "0.9.0-rc1".to_owned(),
            at: published(),
        };
        assert_eq!(missed_release(&unreadable, "0.8.2", now), None);
    }

    #[test]
    fn a_missed_release_is_found_by_the_first_reach_look_after_the_grace() {
        block_on(async {
            let (packages, _services) = packages_at("0.8.2");
            let releases = releases_with("0.9.0");
            let mut look = REACH_LOOK;
            while look < REACH_GRACE {
                let early = look_for_missed(&packages, &releases, &after(look)).await;
                assert_eq!(early.unwrap(), None);
                look += REACH_LOOK;
            }
            let found = look_for_missed(&packages, &releases, &after(look))
                .await
                .unwrap();
            assert!(found.is_some(), "the look at {look:?} is past the grace");
            assert!(
                look <= REACH_GRACE + REACH_LOOK,
                "said within a look of 30 minutes"
            );
        });
    }
}
