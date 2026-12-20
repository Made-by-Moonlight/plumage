use std::path::PathBuf;

use plumage_client_app::{CleanError, Place};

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
    world.0.workspaces.fail_next_clean(CleanError::Busy);
    world.0.harnesses.every_agent(builder());

    let status = world.doing_after(HOUR);

    world.has_finished("a", &status.doing);
    let notices = world.record().notices;
    assert!(
        notices
            .iter()
            .any(|notice| notice.starts_with("build output was not removed")),
        "{notices:?}"
    );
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
