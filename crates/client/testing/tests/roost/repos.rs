use plumage_client_app::PlumeRecords as _;
use plumage_client_app::{InspectError, RepoProblem};
use plumage_kernel::{CheckCommand, Fault};

use super::*;

fn design() -> RepoName {
    RepoName::parse("design").unwrap()
}

fn design_source() -> RepoSource {
    RepoSource {
        name: design(),
        remote: RemoteAddress::new("fake-design"),
        checks: Vec::new(),
    }
}

impl World {
    fn add_in(&self, raw: &str, repo: RepoName, reads: &[RepoName]) {
        let draft = Draft {
            name: name(raw),
            title: Title::parse("Rotate plume tokens daily").unwrap(),
            verifies: None,
            level: plumage_kernel::ItemLevel::Standard,
            tags: Vec::new(),
            brief: Brief {
                outcome: Some("It works.".parse().unwrap()),
                repo: Some(repo),
                reads: reads.to_vec(),
                ..Brief::default()
            },
            links: Links::default(),
        };
        block_on(self.0.board.add(&draft)).unwrap();
    }

    fn with_design() -> Self {
        let world = Self::new();
        world
            .0
            .workspaces
            .push_from_elsewhere(&design(), DEFAULT_BRANCH, "spec", "tokens live a day")
            .unwrap();
        let (roost, _) = block_on(Roost::open(world.0.clone())).unwrap();
        roost.add_repo(&design_source()).unwrap();
        world
    }
}

#[test]
fn a_plume_works_in_every_repo_its_roost_has_and_reads_others_apart() {
    let world = World::with_design();
    world.add_in("a", repo(), &[]);
    world.add_in("b", design(), &[repo()]);
    world.0.harnesses.every_agent(builder());

    let status = world.doing_after(HOUR);

    world.has_finished("a", &status.doing);
    world.has_finished("b", &status.doing);
    assert_eq!(world.sessions(), 2);
    let folders: Vec<PathBuf> = world
        .0
        .harnesses
        .launches()
        .into_iter()
        .map(|launch| launch.workspace)
        .collect();
    assert_ne!(folders[0], folders[1]);
    assert_eq!(world.count("open_read"), 1);
    assert!(world.count("close_reads") >= 2);
    assert_eq!(status.repo, None);
    assert_eq!(
        world.0.records.repos().unwrap(),
        [source(), design_source()]
    );
}

#[test]
fn an_item_waits_for_a_roost_with_every_repo_it_needs() {
    let world = World::new();
    world.add_in("b", repo(), &[design()]);
    world.0.harnesses.every_agent(builder());
    let status = world.doing_after(HOUR);
    assert_eq!(status.doing, Doing::Idle);
    assert_eq!(world.sessions(), 0);
    let wanted = world.item("b").repos;
    assert_eq!(wanted.len(), 2);
    assert!(wanted[0].asked_at.is_some());
    assert_eq!(wanted[1].asked_at, None);
}

#[test]
fn repos_are_added_and_removed_but_not_while_an_item_is_held_in_one() {
    let world = World::with_design();
    world.add("a");
    world.0.harnesses.every_agent(endless([WHOAMI]));
    world.while_running(async |roost| {
        world.wait(MINUTE).await;
        assert_eq!(
            roost.status().plumes[0].repo.as_ref().map(RepoName::as_str),
            Some("plumage")
        );
        roost.add_repo(&design_source()).unwrap();
        let elsewhere = RepoSource {
            remote: RemoteAddress::new("elsewhere"),
            ..design_source()
        };
        roost.add_repo(&elsewhere).unwrap();
        let moved = roost.status().repos;
        assert!(moved.iter().any(|one| one.name == design_source().name
            && one.remote == elsewhere.remote
            && one.checks == design_source().checks));
        roost.add_repo(&design_source()).unwrap();
        assert!(matches!(
            roost.remove_repo(&repo()),
            Err(RoostControlError::RepoInUse { holding }) if holding == [(plume("tawny"), name("a"))]
        ));
        let refused = roost.remove_repo(&repo()).unwrap_err().to_string();
        assert_eq!(refused, "tawny holds a in this repo");
        world.0.records.fail_next_writes(1);
        assert!(matches!(
            roost.remove_repo(&design()),
            Err(RoostControlError::NotRecorded(_))
        ));
        roost.remove_repo(&design()).unwrap();
        assert!(matches!(
            roost.remove_repo(&design()),
            Err(RoostControlError::UnknownRepo)
        ));
        assert_eq!(roost.status().repos, [source()]);
    });
    assert_eq!(world.0.records.repos().unwrap(), [source()]);
}

#[test]
fn a_roost_without_repos_holds_its_plumes_until_one_is_added() {
    let world = World(FakeRoostPorts::default());
    world
        .0
        .workspaces
        .push_from_elsewhere(&repo(), DEFAULT_BRANCH, "readme", "hello")
        .unwrap();
    let (roost, _) = block_on(Roost::open(world.0.clone())).unwrap();
    roost.add(&setup("tawny"), None).unwrap();
    drop(roost);
    world.add("a");
    world.0.harnesses.every_agent(builder());
    world.while_running(async |roost| {
        world.wait(MINUTE).await;
        let status = roost.status().plumes.remove(0);
        assert!(
            held_because(&status).contains("plumage repo add"),
            "{status:?}"
        );
        roost.add_repo(&source()).unwrap();
        world.wait(MINUTE).await;
    });
    assert_eq!(world.0.board.submissions(), 1);
}

#[test]
fn a_plume_from_before_repos_carries_on_its_item_after_the_upgrade() {
    let world = World::with_item("a");
    world
        .0
        .harnesses
        .next_agent(endless([WHOAMI, FakeStep::Write("draft", "precious")]));
    world.doing_after(MINUTE);
    let held = world.record();
    assert_eq!(held.duty.holding(), Some((&name("a"), &repo())));
    world.0.records.set_repos(&[]).unwrap();
    world.0.records.set_repos(&[source()]).unwrap();
    world.0.harnesses.every_agent(agent([
        WHOAMI,
        FakeStep::Write("feature", "done"),
        submit(),
    ]));

    let status = world.doing_after(MINUTE);

    world.has_finished("a", &status.doing);
    assert_eq!(
        (world.count("prepare"), world.0.board.submissions()),
        (1, 1)
    );
    let launches = world.0.harnesses.launches();
    assert_eq!(launches[0].workspace, launches[1].workspace);
    assert_eq!(
        world
            .0
            .workspaces
            .read(&launches[1].workspace, "draft")
            .as_deref(),
        Some("precious")
    );
}

#[test]
fn work_gets_its_repo_s_defaults_after_its_own_checks_when_claimed() {
    let world = World::new();
    let defaults: Vec<CheckCommand> = ["just check", "just test"]
        .map(|check| check.parse().unwrap())
        .to_vec();
    let (roost, _) = block_on(Roost::open(world.0.clone())).unwrap();
    assert!(matches!(
        roost.set_repo_checks(&design(), &defaults),
        Err(RoostControlError::UnknownRepo)
    ));
    world.0.records.fail_next_writes(1);
    assert!(matches!(
        roost.set_repo_checks(&repo(), &defaults),
        Err(RoostControlError::NotRecorded(_))
    ));
    roost.set_repo_checks(&repo(), &defaults).unwrap();
    assert_eq!(roost.status().repos[0].checks, defaults);
    drop(roost);
    assert_eq!(world.0.records.repos().unwrap()[0].checks, defaults);
    world.add("a");
    world.add_checked("b", &["cargo test"]);
    world.0.harnesses.every_agent(builder());

    let status = world.doing_after(HOUR);

    world.has_finished("a", &status.doing);
    world.has_finished("b", &status.doing);
    let a = world.item("a");
    assert_eq!(a.brief.checks, defaults);
    let ran = a.result.unwrap().checked.unwrap().runs;
    let ran: Vec<&CheckCommand> = ran.iter().map(|run| &run.command).collect();
    assert_eq!(ran, defaults.iter().collect::<Vec<_>>());
    assert_eq!(a.edits[0].by, plume("tawny"));
    let b = world.item("b").brief.checks;
    let own = "cargo test".parse::<CheckCommand>().unwrap();
    assert_eq!(b, [vec![own], defaults].concat());
}

#[test]
fn checking_a_repo_says_in_a_line_each_what_is_missing_and_adds_nothing() {
    let world = World::new();
    let (roost, _) = block_on(Roost::open(world.0.clone())).unwrap();
    let nothing = block_on(roost.check_repo(&design_source(), None)).unwrap();
    assert_eq!(nothing, Vec::<String>::new());

    world.0.workspaces.finds_in_repos(vec![
        RepoProblem::CannotWrite("denied".to_owned()),
        RepoProblem::CheckoutAhead {
            folder: PathBuf::from("/work/design"),
            commits: 3,
        },
    ]);
    world.0.forge.cannot_finish_work("glab is not logged in");
    let near = PathBuf::from("/work/design/src");
    let lines = block_on(roost.check_repo(&design_source(), Some(&near))).unwrap();
    assert_eq!(lines.len(), 3, "{lines:?}");
    assert!(lines[0].starts_with("the remote can be read but not written to"));
    assert!(lines[1].contains("3 commits ahead"));
    assert!(lines[2].contains("work here could not be finished: glab is not logged in"));
    assert_eq!(
        world.0.workspaces.inspections(),
        [(design(), None), (design(), Some(near))]
    );
    assert_eq!(roost.status().repos, [source()]);

    world
        .0
        .workspaces
        .fail_inspecting(InspectError::Unavailable(Fault::new(InjectedFault)));
    let lost = block_on(roost.check_repo(&design_source(), None));
    assert!(matches!(lost, Err(RoostControlError::Unavailable(_))));
    world.0.workspaces.fail_inspecting(InspectError::Busy);
    assert!(block_on(roost.check_repo(&design_source(), None)).is_err());
}

impl World {
    fn advice_after(&self, waits: &[Duration], change: impl Fn(usize)) -> Vec<Vec<String>> {
        let clock = self.0.clock.clone();
        let seen = clock.run(async {
            let (roost, keepers) = Roost::open(self.0.clone()).await.unwrap();
            let person = async {
                let mut seen = Vec::new();
                for (index, wait) in waits.iter().enumerate() {
                    change(index);
                    clock.sleep(*wait).await;
                    seen.push(roost.status().advice);
                }
                roost.stop();
                seen
            };
            both(both(keep(keepers), roost.watcher().run()), person)
                .await
                .1
        });
        seen.unwrap()
    }
}

#[test]
fn a_repo_that_stops_being_usable_is_said_once_and_unsaid_when_it_is_usable_again() {
    let world = World::new();
    let found = |index: usize| match index {
        1 => {
            world
                .0
                .workspaces
                .finds_in_repos(vec![RepoProblem::CannotWrite("denied".to_owned())]);
        }
        3 => world.0.workspaces.finds_in_repos(Vec::new()),
        _other => {}
    };

    let seen = world.advice_after(&[HOUR; 4], found);

    assert_eq!(seen[0], Vec::<String>::new());
    assert_eq!(seen[1].len(), 1, "{:?}", seen[1]);
    assert!(
        seen[1][0].contains("the remote can be read but not written to"),
        "{:?}",
        seen[1]
    );
    assert_eq!(seen[2], seen[1]);
    assert_eq!(seen[3], Vec::<String>::new());
}

#[test]
fn a_repo_that_cannot_be_looked_at_for_now_is_left_as_it_was() {
    let world = World::new();
    world
        .0
        .workspaces
        .finds_in_repos(vec![RepoProblem::CannotWrite("denied".to_owned())]);
    let busy = |index: usize| {
        if index == 1 {
            world.0.workspaces.fail_inspecting(InspectError::Busy);
        }
    };

    let seen = world.advice_after(&[HOUR; 3], busy);

    assert_eq!(seen[0].len(), 1);
    assert_eq!(seen[1], seen[0]);
    assert_eq!(seen[2], seen[0]);
}

#[test]
fn a_remote_nothing_answers_is_looked_at_again_within_a_minute_and_unsaid_once_it_answers() {
    let world = World::new();
    world
        .0
        .workspaces
        .finds_in_repos(vec![RepoProblem::NoConnection(
            "Could not resolve host".to_owned(),
        )]);
    let network_back = |index: usize| {
        if index == 1 {
            world.0.workspaces.finds_in_repos(Vec::new());
        }
    };

    let seen = world.advice_after(&[SECOND * 20, MINUTE], network_back);

    assert_eq!(seen[0].len(), 1, "{:?}", seen[0]);
    assert!(
        seen[0][0].contains("there is no connection to the remote's host"),
        "{:?}",
        seen[0]
    );
    assert!(!seen[0][0].contains("log in"), "{:?}", seen[0]);
    assert!(!seen[0][0].contains("will get stuck"), "{:?}", seen[0]);
    assert_eq!(seen[1], Vec::<String>::new());
}

#[test]
fn a_refused_login_still_gets_the_advice_to_log_in() {
    let world = World::new();
    world
        .0
        .workspaces
        .finds_in_repos(vec![RepoProblem::CannotRead(
            "did not accept a login".to_owned(),
        )]);

    let seen = world.advice_after(&[MINUTE], |_| {});

    assert_eq!(seen[0].len(), 1, "{:?}", seen[0]);
    assert!(
        seen[0][0].contains("the remote cannot be read")
            && seen[0][0].contains("log in to its host, or fix the address")
            && seen[0][0].contains("will get stuck"),
        "{:?}",
        seen[0]
    );
}

#[test]
fn advice_about_a_repo_goes_when_the_repo_is_removed_or_given_another_remote() {
    let world = World::with_design();
    world
        .0
        .workspaces
        .finds_in_repos(vec![RepoProblem::CannotWrite("denied".to_owned())]);
    let about_design = |roost: &Roost<_>| {
        roost
            .status()
            .advice
            .iter()
            .filter(|line| line.contains("work in design"))
            .count()
    };
    let clock = world.0.clock.clone();
    let seen = clock
        .run(async {
            let (roost, keepers) = Roost::open(world.0.clone()).await.unwrap();
            let person = async {
                clock.sleep(HOUR).await;
                let said = about_design(&roost);
                let elsewhere = RepoSource {
                    remote: RemoteAddress::new("elsewhere"),
                    ..design_source()
                };
                roost.add_repo(&elsewhere).unwrap();
                let after_moving = about_design(&roost);
                clock.sleep(HOUR).await;
                let said_again = about_design(&roost);
                roost.remove_repo(&design()).unwrap();
                let after_removing = about_design(&roost);
                roost.stop();
                [said, after_moving, said_again, after_removing]
            };
            both(both(keep(keepers), roost.watcher().run()), person)
                .await
                .1
        })
        .unwrap();
    assert_eq!(seen, [1, 0, 1, 0]);
}

#[test]
fn a_builder_is_shown_the_mirrors_of_its_repo_and_the_repos_it_reads_and_the_folder_they_are_opened_in()
 {
    let world = World::with_design();
    world.add_in("a", design(), &[repo()]);
    world.0.harnesses.every_agent(builder());

    world.doing_after(HOUR);

    let launches = world.0.harnesses.launches();
    assert_eq!(
        launches[0].mirrors,
        [
            PathBuf::from("/mirrors/design"),
            PathBuf::from("/mirrors/plumage"),
            PathBuf::from("/reads/tawny/design")
        ]
    );
}
