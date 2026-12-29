use std::collections::BTreeSet;

use plumage_kernel::{DesignWait, ItemName, PlumeName, SessionCost, StepKind, UnixMillis};

use crate::{DesignUsage, Item, ItemState, ModelPrice, SessionUsage, Task};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MarkedStep {
    pub kind: StepKind,
    pub started_at: UnixMillis,
    pub ended_at: Option<UnixMillis>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkStep {
    pub kind: StepKind,
    pub started_at: UnixMillis,
    pub ended_at: Option<UnixMillis>,
    pub by: Option<PlumeName>,
    pub harness: Option<String>,
    pub model: Option<String>,
    pub cost: Option<SessionCost>,
}

impl WorkStep {
    fn marked(mark: &MarkedStep) -> Self {
        Self {
            kind: mark.kind,
            started_at: mark.started_at,
            ended_at: mark.ended_at,
            by: None,
            harness: None,
            model: None,
            cost: None,
        }
    }

    fn built(item: &Item, run: &SessionUsage, prices: &[ModelPrice]) -> Self {
        Self {
            kind: session_kind(item),
            started_at: run.started_at,
            ended_at: run.ended_at,
            by: Some(run.plume.clone()),
            harness: Some(run.harness.clone()),
            model: run.model.clone(),
            cost: Some(run.cost(prices)),
        }
    }

    fn worked_out(run: &DesignUsage, cost: Option<SessionCost>) -> Self {
        Self {
            kind: StepKind::WorkedOut,
            started_at: run.started_at,
            ended_at: run.ended_at,
            by: Some(run.plume.clone()),
            harness: Some(run.harness.clone()),
            model: run.model.clone(),
            cost,
        }
    }
}

fn session_kind(item: &Item) -> StepKind {
    match (&item.task, &item.links.reworks) {
        (Task::Verify(_), _) => StepKind::Checked,
        (Task::Work, Some(_)) => StepKind::Fixed,
        (Task::Work, None) => StepKind::Built,
    }
}

pub fn waiting_of(item: &Item, signed: &BTreeSet<DesignWait>) -> Option<StepKind> {
    if item.withdrawn.is_some() {
        return None;
    }
    match &item.state {
        ItemState::Done(_) if item.merge_wait.is_some() => Some(StepKind::WaitingForPerson),
        ItemState::Done(_) | ItemState::Claimed(_) => None,
        ItemState::Waiting(_) => Some(StepKind::WaitingForPerson),
        ItemState::Open => {
            let unsigned_design = item
                .links
                .design
                .as_ref()
                .is_some_and(|wait| !signed.contains(wait));
            if item.needs_person || unsigned_design {
                Some(StepKind::WaitingForPerson)
            } else {
                Some(StepKind::Waiting)
            }
        }
    }
}

pub fn waited_to_be_taken(item: &Item, recorded: &[MarkedStep]) -> Option<MarkedStep> {
    let kept_from_birth = recorded.iter().any(|mark| mark.started_at == item.added_at);
    let may_have_waited_for_a_person =
        item.needs_person || item.links.design.is_some() || item.links.reworks.is_some();
    if item.withdrawn.is_some() || kept_from_birth || may_have_waited_for_a_person {
        return None;
    }
    let started_at = item.added_at;
    match (item.first_claimed_at, &item.state) {
        (Some(taken), _) => Some(MarkedStep {
            kind: StepKind::Waiting,
            started_at,
            ended_at: Some(taken),
        }),
        (None, ItemState::Open) => Some(MarkedStep {
            kind: StepKind::Waiting,
            started_at,
            ended_at: None,
        }),
        (None, ItemState::Waiting(_) | ItemState::Claimed(_) | ItemState::Done(_)) => None,
    }
}

pub fn steps_of(
    family: &[&Item],
    runs: &[SessionUsage],
    designs: &[DesignUsage],
    shared_designs: &[DesignUsage],
    marks: &[(ItemName, MarkedStep)],
    prices: &[ModelPrice],
) -> Vec<WorkStep> {
    let mut all: Vec<WorkStep> = Vec::new();
    for item in family {
        let own: Vec<MarkedStep> = marks
            .iter()
            .filter(|(named, _)| named == &item.name)
            .map(|(_, mark)| mark.clone())
            .collect();
        all.extend(
            waited_to_be_taken(item, &own)
                .as_ref()
                .map(WorkStep::marked),
        );
        for run in runs.iter().filter(|run| run.item == item.name) {
            all.push(WorkStep::built(item, run, prices));
        }
    }
    all.extend(
        designs
            .iter()
            .map(|run| WorkStep::worked_out(run, Some(run.cost(prices)))),
    );
    all.extend(
        shared_designs
            .iter()
            .map(|run| WorkStep::worked_out(run, None)),
    );
    all.extend(marks.iter().map(|(_, mark)| WorkStep::marked(mark)));
    all.sort_by_key(|step| (step.started_at, step.kind));
    all
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use plumage_kernel::{
        CheckCommand, ItemName, Outcome, PlumeName, Remark, SessionCost, StepKind, Title,
        UnixMillis, Withdrawal, WorkId,
    };

    use super::{MarkedStep, steps_of as steps, waited_to_be_taken, waiting_of};
    use crate::{Brief, Completion, DesignUsage, Item, ItemState, Links, SessionUsage, Task};

    fn at(millis: i64) -> UnixMillis {
        UnixMillis::new(millis)
    }

    fn work(name: &str) -> Item {
        Item::new(
            ItemName::parse(name).unwrap(),
            Title::parse("Rotate plume tokens daily").unwrap(),
            Task::Work,
            BTreeSet::new(),
            Brief {
                outcome: Some(Outcome::parse("No token lives longer than a day.").unwrap()),
                checks: vec![CheckCommand::parse("just check").unwrap()],
                ..Brief::default()
            },
            Links::default(),
            at(0),
        )
        .unwrap()
    }

    fn run(item: &str, started: i64, ended: Option<i64>) -> SessionUsage {
        SessionUsage {
            item: ItemName::parse(item).unwrap(),
            plume: PlumeName::parse("wren").unwrap(),
            session: "s".to_owned(),
            started_at: at(started),
            ended_at: ended.map(at),
            harness: "claude".to_owned(),
            model: Some("m".to_owned()),
            usage: None,
        }
    }

    fn design(started: i64) -> DesignUsage {
        DesignUsage {
            work: WorkId::parse("frame-it").unwrap(),
            plume: PlumeName::parse("finch").unwrap(),
            session: "d".to_owned(),
            started_at: at(started),
            ended_at: Some(at(started + 1)),
            harness: "claude".to_owned(),
            model: None,
            usage: None,
        }
    }

    #[test]
    fn an_item_nobody_took_yet_waits_with_an_open_end() {
        assert_eq!(
            waited_to_be_taken(&work("one"), &[]),
            Some(MarkedStep {
                kind: StepKind::Waiting,
                started_at: at(0),
                ended_at: None,
            })
        );
    }

    #[test]
    fn an_item_waited_until_its_first_pickup() {
        let taken = Item {
            first_claimed_at: Some(at(40)),
            ..work("one")
        };
        assert_eq!(
            waited_to_be_taken(&taken, &[]).and_then(|wait| wait.ended_at),
            Some(at(40))
        );
    }

    #[test]
    fn work_done_before_pickups_were_kept_has_no_wait() {
        let done = Item {
            state: ItemState::Done(Completion {
                by: PlumeName::parse("wren").unwrap(),
                at: at(9),
                verdict: None,
                craft: None,
            }),
            ..work("one")
        };
        assert_eq!(waited_to_be_taken(&done, &[]), None);
    }

    #[test]
    fn a_run_is_a_step_of_the_kind_of_its_item_with_who_where_and_what_it_cost() {
        let built = work("one");
        let checked = Item {
            task: Task::Verify(built.name.clone()),
            ..work("one-check")
        };
        let fixed = Item {
            links: Links {
                reworks: Some(built.name.clone()),
                ..Links::default()
            },
            ..work("one-fix")
        };
        let got = steps(
            &[&built, &checked, &fixed],
            &[
                run("one", 10, Some(20)),
                run("one-check", 30, None),
                run("one-fix", 50, Some(60)),
            ],
            &[],
            &[],
            &[],
            &[],
        );
        let kinds: Vec<StepKind> = got.iter().map(|step| step.kind).collect();
        assert_eq!(
            kinds,
            [
                StepKind::Waiting,
                StepKind::Waiting,
                StepKind::Built,
                StepKind::Checked,
                StepKind::Fixed,
            ]
        );
        let built_step = got
            .iter()
            .find(|step| step.kind == StepKind::Built)
            .unwrap();
        assert_eq!(built_step.ended_at, Some(at(20)));
        assert_eq!(built_step.harness.as_deref(), Some("claude"));
        assert_eq!(built_step.model.as_deref(), Some("m"));
        assert_eq!(built_step.cost, Some(SessionCost::NotReported));
        let checked_step = got
            .iter()
            .find(|step| step.kind == StepKind::Checked)
            .unwrap();
        assert_eq!(checked_step.ended_at, None);
    }

    #[test]
    fn designing_is_shown_but_costs_nothing_where_the_work_sent_several_items() {
        let got = steps(
            &[],
            &[],
            &[design(5)],
            &[design(7)],
            &[(
                ItemName::parse("one").unwrap(),
                MarkedStep {
                    kind: StepKind::WaitingForPerson,
                    started_at: at(9),
                    ended_at: Some(at(12)),
                },
            )],
            &[],
        );
        let shown: Vec<(StepKind, Option<SessionCost>)> =
            got.iter().map(|step| (step.kind, step.cost)).collect();
        assert_eq!(
            shown,
            [
                (StepKind::WorkedOut, Some(SessionCost::NotReported)),
                (StepKind::WorkedOut, None),
                (StepKind::WaitingForPerson, None),
            ]
        );
    }

    fn withdrawn(item: Item) -> Item {
        Item {
            withdrawn: Some(Withdrawal {
                by: PlumeName::parse("wren").unwrap(),
                at: at(3),
                reason: Remark::pull_request_closed(),
            }),
            ..item
        }
    }

    #[test]
    fn a_withdrawn_item_nobody_took_has_no_wait() {
        assert_eq!(waited_to_be_taken(&withdrawn(work("one")), &[]), None);
    }

    #[test]
    fn an_item_that_may_have_waited_for_a_person_first_has_no_derived_wait() {
        let held = Item {
            needs_person: true,
            first_claimed_at: Some(at(40)),
            ..work("one")
        };
        assert_eq!(waited_to_be_taken(&held, &[]), None);
    }

    #[test]
    fn an_item_whose_waits_were_kept_from_the_start_is_not_derived_again() {
        let kept = [MarkedStep {
            kind: StepKind::WaitingForPerson,
            started_at: at(0),
            ended_at: Some(at(5)),
        }];
        let taken = Item {
            first_claimed_at: Some(at(40)),
            ..work("one")
        };
        assert_eq!(waited_to_be_taken(&taken, &kept), None);
    }

    #[test]
    fn what_an_item_waits_for_follows_its_state() {
        let none = BTreeSet::new();
        assert_eq!(waiting_of(&work("one"), &none), Some(StepKind::Waiting));
        let held = Item {
            needs_person: true,
            ..work("one")
        };
        assert_eq!(waiting_of(&held, &none), Some(StepKind::WaitingForPerson));
        assert_eq!(waiting_of(&withdrawn(held), &none), None);
    }
}
