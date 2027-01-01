use std::collections::BTreeSet;

use plumage_kernel::{
    Decision, ItemKind, ItemName, Micros, PlumeName, SessionCost, StepKind, Title, UnixMillis,
    Verdict,
};

use crate::under_way::{family_of, stretches_between};
use crate::{Card, CardState, ItemDetail, ItemStep, RunCost, Stretch, dollars, span_label};

const HOUR_MS: i64 = 3_600_000;
const DAY_MS: i64 = 24 * HOUR_MS;
const MOST_TICKS: usize = 8;
const WEEKDAYS: [&str; 7] = [
    "Sunday",
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
];

pub(crate) fn when_label(at: UnixMillis) -> String {
    let in_day = at.get().rem_euclid(DAY_MS);
    format!(
        "{} {:02}:{:02}",
        crate::date_label(at),
        in_day / HOUR_MS,
        (in_day % HOUR_MS) / 60_000
    )
}

fn day_name(at: UnixMillis, now: UnixMillis, full: bool) -> String {
    let day = at.get().div_euclid(DAY_MS);
    let back = now.get().div_euclid(DAY_MS) - day;
    if back == 0 {
        return if full { "today" } else { "Today" }.to_owned();
    }
    if !(-6..7).contains(&back) {
        return crate::date_label(at);
    }
    let weekday = WEEKDAYS
        .get(usize::try_from((day + 4).rem_euclid(7)).unwrap_or(0))
        .copied()
        .unwrap_or_default();
    if full {
        weekday.to_owned()
    } else {
        weekday.chars().take(3).collect()
    }
}

const COUNT_WORDS: [&str; 13] = [
    "no", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten", "eleven",
    "twelve",
];

pub(crate) fn count_words(count: usize) -> String {
    COUNT_WORDS
        .get(count)
        .map_or_else(|| count.to_string(), |words| (*words).to_owned())
}

pub(crate) fn capitalized(words: &str) -> String {
    let mut letters = words.chars();
    match letters.next() {
        Some(first) => first.to_uppercase().chain(letters).collect(),
        None => String::new(),
    }
}

pub(crate) fn when_since(at: UnixMillis, now: UnixMillis) -> String {
    format!("{} {}", day_name(at, now, false), clock_label(at))
}

fn clock_label(at: UnixMillis) -> String {
    let in_day = at.get().rem_euclid(DAY_MS);
    format!("{:02}:{:02}", in_day / HOUR_MS, (in_day % HOUR_MS) / 60_000)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionRef {
    pub plume: PlumeName,
    pub began: UnixMillis,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PieceLog {
    pub at: String,
    pub text: String,
    pub failed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PieceStep {
    pub kind: StepKind,
    pub started_at: UnixMillis,
    pub ended_at: Option<UnixMillis>,
    pub when: String,
    pub title: String,
    pub who: String,
    pub took: String,
    pub say: String,
    pub log: Vec<PieceLog>,
    pub sessions: Vec<SessionRef>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Piece {
    pub name: ItemName,
    pub title: Title,
    pub feature: Option<ItemName>,
    pub project: Option<String>,
    pub summary: String,
    pub steps: Vec<PieceStep>,
}

fn members_of<'a>(
    root: &ItemName,
    cards: &[Card],
    details: &'a [ItemDetail],
) -> Vec<&'a ItemDetail> {
    let family = family_of(cards, root);
    details
        .iter()
        .filter(|detail| family.iter().any(|card| card.name == detail.card.name))
        .collect()
}

fn inside(step: &ItemStep, at: UnixMillis) -> bool {
    at >= step.started_at && step.ended_at.is_none_or(|end| at < end)
}

fn has_session(kind: StepKind) -> bool {
    matches!(kind, StepKind::Built | StepKind::Checked | StepKind::Fixed)
}

fn begun_in(step: &ItemStep, at: UnixMillis) -> bool {
    inside(step, at) || (at == step.started_at && step.ended_at == Some(at))
}

fn sessions_in<'a>(step: &ItemStep, members: &[&'a ItemDetail]) -> Vec<&'a RunCost> {
    if !has_session(step.kind) {
        return Vec::new();
    }
    let mut found: Vec<&RunCost> = Vec::new();
    for run in members
        .iter()
        .flat_map(|detail| &detail.sessions)
        .filter(|run| begun_in(step, run.started_at))
    {
        if !found
            .iter()
            .any(|seen| seen.plume == run.plume && seen.started_at == run.started_at)
        {
            found.push(run);
        }
    }
    found.sort_by_key(|run| run.started_at);
    found
}

fn craft(run: &RunCost) -> String {
    match &run.model {
        Some(model) => format!("{}, on {} {model}", run.plume, run.harness),
        None => format!("{}, on {}", run.plume, run.harness),
    }
}

fn spent(runs: &[&RunCost]) -> Option<String> {
    if runs.is_empty() {
        return None;
    }
    let mut total = Micros(0);
    for run in runs {
        match run.cost {
            SessionCost::Priced(money) => total = total + money,
            SessionCost::Unpriced | SessionCost::NotReported => {
                return Some("cost not reported".to_owned());
            }
        }
    }
    Some(dollars(total))
}

fn who_of(kind: StepKind, runs: &[&RunCost]) -> String {
    match kind {
        StepKind::WorkedOut => "you and Aerie".to_owned(),
        StepKind::Merged => "Plumage".to_owned(),
        StepKind::WaitingForPerson => "you".to_owned(),
        StepKind::Waiting => String::new(),
        StepKind::Built | StepKind::Checked | StepKind::Fixed => {
            let mut named: Vec<String> = Vec::new();
            for run in runs {
                let text = craft(run);
                if !named.contains(&text) {
                    named.push(text);
                }
            }
            named.join("; ")
        }
    }
}

fn sent_back(step: &ItemStep, after: &[ItemStep], members: &[&ItemDetail]) -> bool {
    let failed_check = members
        .iter()
        .filter(|detail| detail.card.verifies.is_some())
        .filter(|detail| {
            matches!(
                detail.card.state,
                CardState::Done {
                    verdict: Some(Verdict::Fail),
                    ..
                }
            )
        })
        .filter_map(|detail| detail.result.as_ref())
        .filter_map(|result| result.checked.as_ref())
        .any(|checked| inside(step, checked.at));
    let fixed_next = after
        .iter()
        .take_while(|later| !matches!(later.kind, StepKind::Checked | StepKind::Merged))
        .any(|later| later.kind == StepKind::Fixed);
    failed_check || fixed_next
}

fn title_of(step: &ItemStep, after: &[ItemStep], members: &[&ItemDetail]) -> String {
    match step.kind {
        StepKind::WorkedOut => "Agreed in the chat".to_owned(),
        StepKind::Waiting => "Waited for a plume".to_owned(),
        StepKind::Built => "Built".to_owned(),
        StepKind::Fixed => "Fixed".to_owned(),
        StepKind::WaitingForPerson => "Waiting for you".to_owned(),
        StepKind::Merged => "Merged".to_owned(),
        StepKind::Checked if sent_back(step, after, members) => "Checked, and sent back".to_owned(),
        StepKind::Checked if step.ended_at.is_some() || !after.is_empty() => {
            "Checked, and passed".to_owned()
        }
        StepKind::Checked => "Being checked".to_owned(),
    }
}

fn say_of(step: &ItemStep, top: &ItemDetail, members: &[&ItemDetail]) -> String {
    let progress = || {
        members
            .iter()
            .flat_map(|detail| &detail.progress)
            .filter(|entry| inside(step, entry.at))
            .max_by_key(|entry| entry.at)
            .map(|entry| entry.done.as_str().to_owned())
    };
    let checked = || {
        members
            .iter()
            .filter(|detail| detail.card.verifies.is_some())
            .filter_map(|detail| detail.result.as_ref())
            .filter(|result| {
                result
                    .checked
                    .as_ref()
                    .is_some_and(|checked| inside(step, checked.at))
            })
            .map(|result| result.summary.as_str().to_owned())
            .next_back()
    };
    match step.kind {
        StepKind::WorkedOut => top.decision.as_ref().map_or_else(
            || "The piece was written after it was agreed in the chat.".to_owned(),
            |decision| decision.ruling().decided.as_str().to_owned(),
        ),
        StepKind::Waiting => "It waited for a plume to take it.".to_owned(),
        StepKind::WaitingForPerson => "Nothing moved until you answered or allowed it.".to_owned(),
        StepKind::Built | StepKind::Fixed => {
            progress().unwrap_or_else(|| "The plume did not write down what it did.".to_owned())
        }
        StepKind::Checked => checked()
            .or_else(progress)
            .unwrap_or_else(|| "A fresh session checked the work.".to_owned()),
        StepKind::Merged => {
            "Plumage put it on top of the latest main, waited for the checks there, and merged it."
                .to_owned()
        }
    }
}

fn log_of(step: &ItemStep, members: &[&ItemDetail]) -> Vec<PieceLog> {
    let mut lines: Vec<(UnixMillis, PieceLog)> = Vec::new();
    for entry in members.iter().flat_map(|detail| &detail.progress) {
        if inside(step, entry.at) {
            lines.push((
                entry.at,
                PieceLog {
                    at: clock_label(entry.at),
                    text: entry.done.as_str().to_owned(),
                    failed: false,
                },
            ));
        }
    }
    for checked in members
        .iter()
        .filter_map(|detail| detail.result.as_ref())
        .filter_map(|result| result.checked.as_ref())
        .filter(|checked| inside(step, checked.at))
    {
        for run in &checked.runs {
            lines.push((
                checked.at,
                PieceLog {
                    at: clock_label(checked.at),
                    text: if run.passed {
                        format!("{}: passed", run.command)
                    } else {
                        format!("{}: failed", run.command)
                    },
                    failed: !run.passed,
                },
            ));
        }
    }
    lines.sort_by_key(|(at, _)| *at);
    lines.into_iter().map(|(_, line)| line).collect()
}

fn step_of(
    step: &ItemStep,
    after: &[ItemStep],
    top: &ItemDetail,
    members: &[&ItemDetail],
    now: UnixMillis,
) -> PieceStep {
    let runs = sessions_in(step, members);
    let end = step.ended_at.unwrap_or(now);
    let lasted = span_label(end.since(step.started_at));
    let took = match spent(&runs) {
        _ if step.kind == StepKind::WorkedOut => String::new(),
        Some(money) => format!("{lasted}, {money}"),
        None => lasted,
    };
    PieceStep {
        kind: step.kind,
        started_at: step.started_at,
        ended_at: step.ended_at,
        when: when_since(step.started_at, now),
        title: title_of(step, after, members),
        who: who_of(step.kind, &runs),
        took,
        say: say_of(step, top, members),
        log: log_of(step, members),
        sessions: runs
            .iter()
            .map(|run| SessionRef {
                plume: run.plume.clone(),
                began: run.started_at,
            })
            .collect(),
    }
}

fn summary_of(top: &ItemDetail, members: &[&ItemDetail], now: UnixMillis) -> String {
    let plumes: BTreeSet<&PlumeName> = members
        .iter()
        .flat_map(|detail| &detail.sessions)
        .map(|run| &run.plume)
        .collect();
    let sent_back = top
        .steps
        .iter()
        .filter(|step| step.kind == StepKind::Fixed)
        .count();
    let how = format!(
        "It went through {} {} and was sent back {}.",
        count_words(plumes.len()),
        if plumes.len() == 1 { "plume" } else { "plumes" },
        match sent_back {
            0 => "no times".to_owned(),
            1 => "once".to_owned(),
            many => format!("{many} times"),
        }
    );
    match top.steps.iter().find(|step| step.kind == StepKind::Merged) {
        Some(merged) => format!(
            "Merged {} {}. {how}",
            day_name(merged.started_at, now, true),
            clock_label(merged.started_at)
        ),
        None => format!(
            "Under way since {}, {} so far. {how}",
            when_since(
                top.steps
                    .first()
                    .map_or(top.card.added_at, |s| s.started_at),
                now
            ),
            span_label(
                now.since(
                    top.steps
                        .first()
                        .map_or(top.card.added_at, |s| s.started_at)
                )
            )
        ),
    }
}

fn first_built(top: &ItemDetail) -> Option<UnixMillis> {
    top.steps
        .iter()
        .find(|step| step.kind == StepKind::Built)
        .map(|step| step.started_at)
}

fn came_first(
    top: &ItemDetail,
    feature: Option<&ItemName>,
    cards: &[Card],
    details: &[ItemDetail],
) -> Option<String> {
    let waited = top
        .steps
        .iter()
        .take_while(|step| step.kind != StepKind::Built)
        .find(|step| step.kind == StepKind::Waiting)?;
    let others = pieces_of(cards, feature?);
    let before = others
        .iter()
        .filter(|other| **other != top.card.name)
        .filter_map(|other| details.iter().find(|detail| &detail.card.name == other))
        .filter_map(first_built)
        .filter(|began| waited.ended_at.is_none_or(|end| *began < end))
        .count();
    match before {
        0 => None,
        1 => Some("one other piece came first".to_owned()),
        many => Some(format!("{} other pieces came first", count_words(many))),
    }
}

impl Piece {
    pub fn of(
        root: &ItemName,
        feature: Option<ItemName>,
        cards: &[Card],
        details: &[ItemDetail],
        project: Option<String>,
        now: UnixMillis,
    ) -> Option<Self> {
        let top = details.iter().find(|detail| &detail.card.name == root)?;
        let members = members_of(root, cards, details);
        let mut steps: Vec<PieceStep> = top
            .steps
            .iter()
            .enumerate()
            .map(|(at, step)| {
                step_of(
                    step,
                    top.steps.get(at + 1..).unwrap_or_default(),
                    top,
                    &members,
                    now,
                )
            })
            .collect();
        if let Some(words) = came_first(top, feature.as_ref(), cards, details)
            && let Some(waited) = steps.iter_mut().find(|step| step.kind == StepKind::Waiting)
        {
            waited.who = words;
        }
        Some(Self {
            name: top.card.name.clone(),
            title: top.card.title.clone(),
            feature,
            project,
            summary: summary_of(top, &members, now),
            steps,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PieceSpan {
    pub stretch: Stretch,
    pub who: Option<PlumeName>,
    pub words: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PieceRow {
    pub name: ItemName,
    pub title: Title,
    pub spans: Vec<PieceSpan>,
    pub state: String,
    pub merged: bool,
    pub at_work: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TimeShare {
    pub kind: StepKind,
    pub words: String,
    pub millis: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PieceTick {
    pub label: String,
    pub place: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PieceSaid {
    pub place: u32,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FeaturePieces {
    pub name: ItemName,
    pub title: Title,
    pub project: Option<String>,
    pub summary: String,
    pub rows: Vec<PieceRow>,
    pub where_time: Vec<TimeShare>,
    pub ticks: Vec<PieceTick>,
    pub said: Vec<PieceSaid>,
    pub now_at: String,
}

const SHARE_KINDS: [StepKind; 4] = [
    StepKind::Built,
    StepKind::Checked,
    StepKind::Fixed,
    StepKind::Waiting,
];

fn share_place(kind: StepKind) -> usize {
    SHARE_KINDS
        .iter()
        .position(|shown| *shown == kind)
        .unwrap_or(SHARE_KINDS.len())
}

fn share_name(kind: StepKind) -> &'static str {
    match kind {
        StepKind::Fixed => "fixed again",
        StepKind::WorkedOut
        | StepKind::Waiting
        | StepKind::Built
        | StepKind::Checked
        | StepKind::WaitingForPerson
        | StepKind::Merged => kind.name(),
    }
}

fn is_root(card: &Card, cards: &[Card]) -> bool {
    card.reworks.is_none()
        && card.verifies.is_none()
        && cards.iter().any(|other| other.name == card.name)
}

pub fn pieces_of(cards: &[Card], feature: &ItemName) -> Vec<ItemName> {
    let head = cards.iter().find(|card| &card.name == feature);
    let work = head
        .and_then(|card| card.decided_in.as_ref())
        .map(|decision| decision.work().clone());
    let project = head.map(|card| &card.project);
    let mut roots: Vec<&Card> = cards
        .iter()
        .filter(|card| card.kind == ItemKind::Work && is_root(card, cards))
        .filter(|card| {
            &card.name == feature
                || project.is_some_and(|project| &card.project == project)
                    && work.as_ref().is_some_and(|work| {
                        card.decided_in
                            .as_ref()
                            .is_some_and(|decision| decision.work() == work)
                    })
        })
        .collect();
    roots.sort_by_key(|card| card.added_at);
    roots.into_iter().map(|card| card.name.clone()).collect()
}

fn waits_on_words(top: &ItemDetail, cards: &[Card]) -> Option<String> {
    let titles: Vec<&str> = top
        .card
        .needs
        .iter()
        .filter_map(|need| {
            cards
                .iter()
                .find(|card| &card.name == need && card.project == top.card.project)
        })
        .filter(|card| !matches!(card.state, CardState::Done { .. }))
        .map(|card| card.title.as_str())
        .collect();
    match titles.as_slice() {
        [] => None,
        [only] => Some(format!("waits on {only}")),
        [first, rest @ ..] => Some(format!("waits on {first} and {} more", rest.len())),
    }
}

fn mark_state(top: &ItemDetail, cards: &[Card], now: UnixMillis) -> (String, bool, bool) {
    let merged = top.steps.iter().find(|s| s.kind == StepKind::Merged);
    if let Some(step) = merged {
        return (
            format!("merged {}", when_since(step.started_at, now)),
            true,
            false,
        );
    }
    match top.steps.last() {
        Some(step) => {
            let since = span_label(now.since(step.started_at));
            let at_work = matches!(
                step.kind,
                StepKind::Built | StepKind::Fixed | StepKind::Checked
            );
            let words = match step.kind {
                StepKind::Built => format!("being built, {since}"),
                StepKind::Fixed => format!("being fixed, {since}"),
                StepKind::Checked => format!("being checked, {since}"),
                StepKind::WaitingForPerson => format!("waiting for you, {since}"),
                StepKind::Waiting => {
                    waits_on_words(top, cards).unwrap_or_else(|| format!("waiting, {since}"))
                }
                StepKind::WorkedOut => format!("being worked out, {since}"),
                StepKind::Merged => "merged".to_owned(),
            };
            (words, false, at_work)
        }
        None => ("not started".to_owned(), false, false),
    }
}

fn bar_words(step: &ItemStep, runs: &[&RunCost], end: UnixMillis) -> String {
    let named = match runs.first() {
        Some(run) => format!("{}, ", run.plume),
        None => String::new(),
    };
    format!(
        "{named}{}, {}",
        step.kind.name(),
        span_label(step.ended_at.unwrap_or(end).since(step.started_at))
    )
}

pub(crate) fn ticks_between(began: UnixMillis, end: UnixMillis, now: UnixMillis) -> Vec<PieceTick> {
    let span = (end.get() - began.get()).max(1);
    let place = |at: i64| {
        u32::try_from(((at - began.get()) * 10_000 / span).clamp(0, 10_000)).unwrap_or(10_000)
    };
    let mut ticks = vec![PieceTick {
        label: when_since(began, now),
        place: 0,
    }];
    let mut day = (began.get().div_euclid(DAY_MS) + 1) * DAY_MS;
    while day < end.get() && ticks.len() < MOST_TICKS {
        ticks.push(PieceTick {
            label: day_name(UnixMillis::new(day), now, false),
            place: place(day),
        });
        day += DAY_MS;
    }
    ticks
}

fn row_of(
    top: &ItemDetail,
    cards: &[Card],
    details: &[ItemDetail],
    (began, end): (UnixMillis, UnixMillis),
    now: UnixMillis,
    share: &mut Vec<(StepKind, i64)>,
) -> PieceRow {
    let members = members_of(&top.card.name, cards, details);
    let stretches = stretches_between(&top.steps, began, end);
    let spans = top
        .steps
        .iter()
        .zip(stretches)
        .map(|(step, stretch)| {
            let runs = sessions_in(step, &members);
            let lasted = step.ended_at.unwrap_or(end).since(step.started_at);
            let millis = i64::try_from(lasted.as_millis()).unwrap_or(i64::MAX);
            match share.iter_mut().find(|(kind, _)| *kind == step.kind) {
                Some((_, total)) => *total += millis,
                None => share.push((step.kind, millis)),
            }
            PieceSpan {
                stretch,
                who: runs.first().map(|run| run.plume.clone()),
                words: bar_words(step, &runs, end),
            }
        })
        .collect();
    let (state, merged, at_work) = mark_state(top, cards, now);
    PieceRow {
        name: top.card.name.clone(),
        title: top.card.title.clone(),
        spans,
        state,
        merged,
        at_work,
    }
}

impl FeaturePieces {
    pub fn of(
        feature: &ItemName,
        cards: &[Card],
        details: &[ItemDetail],
        project: Option<String>,
        now: UnixMillis,
    ) -> Option<Self> {
        let head = details.iter().find(|detail| &detail.card.name == feature)?;
        let roots: Vec<&ItemDetail> = pieces_of(cards, feature)
            .iter()
            .filter_map(|root| details.iter().find(|detail| &detail.card.name == root))
            .collect();
        let began = roots
            .iter()
            .filter_map(|top| top.steps.first().map(|step| step.started_at))
            .min()
            .unwrap_or(head.card.added_at);
        let all_in = roots
            .iter()
            .all(|top| top.steps.iter().any(|step| step.kind == StepKind::Merged));
        let end = if all_in {
            roots
                .iter()
                .filter_map(|top| top.steps.last().map(|step| step.started_at))
                .max()
                .unwrap_or(now)
        } else {
            now
        };
        let mut share: Vec<(StepKind, i64)> = Vec::new();
        let rows: Vec<PieceRow> = roots
            .iter()
            .map(|top| row_of(top, cards, details, (began, end), now, &mut share))
            .collect();
        let in_count = rows.iter().filter(|row| row.merged).count();
        let summary = format!(
            "{} of {} {} {} in.",
            if in_count == 0 {
                "None".to_owned()
            } else {
                capitalized(&count_words(in_count))
            },
            count_words(rows.len()),
            if rows.len() == 1 { "piece" } else { "pieces" },
            if in_count == 1 || rows.len() == 1 {
                "is"
            } else {
                "are"
            },
        );
        let span = (end.get() - began.get()).max(1);
        let mut decisions: Vec<&Decision> = Vec::new();
        for decision in roots.iter().filter_map(|top| top.decision.as_ref()) {
            if !decisions.iter().any(|seen| seen.id == decision.id) {
                decisions.push(decision);
            }
        }
        let said = decisions
            .into_iter()
            .map(|decision| {
                let at = decision.first.at;
                PieceSaid {
                    place: u32::try_from(
                        ((at.get() - began.get()) * 10_000 / span).clamp(0, 10_000),
                    )
                    .unwrap_or(0),
                    text: decision.ruling().decided.as_str().to_owned(),
                }
            })
            .collect();
        share.sort_by_key(|(kind, _)| share_place(*kind));
        Some(Self {
            name: head.card.name.clone(),
            title: head.card.title.clone(),
            project,
            summary,
            rows,
            where_time: share
                .into_iter()
                .filter(|(kind, _)| share_place(*kind) < SHARE_KINDS.len())
                .map(|(kind, millis)| TimeShare {
                    kind,
                    words: format!(
                        "{} {}",
                        span_label(std::time::Duration::from_millis(
                            u64::try_from(millis).unwrap_or(0)
                        )),
                        share_name(kind)
                    ),
                    millis,
                })
                .collect(),
            ticks: ticks_between(began, end, now),
            said,
            now_at: when_since(now, now),
        })
    }
}

#[cfg(test)]
mod tests {
    use plumage_kernel::{
        CheckCommand, Decision, DecisionId, ItemCost, ItemKind, ItemLevel, ItemName, Line, Micros,
        PlumeName, ProjectId, Prose, Recorded, Ruling, SessionCost, StepKind, Title, UnixMillis,
        Verdict, WorkId,
    };

    use super::{FeaturePieces, Piece, pieces_of};
    use crate::{
        Brief, Card, CardState, CheckRun, Checked, ItemDetail, ItemStep, Links, ProgressEntry,
        RunCost, WorkResult,
    };

    const HOUR: i64 = 3_600_000;

    fn name(raw: &str) -> ItemName {
        ItemName::parse(raw).unwrap()
    }

    fn plume(raw: &str) -> PlumeName {
        PlumeName::parse(raw).unwrap()
    }

    fn card(raw: &str, work: Option<&str>) -> Card {
        Card {
            name: name(raw),
            title: Title::parse("Designs drawn in the chat").unwrap(),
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
            repo_gap: None,
            needs: Vec::new(),
            reworks: None,
            decided_in: work.map(|work| DecisionId::of(&WorkId::parse(work).unwrap(), 1)),
            decision: None,
            claimed_before: false,
            picked_up_at: None,
            given_up: Vec::new(),
            held_back: Vec::new(),
            after_merge: None,
            merge_wait: None,
            design: None,
            project: None,
            suspended: None,
            waits_on_suspended: Vec::new(),
        }
    }

    fn step(kind: StepKind, from: i64, to: Option<i64>) -> ItemStep {
        ItemStep {
            kind,
            started_at: UnixMillis::new(from * HOUR),
            ended_at: to.map(|to| UnixMillis::new(to * HOUR)),
        }
    }

    fn run(who: &str, at: i64, cost: SessionCost) -> RunCost {
        RunCost {
            item: None,
            work: None,
            plume: plume(who),
            harness: "codex".to_owned(),
            model: Some("gpt".to_owned()),
            started_at: UnixMillis::new(at * HOUR),
            tokens: None,
            cost,
        }
    }

    fn detail(raw: &str, work: Option<&str>, steps: Vec<ItemStep>) -> ItemDetail {
        ItemDetail {
            now: UnixMillis::new(100 * HOUR),
            card: card(raw, work),
            brief: Brief::default(),
            links: Links::default(),
            progress: Vec::new(),
            reported: None,
            observed: None,
            result: None,
            questions: Vec::new(),
            answered_by: Vec::new(),
            decision: None,
            edits: Vec::new(),
            repos: Vec::new(),
            sessions: Vec::new(),
            cost: ItemCost::default(),
            shared_design: Vec::new(),
            taking: None,
            steps,
        }
    }

    fn built_and_fixed() -> ItemDetail {
        let mut own = detail(
            "pictures",
            Some("designs"),
            vec![
                step(StepKind::Waiting, 0, Some(10)),
                step(StepKind::Built, 10, Some(14)),
                step(StepKind::Checked, 14, Some(16)),
                step(StepKind::Fixed, 16, Some(18)),
                step(StepKind::Checked, 18, Some(20)),
                step(StepKind::Merged, 20, None),
            ],
        );
        own.sessions = vec![
            run("kite", 11, SessionCost::Priced(Micros(840_000))),
            run("wren", 14, SessionCost::Priced(Micros(210_000))),
            run("finch", 17, SessionCost::NotReported),
            run("wren", 19, SessionCost::Priced(Micros(180_000))),
        ];
        own.progress = vec![ProgressEntry {
            plume: plume("kite"),
            at: UnixMillis::new(13 * HOUR),
            done: Prose::parse("Added the picture step.").unwrap(),
            learned: None,
            left: None,
            branch: None,
            commit: None,
        }];
        own
    }

    #[test]
    fn a_piece_has_a_step_for_each_of_its_steps_with_who_did_it_and_what_it_cost() {
        let own = built_and_fixed();
        let cards = vec![own.card.clone()];
        let piece = Piece::of(
            &name("pictures"),
            None,
            &cards,
            &[own],
            None,
            UnixMillis::new(30 * HOUR),
        )
        .unwrap();
        let titles: Vec<&str> = piece.steps.iter().map(|step| step.title.as_str()).collect();
        assert_eq!(
            titles,
            [
                "Waited for a plume",
                "Built",
                "Checked, and sent back",
                "Fixed",
                "Checked, and passed",
                "Merged"
            ]
        );
        assert_eq!(piece.steps[1].who, "kite, on codex gpt");
        assert_eq!(piece.steps[1].took, "4 h, $0.84");
        assert_eq!(piece.steps[3].took, "2 h, cost not reported");
        assert_eq!(piece.steps[5].who, "Plumage");
        assert_eq!(piece.steps[1].say, "Added the picture step.");
        assert_eq!(piece.steps[1].log.len(), 1);
        assert_eq!(piece.steps[1].sessions.len(), 1);
        assert_eq!(piece.steps[0].sessions.len(), 0);
        assert!(piece.summary.contains("three plumes"), "{}", piece.summary);
        assert!(
            piece.summary.contains("sent back once"),
            "{}",
            piece.summary
        );
    }

    #[test]
    fn a_check_is_sent_back_even_when_a_wait_comes_before_the_fix() {
        let own = detail(
            "pictures",
            None,
            vec![
                step(StepKind::Built, 0, Some(4)),
                step(StepKind::Checked, 4, Some(6)),
                step(StepKind::Waiting, 6, Some(9)),
                step(StepKind::Fixed, 9, Some(11)),
                step(StepKind::Checked, 11, Some(12)),
                step(StepKind::Merged, 12, None),
            ],
        );
        let cards = vec![own.card.clone()];
        let piece = Piece::of(
            &name("pictures"),
            None,
            &cards,
            &[own],
            None,
            UnixMillis::new(30 * HOUR),
        )
        .unwrap();
        assert_eq!(piece.steps[1].title, "Checked, and sent back");
        assert_eq!(piece.steps[4].title, "Checked, and passed");
    }

    #[test]
    fn a_check_with_a_failed_verdict_is_sent_back_before_any_fix_exists() {
        let own = detail(
            "pictures",
            None,
            vec![
                step(StepKind::Built, 0, Some(4)),
                step(StepKind::Checked, 4, Some(6)),
                step(StepKind::WaitingForPerson, 6, None),
            ],
        );
        let mut check = detail("verify-pictures", None, Vec::new());
        check.card.verifies = Some(name("pictures"));
        check.card.reworks = None;
        check.card.state = CardState::Done {
            plume: plume("wren"),
            at: UnixMillis::new(6 * HOUR),
            verdict: Some(Verdict::Fail),
            craft: None,
        };
        check.result = Some(WorkResult {
            summary: Prose::parse("It fails.").unwrap(),
            final_commit: None,
            checked: Some(Checked {
                at: UnixMillis::new(5 * HOUR),
                runs: vec![CheckRun {
                    command: CheckCommand::parse("just test").unwrap(),
                    passed: false,
                    output: None,
                }],
            }),
        });
        let mut verifying = check.card.clone();
        verifying.verifies = Some(name("pictures"));
        let cards = vec![own.card.clone(), verifying];
        let piece = Piece::of(
            &name("pictures"),
            None,
            &cards,
            &[own, check],
            None,
            UnixMillis::new(30 * HOUR),
        )
        .unwrap();
        assert_eq!(piece.steps[1].title, "Checked, and sent back");
        let failed: Vec<&str> = piece.steps[1]
            .log
            .iter()
            .filter(|line| line.failed)
            .map(|line| line.text.as_str())
            .collect();
        assert_eq!(failed, ["just test: failed"]);
    }

    #[test]
    fn a_session_known_to_the_root_and_its_rework_is_counted_once() {
        let mut own = detail(
            "pictures",
            None,
            vec![
                step(StepKind::Built, 0, Some(4)),
                step(StepKind::Waiting, 4, Some(6)),
                step(StepKind::Fixed, 6, Some(8)),
            ],
        );
        let kite = run("kite", 1, SessionCost::Priced(Micros(500_000)));
        let finch = run("finch", 7, SessionCost::Priced(Micros(300_000)));
        own.sessions = vec![kite.clone(), finch.clone()];
        let mut rework = detail("pictures-rework-1", None, Vec::new());
        rework.card.reworks = Some(name("pictures"));
        rework.sessions = vec![finch];
        let cards = vec![own.card.clone(), rework.card.clone()];
        let piece = Piece::of(
            &name("pictures"),
            None,
            &cards,
            &[own, rework],
            None,
            UnixMillis::new(30 * HOUR),
        )
        .unwrap();
        assert_eq!(piece.steps[2].sessions.len(), 1);
        assert_eq!(piece.steps[2].took, "2 h, $0.30");
        assert_eq!(piece.steps[0].sessions.len(), 1);
        assert_eq!(piece.steps[1].sessions.len(), 0);
        assert_eq!(piece.steps[1].who, "");
    }

    #[test]
    fn a_decision_shared_by_pieces_is_said_once_on_the_timeline() {
        let decision = Decision {
            id: DecisionId::of(&WorkId::parse("designs").unwrap(), 1),
            answers: None,
            first: Recorded {
                by: plume("tawny"),
                at: UnixMillis::new(HOUR),
                ruling: Ruling {
                    decided: Line::parse("Every design shows as a picture.").unwrap(),
                    why: Prose::parse("To see it.").unwrap(),
                    considered: Vec::new(),
                },
            },
            edits: Vec::new(),
        };
        let mut one = detail(
            "one",
            Some("designs"),
            vec![step(StepKind::Waiting, 0, None)],
        );
        one.decision = Some(decision.clone());
        let mut two = detail(
            "two",
            Some("designs"),
            vec![step(StepKind::Waiting, 0, None)],
        );
        two.decision = Some(decision);
        let cards = vec![one.card.clone(), two.card.clone()];
        let pieces = FeaturePieces::of(
            &name("one"),
            &cards,
            &[one, two],
            None,
            UnixMillis::new(30 * HOUR),
        )
        .unwrap();
        assert_eq!(pieces.said.len(), 1);
    }

    #[test]
    fn a_piece_that_is_not_known_has_no_page() {
        assert_eq!(
            Piece::of(&name("nothing"), None, &[], &[], None, UnixMillis::new(0)),
            None
        );
    }

    #[test]
    fn the_pieces_of_a_feature_are_the_items_agreed_in_the_same_chat() {
        let mut first = card("one", Some("designs"));
        first.added_at = UnixMillis::new(5);
        let second = card("two", Some("designs"));
        let other = card("three", Some("elsewhere"));
        let mut check = card("one-check", Some("designs"));
        check.verifies = Some(name("one"));
        let cards = vec![first, second, other, check];
        assert_eq!(
            pieces_of(&cards, &name("one")),
            vec![name("two"), name("one")]
        );
        assert_eq!(pieces_of(&cards, &name("three")), vec![name("three")]);
    }

    #[test]
    fn a_feature_shows_its_pieces_on_one_timeline_and_where_the_time_went() {
        let own = built_and_fixed();
        let waiting = detail(
            "later",
            Some("designs"),
            vec![step(StepKind::Waiting, 0, None)],
        );
        let cards = vec![own.card.clone(), waiting.card.clone()];
        let pieces = FeaturePieces::of(
            &name("pictures"),
            &cards,
            &[own, waiting],
            Some("Plumage".to_owned()),
            UnixMillis::new(30 * HOUR),
        )
        .unwrap();
        assert_eq!(pieces.rows.len(), 2);
        assert_eq!(pieces.summary, "One of two pieces is in.");
        let row = pieces.rows.iter().find(|row| row.merged).unwrap();
        assert_eq!(row.spans.len(), 6);
        assert_eq!(row.spans[1].who, Some(plume("kite")));
        let later = pieces.rows.iter().find(|row| !row.merged).unwrap();
        assert!(later.state.starts_with("waiting"), "{}", later.state);
        assert!(
            pieces
                .where_time
                .iter()
                .any(|share| share.kind == StepKind::Built && share.words == "4 h built")
        );
        assert_eq!(pieces.ticks[0].place, 0);
        assert!(pieces.ticks.len() > 1);
    }

    #[test]
    fn a_feature_that_is_not_known_has_no_pieces() {
        assert_eq!(
            FeaturePieces::of(&name("nothing"), &[], &[], None, UnixMillis::new(0)),
            None
        );
    }

    fn feature_of(own: ItemDetail, others: Vec<ItemDetail>, now: i64) -> FeaturePieces {
        let mut all = vec![own];
        all.extend(others);
        let cards: Vec<Card> = all.iter().map(|one| one.card.clone()).collect();
        FeaturePieces::of(
            &name("pictures"),
            &cards,
            &all,
            None,
            UnixMillis::new(now * HOUR),
        )
        .unwrap()
    }

    #[test]
    fn days_read_as_weekdays_and_today_not_as_dates() {
        let own = built_and_fixed();
        let cards = vec![own.card.clone()];
        let piece = Piece::of(
            &name("pictures"),
            None,
            &cards,
            std::slice::from_ref(&own),
            None,
            UnixMillis::new(30 * HOUR),
        )
        .unwrap();
        assert_eq!(piece.steps[1].when, "Thu 10:00");
        assert_eq!(
            piece.summary.split(". ").next(),
            Some("Merged Thursday 20:00")
        );
        let pieces = feature_of(own, Vec::new(), 30);
        assert_eq!(pieces.ticks[0].label, "Thu 00:00");
        assert_eq!(pieces.now_at, "Today 06:00");
        assert_eq!(pieces.rows[0].state, "merged Thu 20:00");
        let later = Piece::of(
            &name("pictures"),
            None,
            &cards,
            &[built_and_fixed()],
            None,
            UnixMillis::new(26 * HOUR),
        )
        .unwrap();
        assert_eq!(later.steps[5].when, "Thu 20:00");
        let on_the_day = Piece::of(
            &name("pictures"),
            None,
            &cards,
            &[built_and_fixed()],
            None,
            UnixMillis::new(21 * HOUR),
        )
        .unwrap();
        assert_eq!(on_the_day.steps[5].when, "Today 20:00");
        assert_eq!(
            on_the_day.summary.split(". ").next(),
            Some("Merged today 20:00")
        );
    }

    #[test]
    fn a_day_a_week_back_or_more_is_named_by_its_date() {
        let own = built_and_fixed();
        let cards = vec![own.card.clone()];
        let piece = Piece::of(
            &name("pictures"),
            None,
            &cards,
            &[own],
            None,
            UnixMillis::new(20 * 24 * HOUR),
        )
        .unwrap();
        assert_eq!(piece.steps[1].when, "1970-01-01 10:00");
    }

    #[test]
    fn where_the_time_went_runs_built_checked_fixed_then_waiting() {
        let pieces = feature_of(built_and_fixed(), Vec::new(), 30);
        let kinds: Vec<StepKind> = pieces.where_time.iter().map(|share| share.kind).collect();
        assert_eq!(
            kinds,
            [
                StepKind::Built,
                StepKind::Checked,
                StepKind::Fixed,
                StepKind::Waiting
            ]
        );
        let words: Vec<&str> = pieces
            .where_time
            .iter()
            .map(|share| share.words.as_str())
            .collect();
        assert_eq!(
            words,
            [
                "4 h built",
                "4 h checked",
                "2 h fixed again",
                "10 h waiting"
            ]
        );
    }

    #[test]
    fn the_pieces_of_a_feature_leave_out_a_same_named_chat_in_another_project() {
        let mut first = card("one", Some("designs"));
        first.project = Some(ProjectId::parse("plumage").unwrap());
        let mut same = card("two", Some("designs"));
        same.project = Some(ProjectId::parse("plumage").unwrap());
        let mut stranger = card("three", Some("designs"));
        stranger.project = Some(ProjectId::parse("other").unwrap());
        let cards = vec![first, same, stranger];
        assert_eq!(
            pieces_of(&cards, &name("one")),
            vec![name("one"), name("two")]
        );
    }

    #[test]
    fn a_waiting_piece_says_what_it_waits_on_and_nothing_when_that_is_unknown() {
        let own = built_and_fixed();
        let mut later = detail(
            "later",
            Some("designs"),
            vec![step(StepKind::Waiting, 0, None)],
        );
        later.card.needs = vec![name("signoff")];
        let mut blocker = detail(
            "signoff",
            Some("designs"),
            vec![step(StepKind::Built, 0, None)],
        );
        blocker.card.title = Title::parse("A person signs off a design").unwrap();
        later.card.needs.push(name("pictures"));
        let pieces = feature_of(own.clone(), vec![later.clone(), blocker], 30);
        let row = pieces
            .rows
            .iter()
            .find(|row| row.name == name("later"))
            .unwrap();
        assert_eq!(row.state, "waits on A person signs off a design and 1 more");
        later.card.needs = vec![name("nothing-known")];
        let alone = feature_of(own, vec![later], 30);
        let row = alone
            .rows
            .iter()
            .find(|row| row.name == name("later"))
            .unwrap();
        assert_eq!(row.state, "waiting, 30 h");
    }

    #[test]
    fn agreeing_in_the_chat_has_no_duration_beside_it() {
        let mut own = detail(
            "pictures",
            Some("designs"),
            vec![
                step(StepKind::WorkedOut, 0, Some(1)),
                step(StepKind::Merged, 1, None),
            ],
        );
        own.sessions = Vec::new();
        let cards = vec![own.card.clone()];
        let piece = Piece::of(
            &name("pictures"),
            None,
            &cards,
            &[own],
            None,
            UnixMillis::new(30 * HOUR),
        )
        .unwrap();
        assert_eq!(piece.steps[0].took, "");
        assert_ne!(piece.steps[1].took, "");
    }

    #[test]
    fn counts_in_the_summaries_are_said_in_words() {
        let mut pieces = Vec::new();
        for at in 0..8 {
            let steps = if at < 3 {
                vec![step(StepKind::Merged, 0, None)]
            } else {
                vec![step(StepKind::Waiting, 0, None)]
            };
            pieces.push(detail(&format!("p{at}"), Some("designs"), steps));
        }
        let head = pieces.remove(0);
        let shown = {
            let mut all = vec![head];
            all.extend(pieces);
            let cards: Vec<Card> = all.iter().map(|one| one.card.clone()).collect();
            FeaturePieces::of(&name("p0"), &cards, &all, None, UnixMillis::new(30 * HOUR)).unwrap()
        };
        assert_eq!(shown.summary, "Three of eight pieces are in.");
        let none = detail("solo", None, vec![step(StepKind::Waiting, 0, None)]);
        let cards = vec![none.card.clone()];
        let alone =
            FeaturePieces::of(&name("solo"), &cards, &[none], None, UnixMillis::new(HOUR)).unwrap();
        assert_eq!(alone.summary, "None of one piece is in.");
        let own = built_and_fixed();
        let cards = vec![own.card.clone()];
        let piece = Piece::of(
            &name("pictures"),
            None,
            &cards,
            &[own],
            None,
            UnixMillis::new(30 * HOUR),
        )
        .unwrap();
        assert!(
            piece
                .summary
                .contains("went through three plumes and was sent back once")
        );
    }

    #[test]
    fn the_first_wait_says_how_many_other_pieces_came_first() {
        let own = built_and_fixed();
        let mut first = detail(
            "first",
            Some("designs"),
            vec![step(StepKind::Built, 1, Some(5))],
        );
        first.card.added_at = UnixMillis::new(0);
        let mut second = detail(
            "second",
            Some("designs"),
            vec![step(StepKind::Built, 2, Some(6))],
        );
        second.card.added_at = UnixMillis::new(1);
        let late = detail(
            "late",
            Some("designs"),
            vec![step(StepKind::Built, 12, Some(13))],
        );
        let all = vec![own.clone(), first, second, late];
        let cards: Vec<Card> = all.iter().map(|one| one.card.clone()).collect();
        let piece = Piece::of(
            &name("pictures"),
            Some(name("pictures")),
            &cards,
            &all,
            None,
            UnixMillis::new(30 * HOUR),
        )
        .unwrap();
        assert_eq!(piece.steps[0].who, "two other pieces came first");
        let alone = Piece::of(
            &name("pictures"),
            Some(name("pictures")),
            &cards[..1],
            &[own],
            None,
            UnixMillis::new(30 * HOUR),
        )
        .unwrap();
        assert_eq!(alone.steps[0].who, "");
    }

    #[test]
    fn a_piece_being_checked_or_fixed_is_at_work() {
        for (kind, words) in [
            (StepKind::Checked, "being checked"),
            (StepKind::Fixed, "being fixed"),
            (StepKind::Built, "being built"),
        ] {
            let one = detail("one", Some("designs"), vec![step(kind, 1, None)]);
            let cards = vec![one.card.clone()];
            let pieces = FeaturePieces::of(
                &name("one"),
                &cards,
                &[one],
                None,
                UnixMillis::new(30 * HOUR),
            )
            .unwrap();
            assert!(pieces.rows[0].state.starts_with(words));
            assert!(pieces.rows[0].at_work, "{words}");
        }
        let waiting = detail(
            "two",
            Some("designs"),
            vec![step(StepKind::Waiting, 1, None)],
        );
        let cards = vec![waiting.card.clone()];
        let pieces = FeaturePieces::of(
            &name("two"),
            &cards,
            &[waiting],
            None,
            UnixMillis::new(30 * HOUR),
        )
        .unwrap();
        assert!(!pieces.rows[0].at_work);
    }
}
