use std::collections::BTreeMap;

use plumage_kernel::{
    ItemName, Question, Spec, SpecCause, SpecLine, StepKind, Title, UnixMillis, Verdict,
};

use crate::piece::{PieceTick, ticks_between, when_label};
use crate::under_way::{family_of, stretches_between};
use crate::{Card, CardState, ItemDetail, Stretch, age_label, span_label};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LeftOut {
    pub text: String,
    pub decided_in: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EventChoice {
    pub text: String,
    pub chosen: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EventAnswer {
    pub by: String,
    pub text: String,
    pub by_agent: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EventKind {
    Agreed,
    FailedCheck,
    Question,
    Merged,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FeatureEvent {
    pub number: u32,
    pub kind: EventKind,
    pub at: UnixMillis,
    pub place: u32,
    pub title: String,
    pub when: String,
    pub body: String,
    pub choices: Vec<EventChoice>,
    pub answer: Option<EventAnswer>,
    pub did: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FeatureLine {
    pub first: String,
    pub now: String,
    pub was: Option<String>,
    pub flag: Option<String>,
    pub agreed_at_start: bool,
    pub added_by: Option<u32>,
    pub changed_by: Option<u32>,
    pub caused_by: Vec<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FeaturePage {
    pub name: ItemName,
    pub title: Title,
    pub project: Option<String>,
    pub what: Option<String>,
    pub why: Option<String>,
    pub stretches: Vec<Stretch>,
    pub began: String,
    pub waited: Option<String>,
    pub ended: Option<String>,
    pub events: Vec<FeatureEvent>,
    pub lines: Vec<FeatureLine>,
    pub left_out: Vec<LeftOut>,
    pub days: Vec<PieceTick>,
    pub has_spec: bool,
}

struct Raw {
    kind: EventKind,
    at: UnixMillis,
    cause: Option<String>,
    title: String,
    when: String,
    body: String,
    choices: Vec<EventChoice>,
    answer: Option<EventAnswer>,
}

impl FeaturePage {
    pub fn of(
        root: &ItemName,
        cards: &[Card],
        details: &[ItemDetail],
        spec: &Spec,
        project: Option<String>,
        now: UnixMillis,
    ) -> Option<Self> {
        let family = family_of(cards, root);
        let top = details.iter().find(|detail| &detail.card.name == root)?;
        let members: Vec<&ItemDetail> = details
            .iter()
            .filter(|detail| family.iter().any(|card| card.name == detail.card.name))
            .collect();
        let began = top
            .steps
            .first()
            .map_or(top.card.added_at, |s| s.started_at);
        let last = top.steps.last();
        let finished = last
            .filter(|step| step.kind == StepKind::Merged)
            .map(|step| step.started_at);
        let end = finished.unwrap_or(now);
        let mut raws = raw_events(top, &members, spec, began);
        raws.sort_by_key(|raw| raw.at);
        let (events, numbers) = numbered(raws, spec, began, end);
        let lines = lines_of(spec, &numbers);
        let waited = last
            .filter(|step| step.kind == StepKind::WaitingForPerson && step.ended_at.is_none())
            .map(|step| format!("{} waiting for you", age_label(now, step.started_at)));
        Some(Self {
            name: top.card.name.clone(),
            title: top.card.title.clone(),
            project,
            what: top.brief.outcome.as_ref().map(|o| o.as_str().to_owned()),
            why: top.brief.why.as_ref().map(|why| why.as_str().to_owned()),
            stretches: stretches_between(&top.steps, began, end),
            began: when_label(began),
            waited,
            ended: finished.map(|at| format!("passed {}", when_label(at))),
            events,
            has_spec: !spec.lines.is_empty(),
            lines,
            left_out: top
                .brief
                .out_of_scope
                .iter()
                .map(|line| LeftOut {
                    text: line.as_str().to_owned(),
                    decided_in: None,
                })
                .collect(),
            days: ticks_between(began, end, now).into_iter().skip(1).collect(),
        })
    }
}

fn raw_events(
    top: &ItemDetail,
    members: &[&ItemDetail],
    spec: &Spec,
    began: UnixMillis,
) -> Vec<Raw> {
    let mut raws = Vec::new();
    if let Some(decision) = &top.decision {
        raws.push(Raw {
            kind: EventKind::Agreed,
            at: decision.first.at.min(began),
            cause: Some(key("agreed", &decision.id)),
            title: "You asked, and it was agreed".to_owned(),
            when: format!("{}, in the chat", when_label(decision.first.at)),
            body: decision.ruling().decided.as_str().to_owned(),
            choices: Vec::new(),
            answer: None,
        });
    }
    for detail in members {
        for question in &detail.questions {
            raws.push(question_event(detail, question));
        }
    }
    let mut failed: Vec<&ItemName> = members
        .iter()
        .filter(|detail| sent_back(detail))
        .map(|detail| &detail.card.name)
        .collect();
    failed.extend(
        spec.lines
            .iter()
            .flat_map(SpecLine::wordings)
            .filter_map(|wording| match &wording.cause {
                SpecCause::FailedCheck(item) => Some(item),
                SpecCause::Agreed(_) | SpecCause::Answered(_) => None,
            }),
    );
    for item in failed {
        if raws
            .iter()
            .any(|raw| raw.cause.as_deref() == Some(key("failed-check", item).as_str()))
        {
            continue;
        }
        let Some(detail) = members.iter().find(|detail| &detail.card.name == item) else {
            continue;
        };
        raws.push(check_event(detail, item));
    }
    if let Some(step) = top.steps.iter().find(|step| step.kind == StepKind::Merged) {
        raws.push(Raw {
            kind: EventKind::Merged,
            at: step.started_at,
            cause: None,
            title: "It merged".to_owned(),
            when: when_label(step.started_at),
            body: "Every check passed and the work reached main.".to_owned(),
            choices: Vec::new(),
            answer: None,
        });
    }
    raws
}

fn question_event(detail: &ItemDetail, question: &Question) -> Raw {
    let statement = question.statement();
    let given = detail
        .answerer(&question.id)
        .zip(question.given(&[]))
        .map(|(giver, given)| (giver.clone(), given));
    let chosen_text = given.as_ref().map(|(_, given)| given.text.as_str());
    Raw {
        kind: EventKind::Question,
        at: question.opening.at,
        cause: Some(key("answered", &question.id)),
        title: statement.question.as_str().to_owned(),
        when: format!(
            "{}, asked by {}",
            when_label(question.opening.at),
            question.asked_by()
        ),
        body: statement.why_it_matters.as_str().to_owned(),
        choices: statement
            .choices
            .as_slice()
            .iter()
            .map(|choice| EventChoice {
                text: choice.text.as_str().to_owned(),
                chosen: chosen_text.is_some_and(|text| text.starts_with(choice.text.as_str())),
            })
            .collect(),
        answer: given.map(|(giver, given)| EventAnswer {
            by: format!(
                "Answered by {}, {} later",
                giver.described(),
                span_label(given.at.since(question.opening.at))
            ),
            text: given.text.as_str().to_owned(),
            by_agent: giver.is_agent(),
        }),
    }
}

fn sent_back(detail: &ItemDetail) -> bool {
    matches!(
        detail.card.state,
        CardState::Done {
            verdict: Some(Verdict::Fail),
            ..
        }
    )
}

fn check_event(detail: &ItemDetail, item: &ItemName) -> Raw {
    let checked = detail
        .result
        .as_ref()
        .and_then(|result| result.checked.as_ref());
    let at = match (&detail.card.state, checked) {
        (CardState::Done { at, .. }, _) => *at,
        (_, Some(checked)) => checked.at,
        (_, None) => detail.card.added_at,
    };
    let commands: Vec<String> = checked
        .map(|checked| {
            checked
                .runs
                .iter()
                .filter(|run| !run.passed)
                .map(|run| run.command.to_string())
                .collect()
        })
        .unwrap_or_default();
    let said = detail
        .result
        .as_ref()
        .map(|result| result.summary.as_str().to_owned());
    let body = match (said, commands.is_empty()) {
        (Some(said), true) => said,
        (Some(said), false) => format!("{said} Failed: {}", commands.join(", ")),
        (None, true) => format!("The work of {item} did not pass its check."),
        (None, false) => format!("Failed: {}", commands.join(", ")),
    };
    let found = match detail.card.holder() {
        Some(plume) => format!("{}, found by {plume}", when_label(at)),
        None => when_label(at),
    };
    Raw {
        kind: EventKind::FailedCheck,
        at,
        cause: Some(key("failed-check", item)),
        title: "A check sent it back".to_owned(),
        when: found,
        body,
        choices: Vec::new(),
        answer: None,
    }
}

fn key(kind: &str, name: &impl std::fmt::Display) -> String {
    format!("{kind}:{name}")
}

fn cause_key(cause: &SpecCause) -> String {
    let (kind, name) = cause.parts();
    format!("{kind}:{name}")
}

fn numbered(
    raws: Vec<Raw>,
    spec: &Spec,
    began: UnixMillis,
    end: UnixMillis,
) -> (Vec<FeatureEvent>, BTreeMap<String, u32>) {
    let span = (end.get() - began.get()).max(1);
    let mut numbers = BTreeMap::new();
    let events = raws
        .into_iter()
        .enumerate()
        .map(|(index, raw)| {
            let number = u32::try_from(index + 1).unwrap_or(u32::MAX);
            let place = (raw.at.get() - began.get()).clamp(0, span) * 10_000 / span;
            let did = did_of(raw.cause.as_deref(), spec);
            if let Some(cause) = raw.cause {
                numbers.insert(cause, number);
            }
            FeatureEvent {
                number,
                kind: raw.kind,
                at: raw.at,
                place: u32::try_from(place).unwrap_or(10_000),
                title: raw.title,
                when: raw.when,
                body: raw.body,
                choices: raw.choices,
                answer: raw.answer,
                did,
            }
        })
        .collect();
    (events, numbers)
}

fn did_of(cause: Option<&str>, spec: &Spec) -> String {
    let Some(cause) = cause else {
        return "No change to the spec".to_owned();
    };
    let added = spec
        .lines
        .iter()
        .filter(|line| cause_key(&line.first.cause) == cause)
        .count();
    let changed = spec
        .lines
        .iter()
        .flat_map(|line| &line.rewrites)
        .filter(|wording| cause_key(&wording.cause) == cause)
        .count();
    let lines = |count: usize| if count == 1 { "line" } else { "lines" };
    match (added, changed) {
        (0, 0) => "No change to the spec".to_owned(),
        (added, 0) => format!("Added {added} {}", lines(added)),
        (0, changed) => format!("Changed {changed} {}", lines(changed)),
        (added, changed) => format!(
            "Added {added} {}, changed {changed} {}",
            lines(added),
            lines(changed)
        ),
    }
}

fn number_of(cause: &SpecCause, numbers: &BTreeMap<String, u32>) -> Option<u32> {
    numbers.get(&cause_key(cause)).copied()
}

fn lines_of(spec: &Spec, numbers: &BTreeMap<String, u32>) -> Vec<FeatureLine> {
    spec.lines
        .iter()
        .map(|line| {
            let first_cause = &line.first.cause;
            let at_start = matches!(first_cause, SpecCause::Agreed(_));
            let latest = line.rewrites.last();
            let mut caused_by: Vec<u32> = line
                .wordings()
                .filter_map(|wording| number_of(&wording.cause, numbers))
                .collect();
            caused_by.dedup();
            let previous = match line.rewrites.len() {
                0 => None,
                1 => Some(&line.first),
                many => line.rewrites.get(many - 2),
            };
            FeatureLine {
                first: line.first.text.as_str().to_owned(),
                now: line.latest().text.as_str().to_owned(),
                was: previous.map(|wording| wording.text.as_str().to_owned()),
                flag: built_differently(spec, line),
                agreed_at_start: at_start,
                added_by: if at_start {
                    None
                } else {
                    number_of(first_cause, numbers)
                },
                changed_by: latest.and_then(|wording| number_of(&wording.cause, numbers)),
                caused_by,
            }
        })
        .collect()
}

fn built_differently(spec: &Spec, line: &SpecLine) -> Option<String> {
    let built = spec
        .built_differently
        .iter()
        .rev()
        .find(|built| built.line == line.id)?;
    Some(match &built.settled {
        plumage_kernel::Settlement::Agreed(_) => {
            format!("Built differently, as agreed: {}", built.how.as_str())
        }
        plumage_kernel::Settlement::Asked(question) => format!(
            "Built differently: {}. Asked in {question}.",
            built.how.as_str()
        ),
    })
}

#[cfg(test)]
mod tests {
    use plumage_kernel::{
        Choice, Choices, Decision, DecisionId, ItemCost, ItemKind, ItemLevel, ItemName, Line,
        Opening, Outcome, PlumeName, Prose, Question, QuestionId, Recorded, Ruling, Settlement,
        Spec, SpecCause, SpecLine, SpecLineId, SpecWording, Statement, Step, StepKind, Title,
        UnixMillis, Verdict, WorkId,
    };

    use super::{EventKind, FeaturePage, LeftOut};
    use crate::{Brief, Card, CardState, ItemDetail, ItemStep, Links, PieceTick};

    const HOUR: i64 = 3_600_000;

    fn name(raw: &str) -> ItemName {
        ItemName::parse(raw).unwrap()
    }

    fn plume(raw: &str) -> PlumeName {
        PlumeName::parse(raw).unwrap()
    }

    fn line(raw: &str) -> Line {
        Line::parse(raw).unwrap()
    }

    fn card(raw: &str) -> Card {
        Card {
            name: name(raw),
            title: Title::parse("Idle tickets on the board").unwrap(),
            kind: ItemKind::Work,
            level: ItemLevel::Standard,
            priority: false,
            verifies: None,
            tags: Vec::new(),
            added_at: UnixMillis::new(0),
            state: CardState::Open,
            needs_person: false,
            to_explain: None,
            withdrawn: None,
            waits_on_withdrawn: Vec::new(),
            suspended: None,
            waits_on_suspended: Vec::new(),
            repo_gap: None,
            needs: Vec::new(),
            reworks: None,
            decided_in: None,
            project: None,
            decision: None,
            claimed_before: false,
            picked_up_at: None,
            given_up: Vec::new(),
            held_back: Vec::new(),
            after_merge: None,
            merge_wait: None,
            design: None,
        }
    }

    fn work() -> WorkId {
        WorkId::parse("tickets").unwrap()
    }

    fn agreed() -> Decision {
        Decision {
            id: DecisionId::of(&work(), 1),
            answers: None,
            first: Recorded {
                by: plume("tawny"),
                at: UnixMillis::new(HOUR),
                ruling: Ruling {
                    decided: line("Withdrawn work leaves the open list."),
                    why: Prose::parse("It is noise.").unwrap(),
                    considered: Vec::new(),
                },
            },
            edits: Vec::new(),
        }
    }

    fn asked() -> Question {
        let item = name("tickets");
        Question {
            id: QuestionId::of(&item, 1),
            item,
            opening: Opening {
                by: plume("wren"),
                at: UnixMillis::new(10 * HOUR),
                statement: Statement {
                    question: "Should tickets with no repo give a reason too?"
                        .parse()
                        .unwrap(),
                    why_it_matters: Prose::parse("Two cases show nothing.").unwrap(),
                    facts: Prose::parse("Both fit.").unwrap(),
                    choices: Choices::new(vec![
                        Choice {
                            text: line("Pass it as it is"),
                            leads_to: line("Nothing changes."),
                        },
                        Choice {
                            text: line("Require both"),
                            leads_to: line("Both say why."),
                        },
                    ])
                    .unwrap(),
                },
            },
            later: Vec::new(),
        }
        .followed_by(
            &plume("claude-for-tawny"),
            UnixMillis::new(22 * HOUR),
            Step::Answered("Require both, on the board itself.".parse().unwrap()),
        )
    }

    fn wording(text: &str, cause: SpecCause, at: i64) -> SpecWording {
        SpecWording {
            by: plume("aerie"),
            at: UnixMillis::new(at),
            text: line(text),
            cause,
        }
    }

    fn detail(steps: Vec<ItemStep>) -> ItemDetail {
        let mut own = card("tickets");
        own.decided_in = Some(agreed().id);
        ItemDetail {
            now: UnixMillis::new(40 * HOUR),
            card: own,
            brief: Brief {
                outcome: Some(Outcome::parse("The board lists only open work.").unwrap()),
                why: Some(Prose::parse("Half the tickets were withdrawn.").unwrap()),
                out_of_scope: vec![line("The live terminal")],
                ..Brief::default()
            },
            links: Links::default(),
            progress: Vec::new(),
            reported: None,
            observed: None,
            result: None,
            questions: vec![asked()],
            answered_by: vec![(
                asked().id,
                plumage_kernel::Giver::Agent {
                    plume: plume("claude"),
                    for_person: Some(plume("tawny")),
                },
            )],
            decision: Some(agreed()),
            edits: Vec::new(),
            repos: Vec::new(),
            sessions: Vec::new(),
            cost: ItemCost::default(),
            shared_design: Vec::new(),
            taking: None,
            steps,
        }
    }

    fn spec() -> Spec {
        let first = SpecLineId::of(&work(), 1);
        let second = SpecLineId::of(&work(), 2);
        let answer = SpecCause::Answered(asked().id);
        Spec {
            lines: vec![
                SpecLine {
                    id: first.clone(),
                    first: wording(
                        "Withdrawn work is not open.",
                        SpecCause::Agreed(agreed().id),
                        HOUR,
                    ),
                    rewrites: vec![wording(
                        "Withdrawn work is not listed.",
                        answer.clone(),
                        22 * HOUR,
                    )],
                },
                SpecLine {
                    id: second,
                    first: wording("A repo nobody serves names that repo.", answer, 22 * HOUR),
                    rewrites: Vec::new(),
                },
            ],
            answers: Vec::new(),
            built_differently: vec![plumage_kernel::BuiltDifferently {
                line: first,
                item: name("tickets"),
                by: plume("wren"),
                at: UnixMillis::new(30 * HOUR),
                how: line("It shows a line but asks nothing"),
                settled: Settlement::Agreed(agreed().id),
            }],
        }
    }

    fn page(steps: Vec<ItemStep>) -> FeaturePage {
        let cards = [detail(Vec::new()).card];
        FeaturePage::of(
            &name("tickets"),
            &cards,
            &[detail(steps)],
            &spec(),
            Some("Plumage".to_owned()),
            UnixMillis::new(40 * HOUR),
        )
        .unwrap()
    }

    fn built() -> Vec<ItemStep> {
        vec![
            ItemStep {
                kind: StepKind::Built,
                started_at: UnixMillis::new(HOUR),
                ended_at: Some(UnixMillis::new(5 * HOUR)),
            },
            ItemStep {
                kind: StepKind::Merged,
                started_at: UnixMillis::new(31 * HOUR),
                ended_at: None,
            },
        ]
    }

    #[test]
    fn the_events_are_numbered_in_time_order_and_say_who_answered() {
        let shown = page(built());
        let kinds: Vec<&EventKind> = shown.events.iter().map(|event| &event.kind).collect();
        assert_eq!(
            kinds,
            [&EventKind::Agreed, &EventKind::Question, &EventKind::Merged]
        );
        assert_eq!(shown.events[1].number, 2);
        let answer = shown.events[1].answer.as_ref().unwrap();
        assert!(answer.by.contains("claude, an agent, for tawny"));
        assert!(answer.by.ends_with("12 h later"));
        assert!(answer.by_agent);
        assert!(shown.events[1].choices[1].chosen);
        assert!(!shown.events[1].choices[0].chosen);
        assert_eq!(shown.events[1].did, "Added 1 line, changed 1 line");
        assert_eq!(shown.events[2].did, "No change to the spec");
    }

    #[test]
    fn each_line_says_what_changed_it_and_keeps_its_first_wording() {
        let shown = page(built());
        let kept = &shown.lines[0];
        assert!(kept.agreed_at_start);
        assert_eq!(kept.first, "Withdrawn work is not open.");
        assert_eq!(kept.now, "Withdrawn work is not listed.");
        assert_eq!(kept.was.as_deref(), Some("Withdrawn work is not open."));
        assert_eq!(kept.changed_by, Some(2));
        assert_eq!(kept.caused_by, [1, 2]);
        assert!(
            kept.flag
                .as_deref()
                .unwrap()
                .starts_with("Built differently, as agreed")
        );
        let added = &shown.lines[1];
        assert!(!added.agreed_at_start);
        assert_eq!(added.added_by, Some(2));
        assert_eq!(added.changed_by, None);
        assert_eq!(
            shown.left_out,
            [LeftOut {
                text: "The live terminal".to_owned(),
                decided_in: None
            }]
        );
    }

    #[test]
    fn the_timeline_marks_each_day_that_starts_after_it_began() {
        let shown = page(built());
        assert_eq!(
            shown.days,
            [PieceTick {
                label: "Today".to_owned(),
                place: 7_666
            }]
        );
    }

    #[test]
    fn a_feature_that_merged_ends_its_timeline_there() {
        let shown = page(built());
        assert!(
            shown
                .ended
                .as_deref()
                .unwrap()
                .starts_with("passed 1970-01-02")
        );
        assert_eq!(shown.stretches.last().unwrap().to, 10_000);
        assert_eq!(shown.events.last().unwrap().place, 10_000);
        assert!(shown.has_spec);
        assert_eq!(shown.project.as_deref(), Some("Plumage"));
    }

    #[test]
    fn work_with_no_spec_still_has_a_page() {
        let cards = [detail(Vec::new()).card];
        let empty = Spec {
            lines: Vec::new(),
            answers: Vec::new(),
            built_differently: Vec::new(),
        };
        let shown = FeaturePage::of(
            &name("tickets"),
            &cards,
            &[detail(Vec::new())],
            &empty,
            None,
            UnixMillis::new(40 * HOUR),
        )
        .unwrap();
        assert!(!shown.has_spec);
        assert_eq!(shown.lines.len(), 0);
        assert_eq!(shown.events.len(), 2);
    }

    #[test]
    fn a_failed_check_of_the_family_shows_when_who_and_why() {
        let mut verifying = detail(Vec::new());
        verifying.card = card("tickets-check");
        verifying.card.verifies = Some(name("tickets"));
        verifying.card.state = CardState::Done {
            plume: plume("kite"),
            at: UnixMillis::new(10 * HOUR),
            verdict: Some(Verdict::Fail),
            craft: None,
        };
        verifying.questions = Vec::new();
        verifying.answered_by = Vec::new();
        verifying.decision = None;
        verifying.result = Some(crate::WorkResult {
            summary: Prose::parse("A waiting ticket still showed a tick.").unwrap(),
            final_commit: None,
            checked: None,
        });
        let cards = [detail(Vec::new()).card, verifying.card.clone()];
        let shown = FeaturePage::of(
            &name("tickets"),
            &cards,
            &[detail(built()), verifying],
            &spec(),
            None,
            UnixMillis::new(40 * HOUR),
        )
        .unwrap();
        let failed = shown
            .events
            .iter()
            .find(|event| event.kind == EventKind::FailedCheck)
            .unwrap();
        assert_eq!(failed.at, UnixMillis::new(10 * HOUR));
        assert!(failed.when.ends_with("found by kite"));
        assert_eq!(failed.body, "A waiting ticket still showed a tick.");
        assert!(shown.events.windows(2).all(|pair| pair[0].at <= pair[1].at));
    }

    #[test]
    fn a_name_with_no_detail_has_no_page() {
        let cards = [card("tickets")];
        let empty = Spec {
            lines: Vec::new(),
            answers: Vec::new(),
            built_differently: Vec::new(),
        };
        assert!(
            FeaturePage::of(
                &name("tickets"),
                &cards,
                &[],
                &empty,
                None,
                UnixMillis::new(0)
            )
            .is_none()
        );
    }
}
