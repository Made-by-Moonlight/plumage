use plumage_client_app::{MergeMethod, ProjectApi as _, ReleaseState};
use plumage_kernel::{ChatMessage, Project, ProjectId, Title, UnixMillis, Verdict, WorkId};

use super::merging::judges;
use super::*;

fn thread() -> WorkId {
    WorkId::parse("tokens").unwrap()
}

fn project() -> ProjectId {
    ProjectId::parse("finch").unwrap()
}

fn in_a_project(world: &World, raw: &str) {
    world.0.projects.start(Project {
        id: project(),
        title: Title::parse("A project").unwrap(),
        created_at: UnixMillis::new(1),
        suspended: None,
    });
    world
        .0
        .projects
        .item_sent_from(&project(), &thread(), &name(raw))
        .unwrap();
}

fn merged(world: &World) -> PlumeStatus {
    merged_while(world, |_| {})
}

fn merged_while(world: &World, midway: impl FnOnce(&Roost<FakeRoostPorts>)) -> PlumeStatus {
    world.built_by_someone_else();
    world.0.harnesses.every_agent(judges(Verdict::Pass));
    let status = world.during(HOUR, midway);
    assert_eq!(world.0.forge.merges().len(), 1);
    status
}

fn said(world: &World) -> Vec<ChatMessage> {
    block_on(world.0.projects.read_project(&project(), None, true))
        .unwrap()
        .messages
}

fn looks(world: &World) -> usize {
    world
        .0
        .forge
        .asked()
        .iter()
        .filter(|(what, _)| *what == "release")
        .count()
}

fn link(world: &World) -> String {
    let merge = &world.0.forge.merges()[0];
    format!("https://forge.test/runs/{}", merge.merge_commit)
}

#[test]
fn a_release_that_failed_after_a_merge_is_told_once_in_the_chat_with_its_link() {
    let world = World::with_item("a");
    in_a_project(&world, "a");
    world.0.forge.release_runs_as(ReleaseState::Failed);

    merged(&world);

    assert!(looks(&world) > 10, "it looked at the run many times");
    let told = said(&world);
    assert_eq!(told.len(), 1, "{told:?}");
    assert_eq!(told[0].work, thread());
    let text = told[0].text.as_str();
    assert!(text.contains(&link(&world)), "{text}");
    assert!(text.contains("release failed"), "{text}");
    assert_eq!(world.record().notices, Vec::<String>::new());
}

#[test]
fn a_release_that_is_run_again_and_passes_is_said_to_be_put_right() {
    let world = World::with_item("a");
    in_a_project(&world, "a");
    world.0.forge.release_runs_as(ReleaseState::Failed);

    merged_while(&world, |_| {
        world.0.forge.release_runs_as(ReleaseState::Passed);
    });

    let told = said(&world);
    assert_eq!(told.len(), 2, "{told:?}");
    assert!(told[0].text.as_str().contains("release failed"));
    let text = told[1].text.as_str();
    assert!(text.contains("put right"), "{text}");
    assert!(text.contains(&link(&world)), "{text}");
}

#[test]
fn a_release_run_that_is_going_again_says_nothing_until_it_ends() {
    let world = World::with_item("a");
    in_a_project(&world, "a");
    world.0.forge.release_runs_as(ReleaseState::Failed);

    merged_while(&world, |_| {
        world.0.forge.release_runs_as(ReleaseState::Running);
    });

    assert_eq!(said(&world).len(), 1);
}

#[test]
fn a_release_that_passes_the_first_time_says_nothing() {
    let world = World::with_item("a");
    in_a_project(&world, "a");
    world.0.forge.release_runs_as(ReleaseState::Passed);

    merged(&world);

    assert_eq!(said(&world), Vec::new());
}

#[test]
fn a_repo_without_a_release_workflow_gets_no_notice_and_no_error() {
    let world = World::with_item("a");
    in_a_project(&world, "a");

    let status = merged(&world);

    assert_eq!(said(&world), Vec::new());
    assert_eq!(status.doing, Doing::Idle);
    assert_eq!(world.record().notices, Vec::<String>::new());
    let looked = looks(&world);
    assert!(looked > 0, "it looked for a release");
    assert!(looked < 60, "it stopped looking once none came: {looked}");
}

#[test]
fn a_failed_release_of_work_no_chat_sent_is_not_told_anywhere_and_is_no_error() {
    let world = World::with_item("a");
    world.0.forge.release_runs_as(ReleaseState::Failed);

    let status = merged(&world);

    assert_eq!(status.doing, Doing::Idle);
    assert_eq!(world.record().notices, Vec::<String>::new());
}

#[test]
fn a_release_failing_after_a_person_merged_held_work_is_told_too() {
    let world = World::with_item("a");
    in_a_project(&world, "a");
    world.0.forge.release_runs_as(ReleaseState::Failed);
    let commit = world.built_by_someone_else();
    world
        .0
        .workspaces
        .change_in_every_commit(&["tools/rules.toml"], Some(super::merging::GUARDED_RULES));
    world.0.harnesses.every_agent(judges(Verdict::Pass));
    world.doing_after(HOUR);
    assert_eq!(said(&world), Vec::new(), "nothing merged yet");
    let pull = world.0.forge.pulls()[0].clone();
    block_on(plumage_client_app::Forge::merge(
        &world.0.forge,
        &source(),
        pull.number,
        &commit,
        MergeMethod::Rebase,
    ))
    .unwrap();

    world.doing_after(HOUR);

    let told = said(&world);
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(told[0].text.as_str().contains(&link(&world)));
}
