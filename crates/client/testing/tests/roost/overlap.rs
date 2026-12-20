use plumage_kernel::Line;

use super::*;

const SHARED: [&str; 3] = [
    "crates/client/app/src/roost/keeper.rs",
    "crates/client/app/src/roost/session.rs",
    "crates/client/app/src/roost/pause.rs",
];

impl World {
    fn add_touching(&self, raw: &str, paths: &[&str]) {
        let draft = Draft {
            name: name(raw),
            title: Title::parse("Rotate plume tokens daily").unwrap(),
            verifies: None,
            level: plumage_kernel::ItemLevel::Standard,
            tags: Vec::new(),
            brief: Brief {
                outcome: Some("It works.".parse().unwrap()),
                repo: Some(repo()),
                paths: paths
                    .iter()
                    .map(|path| Line::parse(path).unwrap())
                    .collect(),
                ..Brief::default()
            },
            links: Links::default(),
        };
        block_on(self.0.board.add(&draft)).unwrap();
    }

    fn claimed(&self, among: &[&str]) -> Vec<String> {
        among
            .iter()
            .filter(|raw| matches!(self.item(raw).card.state, CardState::Claimed { .. }))
            .map(|raw| (*raw).to_owned())
            .collect()
    }
}

#[test]
fn an_item_that_changes_most_of_the_files_of_work_in_progress_is_held_back() {
    let world = World::new();
    world.knows("snowy");
    world.add_touching("a", &SHARED);
    world.add_touching("b", &SHARED);
    world.0.harnesses.every_agent(endless([WHOAMI]));

    world.while_running(async |_| {
        world.wait(SECOND * 10).await;
        assert_eq!(world.sessions(), 1);
        assert_eq!(world.claimed(&["a", "b"]), ["a"]);
    });

    let progress = world.item("b").progress;
    assert!(
        progress
            .iter()
            .any(|entry| entry.done.as_str().contains("a (")
                && entry.done.as_str().contains("keeper.rs")),
        "{progress:?}"
    );
}

#[test]
fn a_plume_held_back_from_an_item_takes_other_work() {
    let world = World::new();
    world.knows("snowy");
    world.add_touching("a", &SHARED);
    world.add_touching("b", &SHARED);
    world.add_touching("c", &["docs/other.md"]);
    world.0.harnesses.every_agent(endless([WHOAMI]));

    world.while_running(async |_| {
        world.wait(MINUTE * 5).await;
        assert_eq!(world.sessions(), 2);
        assert_eq!(world.claimed(&["a", "b", "c"]), ["a", "c"]);
    });
}

#[test]
fn work_that_shares_only_a_file_or_two_is_not_held_back() {
    let world = World::new();
    world.knows("snowy");
    world.add_touching("a", &SHARED);
    world.add_touching("b", &[SHARED[0], "docs/other.md", "docs/more.md"]);
    world.0.harnesses.every_agent(endless([WHOAMI]));

    world.while_running(async |_| {
        world.wait(MINUTE * 5).await;
        assert_eq!(world.sessions(), 2);
        assert_eq!(world.claimed(&["a", "b"]), ["a", "b"]);
    });
}

#[test]
fn an_item_that_names_no_paths_is_never_held_back() {
    let world = World::new();
    world.knows("snowy");
    world.add_touching("a", &SHARED);
    world.add("b");
    world.0.harnesses.every_agent(endless([WHOAMI]));

    world.while_running(async |_| {
        world.wait(MINUTE * 5).await;
        assert_eq!(world.claimed(&["a", "b"]), ["a", "b"]);
    });
}

#[test]
fn the_held_back_item_is_taken_once_the_work_it_overlaps_is_done() {
    let world = World::new();
    world.knows("snowy");
    world.add_touching("a", &SHARED);
    world.add_touching("b", &SHARED);
    world.0.harnesses.every_agent(builder());

    world.while_running(async |_| {
        world.wait(HOUR * 3).await;
    });

    world.0.board.answer_after(Duration::ZERO);
    assert!(world.is_done("a"));
    assert!(world.is_done("b"));
}
