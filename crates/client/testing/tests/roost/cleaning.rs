use std::path::PathBuf;

use plumage_client_app::{CleanError, DiskSpace, Place, Stranger, Trimmed};

use super::*;

fn tawny_place() -> Place {
    Place {
        plume: plume("tawny"),
        repo: repo(),
    }
}

#[test]
fn a_finished_item_leaves_no_build_output_and_the_limit_is_kept() {
    let mut world = World::with_item("a");
    world.0.pace.disk.workspace_limit = 1_000;
    world.0.harnesses.every_agent(builder());

    let status = world.doing_after(HOUR);

    world.has_finished("a", &status.doing);
    assert!(world.0.workspaces.cleaned().contains(&tawny_place()));
    let trims = world.0.workspaces.trims();
    assert_eq!(trims.first().map(|(limit, _)| *limit), Some(1_000));
    assert!(trims.iter().all(|(limit, _)| *limit == 1_000));
}

#[test]
fn build_output_that_cannot_be_removed_is_told_and_tried_again() {
    let world = World::with_item("a");
    for _ in 0..8 {
        world.0.workspaces.fail_next_clean(CleanError::Busy);
    }
    world.0.harnesses.every_agent(builder());

    let status = world.doing_after(MINUTE);

    world.has_finished("a", &status.doing);
    let notices = world.record().notices;
    assert!(
        notices
            .iter()
            .any(|notice| notice.starts_with("build output was not removed")),
        "{notices:?}"
    );
    world.doing_after(HOUR);
    assert!(world.0.workspaces.cleaned().contains(&tawny_place()));
}

#[test]
fn builds_share_one_compiler_cache_unless_a_person_chose_another() {
    let mut world = World::with_item("a");
    world.0.pace.disk.compiler_cache = Some(PathBuf::from("/cache/sccache"));
    world.0.harnesses.every_agent(builder());

    world.doing_after(HOUR);

    let launches = world.0.harnesses.launches();
    let set: Vec<(String, String)> = launches[0]
        .toolchain
        .variables()
        .iter()
        .map(|variable| (variable.name.clone(), variable.value.clone()))
        .collect();
    assert!(set.contains(&("SCCACHE_DIR".to_owned(), "/cache/sccache".to_owned())));
    assert!(set.contains(&("RUSTC_WRAPPER".to_owned(), "sccache".to_owned())));
}

fn plentiful() -> DiskSpace {
    DiskSpace {
        free: 50,
        total: 100,
    }
}

fn nearly_full() -> DiskSpace {
    DiskSpace {
        free: 5,
        total: 100,
    }
}

fn building_for(minutes: u32) -> FakeAgent {
    agent([
        WHOAMI,
        tool(ToolStatus::Running),
        FakeStep::Wait(MINUTE * minutes),
        tool(ToolStatus::Succeeded),
        FakeStep::Write("feature", "done"),
        submit(),
    ])
}

fn while_watched<T>(world: &World, person: impl AsyncFnOnce(&Roost<FakeRoostPorts>) -> T) -> T {
    let outcome = world.0.clock.run(async {
        let (roost, keepers) = Roost::open(world.0.clone()).await.unwrap();
        let person = async {
            let outcome = person(&roost).await;
            roost.stop();
            outcome
        };
        both(both(keep(keepers), roost.watcher().run()), person)
            .await
            .1
    });
    outcome.unwrap()
}

#[test]
fn cleaning_goes_on_by_a_timer_while_a_plume_builds_and_leaves_its_workspace_alone() {
    let world = World::with_item("a");
    world.0.harnesses.next_agent(building_for(35));
    while_watched(&world, async |_| {
        world.wait(MINUTE).await;
        let early = world.0.workspaces.trims().len();
        world.wait(MINUTE * 30).await;
        let trims = world.0.workspaces.trims();
        assert!(trims.len() >= early + 3, "{trims:?}");
        assert_eq!(trims.last().unwrap().1, [tawny_place()]);
    });
}

#[test]
fn nothing_starts_while_the_disk_is_nearly_full_and_a_person_is_told_why() {
    let world = World::with_item("a");
    world.0.workspaces.set_space(nearly_full());
    world.0.workspaces.set_space_after_cleaning(nearly_full());
    world.0.harnesses.every_agent(builder());
    let seen = std::cell::RefCell::new(None);

    let status = world.during(HOUR, |roost| {
        let status = roost.status();
        *seen.borrow_mut() = Some((status.plumes[0].doing.clone(), status.advice));
        world.0.workspaces.set_space(plentiful());
    });

    let (doing, advice) = seen.into_inner().unwrap();
    assert!(
        matches!(&doing, Doing::Held { why, .. } if why.contains("less than a tenth")),
        "{doing:?}"
    );
    assert!(
        advice
            .iter()
            .any(|line| line.contains("no new work starts"))
    );
    assert_eq!(world.sessions(), 1);
    world.has_finished("a", &status.doing);
}

#[test]
fn old_output_is_cleaned_first_and_work_starts_if_that_makes_room() {
    let world = World::with_item("a");
    world.0.workspaces.set_space(nearly_full());
    world.0.workspaces.set_space_after_cleaning(plentiful());
    world.0.harnesses.every_agent(builder());

    let status = world.doing_after(HOUR);

    world.has_finished("a", &status.doing);
    assert!(
        world
            .0
            .workspaces
            .trims()
            .iter()
            .any(|(limit, _)| *limit == 0)
    );
}

fn stranger(path: &str) -> Stranger {
    Stranger {
        path: PathBuf::from(path),
        size: 10,
    }
}

#[test]
fn a_workspace_is_noticed_once_however_many_strangers_it_holds_and_not_after_cleaning_works() {
    let world = World::new();
    let left = Trimmed {
        cleared: 0,
        size: 5_000,
        in_progress: 0,
        failed: vec![PathBuf::from("/w/two")],
        strangers: vec![
            stranger("/w/one/x"),
            stranger("/w/one/y"),
            stranger("/w/one/z"),
        ],
    };
    world.0.workspaces.next_trim_leaves(left.clone());
    world.0.workspaces.next_trim_leaves(left);
    while_watched(&world, async |roost| {
        world.wait(MINUTE).await;
        let notices: Vec<String> = roost
            .status()
            .advice
            .into_iter()
            .filter(|line| line.starts_with("/w/"))
            .collect();
        assert_eq!(notices.len(), 2, "{notices:?}");
        assert!(notices[0].contains('x') && notices[0].contains('z'));
        assert!(notices[1].contains("could not be cleaned"));
        let disk = roost.status().disk.unwrap();
        assert_eq!(disk.used, 5_000);
        assert_eq!(disk.cleaned_at, None);
        world.wait(MINUTE * 15).await;
        assert!(
            roost
                .status()
                .advice
                .iter()
                .all(|line| !line.starts_with("/w/"))
        );
    });
}

#[test]
fn a_cleaning_that_removed_something_is_remembered_with_its_time() {
    let world = World::new();
    let cleared = Trimmed {
        cleared: 2,
        size: 700,
        in_progress: 300,
        failed: Vec::new(),
        strangers: Vec::new(),
    };
    world.0.workspaces.next_trim_leaves(cleared.clone());
    world.0.workspaces.next_trim_leaves(cleared);
    while_watched(&world, async |roost| {
        world.wait(MINUTE).await;
        let disk = roost.status().disk.unwrap();
        assert_eq!((disk.used, disk.limit), (700, 20 * 1024 * 1024 * 1024));
        assert_eq!(disk.in_progress, 300);
        assert!(disk.cleaned_at.is_some());
    });
}

#[test]
fn a_cleaning_that_fails_as_a_whole_is_told_and_tried_again_by_the_timer() {
    let world = World::new();
    for _ in 0..20 {
        world.0.workspaces.fail_next_trim(CleanError::Busy);
    }
    while_watched(&world, async |roost| {
        world.wait(MINUTE).await;
        assert!(
            roost
                .status()
                .advice
                .iter()
                .any(|line| line.contains("could not be cleaned"))
        );
        world.wait(MINUTE * 15).await;
        assert_eq!(roost.status().advice, Vec::<String>::new());
    });
}

#[test]
fn removing_a_repo_deletes_the_workspaces_of_work_that_is_done() {
    let world = World::with_item("a");
    world.0.harnesses.every_agent(builder());
    let status = world.doing_after(HOUR);
    world.has_finished("a", &status.doing);
    world.0.workspaces.hold_work_in_every_desk(None);
    assert!(world.0.workspaces.desks() > 0);

    world.while_running(async |roost| {
        roost.remove_repo(&repo()).unwrap();
        roost.forget_files_of(&repo()).await;
    });

    assert_eq!(world.0.workspaces.desks(), 0);
    assert!(world.count("discard_copy") >= 1);
}

#[test]
fn removing_a_repo_keeps_workspaces_with_work_that_is_not_on_the_remote() {
    let world = World::with_item("a");
    world.0.harnesses.every_agent(builder());
    let status = world.doing_after(HOUR);
    world.has_finished("a", &status.doing);
    world.0.workspaces.hold_work_in_every_desk(Some(&name("a")));
    let before = world.0.workspaces.desks();
    assert!(before > 0);

    world.while_running(async |roost| {
        roost.remove_repo(&repo()).unwrap();
        roost.forget_files_of(&repo()).await;
    });

    assert_eq!(world.0.workspaces.desks(), before);
}

fn notices_of_build_output(world: &World) -> Vec<String> {
    world
        .record()
        .notices
        .into_iter()
        .filter(|notice| notice.starts_with("build output was not removed"))
        .collect()
}

#[test]
fn a_note_about_build_output_that_was_not_removed_goes_once_a_later_clean_up_went_through() {
    let world = World::with_item("a");
    for _ in 0..8 {
        world.0.workspaces.fail_next_clean(CleanError::Busy);
    }
    world.0.harnesses.every_agent(builder());
    world.doing_after(MINUTE);
    assert_eq!(notices_of_build_output(&world).len(), 1);

    world.doing_after(HOUR);

    assert_eq!(notices_of_build_output(&world), Vec::<String>::new());
}

#[test]
fn a_note_about_build_output_kept_by_an_earlier_version_goes_once_a_clean_up_went_through() {
    let world = World::with_item("a");
    world.0.harnesses.every_agent(builder());
    world.doing_after(HOUR);
    let mut record = world.record();
    record
        .notices
        .push("build output was not removed: it is busy".to_owned());
    plumage_client_app::PlumeRecords::store(&world.0.records, &record).unwrap();

    world.add("b");
    world.doing_after(HOUR);

    assert_eq!(notices_of_build_output(&world), Vec::<String>::new());
}
