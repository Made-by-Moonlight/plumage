use std::collections::{BTreeMap, BTreeSet};

use plumage_kernel::{IdeaLevel, ItemKind, ItemLevel, ItemName, ProjectId, WorkRef, WorkWait};

use crate::under_way::{Thread, family_of, finished, is_under_way, root_of};
use crate::{Card, CardState, Home};

const LAST_COLUMN: usize = 4;
const FIRST_WAITING_COLUMN: usize = 2;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlannedIdea {
    pub project: String,
    pub project_id: ProjectId,
    pub number: u64,
    pub title: String,
    pub level: IdeaLevel,
    pub url: String,
    pub source: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlannedStanding {
    UnderWay,
    NeedsYou,
    CanStart,
    Waiting,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Related {
    pub name: ItemName,
    pub title: String,
    pub project: Option<String>,
    pub standing: PlannedStanding,
    pub note: String,
    pub suspended: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlannedFeature {
    pub name: ItemName,
    pub title: String,
    pub project: Option<String>,
    pub what: String,
    pub standing: PlannedStanding,
    pub note: String,
    pub held: bool,
    pub column: u32,
    pub row: u32,
    pub needs: Vec<ItemName>,
    pub first: Vec<Related>,
    pub frees: Vec<Related>,
    pub frees_count: u32,
    pub place: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Alone {
    pub name: ItemName,
    pub title: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Planned {
    pub features: Vec<PlannedFeature>,
    pub on_their_own: Vec<Alone>,
    pub ideas: Vec<PlannedIdea>,
    pub projects: Vec<String>,
    pub has_suspended: bool,
    pub only: Option<String>,
    pub aiming: Option<ItemName>,
    pub head: String,
    pub rows: u32,
}

pub struct PlannedInput<'a> {
    pub cards: &'a [Card],
    pub outcomes: &'a BTreeMap<ItemName, String>,
    pub homes: &'a BTreeMap<ProjectId, Home>,
    pub work_waits: &'a [WorkWait],
    pub ideas: Vec<PlannedIdea>,
    pub only: Option<&'a str>,
    pub aim: Option<&'a ItemName>,
}

struct Facts<'a> {
    card: &'a Card,
    project: Option<String>,
    under_way: bool,
    needs_you: bool,
    claimed: bool,
}

impl Facts<'_> {
    fn suspended(&self) -> bool {
        self.card.suspended.is_some()
    }

    fn left_out(&self, only: Option<&str>) -> bool {
        self.suspended() && self.project.as_deref() != only
    }
}

impl Planned {
    pub fn of(input: &PlannedInput<'_>) -> Self {
        let facts = facts_of(input);
        let needs = needs_of(input, &facts);
        let up = reach(&needs);
        let down = reverse(&up);
        let mut depths = BTreeMap::new();
        for name in facts.keys() {
            depth_of(name, &facts, &needs, &mut depths, &mut BTreeSet::new());
        }
        let (alone, unrelated) = set_aside(&facts, &needs, &down);
        let graph: Vec<&ItemName> = facts
            .keys()
            .filter(|name| !alone.contains(*name) && !unrelated.contains(*name))
            .collect();
        let down = on_the_map(&down, &graph);
        let projects = project_titles(&facts, &unrelated, input);
        let has_suspended = any_suspended(&facts, &unrelated, input);
        let only = input
            .only
            .filter(|title| projects.iter().any(|one| one == title));
        let aim = input.aim.filter(|name| graph.contains(name));
        let shown = shown_of(&graph, &facts, &up, only, aim);
        let sorter = Sorter {
            depths: &depths,
            down: &down,
        };
        let order = aim.map_or_else(Vec::new, |aim| {
            let mut path: Vec<&ItemName> = up.get(aim).into_iter().flatten().collect();
            sorter.sort(&mut path);
            path.push(aim);
            path
        });
        let placed = place(&shown, &depths, &needs, &sorter);
        let by_name = |name: &ItemName| facts.get(name);
        let mut features: Vec<PlannedFeature> = shown
            .iter()
            .filter_map(|name| {
                let fact = by_name(name)?;
                let (column, row) = placed.get(name).copied()?;
                Some(feature_of(
                    name,
                    fact,
                    column,
                    row,
                    &Context {
                        input,
                        facts: &facts,
                        needs: &needs,
                        up: &up,
                        down: &down,
                        depths: &depths,
                        shown: &shown,
                        order: &order,
                        sorter: &sorter,
                    },
                ))
            })
            .collect();
        features.sort_by_key(|feature| (feature.column, feature.row));
        let rows = features
            .iter()
            .map(|feature| feature.row + 1)
            .max()
            .unwrap_or(0);
        let head = head_of(input, &facts, &graph, &depths, &order, only);
        let mut on_their_own: Vec<Alone> = alone
            .iter()
            .filter(|name| {
                facts.get(**name).is_some_and(|fact| {
                    !fact.left_out(only) && (only.is_none() || fact.project.as_deref() == only)
                })
            })
            .filter_map(|name| {
                let fact = facts.get(*name)?;
                Some(Alone {
                    name: (*name).clone(),
                    title: fact.card.title.as_str().to_owned(),
                })
            })
            .collect();
        on_their_own.sort_by(|a, b| a.title.cmp(&b.title).then_with(|| a.name.cmp(&b.name)));
        let mut ideas: Vec<PlannedIdea> = input
            .ideas
            .iter()
            .filter(|idea| !idea_left_out(input, idea, only))
            .cloned()
            .collect();
        ideas.sort_by(|a, b| (&a.project, a.number).cmp(&(&b.project, b.number)));
        Self {
            features,
            on_their_own,
            ideas,
            projects,
            has_suspended,
            only: only.map(str::to_owned),
            aiming: aim.cloned(),
            head,
            rows,
        }
    }

    pub fn to_start_for(&self, name: &ItemName) -> Vec<ItemName> {
        let Some(feature) = self.features.iter().find(|feature| &feature.name == name) else {
            return Vec::new();
        };
        let not_started = |standing: PlannedStanding| match standing {
            PlannedStanding::CanStart | PlannedStanding::Waiting => true,
            PlannedStanding::UnderWay | PlannedStanding::NeedsYou => false,
        };
        feature
            .first
            .iter()
            .filter(|related| not_started(related.standing))
            .map(|related| related.name.clone())
            .chain(not_started(feature.standing).then(|| name.clone()))
            .collect()
    }
}

struct Context<'a> {
    input: &'a PlannedInput<'a>,
    facts: &'a BTreeMap<ItemName, Facts<'a>>,
    needs: &'a BTreeMap<ItemName, BTreeSet<ItemName>>,
    up: &'a BTreeMap<ItemName, BTreeSet<ItemName>>,
    down: &'a BTreeMap<ItemName, BTreeSet<ItemName>>,
    depths: &'a BTreeMap<ItemName, usize>,
    shown: &'a [&'a ItemName],
    order: &'a [&'a ItemName],
    sorter: &'a Sorter<'a>,
}

struct Sorter<'a> {
    depths: &'a BTreeMap<ItemName, usize>,
    down: &'a BTreeMap<ItemName, BTreeSet<ItemName>>,
}

impl Sorter<'_> {
    fn freed(&self, name: &ItemName) -> usize {
        self.down.get(name).map_or(0, BTreeSet::len)
    }

    fn depth(&self, name: &ItemName) -> usize {
        self.depths.get(name).copied().unwrap_or(1)
    }

    fn sort(&self, names: &mut [&ItemName]) {
        names.sort_by(|a, b| {
            self.depth(a)
                .cmp(&self.depth(b))
                .then_with(|| self.freed(b).cmp(&self.freed(a)))
                .then_with(|| a.cmp(b))
        });
    }
}

pub fn features_under_way(cards: &[Card]) -> Vec<&ItemName> {
    let by_name: BTreeMap<&ItemName, &Card> = cards.iter().map(|card| (&card.name, card)).collect();
    cards
        .iter()
        .filter(|card| {
            card.kind == ItemKind::Work
                && card.reworks.is_none()
                && card.verifies.is_none()
                && root_of(card, &by_name) == &card.name
                && is_under_way(card, &family_of(cards, &card.name))
        })
        .map(|card| &card.name)
        .collect()
}

fn facts_of<'a>(input: &PlannedInput<'a>) -> BTreeMap<ItemName, Facts<'a>> {
    let by_name: BTreeMap<&ItemName, &Card> =
        input.cards.iter().map(|card| (&card.name, card)).collect();
    let mut facts = BTreeMap::new();
    for card in input.cards {
        if card.kind != ItemKind::Work || card.reworks.is_some() || card.verifies.is_some() {
            continue;
        }
        if root_of(card, &by_name) != &card.name {
            continue;
        }
        let family = family_of(input.cards, &card.name);
        if !is_under_way(card, &family) {
            continue;
        }
        let live: Vec<&&Card> = family
            .iter()
            .filter(|member| member.withdrawn.is_none() && !finished(member))
            .collect();
        let started = card.claimed_before
            || live
                .iter()
                .any(|member| !matches!(member.state, CardState::Open));
        let project = card
            .project
            .as_ref()
            .and_then(|project| input.homes.get(project))
            .map(|home| home.title.clone());
        facts.insert(
            card.name.clone(),
            Facts {
                card,
                project,
                under_way: started,
                needs_you: live
                    .iter()
                    .any(|member| member.reason_for_person().is_some()),
                claimed: live
                    .iter()
                    .any(|member| matches!(member.state, CardState::Claimed { .. })),
            },
        );
    }
    facts
}

fn needs_of(
    input: &PlannedInput<'_>,
    facts: &BTreeMap<ItemName, Facts<'_>>,
) -> BTreeMap<ItemName, BTreeSet<ItemName>> {
    let by_name: BTreeMap<&ItemName, &Card> =
        input.cards.iter().map(|card| (&card.name, card)).collect();
    let mut needs: BTreeMap<ItemName, BTreeSet<ItemName>> = BTreeMap::new();
    for card in input.cards {
        let root = root_of(card, &by_name);
        if !facts.contains_key(root) {
            continue;
        }
        for need in &card.needs {
            let Some(wanted) = by_name.get(need) else {
                continue;
            };
            let wanted = root_of(wanted, &by_name);
            if wanted != root && facts.contains_key(wanted) {
                needs
                    .entry(root.clone())
                    .or_default()
                    .insert(wanted.clone());
            }
        }
    }
    let features = features_by_work(input, facts);
    for wait in input.work_waits {
        let (Some(works), Some(neededs)) = (features.get(&wait.work), features.get(&wait.needs))
        else {
            continue;
        };
        for work in works {
            for needed in neededs {
                if work != needed {
                    needs
                        .entry((*work).clone())
                        .or_default()
                        .insert((*needed).clone());
                }
            }
        }
    }
    needs
}

fn features_by_work<'a>(
    input: &PlannedInput<'_>,
    facts: &'a BTreeMap<ItemName, Facts<'_>>,
) -> BTreeMap<WorkRef, Vec<&'a ItemName>> {
    let mut found: BTreeMap<WorkRef, Vec<&ItemName>> = BTreeMap::new();
    for (name, fact) in facts {
        let Some(thread) = Thread::of(fact.card) else {
            continue;
        };
        if input.homes.contains_key(&thread.project) {
            found
                .entry(WorkRef::new(&thread.project, &thread.work))
                .or_default()
                .push(name);
        }
    }
    found
}

fn reach(needs: &BTreeMap<ItemName, BTreeSet<ItemName>>) -> BTreeMap<ItemName, BTreeSet<ItemName>> {
    let mut reached = BTreeMap::new();
    for start in needs.keys() {
        let mut seen: BTreeSet<ItemName> = BTreeSet::new();
        let mut pending: Vec<&ItemName> = needs.get(start).into_iter().flatten().collect();
        while let Some(next) = pending.pop() {
            if next == start || !seen.insert(next.clone()) {
                continue;
            }
            pending.extend(needs.get(next).into_iter().flatten());
        }
        reached.insert(start.clone(), seen);
    }
    reached
}

fn reverse(up: &BTreeMap<ItemName, BTreeSet<ItemName>>) -> BTreeMap<ItemName, BTreeSet<ItemName>> {
    let mut down: BTreeMap<ItemName, BTreeSet<ItemName>> = BTreeMap::new();
    for (name, before) in up {
        for one in before {
            down.entry(one.clone()).or_default().insert(name.clone());
        }
    }
    down
}

fn depth_of(
    name: &ItemName,
    facts: &BTreeMap<ItemName, Facts<'_>>,
    needs: &BTreeMap<ItemName, BTreeSet<ItemName>>,
    depths: &mut BTreeMap<ItemName, usize>,
    visiting: &mut BTreeSet<ItemName>,
) -> usize {
    if let Some(known) = depths.get(name) {
        return *known;
    }
    if facts.get(name).is_some_and(|fact| fact.under_way) {
        depths.insert(name.clone(), 0);
        return 0;
    }
    if !visiting.insert(name.clone()) {
        return 1;
    }
    let before: Vec<&ItemName> = needs.get(name).into_iter().flatten().collect();
    let depth = if before.is_empty() {
        1
    } else {
        let deepest = before
            .iter()
            .map(|need| depth_of(need, facts, needs, depths, visiting))
            .max()
            .unwrap_or(0);
        (deepest + 1).max(FIRST_WAITING_COLUMN)
    };
    visiting.remove(name);
    depths.insert(name.clone(), depth);
    depth
}

type Aside<'a> = (BTreeSet<&'a ItemName>, BTreeSet<&'a ItemName>);

fn set_aside<'a>(
    facts: &'a BTreeMap<ItemName, Facts<'_>>,
    needs: &BTreeMap<ItemName, BTreeSet<ItemName>>,
    down: &BTreeMap<ItemName, BTreeSet<ItemName>>,
) -> Aside<'a> {
    let nothing_waits = |name: &ItemName| down.get(name).is_none_or(BTreeSet::is_empty);
    let alone = facts
        .iter()
        .filter(|(name, fact)| {
            !fact.under_way
                && fact.card.level == ItemLevel::Light
                && needs.get(*name).is_none_or(BTreeSet::is_empty)
                && nothing_waits(name)
        })
        .map(|(name, _fact)| name)
        .collect();
    let planned_waits_on = |name: &ItemName| {
        down.get(name).is_some_and(|after| {
            after
                .iter()
                .any(|one| facts.get(one).is_some_and(|fact| !fact.under_way))
        })
    };
    let unrelated = facts
        .iter()
        .filter(|(name, fact)| fact.under_way && !planned_waits_on(name))
        .map(|(name, _fact)| name)
        .collect();
    (alone, unrelated)
}

fn on_the_map(
    down: &BTreeMap<ItemName, BTreeSet<ItemName>>,
    graph: &[&ItemName],
) -> BTreeMap<ItemName, BTreeSet<ItemName>> {
    down.iter()
        .map(|(name, freed)| {
            let kept = freed
                .iter()
                .filter(|one| graph.contains(one))
                .cloned()
                .collect();
            (name.clone(), kept)
        })
        .collect()
}

fn idea_suspended(input: &PlannedInput<'_>, idea: &PlannedIdea) -> bool {
    input
        .homes
        .get(&idea.project_id)
        .is_some_and(|home| home.suspended_at.is_some())
}

fn any_suspended(
    facts: &BTreeMap<ItemName, Facts<'_>>,
    unrelated: &BTreeSet<&ItemName>,
    input: &PlannedInput<'_>,
) -> bool {
    facts
        .iter()
        .any(|(name, fact)| !unrelated.contains(name) && fact.suspended())
        || input.ideas.iter().any(|idea| idea_suspended(input, idea))
}

fn idea_left_out(input: &PlannedInput<'_>, idea: &PlannedIdea, only: Option<&str>) -> bool {
    idea_suspended(input, idea) && only != Some(idea.project.as_str())
}

fn project_titles(
    facts: &BTreeMap<ItemName, Facts<'_>>,
    unrelated: &BTreeSet<&ItemName>,
    input: &PlannedInput<'_>,
) -> Vec<String> {
    let mut titles: BTreeSet<String> = facts
        .iter()
        .filter(|(name, _fact)| !unrelated.contains(*name))
        .filter_map(|(_name, fact)| fact.project.clone())
        .collect();
    titles.extend(
        input
            .ideas
            .iter()
            .filter(|idea| idea_suspended(input, idea))
            .map(|idea| idea.project.clone()),
    );
    titles.into_iter().collect()
}

fn shown_of<'a>(
    graph: &[&'a ItemName],
    facts: &BTreeMap<ItemName, Facts<'_>>,
    up: &BTreeMap<ItemName, BTreeSet<ItemName>>,
    only: Option<&str>,
    aim: Option<&ItemName>,
) -> Vec<&'a ItemName> {
    let of_project = |name: &ItemName| {
        facts
            .get(name)
            .is_some_and(|fact| fact.project.as_deref() == only)
    };
    graph
        .iter()
        .copied()
        .filter(|name| match (aim, only) {
            (Some(aim), _) => {
                *name == aim || up.get(aim).is_some_and(|before| before.contains(*name))
            }
            (None, None) => !facts.get(name).is_some_and(|fact| fact.left_out(only)),
            (None, Some(_)) => {
                of_project(name)
                    || graph.iter().any(|other| {
                        of_project(other)
                            && up.get(*other).is_some_and(|before| before.contains(*name))
                    })
            }
        })
        .collect()
}

fn place(
    shown: &[&ItemName],
    depths: &BTreeMap<ItemName, usize>,
    needs: &BTreeMap<ItemName, BTreeSet<ItemName>>,
    sorter: &Sorter<'_>,
) -> BTreeMap<ItemName, (u32, u32)> {
    let mut placed: BTreeMap<ItemName, (u32, u32)> = BTreeMap::new();
    for column in 0..=LAST_COLUMN {
        let mut names: Vec<&ItemName> = shown
            .iter()
            .copied()
            .filter(|name| depths.get(*name).copied().unwrap_or(1).min(LAST_COLUMN) == column)
            .collect();
        if column < FIRST_WAITING_COLUMN {
            names.sort_by(|a, b| sorter.freed(b).cmp(&sorter.freed(a)).then_with(|| a.cmp(b)));
        } else {
            let middle = |name: &ItemName| {
                let rows: Vec<u32> = needs
                    .get(name)
                    .into_iter()
                    .flatten()
                    .filter_map(|need| placed.get(need).map(|(_column, row)| *row))
                    .collect();
                if rows.is_empty() {
                    0.0
                } else {
                    f64::from(rows.iter().sum::<u32>())
                        / f64::from(u32::try_from(rows.len()).unwrap_or(1))
                }
            };
            names.sort_by(|a, b| middle(a).total_cmp(&middle(b)).then_with(|| a.cmp(b)));
        }
        for (row, name) in names.into_iter().enumerate() {
            placed.insert(
                name.clone(),
                (
                    u32::try_from(column).unwrap_or(0),
                    u32::try_from(row).unwrap_or(0),
                ),
            );
        }
    }
    placed
}

fn related(name: &ItemName, context: &Context<'_>) -> Option<Related> {
    let fact = context.facts.get(name)?;
    let depth = context.depths.get(name).copied().unwrap_or(1);
    let (standing, note) = standing_of(fact, depth);
    Some(Related {
        name: name.clone(),
        title: fact.card.title.as_str().to_owned(),
        project: fact.project.clone(),
        standing,
        note,
        suspended: fact.suspended(),
    })
}

fn standing_of(fact: &Facts<'_>, depth: usize) -> (PlannedStanding, String) {
    if fact.suspended() {
        (
            PlannedStanding::Waiting,
            "its project is suspended".to_owned(),
        )
    } else if fact.needs_you {
        (PlannedStanding::NeedsYou, "needs you".to_owned())
    } else if fact.under_way {
        let note = if fact.claimed {
            "being built"
        } else {
            "under way"
        };
        (PlannedStanding::UnderWay, note.to_owned())
    } else if depth <= 1 {
        (PlannedStanding::CanStart, "can start now".to_owned())
    } else {
        (PlannedStanding::Waiting, "waiting".to_owned())
    }
}

fn suspended_behind(name: &ItemName, context: &Context<'_>) -> Option<String> {
    let fact = context.facts.get(name)?;
    if fact.suspended() || fact.under_way || fact.needs_you {
        return None;
    }
    let held: Vec<String> = context
        .needs
        .get(name)
        .into_iter()
        .flatten()
        .filter_map(|need| context.facts.get(need))
        .filter(|need| need.suspended())
        .map(|need| match &need.project {
            Some(project) => format!("{} in {project}", need.card.title.as_str()),
            None => need.card.title.as_str().to_owned(),
        })
        .collect();
    (!held.is_empty()).then(|| format!("waits on {}, which is suspended", held.join(", ")))
}

fn feature_of(
    name: &ItemName,
    fact: &Facts<'_>,
    column: u32,
    row: u32,
    context: &Context<'_>,
) -> PlannedFeature {
    let depth = context.depths.get(name).copied().unwrap_or(1);
    let (standing, mut note) = standing_of(fact, depth);
    let mut held = fact.suspended();
    if let Some(stopped) = suspended_behind(name, context) {
        note = stopped;
        held = true;
    }
    let mut before: Vec<&ItemName> = context.up.get(name).into_iter().flatten().collect();
    context.sorter.sort(&mut before);
    let mut after: Vec<&ItemName> = context.down.get(name).into_iter().flatten().collect();
    after.sort_by(|a, b| {
        context
            .sorter
            .depth(a)
            .cmp(&context.sorter.depth(b))
            .then_with(|| a.cmp(b))
    });
    let frees_count = after.len();
    let direct: Vec<ItemName> = context
        .needs
        .get(name)
        .into_iter()
        .flatten()
        .filter(|need| context.shown.contains(need))
        .cloned()
        .collect();
    let place = context
        .order
        .iter()
        .position(|one| *one == name)
        .map(|at| u32::try_from(at + 1).unwrap_or(u32::MAX));
    PlannedFeature {
        name: name.clone(),
        title: fact.card.title.as_str().to_owned(),
        project: fact.project.clone(),
        what: context
            .input
            .outcomes
            .get(name)
            .cloned()
            .unwrap_or_default(),
        standing,
        note,
        held,
        column,
        row,
        needs: direct,
        first: before
            .iter()
            .filter_map(|one| related(one, context))
            .collect(),
        frees: after
            .iter()
            .filter_map(|one| related(one, context))
            .collect(),
        frees_count: u32::try_from(frees_count).unwrap_or(u32::MAX),
        place,
    }
}

fn head_of(
    input: &PlannedInput<'_>,
    facts: &BTreeMap<ItemName, Facts<'_>>,
    graph: &[&ItemName],
    depths: &BTreeMap<ItemName, usize>,
    order: &[&ItemName],
    only: Option<&str>,
) -> String {
    if let Some(aim) = input.aim.filter(|aim| graph.contains(aim)) {
        let title = facts
            .get(aim)
            .map_or_else(String::new, |fact| fact.card.title.as_str().to_owned());
        return format!("{} to finish before {title}", order.len().saturating_sub(1));
    }
    let mine: Vec<&&ItemName> = graph
        .iter()
        .filter(|name| {
            facts.get(**name).is_some_and(|fact| {
                !fact.left_out(only) && (only.is_none() || fact.project.as_deref() == only)
            })
        })
        .collect();
    let planned = mine
        .iter()
        .filter(|name| depths.get(***name).copied().unwrap_or(1) > 0)
        .count();
    let ready = mine
        .iter()
        .filter(|name| depths.get(***name).copied().unwrap_or(1) == 1)
        .filter(|name| facts.get(***name).is_some_and(|fact| !fact.suspended()))
        .count();
    let ready = if ready == 0 {
        "none".to_owned()
    } else {
        ready.to_string()
    };
    match planned {
        0 => "Nothing is planned".to_owned(),
        1 => format!("1 feature planned, {ready} can start now"),
        many => format!("{many} features planned, {ready} can start now"),
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use plumage_kernel::{
        DecisionId, ItemKind, ItemLevel, ItemName, PlumeName, ProjectId, Title, UnixMillis, WorkId,
        WorkRef, WorkWait,
    };

    use super::{Planned, PlannedInput, PlannedStanding};
    use crate::{Card, CardState, Home};

    fn card(name: &str, needs: &[&str]) -> Card {
        Card {
            name: ItemName::parse(name).unwrap(),
            title: Title::parse(&format!("Title of {name}")).unwrap(),
            kind: ItemKind::Work,
            level: ItemLevel::Standard,
            priority: false,
            verifies: None,
            tags: Vec::new(),
            added_at: UnixMillis::new(1),
            state: CardState::Open,
            needs_person: false,
            to_explain: None,
            withdrawn: None,
            waits_on_withdrawn: Vec::new(),
            suspended: None,
            waits_on_suspended: Vec::new(),
            project: None,
            repo_gap: None,
            needs: needs.iter().map(|n| ItemName::parse(n).unwrap()).collect(),
            reworks: None,
            decided_in: None,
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
        let mut one = card(name, &[]);
        one.state = CardState::Claimed {
            plume: PlumeName::parse("wren").unwrap(),
            renewed_at: UnixMillis::new(1),
            paused: None,
            failed_tries: 0,
            craft: None,
        };
        one
    }

    fn plan(cards: &[Card], only: Option<&str>, aim: Option<&str>) -> Planned {
        plan_with(cards, &BTreeMap::new(), &[], only, aim)
    }

    fn plan_with(
        cards: &[Card],
        homes: &BTreeMap<ProjectId, Home>,
        waits: &[WorkWait],
        only: Option<&str>,
        aim: Option<&str>,
    ) -> Planned {
        let aim = aim.map(|name| ItemName::parse(name).unwrap());
        Planned::of(&PlannedInput {
            cards,
            outcomes: &BTreeMap::new(),
            homes,
            work_waits: waits,
            ideas: Vec::new(),
            only,
            aim: aim.as_ref(),
        })
    }

    fn column_of(planned: &Planned, name: &str) -> u32 {
        planned
            .features
            .iter()
            .find(|feature| feature.name.as_str() == name)
            .unwrap()
            .column
    }

    fn names(planned: &Planned) -> Vec<&str> {
        planned
            .features
            .iter()
            .map(|feature| feature.name.as_str())
            .collect()
    }

    fn chain() -> Vec<Card> {
        vec![
            claimed("base"),
            card("free", &[]),
            card("then", &["base"]),
            card("after", &["then", "free"]),
            card("later", &["after"]),
            card("last", &["later"]),
        ]
    }

    #[test]
    fn features_sit_in_columns_by_what_has_to_happen_first() {
        let planned = plan(&chain(), None, None);
        let columns: Vec<u32> = ["base", "free", "then", "after", "later", "last"]
            .iter()
            .map(|name| column_of(&planned, name))
            .collect();
        assert_eq!(columns, vec![0, 1, 2, 3, 4, 4]);
    }

    #[test]
    fn a_feature_says_what_it_waits_on_and_what_it_frees() {
        let planned = plan(&chain(), None, None);
        let after = planned
            .features
            .iter()
            .find(|feature| feature.name.as_str() == "after")
            .unwrap();
        let first: Vec<&str> = after.first.iter().map(|one| one.name.as_str()).collect();
        let frees: Vec<&str> = after.frees.iter().map(|one| one.name.as_str()).collect();
        assert_eq!(first, vec!["base", "free", "then"]);
        assert_eq!(frees, vec!["later", "last"]);
        assert_eq!(after.frees_count, 2);
    }

    #[test]
    fn what_frees_the_most_comes_first_in_its_column() {
        let cards = vec![
            card("small", &[]),
            card("big", &[]),
            card("one", &["big"]),
            card("two", &["big"]),
        ];
        let planned = plan(&cards, None, None);
        assert_eq!(names(&planned)[..2], ["big", "small"]);
    }

    #[test]
    fn standing_is_said_in_words() {
        let planned = plan(&chain(), None, None);
        let note = |name: &str| {
            let feature = planned
                .features
                .iter()
                .find(|feature| feature.name.as_str() == name)
                .unwrap();
            (feature.standing, feature.note.clone())
        };
        assert_eq!(
            note("base"),
            (PlannedStanding::UnderWay, "being built".to_owned())
        );
        assert_eq!(
            note("free"),
            (PlannedStanding::CanStart, "can start now".to_owned())
        );
        assert_eq!(
            note("then"),
            (PlannedStanding::Waiting, "waiting".to_owned())
        );
    }

    #[test]
    fn a_feature_that_needs_a_person_is_said_to() {
        let mut asking = claimed("asks");
        asking.needs_person = true;
        let planned = plan(&[asking, card("later", &["asks"])], None, None);
        let asks = planned
            .features
            .iter()
            .find(|feature| feature.name.as_str() == "asks")
            .unwrap();
        assert_eq!(asks.standing, PlannedStanding::NeedsYou);
        assert_eq!(asks.note, "needs you");
    }

    #[test]
    fn aiming_keeps_only_the_work_leading_to_a_feature_numbered_in_order() {
        let planned = plan(&chain(), None, Some("after"));
        assert_eq!(planned.features.len(), 4);
        let places: Vec<(&str, Option<u32>)> = ["base", "free", "then", "after"]
            .iter()
            .map(|name| {
                let feature = planned
                    .features
                    .iter()
                    .find(|feature| feature.name.as_str() == *name)
                    .unwrap();
                (*name, feature.place)
            })
            .collect();
        assert_eq!(
            places,
            vec![
                ("base", Some(1)),
                ("free", Some(2)),
                ("then", Some(3)),
                ("after", Some(4))
            ]
        );
        assert_eq!(planned.head, "3 to finish before Title of after");
        assert_eq!(planned.aiming, Some(ItemName::parse("after").unwrap()));
    }

    #[test]
    fn the_work_to_start_for_a_feature_leaves_out_what_is_under_way() {
        let planned = plan(&chain(), None, None);
        let work = |name: &str| -> Vec<String> {
            planned
                .to_start_for(&ItemName::parse(name).unwrap())
                .iter()
                .map(ToString::to_string)
                .collect()
        };
        assert_eq!(work("then"), vec!["then"]);
        assert_eq!(work("after"), vec!["free", "then", "after"]);
        assert_eq!(work("base"), Vec::<String>::new());
        assert_eq!(work("nope"), Vec::<String>::new());
    }

    #[test]
    fn work_under_way_that_nothing_waits_on_is_left_to_the_under_way_view() {
        let busy = claimed("busy");
        let planned = plan(&[busy], None, None);
        assert_eq!(planned.features.len(), 0);
        assert_eq!(planned.projects, Vec::<String>::new());
        assert_eq!(planned.head, "Nothing is planned");
    }

    #[test]
    fn under_way_work_only_other_under_way_work_waits_on_is_left_off_and_not_freed() {
        let base = claimed("base");
        let mut busy = claimed("busy");
        busy.needs = vec![ItemName::parse("base").unwrap()];
        let planned = plan(&[base, busy], None, None);
        assert_eq!(planned.features.len(), 0);
    }

    #[test]
    fn aiming_at_work_left_off_the_map_aims_at_nothing() {
        let planned = plan(&[claimed("busy")], None, Some("busy"));
        assert_eq!(planned.aiming, None);
        assert_eq!(planned.head, "Nothing is planned");
    }

    #[test]
    fn what_a_feature_frees_is_only_what_is_on_the_map() {
        let base = claimed("base");
        let mid = card("mid", &["base"]);
        let planned = plan(&[base, mid], None, None);
        let base = planned
            .features
            .iter()
            .find(|one| one.name.as_str() == "base")
            .unwrap();
        assert_eq!(base.frees.len(), 1);
        assert_eq!(base.frees_count, 1);
    }

    #[test]
    fn aiming_at_an_unknown_feature_aims_at_nothing() {
        let planned = plan(&chain(), None, Some("nope"));
        assert_eq!(planned.aiming, None);
        assert_eq!(planned.features.len(), 6);
    }

    fn home(project: &str, title: &str) -> Home {
        Home {
            id: ProjectId::parse(project).unwrap(),
            title: title.to_owned(),
            suspended_at: None,
        }
    }

    fn at(card: &mut Card, work: &str, project: &str) {
        let work = WorkId::parse(work).unwrap();
        card.decided_in = Some(DecisionId::of(&work, 1));
        card.project = Some(ProjectId::parse(project).unwrap());
    }

    fn homes_of(pairs: &[(&str, &str)]) -> BTreeMap<ProjectId, Home> {
        pairs
            .iter()
            .map(|(project, title)| (ProjectId::parse(project).unwrap(), home(project, title)))
            .collect()
    }

    #[test]
    fn a_project_filter_keeps_what_the_project_waits_on_in_others() {
        let mut a = card("plumage-one", &[]);
        let mut b = card("murmur-one", &["plumage-one"]);
        let mut c = card("plumage-two", &[]);
        at(&mut a, "wa", "plumage");
        at(&mut b, "wb", "murmur");
        at(&mut c, "wc", "plumage");
        let homes = homes_of(&[("plumage", "Plumage"), ("murmur", "Murmur")]);
        let cards = [a, b, c];
        let planned = plan_with(&cards, &homes, &[], Some("Murmur"), None);
        let mut kept = names(&planned);
        kept.sort_unstable();
        assert_eq!(kept, vec!["murmur-one", "plumage-one"]);
        assert_eq!(planned.projects, vec!["Murmur", "Plumage"]);
        assert_eq!(planned.only.as_deref(), Some("Murmur"));
    }

    #[test]
    fn a_feature_is_in_the_project_its_card_names_without_a_decision() {
        let mut a = card("plumage-one", &[]);
        a.project = Some(ProjectId::parse("plumage").unwrap());
        let mut b = card("murmur-one", &["plumage-one"]);
        b.project = Some(ProjectId::parse("murmur").unwrap());
        let homes = homes_of(&[("plumage", "Plumage"), ("murmur", "Murmur")]);
        let cards = [a, b];
        let planned = plan_with(&cards, &homes, &[], Some("Murmur"), None);
        let projects: Vec<Option<&str>> = planned
            .features
            .iter()
            .map(|feature| feature.project.as_deref())
            .collect();
        assert_eq!(projects, vec![Some("Plumage"), Some("Murmur")]);
        assert_eq!(planned.projects, vec!["Murmur", "Plumage"]);
        assert_eq!(names(&planned).len(), 2);
    }

    #[test]
    fn two_projects_sharing_a_work_id_keep_their_own_links() {
        let mut a = card("first", &[]);
        let mut b = card("second", &[]);
        let mut c = card("third", &[]);
        at(&mut a, "same", "accounts");
        at(&mut b, "same", "shop");
        at(&mut c, "other", "shop");
        let homes = homes_of(&[("accounts", "Accounts"), ("shop", "Shop")]);
        let wait = WorkWait {
            work: WorkRef::new(
                &ProjectId::parse("shop").unwrap(),
                &WorkId::parse("other").unwrap(),
            ),
            needs: WorkRef::new(
                &ProjectId::parse("shop").unwrap(),
                &WorkId::parse("same").unwrap(),
            ),
        };
        let cards = [a, b, c];
        let planned = plan_with(&cards, &homes, &[wait], None, None);
        assert_eq!(column_of(&planned, "third"), 2);
        assert_eq!(column_of(&planned, "second"), 1);
    }

    #[test]
    fn under_way_columns_order_by_what_the_map_shows_they_free() {
        let mut off_map = Vec::new();
        for name in ["u-dep-1", "u-dep-2", "u-dep-3"] {
            let mut one = claimed(name);
            one.needs = vec![ItemName::parse("a-wide").unwrap()];
            off_map.push(one);
        }
        let mut cards = vec![
            claimed("a-wide"),
            card("a-planned", &["a-wide"]),
            claimed("b-busy"),
            card("b-first", &["b-busy"]),
            card("b-second", &["b-busy"]),
        ];
        cards.extend(off_map);
        let planned = plan(&cards, None, None);
        let order: Vec<(&str, u32)> = planned
            .features
            .iter()
            .filter(|feature| feature.column == 0)
            .map(|feature| (feature.name.as_str(), feature.frees_count))
            .collect();
        assert_eq!(order, vec![("b-busy", 2), ("a-wide", 1)]);
    }

    fn suspended_finch() -> Vec<Card> {
        let mut song = card("song", &[]);
        at(&mut song, "song", "finch");
        song.suspended = Some(Box::new(plumage_kernel::Suspension {
            by: PlumeName::parse("ana").unwrap(),
            at: UnixMillis::new(0),
            ends_sessions: false,
        }));
        let mut tune = card("tune", &[]);
        at(&mut tune, "tune", "finch");
        tune.suspended = song.suspended.clone();
        let mut choir = card("choir", &["song"]);
        at(&mut choir, "choir", "plumage");
        let mut band = card("band", &[]);
        at(&mut band, "band", "plumage");
        vec![song, tune, choir, band]
    }

    fn finch_homes() -> BTreeMap<ProjectId, Home> {
        homes_of(&[("finch", "Finch"), ("plumage", "Plumage")])
    }

    #[test]
    fn a_suspended_project_is_left_out_unless_the_filter_chooses_it() {
        let planned = plan_with(&suspended_finch(), &finch_homes(), &[], None, None);
        assert_eq!(names(&planned), vec!["band", "choir"]);
        assert_eq!(planned.projects, vec!["Finch", "Plumage"]);

        let chosen = plan_with(&suspended_finch(), &finch_homes(), &[], Some("Finch"), None);
        assert_eq!(names(&chosen), vec!["song", "tune"]);
        let note = &chosen.features[0].note;
        assert_eq!(note, "its project is suspended");
    }

    #[test]
    fn work_waiting_on_a_suspended_project_says_so_by_name() {
        let planned = plan_with(&suspended_finch(), &finch_homes(), &[], None, None);
        let choir = planned
            .features
            .iter()
            .find(|feature| feature.name.as_str() == "choir")
            .unwrap();
        assert_eq!(
            choir.note,
            "waits on Title of song in Finch, which is suspended"
        );
        assert_eq!(choir.standing, PlannedStanding::Waiting);
    }

    #[test]
    fn the_head_leaves_out_a_suspended_project_unless_chosen() {
        let planned = plan_with(&suspended_finch(), &finch_homes(), &[], None, None);
        assert_eq!(planned.head, "2 features planned, 1 can start now");
        let chosen = plan_with(&suspended_finch(), &finch_homes(), &[], Some("Finch"), None);
        assert_eq!(chosen.head, "2 features planned, none can start now");
    }

    fn idea(project: &str, title: &str, number: u64) -> super::PlannedIdea {
        super::PlannedIdea {
            project: title.to_owned(),
            project_id: ProjectId::parse(project).unwrap(),
            number,
            title: format!("Idea {number}"),
            level: plumage_kernel::IdeaLevel::Keep,
            url: String::new(),
            source: String::new(),
        }
    }

    fn plan_ideas(
        homes: &BTreeMap<ProjectId, Home>,
        ideas: Vec<super::PlannedIdea>,
        only: Option<&str>,
    ) -> Planned {
        Planned::of(&PlannedInput {
            cards: &[],
            outcomes: &BTreeMap::new(),
            homes,
            work_waits: &[],
            ideas,
            only,
            aim: None,
        })
    }

    fn finch_suspended_homes() -> BTreeMap<ProjectId, Home> {
        let mut homes = finch_homes();
        homes
            .get_mut(&ProjectId::parse("finch").unwrap())
            .unwrap()
            .suspended_at = Some(UnixMillis::new(5));
        homes
    }

    #[test]
    fn a_suspended_projects_ideas_are_left_out_unless_the_filter_chooses_it() {
        let homes = finch_suspended_homes();
        let ideas = vec![idea("finch", "Finch", 1), idea("plumage", "Plumage", 2)];
        let planned = plan_ideas(&homes, ideas.clone(), None);
        let shown: Vec<u64> = planned.ideas.iter().map(|one| one.number).collect();
        assert_eq!(shown, vec![2]);
        assert_eq!(planned.projects, vec!["Finch"]);

        let chosen = plan_ideas(&homes, ideas, Some("Finch"));
        let shown: Vec<u64> = chosen.ideas.iter().map(|one| one.number).collect();
        assert_eq!(shown, vec![1, 2]);
        assert_eq!(chosen.only.as_deref(), Some("Finch"));
    }

    #[test]
    fn a_suspended_projects_small_fixes_are_left_out_unless_the_filter_chooses_it() {
        let mut cards = suspended_finch();
        for card in &mut cards {
            if card.name.as_str() == "tune" {
                card.level = ItemLevel::Light;
            }
        }
        let planned = plan_with(&cards, &finch_homes(), &[], None, None);
        assert_eq!(planned.on_their_own.len(), 0);
        assert_eq!(planned.projects, vec!["Finch", "Plumage"]);
        let chosen = plan_with(&cards, &finch_homes(), &[], Some("Finch"), None);
        let alone: Vec<&str> = chosen
            .on_their_own
            .iter()
            .map(|one| one.name.as_str())
            .collect();
        assert_eq!(alone, vec!["tune"]);
    }

    #[test]
    fn has_suspended_is_set_when_a_suspended_project_has_only_ideas_beside_an_active_one() {
        let homes = finch_suspended_homes();
        let ideas = vec![idea("finch", "Finch", 1), idea("plumage", "Plumage", 2)];
        assert!(plan_ideas(&homes, ideas, None).has_suspended);
    }

    #[test]
    fn has_suspended_is_set_when_work_without_a_project_is_shown_beside_a_suspended_one() {
        let mut cards = suspended_finch();
        cards.retain(|card| card.name.as_str() == "tune");
        let mut loose = card("loose", &[]);
        loose.level = ItemLevel::Light;
        cards.push(loose);
        let planned = plan_with(&cards, &finch_homes(), &[], None, None);
        assert!(planned.has_suspended);
        assert_eq!(planned.projects, vec!["Finch"]);
        assert_eq!(planned.on_their_own.len(), 1);
    }

    #[test]
    fn has_suspended_is_clear_when_nothing_is_suspended() {
        let mut cards = suspended_finch();
        for card in &mut cards {
            card.suspended = None;
        }
        assert!(!plan_with(&cards, &finch_homes(), &[], None, None).has_suspended);
        let ideas = vec![idea("finch", "Finch", 1)];
        assert!(!plan_ideas(&finch_homes(), ideas, None).has_suspended);
    }

    #[test]
    fn a_sole_suspended_project_with_only_ideas_can_still_be_chosen() {
        let homes = finch_suspended_homes();
        let planned = plan_ideas(&homes, vec![idea("finch", "Finch", 1)], None);
        assert_eq!(planned.ideas.len(), 0);
        assert_eq!(planned.projects, vec!["Finch"]);
    }

    #[test]
    fn work_held_by_suspension_is_marked_on_the_card_and_on_what_it_waits_on() {
        let planned = plan_with(&suspended_finch(), &finch_homes(), &[], None, None);
        let choir = planned
            .features
            .iter()
            .find(|feature| feature.name.as_str() == "choir")
            .unwrap();
        let band = planned
            .features
            .iter()
            .find(|feature| feature.name.as_str() == "band")
            .unwrap();
        assert!(choir.held);
        assert!(!band.held);
        assert!(choir.first.iter().all(|one| one.suspended));
        let chosen = plan_with(&suspended_finch(), &finch_homes(), &[], Some("Finch"), None);
        assert!(chosen.features.iter().all(|feature| feature.held));
    }

    #[test]
    fn an_unknown_project_filter_filters_nothing() {
        let planned = plan(&chain(), Some("Nowhere"), None);
        assert_eq!(planned.only, None);
        assert_eq!(planned.features.len(), 6);
    }

    #[test]
    fn links_between_features_of_different_projects_make_one_wait_on_the_other() {
        let mut a = card("first", &[]);
        let mut b = card("second", &[]);
        at(&mut a, "wa", "accounts");
        at(&mut b, "wb", "shop");
        let homes = homes_of(&[("accounts", "Accounts"), ("shop", "Shop")]);
        let wait = WorkWait {
            work: WorkRef::new(
                &ProjectId::parse("shop").unwrap(),
                &WorkId::parse("wb").unwrap(),
            ),
            needs: WorkRef::new(
                &ProjectId::parse("accounts").unwrap(),
                &WorkId::parse("wa").unwrap(),
            ),
        };
        let cards = [a, b];
        let planned = plan_with(&cards, &homes, &[wait], None, None);
        assert_eq!(column_of(&planned, "first"), 1);
        assert_eq!(column_of(&planned, "second"), 2);
    }

    #[test]
    fn small_fixes_nothing_waits_on_are_listed_on_their_own() {
        let mut fix = card("fix", &[]);
        fix.level = ItemLevel::Light;
        let mut linked = card("linked", &["fix"]);
        linked.level = ItemLevel::Light;
        let mut tiny = card("tiny", &[]);
        tiny.level = ItemLevel::Light;
        let planned = plan(&[fix, linked, tiny], None, None);
        let alone: Vec<&str> = planned
            .on_their_own
            .iter()
            .map(|one| one.name.as_str())
            .collect();
        assert_eq!(alone, vec!["tiny"]);
        assert_eq!(planned.features.len(), 2);
    }

    #[test]
    fn the_head_counts_what_is_planned_and_what_can_start() {
        assert_eq!(
            plan(&chain(), None, None).head,
            "5 features planned, 1 can start now"
        );
        assert_eq!(plan(&[], None, None).head, "Nothing is planned");
        assert_eq!(
            plan(&[claimed("only")], None, None).head,
            "Nothing is planned"
        );
        assert_eq!(
            plan(&[card("one", &["gone"])], None, None).head,
            "1 feature planned, 1 can start now"
        );
        assert_eq!(
            plan(&[card("a", &[]), card("b", &["a"])], None, None).head,
            "2 features planned, 1 can start now"
        );
        assert_eq!(
            plan(&[claimed("a"), card("b", &["a"])], None, None).head,
            "1 feature planned, none can start now"
        );
    }

    #[test]
    fn a_loop_among_needs_does_not_hang() {
        let planned = plan(&[card("a", &["b"]), card("b", &["a"])], None, None);
        assert_eq!(planned.features.len(), 2);
    }

    #[test]
    fn finished_and_withdrawn_work_is_left_out() {
        let mut done = card("done", &[]);
        done.state = CardState::Done {
            plume: PlumeName::parse("wren").unwrap(),
            at: UnixMillis::new(2),
            verdict: None,
            craft: None,
        };
        let planned = plan(&[done, card("waits", &["done"])], None, None);
        assert_eq!(names(&planned), vec!["waits"]);
        assert_eq!(column_of(&planned, "waits"), 1);
    }

    #[test]
    fn a_feature_of_two_pieces_keeps_every_wait_on_both_sides() {
        let mut cards = [
            card("a-one", &[]),
            card("a-two", &[]),
            card("b-one", &[]),
            card("b-two", &[]),
        ];
        at(&mut cards[0], "wa", "accounts");
        at(&mut cards[1], "wa", "accounts");
        at(&mut cards[2], "wb", "shop");
        at(&mut cards[3], "wb", "shop");
        let homes = homes_of(&[("accounts", "Accounts"), ("shop", "Shop")]);
        let wait = WorkWait {
            work: WorkRef::new(
                &ProjectId::parse("shop").unwrap(),
                &WorkId::parse("wb").unwrap(),
            ),
            needs: WorkRef::new(
                &ProjectId::parse("accounts").unwrap(),
                &WorkId::parse("wa").unwrap(),
            ),
        };
        let planned = plan_with(&cards, &homes, &[wait], None, None);
        assert_eq!(column_of(&planned, "a-one"), 1);
        assert_eq!(column_of(&planned, "a-two"), 1);
        assert_eq!(column_of(&planned, "b-one"), 2);
        assert_eq!(column_of(&planned, "b-two"), 2);
    }

    #[test]
    fn a_finished_feature_with_a_live_rework_is_still_under_way() {
        let mut root = card("root", &[]);
        root.state = CardState::Done {
            plume: PlumeName::parse("wren").unwrap(),
            at: UnixMillis::new(2),
            verdict: None,
            craft: None,
        };
        let mut rework = card("root-rework", &[]);
        rework.reworks = Some(ItemName::parse("root").unwrap());
        let finished = [root.clone()];
        let live = [root, rework];
        assert_eq!(super::features_under_way(&finished).len(), 0);
        assert_eq!(
            super::features_under_way(&live),
            vec![&ItemName::parse("root").unwrap()]
        );
    }
}
