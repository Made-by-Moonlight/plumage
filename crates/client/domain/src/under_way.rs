use std::collections::BTreeMap;

use plumage_kernel::{
    DesignWait, GateKind, ItemKind, ItemName, MergeGates, ProjectId, StepKind, Title, UnixMillis,
    WorkId,
};

use crate::{AerieView, Card, CardState, ItemDetail, ItemStep};

const WEEK_MS: i64 = 7 * 24 * 3_600_000;
const BUCKET_MS: i64 = 2 * 3_600_000;
pub const BUCKETS: usize = 84;
const WHOLE: i64 = 10_000;
pub const WHOLE_POINTS: u32 = 10_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Attention {
    NeedsYou(String),
    Waiting,
    Moving,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stretch {
    pub kind: StepKind,
    pub from: u32,
    pub to: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignOff {
    pub wait: DesignWait,
    pub version: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GateStop {
    pub kind: GateKind,
    pub waits_for_person: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Feature {
    pub name: ItemName,
    pub title: Title,
    pub priority: bool,
    pub attention: Attention,
    pub since: UnixMillis,
    pub stretches: Vec<Stretch>,
    pub spec_changes: Vec<u32>,
    pub sign_off: Option<SignOff>,
    pub gate: Option<GateStop>,
    pub pieces: Pieces,
    pub failed_tries: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pieces {
    pub total: usize,
    pub merged: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Home {
    pub id: ProjectId,
    pub title: String,
    pub suspended_at: Option<UnixMillis>,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Thread {
    pub project: ProjectId,
    pub work: WorkId,
}

impl Thread {
    pub fn of(card: &Card) -> Option<Self> {
        Some(Self {
            project: card.project.clone()?,
            work: card.decided_in.as_ref()?.work().clone(),
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectFeatures {
    pub home: Option<Home>,
    pub gates: Option<MergeGates>,
    pub aerie: Option<AerieView>,
    pub features: Vec<Feature>,
    pub activity: Vec<[u32; 7]>,
    pub planned: Option<usize>,
    pub last_finished: Option<UnixMillis>,
}

impl ProjectFeatures {
    pub fn is_suspended(&self) -> bool {
        self.home
            .as_ref()
            .is_some_and(|home| home.suspended_at.is_some())
    }

    pub fn needing_you(&self) -> usize {
        if self.is_suspended() {
            return 0;
        }
        self.features
            .iter()
            .filter(|feature| matches!(feature.attention, Attention::NeedsYou(_)))
            .count()
    }

    pub fn waiting(&self) -> usize {
        self.features
            .iter()
            .filter(|feature| feature.attention == Attention::Waiting)
            .count()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnderWay {
    pub now: UnixMillis,
    pub projects: Vec<ProjectFeatures>,
    pub working_now: usize,
}

impl UnderWay {
    pub fn of(
        cards: &[Card],
        details: &[ItemDetail],
        homes: &BTreeMap<ProjectId, Home>,
        unsigned: &BTreeMap<DesignWait, u32>,
        gates: &BTreeMap<ProjectId, MergeGates>,
        rewrites: &BTreeMap<Thread, Vec<UnixMillis>>,
        now: UnixMillis,
    ) -> Self {
        let by_name: BTreeMap<&ItemName, &Card> =
            cards.iter().map(|card| (&card.name, card)).collect();
        let steps: BTreeMap<&ItemName, &[ItemStep]> = details
            .iter()
            .map(|detail| (&detail.card.name, detail.steps.as_slice()))
            .collect();
        let mut families: BTreeMap<&ItemName, Vec<&Card>> = BTreeMap::new();
        for card in cards {
            families
                .entry(root_of(card, &by_name))
                .or_default()
                .push(card);
        }
        let pieces = count_pieces(&families, &by_name);
        let mut grouped: BTreeMap<Option<&Home>, Vec<Feature>> = BTreeMap::new();
        let mut all_steps: BTreeMap<Option<&Home>, Vec<&[ItemStep]>> = BTreeMap::new();
        for (root, members) in &families {
            let Some(card) = by_name.get(root) else {
                continue;
            };
            if !is_under_way(card, members) {
                continue;
            }
            let own = steps.get(root).copied().unwrap_or_default();
            let home = card.project.as_ref().and_then(|project| homes.get(project));
            all_steps.entry(home).or_default().push(own);
            let changed = Thread::of(card)
                .and_then(|thread| rewrites.get(&thread))
                .map_or(&[][..], Vec::as_slice);
            let of_feature = Thread::of(card)
                .and_then(|thread| pieces.get(&thread))
                .copied()
                .unwrap_or(Pieces {
                    total: 1,
                    merged: 0,
                });
            grouped.entry(home).or_default().push(feature(
                card, members, own, changed, unsigned, now, of_feature,
            ));
        }
        for home in homes.values() {
            grouped.entry(Some(home)).or_default();
        }
        let mut finished_at: BTreeMap<&ProjectId, UnixMillis> = BTreeMap::new();
        for card in cards {
            if let (Some(project), CardState::Done { at, .. }) = (&card.project, &card.state)
                && card.kind == ItemKind::Work
                && card.withdrawn.is_none()
                && finished(card)
            {
                let latest = finished_at.entry(project).or_insert(*at);
                *latest = (*latest).max(*at);
            }
        }
        let mut projects: Vec<ProjectFeatures> = grouped
            .into_iter()
            .map(|(home, mut features)| {
                features.sort_by(|a, b| order(a).cmp(&order(b)));
                let seen = all_steps.remove(&home).unwrap_or_default();
                ProjectFeatures {
                    gates: home.and_then(|home| gates.get(&home.id)).cloned(),
                    aerie: None,
                    home: home.cloned(),
                    features,
                    activity: activity(&seen, now),
                    planned: None,
                    last_finished: home.and_then(|home| finished_at.get(&home.id)).copied(),
                }
            })
            .collect();
        projects.sort_by(|a, b| {
            let rank = |project: &ProjectFeatures| {
                (
                    project.is_suspended(),
                    project.features.is_empty(),
                    project.home.is_none(),
                    std::cmp::Reverse(project.needing_you()),
                    project.home.as_ref().map(|home| home.title.clone()),
                )
            };
            rank(a).cmp(&rank(b))
        });
        let working_now = cards
            .iter()
            .filter(|card| matches!(card.state, CardState::Claimed { .. }))
            .count();
        Self {
            now,
            projects,
            working_now,
        }
    }

    pub fn features(&self) -> usize {
        self.projects
            .iter()
            .map(|project| project.features.len())
            .sum()
    }

    pub fn needing_you(&self) -> usize {
        self.projects.iter().map(ProjectFeatures::needing_you).sum()
    }
}

fn count_pieces(
    families: &BTreeMap<&ItemName, Vec<&Card>>,
    by_name: &BTreeMap<&ItemName, &Card>,
) -> BTreeMap<Thread, Pieces> {
    let mut pieces: BTreeMap<Thread, Pieces> = BTreeMap::new();
    for (root, members) in families {
        let Some(card) = by_name.get(root) else {
            continue;
        };
        let Some(thread) = Thread::of(card) else {
            continue;
        };
        if card.kind != ItemKind::Work || card.withdrawn.is_some() {
            continue;
        }
        let counted = pieces.entry(thread).or_insert(Pieces {
            total: 0,
            merged: 0,
        });
        counted.total += 1;
        if !is_under_way(card, members) {
            counted.merged += 1;
        }
    }
    pieces
}

fn order(feature: &Feature) -> (u8, bool, UnixMillis, &ItemName) {
    let rank = match feature.attention {
        Attention::NeedsYou(_) => 0,
        Attention::Waiting | Attention::Moving => 1,
    };
    (rank, !feature.priority, feature.since, &feature.name)
}

pub(crate) fn root_of<'a>(
    card: &'a Card,
    by_name: &BTreeMap<&'a ItemName, &'a Card>,
) -> &'a ItemName {
    let mut current = card;
    for _hop in 0..by_name.len() {
        let Some(parent) = current.reworks.as_ref().or(current.verifies.as_ref()) else {
            return &current.name;
        };
        match by_name.get(parent) {
            Some(next) => current = next,
            None => return &current.name,
        }
    }
    &current.name
}

pub(crate) fn is_under_way(root: &Card, family: &[&Card]) -> bool {
    root.kind == ItemKind::Work
        && root.withdrawn.is_none()
        && family
            .iter()
            .any(|card| card.withdrawn.is_none() && !finished(card))
}

pub(crate) fn finished(card: &Card) -> bool {
    matches!(card.state, CardState::Done { .. })
        && card.merge_wait.is_none()
        && card.merged_and_verifying().is_none()
}

fn asks_you(card: &Card) -> Option<String> {
    card.reason_for_person()
}

fn feature(
    root: &Card,
    members: &[&Card],
    steps: &[ItemStep],
    rewrites: &[UnixMillis],
    unsigned: &BTreeMap<DesignWait, u32>,
    now: UnixMillis,
    pieces: Pieces,
) -> Feature {
    let live: Vec<&&Card> = members
        .iter()
        .filter(|card| card.withdrawn.is_none() && !finished(card))
        .collect();
    let attention = match live.iter().find_map(|card| asks_you(card)) {
        Some(reason) => Attention::NeedsYou(reason),
        None if live
            .iter()
            .all(|card| matches!(card.state, CardState::Open)) =>
        {
            Attention::Waiting
        }
        None => Attention::Moving,
    };
    let sign_off = live.iter().find_map(|card| {
        let awaited = card.design.as_deref().filter(|design| !design.signed_off)?;
        let version = *unsigned.get(&awaited.wait)?;
        Some(SignOff {
            wait: awaited.wait.clone(),
            version,
        })
    });
    let gate = live
        .iter()
        .find_map(|card| card.merge_wait.as_ref().and_then(|wait| wait.gate))
        .map(|kind| GateStop {
            kind,
            waits_for_person: true,
        })
        .or_else(|| {
            live.iter()
                .any(|card| {
                    matches!(card.state, CardState::Open)
                        && card
                            .design
                            .as_deref()
                            .is_some_and(|design| !design.signed_off)
                })
                .then_some(GateStop {
                    kind: GateKind::DesignSignOff,
                    waits_for_person: true,
                })
        })
        .or_else(|| {
            let checks: Vec<&&&Card> = live.iter().filter(|card| card.verifies.is_some()).collect();
            (!checks.is_empty()).then(|| GateStop {
                kind: GateKind::MatchesItsSpec,
                waits_for_person: checks.iter().any(|card| asks_you(card).is_some()),
            })
        });
    let since = steps.last().map_or(root.added_at, |step| step.started_at);
    Feature {
        name: root.name.clone(),
        title: root.title.clone(),
        priority: members.iter().any(|card| card.priority),
        attention,
        since,
        stretches: stretches(steps, now),
        spec_changes: spec_changes(rewrites, now),
        sign_off,
        gate,
        pieces,
        failed_tries: live
            .iter()
            .filter_map(|card| match card.state {
                CardState::Claimed { failed_tries, .. } => Some(failed_tries),
                CardState::Open | CardState::Waiting(_) | CardState::Done { .. } => None,
            })
            .max()
            .unwrap_or(0),
    }
}

pub fn family_names(cards: &[Card], root: &ItemName) -> Vec<ItemName> {
    family_of(cards, root)
        .into_iter()
        .map(|card| card.name.clone())
        .collect()
}

pub(crate) fn family_of<'a>(cards: &'a [Card], root: &ItemName) -> Vec<&'a Card> {
    let by_name: BTreeMap<&ItemName, &Card> = cards.iter().map(|card| (&card.name, card)).collect();
    cards
        .iter()
        .filter(|card| root_of(card, &by_name) == root)
        .collect()
}

pub(crate) fn stretches_between(
    steps: &[ItemStep],
    began: UnixMillis,
    end: UnixMillis,
) -> Vec<Stretch> {
    let span = (end.get() - began.get()).max(1);
    let place = |at: i64| {
        let basis = (at - began.get()).saturating_mul(WHOLE) / span;
        u32::try_from(basis.clamp(0, WHOLE)).unwrap_or(WHOLE_POINTS)
    };
    steps
        .iter()
        .map(|step| {
            let to = step.ended_at.map_or(end.get(), UnixMillis::get);
            Stretch {
                kind: step.kind,
                from: place(step.started_at.get()),
                to: place(to.max(step.started_at.get())),
            }
        })
        .collect()
}

fn place(at: i64, now: UnixMillis) -> u32 {
    let basis = (at - (now.get() - WEEK_MS)).saturating_mul(WHOLE) / WEEK_MS;
    u32::try_from(basis.clamp(0, WHOLE)).unwrap_or(WHOLE_POINTS)
}

fn spec_changes(rewrites: &[UnixMillis], now: UnixMillis) -> Vec<u32> {
    let start = now.get() - WEEK_MS;
    let mut marks: Vec<u32> = rewrites
        .iter()
        .filter(|at| at.get() > start && at.get() <= now.get())
        .map(|at| place(at.get(), now))
        .collect();
    marks.sort_unstable();
    marks.dedup();
    marks
}

fn stretches(steps: &[ItemStep], now: UnixMillis) -> Vec<Stretch> {
    let start = now.get() - WEEK_MS;
    let place = |at: i64| place(at, now);
    steps
        .iter()
        .filter_map(|step| {
            let end = step.ended_at.map_or(now.get(), UnixMillis::get);
            (end > start).then(|| Stretch {
                kind: step.kind,
                from: place(step.started_at.get()),
                to: place(end.max(step.started_at.get())),
            })
        })
        .collect()
}

fn activity(seen: &[&[ItemStep]], now: UnixMillis) -> Vec<[u32; 7]> {
    let start = now.get() - WEEK_MS;
    let mut buckets = vec![[0u32; 7]; BUCKETS];
    for steps in seen {
        for (index, bucket) in buckets.iter_mut().enumerate() {
            let at = i64::try_from(index).unwrap_or(i64::MAX);
            let middle = start + at * BUCKET_MS + BUCKET_MS / 2;
            let covering = steps.iter().find(|step| {
                step.started_at.get() <= middle
                    && step.ended_at.map_or(now.get(), UnixMillis::get) > middle
            });
            let kind = covering.map(|step| step.kind).or_else(|| {
                let begun = steps.iter().map(|step| step.started_at.get()).min()?;
                (begun <= middle).then_some(StepKind::Waiting)
            });
            let slot = kind.and_then(|kind| StepKind::ALL.iter().position(|one| *one == kind));
            if let Some(count) = slot.and_then(|slot| bucket.get_mut(slot)) {
                *count += 1;
            }
        }
    }
    buckets
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::WEEK_MS;

    use plumage_kernel::{
        DesignWait, GateKind, ItemKind, ItemLevel, ItemName, Line, MergeGates, PlumeName,
        ProjectId, StepKind, Title, UnixMillis,
    };

    use super::{Attention, BUCKETS, GateStop, Home, SignOff, Thread, UnderWay, WHOLE_POINTS};
    use crate::{AwaitedDesign, Card, CardState, ItemDetail, ItemStep};

    const HOUR: i64 = 3_600_000;
    const NOW: i64 = 400 * HOUR;

    fn card(name: &str, state: CardState) -> Card {
        Card {
            name: ItemName::parse(name).unwrap(),
            title: Title::parse(&format!("Title of {name}")).unwrap(),
            kind: ItemKind::Work,
            level: ItemLevel::Standard,
            priority: false,
            verifies: None,
            tags: Vec::new(),
            added_at: UnixMillis::new(HOUR),
            state,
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

    fn claimed(name: &str) -> Card {
        card(
            name,
            CardState::Claimed {
                plume: PlumeName::parse("wren").unwrap(),
                renewed_at: UnixMillis::new(NOW),
                paused: None,
                failed_tries: 0,
                craft: None,
            },
        )
    }

    fn detail_of(card: &Card, steps: Vec<ItemStep>) -> ItemDetail {
        ItemDetail {
            now: UnixMillis::new(NOW),
            card: card.clone(),
            brief: crate::Brief::default(),
            links: crate::Links::default(),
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
            cost: plumage_kernel::ItemCost::default(),
            shared_design: Vec::new(),
            taking: None,
            steps,
        }
    }

    fn step(kind: StepKind, from: i64, to: Option<i64>) -> ItemStep {
        ItemStep {
            kind,
            started_at: UnixMillis::new(from),
            ended_at: to.map(UnixMillis::new),
        }
    }

    fn under_way(cards: &[Card], details: &[ItemDetail]) -> UnderWay {
        UnderWay::of(
            cards,
            details,
            &BTreeMap::new(),
            &BTreeMap::new(),
            &BTreeMap::new(),
            &BTreeMap::new(),
            UnixMillis::new(NOW),
        )
    }

    #[test]
    fn a_feature_that_needs_you_comes_before_one_that_is_moving() {
        let mut asking = card("asking", CardState::Open);
        asking.needs_person = true;
        let moving = claimed("moving");
        let cards = [moving, asking];
        let shown = under_way(&cards, &[]);
        let names: Vec<&str> = shown.projects[0]
            .features
            .iter()
            .map(|feature| feature.name.as_str())
            .collect();
        assert_eq!(names, ["asking", "moving"]);
        assert!(matches!(
            shown.projects[0].features[0].attention,
            Attention::NeedsYou(_)
        ));
        assert_eq!(shown.needing_you(), 1);
    }

    #[test]
    fn priority_work_comes_before_work_that_has_waited_longer() {
        let mut later = card("later", CardState::Open);
        later.added_at = UnixMillis::new(10 * HOUR);
        later.priority = true;
        let mut earlier = card("earlier", CardState::Open);
        earlier.added_at = UnixMillis::new(2 * HOUR);
        let shown = under_way(&[earlier, later], &[]);
        let names: Vec<&str> = shown.projects[0]
            .features
            .iter()
            .map(|feature| feature.name.as_str())
            .collect();
        assert_eq!(names, ["later", "earlier"]);
    }

    #[test]
    fn of_equal_standing_the_one_that_waited_longest_comes_first() {
        let mut older = card("older", CardState::Open);
        older.added_at = UnixMillis::new(2 * HOUR);
        let mut newer = card("newer", CardState::Open);
        newer.added_at = UnixMillis::new(9 * HOUR);
        let shown = under_way(&[newer, older], &[]);
        assert_eq!(shown.projects[0].features[0].name.as_str(), "older");
        assert_eq!(shown.projects[0].waiting(), 2);
    }

    #[test]
    fn a_verification_and_a_rework_belong_to_the_feature_they_follow() {
        let work = claimed("work");
        let mut check = card("work-check", CardState::Open);
        check.kind = ItemKind::Verification;
        check.verifies = Some(work.name.clone());
        check.needs_person = true;
        let shown = under_way(&[work, check], &[]);
        assert_eq!(shown.features(), 1);
        assert!(matches!(
            shown.projects[0].features[0].attention,
            Attention::NeedsYou(_)
        ));
    }

    #[test]
    fn finished_and_withdrawn_work_is_not_under_way() {
        let done = card(
            "done",
            CardState::Done {
                plume: PlumeName::parse("wren").unwrap(),
                at: UnixMillis::new(NOW),
                verdict: None,
                craft: None,
            },
        );
        let mut gone = card("gone", CardState::Open);
        gone.withdrawn = Some(plumage_kernel::Withdrawal {
            reason: plumage_kernel::Remark::parse("not wanted").unwrap(),
            by: PlumeName::parse("wren").unwrap(),
            at: UnixMillis::new(NOW),
        });
        assert_eq!(under_way(&[done, gone], &[]).features(), 0);
    }

    #[test]
    fn steps_are_placed_across_the_last_week_and_clipped_to_it() {
        let work = claimed("work");
        let detail = detail_of(
            &work,
            vec![
                step(StepKind::Built, NOW - 400 * HOUR, Some(NOW - 200 * HOUR)),
                step(StepKind::Checked, NOW - 24 * HOUR, Some(NOW - 12 * HOUR)),
                step(StepKind::WaitingForPerson, NOW - 12 * HOUR, None),
            ],
        );
        let shown = under_way(&[work], &[detail]);
        let stretches = &shown.projects[0].features[0].stretches;
        assert_eq!(stretches.len(), 2);
        assert_eq!(stretches[0].kind, StepKind::Checked);
        assert_eq!(stretches[1].to, WHOLE_POINTS);
        assert!(stretches[0].from > 8_000 && stretches[0].to < stretches[1].to);
    }

    #[test]
    fn activity_counts_each_step_in_the_buckets_it_covers() {
        let work = claimed("work");
        let detail = detail_of(
            &work,
            vec![step(StepKind::Built, NOW - 5 * HOUR, Some(NOW - HOUR))],
        );
        let shown = under_way(&[work], &[detail]);
        let activity = &shown.projects[0].activity;
        assert_eq!(activity.len(), BUCKETS);
        let built = 2;
        let total: u32 = activity.iter().map(|bucket| bucket[built]).sum();
        assert!(total >= 2);
        assert_eq!(activity[0][built], 0);
    }

    #[test]
    fn a_person_to_allow_it_is_said_so_even_when_no_repo_is_served() {
        let mut asking = card("asking", CardState::Open);
        asking.needs_person = true;
        asking.repo_gap = Some(crate::RepoGap::NamesNone);
        let shown = under_way(&[asking], &[]);
        assert_eq!(
            shown.projects[0].features[0].attention,
            Attention::NeedsYou("Waits for a person to allow it".to_owned())
        );
    }

    #[test]
    fn one_feature_never_fills_a_bucket_more_than_once() {
        let work = claimed("work");
        let detail = detail_of(
            &work,
            vec![
                step(StepKind::Waiting, NOW - 10 * HOUR, Some(NOW - 9 * HOUR)),
                step(StepKind::Built, NOW - 9 * HOUR, Some(NOW - 8 * HOUR)),
                step(StepKind::Checked, NOW - 8 * HOUR, Some(NOW - 7 * HOUR)),
                step(StepKind::Merged, NOW - 7 * HOUR, None),
            ],
        );
        let shown = under_way(&[work], &[detail]);
        assert!(
            shown.projects[0]
                .activity
                .iter()
                .all(|bucket| bucket.iter().sum::<u32>() <= 1)
        );
    }

    #[test]
    fn features_are_grouped_under_the_project_they_belong_to_with_or_without_a_decision() {
        let mut one = claimed("one");
        one.project = Some(ProjectId::parse("plumage").unwrap());
        let two = claimed("two");
        let mut homes = BTreeMap::new();
        homes.insert(
            ProjectId::parse("plumage").unwrap(),
            Home {
                id: plumage_kernel::ProjectId::parse("plumage").unwrap(),
                title: "Plumage".to_owned(),
                suspended_at: None,
            },
        );
        let shown = UnderWay::of(
            &[one, two],
            &[],
            &homes,
            &BTreeMap::new(),
            &BTreeMap::new(),
            &BTreeMap::new(),
            UnixMillis::new(NOW),
        );
        assert_eq!(shown.projects.len(), 2);
        assert_eq!(shown.projects[0].home.as_ref().unwrap().title, "Plumage");
        assert!(shown.projects[1].home.is_none());
        assert_eq!(shown.working_now, 2);
    }

    #[test]
    fn a_feature_marks_where_its_spec_was_rewritten_within_the_week() {
        let mut one = claimed("one");
        one.decided_in = Some(plumage_kernel::DecisionId::parse("plan-d1").unwrap());
        one.project = Some(ProjectId::parse("plumage").unwrap());
        let thread = Thread::of(&one).unwrap();
        let mut homes = BTreeMap::new();
        homes.insert(
            thread.project.clone(),
            Home {
                id: plumage_kernel::ProjectId::parse("plumage").unwrap(),
                title: "Plumage".to_owned(),
                suspended_at: None,
            },
        );
        let mut rewrites = BTreeMap::new();
        rewrites.insert(
            thread,
            vec![
                UnixMillis::new(NOW - 2 * WEEK_MS),
                UnixMillis::new(NOW - WEEK_MS / 2),
                UnixMillis::new(NOW - WEEK_MS / 2),
                UnixMillis::new(NOW),
                UnixMillis::new(NOW + 1),
            ],
        );
        let shown = UnderWay::of(
            &[one],
            &[],
            &homes,
            &BTreeMap::new(),
            &BTreeMap::new(),
            &rewrites,
            UnixMillis::new(NOW),
        );
        assert_eq!(
            shown.projects[0].features[0].spec_changes,
            vec![5_000, WHOLE_POINTS]
        );
    }

    #[test]
    fn a_feature_without_rewrites_has_no_spec_marks() {
        let shown = under_way(&[claimed("one")], &[]);
        assert_eq!(
            shown.projects[0].features[0].spec_changes,
            Vec::<u32>::new()
        );
    }

    #[test]
    fn a_feature_awaiting_a_design_offers_its_latest_version_to_sign_off() {
        let wait = DesignWait {
            project: ProjectId::parse("plumage").unwrap(),
            name: Line::parse("login").unwrap(),
        };
        let mut waiting = card("waiting", CardState::Open);
        waiting.design = Some(Box::new(AwaitedDesign {
            wait: wait.clone(),
            signed_off: false,
        }));
        let mut unsigned = BTreeMap::new();
        unsigned.insert(wait.clone(), 3);
        let shown = UnderWay::of(
            &[waiting.clone()],
            &[],
            &BTreeMap::new(),
            &unsigned,
            &BTreeMap::new(),
            &BTreeMap::new(),
            UnixMillis::new(NOW),
        );
        assert_eq!(
            shown.projects[0].features[0].sign_off,
            Some(SignOff { wait, version: 3 })
        );
        let none = UnderWay::of(
            &[waiting],
            &[],
            &BTreeMap::new(),
            &BTreeMap::new(),
            &BTreeMap::new(),
            &BTreeMap::new(),
            UnixMillis::new(NOW),
        );
        assert_eq!(none.projects[0].features[0].sign_off, None);
    }

    #[test]
    fn a_feature_held_at_a_gate_names_it_and_waits_there_for_a_person() {
        let mut held = card("held", CardState::Open);
        held.merge_wait = Some(plumage_kernel::MergeWait {
            why: Line::parse("it changes guarded files").unwrap(),
            pull_request: Line::parse("https://example.test/1").unwrap(),
            gate: Some(GateKind::YourApproval),
        });
        let shown = under_way(&[held], &[]);
        assert_eq!(
            shown.projects[0].features[0].gate,
            Some(GateStop {
                kind: GateKind::YourApproval,
                waits_for_person: true
            })
        );
    }

    #[test]
    fn a_feature_whose_spec_is_being_checked_is_at_the_spec_gate_and_waits_for_no_person() {
        let work = claimed("work");
        let mut check = claimed("check");
        check.verifies = Some(work.name.clone());
        let shown = under_way(&[work, check], &[]);
        assert_eq!(
            shown.projects[0].features[0].gate,
            Some(GateStop {
                kind: GateKind::MatchesItsSpec,
                waits_for_person: false
            })
        );
    }

    #[test]
    fn a_spec_check_that_asks_a_question_waits_at_the_spec_gate_for_a_person() {
        let work = claimed("work");
        let mut check = card("check", CardState::Open);
        check.verifies = Some(work.name.clone());
        check.needs_person = true;
        let shown = under_way(&[work, check], &[]);
        assert_eq!(
            shown.projects[0].features[0].gate,
            Some(GateStop {
                kind: GateKind::MatchesItsSpec,
                waits_for_person: true
            })
        );
    }

    #[test]
    fn an_unsigned_design_is_the_design_gate_even_without_a_version_to_sign() {
        let mut waiting = card("waiting", CardState::Open);
        waiting.design = Some(Box::new(AwaitedDesign {
            wait: DesignWait {
                project: ProjectId::parse("plumage").unwrap(),
                name: Line::parse("login").unwrap(),
            },
            signed_off: false,
        }));
        let shown = under_way(&[waiting], &[]);
        let feature = &shown.projects[0].features[0];
        assert_eq!(feature.sign_off, None);
        assert_eq!(
            feature.gate,
            Some(GateStop {
                kind: GateKind::DesignSignOff,
                waits_for_person: true
            })
        );
    }

    #[test]
    fn a_feature_not_at_the_gates_has_no_gate() {
        let shown = under_way(&[claimed("work")], &[]);
        assert_eq!(shown.projects[0].features[0].gate, None);
    }

    #[test]
    fn a_project_shows_its_own_gates() {
        let mut one = claimed("one");
        one.project = Some(ProjectId::parse("plumage").unwrap());
        let home = Home {
            id: ProjectId::parse("plumage").unwrap(),
            title: "Plumage".to_owned(),
            suspended_at: None,
        };
        let mut homes = BTreeMap::new();
        homes.insert(home.id.clone(), home.clone());
        let fewer = MergeGates::standard()
            .changed(plumage_kernel::GateChange::Remove(GateKind::YourApproval))
            .unwrap();
        let mut kept = BTreeMap::new();
        kept.insert(home.id, fewer.clone());
        let shown = UnderWay::of(
            &[one],
            &[],
            &homes,
            &BTreeMap::new(),
            &kept,
            &BTreeMap::new(),
            UnixMillis::new(NOW),
        );
        assert_eq!(shown.projects[0].gates, Some(fewer));
    }

    fn homes_with_finch_suspended() -> BTreeMap<ProjectId, Home> {
        let mut homes = BTreeMap::new();
        for (id, title, suspended_at) in [
            ("finch", "Finch", Some(UnixMillis::new(NOW - 5 * HOUR))),
            ("plumage", "Plumage", None),
        ] {
            homes.insert(
                ProjectId::parse(id).unwrap(),
                Home {
                    id: ProjectId::parse(id).unwrap(),
                    title: title.to_owned(),
                    suspended_at,
                },
            );
        }
        homes
    }

    fn in_project(mut card: Card, project: &str) -> Card {
        card.project = Some(ProjectId::parse(project).unwrap());
        card
    }

    #[test]
    fn a_suspended_project_comes_last_even_after_work_of_no_project() {
        let mut ask = in_project(claimed("ask"), "finch");
        ask.needs_person = true;
        let shown = UnderWay::of(
            &[
                ask,
                in_project(claimed("song"), "plumage"),
                claimed("loose"),
            ],
            &[],
            &homes_with_finch_suspended(),
            &BTreeMap::new(),
            &BTreeMap::new(),
            &BTreeMap::new(),
            UnixMillis::new(NOW),
        );
        let order: Vec<Option<&str>> = shown
            .projects
            .iter()
            .map(|project| project.home.as_ref().map(|home| home.title.as_str()))
            .collect();
        assert_eq!(order, [Some("Plumage"), None, Some("Finch")]);
        assert!(shown.projects[2].is_suspended());
        assert_eq!(
            shown.projects[2]
                .home
                .as_ref()
                .and_then(|home| home.suspended_at),
            Some(UnixMillis::new(NOW - 5 * HOUR))
        );
    }

    #[test]
    fn what_waits_for_the_person_in_a_suspended_project_is_shown_but_not_counted() {
        let mut ask = in_project(claimed("ask"), "finch");
        ask.needs_person = true;
        let mut asking = in_project(claimed("asking"), "plumage");
        asking.needs_person = true;
        let shown = UnderWay::of(
            &[ask, asking],
            &[],
            &homes_with_finch_suspended(),
            &BTreeMap::new(),
            &BTreeMap::new(),
            &BTreeMap::new(),
            UnixMillis::new(NOW),
        );
        let finch = shown.projects.last().unwrap();
        assert_eq!(finch.features.len(), 1);
        assert!(matches!(
            finch.features[0].attention,
            Attention::NeedsYou(_)
        ));
        assert_eq!(finch.needing_you(), 0);
        assert_eq!(shown.needing_you(), 1);
    }

    #[test]
    fn a_suspended_project_with_nothing_under_way_is_still_listed_to_resume() {
        let shown = UnderWay::of(
            &[],
            &[],
            &homes_with_finch_suspended(),
            &BTreeMap::new(),
            &BTreeMap::new(),
            &BTreeMap::new(),
            UnixMillis::new(NOW),
        );
        assert_eq!(shown.projects.len(), 2);
        let finch = shown.projects.last().unwrap();
        assert!(finch.is_suspended());
        assert_eq!(finch.features.len(), 0);
    }

    fn homes_of(ids: &[(&str, &str)]) -> BTreeMap<ProjectId, Home> {
        ids.iter()
            .map(|(id, title)| {
                let id = ProjectId::parse(id).unwrap();
                (
                    id.clone(),
                    Home {
                        id,
                        title: (*title).to_owned(),
                        suspended_at: None,
                    },
                )
            })
            .collect()
    }

    fn done_at(name: &str, at: i64) -> Card {
        card(
            name,
            CardState::Done {
                plume: PlumeName::parse("wren").unwrap(),
                at: UnixMillis::new(at),
                verdict: None,
                craft: None,
            },
        )
    }

    #[test]
    fn a_project_whose_work_is_all_done_is_listed_with_when_it_last_finished() {
        let homes = homes_of(&[("finch", "Finch")]);
        let shown = UnderWay::of(
            &[
                in_project(done_at("early", 10 * HOUR), "finch"),
                in_project(done_at("late", 30 * HOUR), "finch"),
            ],
            &[],
            &homes,
            &BTreeMap::new(),
            &BTreeMap::new(),
            &BTreeMap::new(),
            UnixMillis::new(NOW),
        );
        assert_eq!(shown.projects.len(), 1);
        let finch = &shown.projects[0];
        assert_eq!(finch.features.len(), 0);
        assert!(!finch.is_suspended());
        assert_eq!(finch.last_finished, Some(UnixMillis::new(30 * HOUR)));
    }

    #[test]
    fn a_project_that_never_had_work_is_listed_with_nothing_finished() {
        let shown = UnderWay::of(
            &[],
            &[],
            &homes_of(&[("finch", "Finch")]),
            &BTreeMap::new(),
            &BTreeMap::new(),
            &BTreeMap::new(),
            UnixMillis::new(NOW),
        );
        assert_eq!(shown.projects.len(), 1);
        assert_eq!(shown.projects[0].features.len(), 0);
        assert_eq!(shown.projects[0].last_finished, None);
    }

    #[test]
    fn a_project_with_nothing_under_way_comes_after_busy_ones_and_before_suspended_ones() {
        let mut homes = homes_with_finch_suspended();
        homes.extend(homes_of(&[("quiet", "Quiet"), ("busy", "Busy")]));
        let mut asking = in_project(claimed("asking"), "busy");
        asking.needs_person = true;
        let shown = UnderWay::of(
            &[
                in_project(done_at("old", 5 * HOUR), "quiet"),
                asking,
                in_project(claimed("song"), "finch"),
            ],
            &[],
            &homes,
            &BTreeMap::new(),
            &BTreeMap::new(),
            &BTreeMap::new(),
            UnixMillis::new(NOW),
        );
        let order: Vec<&str> = shown
            .projects
            .iter()
            .filter_map(|project| project.home.as_ref())
            .map(|home| home.title.as_str())
            .collect();
        assert_eq!(order, ["Busy", "Plumage", "Quiet", "Finch"]);
        assert_eq!(shown.projects[2].features.len(), 0);
        assert!(shown.projects[3].is_suspended());
    }

    fn piece_of(card: Card, project: &str, decision: &str) -> Card {
        let mut piece = in_project(card, project);
        piece.decided_in = Some(plumage_kernel::DecisionId::parse(decision).unwrap());
        piece
    }

    fn pieces_shown(cards: &[Card]) -> Vec<(String, usize, usize)> {
        let homes = homes_of(&[("finch", "Finch")]);
        let shown = UnderWay::of(
            cards,
            &[],
            &homes,
            &BTreeMap::new(),
            &BTreeMap::new(),
            &BTreeMap::new(),
            UnixMillis::new(NOW),
        );
        shown.projects[0]
            .features
            .iter()
            .map(|feature| {
                (
                    feature.name.to_string(),
                    feature.pieces.merged,
                    feature.pieces.total,
                )
            })
            .collect()
    }

    #[test]
    fn a_feature_counts_its_pieces_and_how_many_are_in() {
        let shown = pieces_shown(&[
            piece_of(done_at("one", HOUR), "finch", "plan-d1"),
            piece_of(done_at("two", HOUR), "finch", "plan-d1"),
            piece_of(claimed("three"), "finch", "plan-d1"),
            piece_of(card("four", CardState::Open), "finch", "plan-d1"),
        ]);
        assert_eq!(
            shown,
            [("four".to_owned(), 2, 4), ("three".to_owned(), 2, 4)]
        );
    }

    #[test]
    fn pieces_of_another_work_or_withdrawn_ones_are_not_counted() {
        let mut withdrawn = piece_of(card("gone", CardState::Open), "finch", "plan-d1");
        withdrawn.withdrawn = Some(plumage_kernel::Withdrawal {
            reason: plumage_kernel::Remark::parse("not wanted").unwrap(),
            by: PlumeName::parse("wren").unwrap(),
            at: UnixMillis::new(NOW),
        });
        let shown = pieces_shown(&[
            piece_of(claimed("here"), "finch", "plan-d1"),
            piece_of(done_at("other", HOUR), "finch", "other-d1"),
            withdrawn,
        ]);
        assert_eq!(shown, [("here".to_owned(), 0, 1)]);
    }

    #[test]
    fn a_feature_with_no_decision_is_one_piece() {
        let shown = pieces_shown(&[in_project(claimed("alone"), "finch")]);
        assert_eq!(shown, [("alone".to_owned(), 0, 1)]);
    }

    #[test]
    fn a_feature_between_steps_is_counted_as_waiting_in_the_bars() {
        let work = claimed("work");
        let detail = detail_of(
            &work,
            vec![step(
                StepKind::Built,
                NOW - 100 * HOUR,
                Some(NOW - 90 * HOUR),
            )],
        );
        let shown = under_way(&[work], &[detail]);
        let waiting = 1;
        let activity = &shown.projects[0].activity;
        let last = activity.last().unwrap();
        assert_eq!(last[waiting], 1);
        let before = activity.first().unwrap();
        assert_eq!(before[waiting], 0);
    }

    #[test]
    fn a_feature_says_how_many_times_its_work_failed() {
        let mut tried = claimed("tried");
        tried.state = CardState::Claimed {
            plume: PlumeName::parse("wren").unwrap(),
            renewed_at: UnixMillis::new(NOW),
            paused: None,
            failed_tries: 3,
            craft: None,
        };
        let shown = under_way(&[tried, claimed("fresh")], &[]);
        let counts: Vec<(String, u32)> = shown.projects[0]
            .features
            .iter()
            .map(|feature| (feature.name.to_string(), feature.failed_tries))
            .collect();
        assert!(counts.contains(&("tried".to_owned(), 3)));
        assert!(counts.contains(&("fresh".to_owned(), 0)));
    }
}
