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

pub fn waiting_of(item: &Item, signed: &BTreeSet<DesignWait>, now: UnixMillis) -> Option<StepKind> {
    if item.withdrawn.is_some() {
        return None;
    }
    match item.state_at(now) {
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

pub fn lapsed_wait(
    item: &Item,
    signed: &BTreeSet<DesignWait>,
    now: UnixMillis,
) -> Option<(StepKind, UnixMillis)> {
    match &item.state {
        ItemState::Claimed(claim) if !item.is_live(claim, now) => {
            waiting_of(item, signed, now).map(|kind| (kind, claim.lapses_at()))
        }
        ItemState::Claimed(_) | ItemState::Open | ItemState::Waiting(_) | ItemState::Done(_) => {
            None
        }
    }
}

pub struct Reading<'a> {
    pub signed: &'a BTreeSet<DesignWait>,
    pub now: UnixMillis,
}

pub fn steps_of(
    family: &[&Item],
    runs: &[SessionUsage],
    designs: &[DesignUsage],
    shared_designs: &[DesignUsage],
    marks: &[(ItemName, MarkedStep)],
    prices: &[ModelPrice],
    reading: &Reading<'_>,
) -> Vec<WorkStep> {
    let mut all: Vec<WorkStep> = Vec::new();
    for item in family {
        let kept = |kind: StepKind, since: UnixMillis| {
            marks.iter().any(|(named, mark)| {
                named == &item.name && mark.kind == kind && mark.started_at == since
            })
        };
        if let Some((kind, since)) = lapsed_wait(item, reading.signed, reading.now)
            .filter(|(kind, since)| !kept(*kind, *since))
        {
            all.push(WorkStep::marked(&MarkedStep {
                kind,
                started_at: since,
                ended_at: None,
            }));
        }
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
        CheckCommand, DesignWait, ItemName, Outcome, PlumeName, Remark, SessionCost, StepKind,
        Title, UnixMillis, Withdrawal, WorkId,
    };

    use super::{MarkedStep, Reading, lapsed_wait, steps_of as steps, waiting_of};
    use crate::{Brief, Claim, DesignUsage, Item, ItemState, Links, SessionUsage, Task, Term};

    fn at(millis: i64) -> UnixMillis {
        UnixMillis::new(millis)
    }

    fn reading(now: UnixMillis) -> Reading<'static> {
        static NONE: BTreeSet<DesignWait> = BTreeSet::new();
        Reading { signed: &NONE, now }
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
            &reading(at(0)),
        );
        let kinds: Vec<StepKind> = got.iter().map(|step| step.kind).collect();
        assert_eq!(
            kinds,
            [StepKind::Built, StepKind::Checked, StepKind::Fixed,]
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
            &reading(at(0)),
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
    fn what_an_item_waits_for_follows_its_state() {
        let none = BTreeSet::new();
        assert_eq!(
            waiting_of(&work("one"), &none, at(0)),
            Some(StepKind::Waiting)
        );
        let held = Item {
            needs_person: true,
            ..work("one")
        };
        assert_eq!(
            waiting_of(&held, &none, at(0)),
            Some(StepKind::WaitingForPerson)
        );
        assert_eq!(waiting_of(&withdrawn(held), &none, at(0)), None);
    }

    fn claimed_until(item: Item, lapses: i64) -> Item {
        Item {
            state: ItemState::Claimed(Claim {
                plume: PlumeName::parse("wren").unwrap(),
                claimed_at: at(1),
                renewed_at: at(1),
                term: Term::Leased {
                    expires_at: at(lapses),
                },
                failed_tries: 0,
                craft: None,
            }),
            ..item
        }
    }

    #[test]
    fn a_lapsed_claim_makes_the_wait_begin_when_it_lapsed() {
        let none = BTreeSet::new();
        let item = claimed_until(work("one"), 50);
        assert_eq!(lapsed_wait(&item, &none, at(49)), None);
        assert_eq!(
            lapsed_wait(&item, &none, at(90)),
            Some((StepKind::Waiting, at(50)))
        );
        assert_eq!(waiting_of(&item, &none, at(90)), Some(StepKind::Waiting));
        assert_eq!(waiting_of(&item, &none, at(49)), None);
    }

    #[test]
    fn a_lapsed_claim_is_shown_as_an_open_wait_from_the_lapse_until_it_is_kept() {
        let item = claimed_until(work("one"), 50);
        let shown = steps(&[&item], &[], &[], &[], &[], &[], &reading(at(90)));
        assert_eq!(
            shown
                .iter()
                .map(|step| (step.kind, step.started_at, step.ended_at))
                .collect::<Vec<_>>(),
            [(StepKind::Waiting, at(50), None)]
        );
        let kept = [(
            item.name.clone(),
            MarkedStep {
                kind: StepKind::Waiting,
                started_at: at(50),
                ended_at: Some(at(70)),
            },
        )];
        let again = steps(&[&item], &[], &[], &[], &kept, &[], &reading(at(90)));
        assert_eq!(again.len(), 1);
    }

    #[test]
    fn work_from_before_steps_were_kept_shows_only_what_was_kept() {
        let waited = Item {
            first_claimed_at: Some(at(40)),
            ..work("one")
        };
        assert_eq!(
            steps(&[&waited], &[], &[], &[], &[], &[], &reading(at(90))),
            []
        );
        assert_eq!(
            steps(&[&work("two")], &[], &[], &[], &[], &[], &reading(at(90))),
            []
        );
    }
}
