use plumage_kernel::{PlumeName, SessionCost, StepKind, UnixMillis};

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

pub fn waited_to_be_taken(item: &Item) -> Option<MarkedStep> {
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
    marks: &[MarkedStep],
    prices: &[ModelPrice],
) -> Vec<WorkStep> {
    let mut all: Vec<WorkStep> = Vec::new();
    for item in family {
        all.extend(waited_to_be_taken(item).as_ref().map(WorkStep::marked));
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
    all.extend(marks.iter().map(WorkStep::marked));
    all.sort_by_key(|step| (step.started_at, step.kind));
    all
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use plumage_kernel::{
        CheckCommand, ItemName, Outcome, PlumeName, SessionCost, StepKind, Title, UnixMillis,
        WorkId,
    };

    use super::{MarkedStep, steps_of as steps, waited_to_be_taken};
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
            waited_to_be_taken(&work("one")),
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
            waited_to_be_taken(&taken).and_then(|wait| wait.ended_at),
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
        assert_eq!(waited_to_be_taken(&done), None);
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
            &[MarkedStep {
                kind: StepKind::WaitingForPerson,
                started_at: at(9),
                ended_at: Some(at(12)),
            }],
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
}
