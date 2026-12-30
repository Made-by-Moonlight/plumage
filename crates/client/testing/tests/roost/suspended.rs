use plumage_client_app::Tally;
use plumage_kernel::Suspension;

use super::*;

impl World {
    pub(super) fn suspend(&self, raw: &str, ends_sessions: bool) {
        let suspension = Suspension {
            by: "ana".parse().unwrap(),
            at: self.0.clock.now(),
            ends_sessions,
        };
        self.0.board.suspend(&name(raw), Some(&suspension));
    }

    fn was_put_aside(&self, raw: &str) {
        let item = self.item(raw);
        assert_eq!(item.card.state, CardState::Open);
        assert_eq!(item.progress.len(), 1);
        let note = &item.progress[0];
        assert!(note.done.as_str().contains("ana suspended"), "{note:?}");
        assert!(note.done.as_str().contains("unfinished work was saved"));
        let branch = note.branch.clone().unwrap();
        assert!(branch.as_str().starts_with("plumage-saved/"), "{branch}");
    }
}

fn drafting() -> FakeAgent {
    endless([WHOAMI, FakeStep::Write("draft", "precious")])
}

fn finishing() -> FakeAgent {
    agent([WHOAMI, FakeStep::Write("feature", "done"), submit()])
}

#[test]
fn work_under_way_in_a_suspended_project_is_finished_and_nothing_new_is_taken() {
    let world = World::with_item("a");
    world.add("b");
    world.0.harnesses.every_agent(agent([
        WHOAMI,
        FakeStep::Wait(MINUTE * 5),
        FakeStep::Write("feature", "done"),
        submit(),
    ]));
    world.while_running(async |roost| {
        world.wait(MINUTE).await;
        world.suspend("a", false);
        world.suspend("b", false);
        world.wait(HOUR * 3).await;
        world.has_finished("a", &doing(roost));
        assert_eq!(world.sessions(), 1);
        assert_eq!(world.item("b").card.state, CardState::Open);
    });
}

#[test]
fn a_session_that_is_to_end_at_once_saves_its_work_and_its_plume_takes_other_work() {
    let world = World::with_item("a");
    world.0.harnesses.next_agent(drafting());
    world.0.harnesses.every_agent(finishing());
    world.while_running(async |roost| {
        world.wait(MINUTE).await;
        assert!(world.is_held("a", "tawny"));
        world.suspend("a", true);
        world.wait(MINUTE * 2).await;
        world.was_put_aside("a");
        assert_eq!(world.sessions(), 1);
        assert_eq!(world.0.harnesses.running(), 0);
        let record = world.record();
        assert_eq!((record.duty, record.tally), (Duty::Free, Tally::default()));
        assert_eq!(record.faulty, None);
        assert_eq!(doing(roost), Doing::Idle);

        world.add("b");
        world.wait(HOUR).await;
        world.has_finished("b", &doing(roost));
        assert_eq!(world.item("a").card.state, CardState::Open);

        world.0.board.suspend(&name("a"), None);
        world.wait(HOUR).await;
    });
    assert_eq!(
        world.0.board.submissions(),
        2,
        "its plume may have it again"
    );
}

#[test]
fn submitted_work_is_still_checked_when_sessions_are_to_end_at_once() {
    let world = World::with_check();
    world.0.harnesses.every_agent(agent([
        WHOAMI,
        FakeStep::Write("feature", "done"),
        submit(),
        FakeStep::Wait(SECOND * 30),
    ]));
    world.while_running(async |_| {
        while world.0.board.submissions() == 0 {
            world.wait(SECOND).await;
        }
        world.suspend("a", true);
        world.wait(HOUR).await;
    });
    assert_eq!(world.0.board.reports(), 1);
    assert_eq!(world.item("a").progress.len(), 0);
}

#[test]
fn a_roost_that_starts_on_work_that_is_to_end_gives_it_back_without_a_harness() {
    let world = World::with_item("a");
    world.0.harnesses.next_agent(drafting());
    world.while_running(async |_| world.wait(MINUTE).await);
    assert!(world.is_held("a", "tawny"));
    world.suspend("a", true);
    world.while_running(async |_| world.wait(MINUTE * 5).await);
    world.was_put_aside("a");
    assert_eq!(world.sessions(), 1);
}

#[test]
fn a_paused_plume_gives_back_what_is_to_end_at_once() {
    let world = World::with_item("a");
    world.0.harnesses.next_agent(drafting());
    world.while_running(async |roost| {
        world.wait(MINUTE).await;
        roost.pause().await.unwrap();
        world.wait(MINUTE).await;
        world.suspend("a", false);
        world.wait(HOUR).await;
        assert!(world.is_held("a", "tawny"));
        world.suspend("a", true);
        world.wait(HOUR).await;
        world.was_put_aside("a");
        assert_eq!(world.sessions(), 1);
    });
}
