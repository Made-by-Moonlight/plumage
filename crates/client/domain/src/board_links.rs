use std::collections::{BTreeMap, BTreeSet};

use plumage_kernel::{DecisionId, ItemName, Line, ProjectId, Verdict};

use crate::{Card, CardState};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NeedState {
    Pending,
    Unverified,
    Reworking,
    Done,
    Withdrawn,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Need {
    pub name: ItemName,
    pub state: NeedState,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CardLinks {
    pub project: Option<ProjectId>,
    pub waits_on: Vec<Need>,
    pub holds_up: Vec<ItemName>,
    pub held_up_blocked: bool,
    pub reworks: Option<ItemName>,
    pub verifies: Option<ItemName>,
    pub carries_out: Option<Line>,
    pub chain: BTreeSet<ItemName>,
}

impl CardLinks {
    pub fn lines(&self) -> Vec<String> {
        let mut lines = Vec::new();
        if let Some(project) = &self.project {
            lines.push(format!("in {project}"));
        }
        for need in &self.waits_on {
            lines.push(match need.state {
                NeedState::Pending => format!("waits on {}", need.name),
                NeedState::Unverified => {
                    format!("waits on {}: built, not verified yet", need.name)
                }
                NeedState::Reworking => format!("waits on {}: being reworked", need.name),
                NeedState::Done => format!("waits on {} ✓", need.name),
                NeedState::Withdrawn => {
                    format!("waits on {}: withdrawn, blocked until put back", need.name)
                }
            });
        }
        if !self.holds_up.is_empty() {
            let names: Vec<&str> = self.holds_up.iter().map(ItemName::as_str).collect();
            let line = format!("holds up {}", names.join(", "));
            lines.push(if self.held_up_blocked {
                format!("{line}: blocked until put back")
            } else {
                line
            });
        }
        if let Some(work) = &self.reworks {
            lines.push(format!("reworks {work}"));
        }
        if let Some(work) = &self.verifies {
            lines.push(format!("verifies {work}"));
        }
        if let Some(decision) = &self.carries_out {
            lines.push(format!("carries out: {decision}"));
        }
        lines
    }

    pub fn summary(&self) -> Option<String> {
        let waiting = self
            .waits_on
            .iter()
            .filter(|need| need.state != NeedState::Done)
            .count();
        match waiting {
            0 => None,
            1 => Some("waits on 1 item".to_owned()),
            count => Some(format!("waits on {count} items")),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TreeRow {
    pub name: ItemName,
    pub depth: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecisionGroup {
    pub project: Option<ProjectId>,
    pub decision: Option<DecisionId>,
    pub wording: Option<Line>,
    pub rows: Vec<TreeRow>,
}

pub fn links_of(cards: &[Card]) -> BTreeMap<ItemName, CardLinks> {
    let by_name: BTreeMap<&ItemName, &Card> = cards.iter().map(|card| (&card.name, card)).collect();
    let mut held: BTreeMap<&ItemName, Vec<&Card>> = BTreeMap::new();
    for card in cards {
        for need in &card.needs {
            held.entry(need).or_default().push(card);
        }
    }
    let mut links = BTreeMap::new();
    for card in cards {
        let waits_on = card
            .needs
            .iter()
            .map(|name| Need {
                name: name.clone(),
                state: match by_name.get(name) {
                    Some(needed) if finished(needed, cards) => NeedState::Done,
                    Some(needed) if needed.withdrawn.is_some() => NeedState::Withdrawn,
                    Some(needed) if withdrawn_behind(needed, cards) => NeedState::Withdrawn,
                    Some(needed) if being_reworked(needed, cards) => NeedState::Reworking,
                    Some(Card {
                        state: CardState::Done { .. },
                        ..
                    }) => NeedState::Unverified,
                    Some(_) | None => NeedState::Pending,
                },
            })
            .collect();
        let mut holds_up: Vec<ItemName> = held.get(&card.name).map_or_else(Vec::new, |holders| {
            holders.iter().map(|holder| holder.name.clone()).collect()
        });
        holds_up.sort();
        links.insert(
            card.name.clone(),
            CardLinks {
                project: card.project.clone(),
                waits_on,
                holds_up,
                held_up_blocked: card.withdrawn.is_some(),
                reworks: card.reworks.clone(),
                verifies: card.verifies.clone(),
                carries_out: card.decision.clone(),
                chain: chain_of(card, &by_name, &held),
            },
        );
    }
    links
}

fn followers<'a>(card: &Card, cards: &'a [Card]) -> impl Iterator<Item = &'a Card> {
    let name = card.name.clone();
    cards.iter().filter(move |other| {
        other.reworks.as_ref() == Some(&name) || other.verifies.as_ref() == Some(&name)
    })
}

fn finished(card: &Card, cards: &[Card]) -> bool {
    let CardState::Done { verdict, .. } = &card.state else {
        return false;
    };
    if let Some(work) = &card.verifies {
        if card.merge_wait.is_some() || card.withdrawn.is_some() {
            return false;
        }
        return match verdict {
            Some(Verdict::Pass) => cards
                .iter()
                .find(|other| &other.name == work)
                .is_none_or(|other| other.merge_wait.is_none()),
            Some(Verdict::Fail) => cards
                .iter()
                .find(|other| &other.name == work)
                .is_some_and(|other| finished(other, cards)),
            None => false,
        };
    }
    let reworks: Vec<&Card> = cards
        .iter()
        .filter(|other| other.reworks.as_ref() == Some(&card.name))
        .collect();
    if !reworks.is_empty() {
        return reworks.iter().all(|rework| finished(rework, cards));
    }
    if card.merge_wait.is_some() || card.withdrawn.is_some() {
        return false;
    }
    let verdicts: BTreeSet<bool> = cards
        .iter()
        .filter(|other| other.verifies.as_ref() == Some(&card.name))
        .filter_map(|check| match &check.state {
            CardState::Done { verdict, .. } => verdict.map(|verdict| verdict == Verdict::Pass),
            CardState::Open | CardState::Waiting(_) | CardState::Claimed { .. } => None,
        })
        .collect();
    verdicts == BTreeSet::from([true])
}

fn being_reworked(need: &Card, cards: &[Card]) -> bool {
    let mut judged: BTreeSet<&ItemName> = BTreeSet::from([&need.name]);
    judged.extend(
        cards
            .iter()
            .filter(|check| check.verifies.as_ref() == Some(&need.name))
            .filter(|check| {
                matches!(
                    check.state,
                    CardState::Done {
                        verdict: Some(Verdict::Fail),
                        ..
                    }
                )
            })
            .map(|check| &check.name),
    );
    cards.iter().any(|rework| {
        rework
            .reworks
            .as_ref()
            .is_some_and(|put_right| judged.contains(put_right))
            && !finished(rework, cards)
    })
}

fn withdrawn_behind(need: &Card, cards: &[Card]) -> bool {
    let mut seen = BTreeSet::new();
    let mut pending: Vec<&Card> = vec![need];
    if let Some(work) = &need.verifies {
        pending.extend(cards.iter().filter(|other| &other.name == work));
    }
    while let Some(card) = pending.pop() {
        if !seen.insert(&card.name) {
            continue;
        }
        if card.withdrawn.is_some() {
            return true;
        }
        pending.extend(followers(card, cards));
    }
    false
}

fn upstream(card: &Card) -> impl Iterator<Item = &ItemName> {
    card.needs
        .iter()
        .chain(card.reworks.iter())
        .chain(card.verifies.iter())
}

fn chain_of(
    start: &Card,
    by_name: &BTreeMap<&ItemName, &Card>,
    held: &BTreeMap<&ItemName, Vec<&Card>>,
) -> BTreeSet<ItemName> {
    let mut chain = BTreeSet::from([start.name.clone()]);
    let mut pending = vec![start];
    while let Some(card) = pending.pop() {
        for name in upstream(card) {
            if let Some(next) = by_name.get(name)
                && chain.insert(name.clone())
            {
                pending.push(next);
            }
        }
    }
    let mut pending = vec![&start.name];
    while let Some(name) = pending.pop() {
        for dependent in dependents(name, held, by_name) {
            if chain.insert(dependent.name.clone()) {
                pending.push(&dependent.name);
            }
        }
    }
    chain
}

fn dependents<'a>(
    name: &ItemName,
    held: &BTreeMap<&ItemName, Vec<&'a Card>>,
    by_name: &BTreeMap<&ItemName, &'a Card>,
) -> Vec<&'a Card> {
    let mut found: Vec<&Card> = held.get(name).cloned().unwrap_or_default();
    found.extend(by_name.values().filter(|card| {
        card.reworks.as_ref() == Some(name) || card.verifies.as_ref() == Some(name)
    }));
    found
}

pub fn decision_groups(cards: &[&Card]) -> Vec<DecisionGroup> {
    type Origin<'a> = (Option<&'a ProjectId>, Option<&'a DecisionId>);
    let mut grouped: BTreeMap<Origin, Vec<&Card>> = BTreeMap::new();
    for card in cards {
        grouped
            .entry((card.project.as_ref(), card.decided_in.as_ref()))
            .or_default()
            .push(card);
    }
    let mut groups: Vec<DecisionGroup> = grouped
        .into_iter()
        .map(|((project, decision), members)| DecisionGroup {
            project: project.cloned(),
            decision: decision.cloned(),
            wording: members.iter().find_map(|card| card.decision.clone()),
            rows: tree_rows(&members),
        })
        .collect();
    groups.sort_by_key(|group| {
        (
            group.project.is_none(),
            group.project.clone(),
            group.decision.is_none(),
            group.decision.clone(),
        )
    });
    groups
}

fn tree_rows(members: &[&Card]) -> Vec<TreeRow> {
    let mut sorted: Vec<&Card> = members.to_vec();
    sorted.sort_by(|a, b| a.name.cmp(&b.name));
    let names: BTreeSet<&ItemName> = sorted.iter().map(|card| &card.name).collect();
    let parents: BTreeMap<ItemName, ItemName> = sorted
        .iter()
        .filter_map(|card| {
            let parent = card
                .needs
                .iter()
                .filter(|need| names.contains(need))
                .min()?;
            Some((card.name.clone(), parent.clone()))
        })
        .collect();
    let mut rows = Vec::new();
    let mut seen = BTreeSet::new();
    let roots = sorted
        .iter()
        .filter(|card| !parents.contains_key(&card.name));
    for root in roots {
        place(&root.name, 0, &parents, &mut seen, &mut rows);
    }
    for card in &sorted {
        place(&card.name, 0, &parents, &mut seen, &mut rows);
    }
    rows
}

fn place(
    name: &ItemName,
    depth: usize,
    parents: &BTreeMap<ItemName, ItemName>,
    seen: &mut BTreeSet<ItemName>,
    rows: &mut Vec<TreeRow>,
) {
    if !seen.insert(name.clone()) {
        return;
    }
    rows.push(TreeRow {
        name: name.clone(),
        depth,
    });
    let children = parents
        .iter()
        .filter(|(_, parent)| *parent == name)
        .map(|(child, _)| child);
    for child in children {
        place(child, depth + 1, parents, seen, rows);
    }
}

#[cfg(test)]
mod tests {
    use plumage_kernel::{
        DecisionId, ItemKind, ItemName, Line, PlumeName, ProjectId, Remark, Title, UnixMillis,
        Verdict, Withdrawal, WorkId,
    };

    use super::NeedState;
    use crate::{BoardView, Card, CardState};

    const HOUR: i64 = 3_600_000;

    fn item(name: &str) -> ItemName {
        ItemName::parse(name).unwrap()
    }

    fn card(name: &str, needs: &[&str]) -> Card {
        Card {
            name: item(name),
            title: Title::parse("Rotate plume tokens daily").unwrap(),
            kind: ItemKind::Work,
            level: plumage_kernel::ItemLevel::Standard,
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
            needs: needs.iter().map(|need| item(need)).collect(),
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
            priority: false,
        }
    }

    fn done(card: Card) -> Card {
        Card {
            state: CardState::Done {
                plume: PlumeName::parse("wren").unwrap(),
                at: UnixMillis::new(HOUR),
                verdict: None,
                craft: None,
            },
            ..card
        }
    }

    fn withdrawn(card: Card) -> Card {
        Card {
            withdrawn: Some(Withdrawal {
                by: PlumeName::parse("kit").unwrap(),
                at: UnixMillis::new(HOUR),
                reason: Remark::parse("Not wanted.").unwrap(),
            }),
            ..card
        }
    }

    fn judged(name: &str, work: &str, verdict: Verdict) -> Card {
        let check = done(Card {
            kind: ItemKind::Verification,
            verifies: Some(item(work)),
            ..card(name, &[])
        });
        Card {
            state: CardState::Done {
                plume: PlumeName::parse("wren").unwrap(),
                at: UnixMillis::new(HOUR),
                verdict: Some(verdict),
                craft: None,
            },
            ..check
        }
    }

    fn view(cards: Vec<Card>) -> BoardView {
        BoardView::arrange(UnixMillis::new(2 * HOUR), cards)
    }

    #[test]
    fn work_still_held_at_a_gate_is_not_finished_for_what_waits_on_it() {
        let held = Card {
            merge_wait: Some(plumage_kernel::MergeWait {
                why: Line::parse("it needs approval").unwrap(),
                pull_request: Line::parse("pull request #1").unwrap(),
                gate: Some(plumage_kernel::GateKind::YourApproval),
            }),
            ..done(card("port", &[]))
        };
        let view = view(vec![
            held,
            judged("verify-port", "port", Verdict::Pass),
            card("adapter", &["port"]),
        ]);

        let adapter = &view.links[&item("adapter")];

        assert_ne!(adapter.waits_on[0].state, NeedState::Done);
        assert!(!adapter.lines().iter().any(|line| line.contains('✓')));
    }

    #[test]
    fn a_passed_verification_of_work_still_held_at_a_gate_is_not_finished() {
        let held = Card {
            merge_wait: Some(plumage_kernel::MergeWait {
                why: Line::parse("it needs approval").unwrap(),
                pull_request: Line::parse("pull request #1").unwrap(),
                gate: Some(plumage_kernel::GateKind::YourApproval),
            }),
            ..done(card("port", &[]))
        };
        let view = view(vec![
            held,
            judged("verify-port", "port", Verdict::Pass),
            card("check-port", &["verify-port"]),
        ]);

        let waiting = &view.links[&item("check-port")];

        assert_ne!(waiting.waits_on[0].state, NeedState::Done);
        assert!(!waiting.lines().iter().any(|line| line.contains('✓')));
    }

    #[test]
    fn a_card_lists_what_it_waits_on_and_what_it_holds_up() {
        let view = view(vec![
            done(card("port", &[])),
            judged("verify-port", "port", Verdict::Pass),
            card("adapter", &["port"]),
            card("budget", &["adapter"]),
            card("merges", &["adapter"]),
        ]);

        let adapter = &view.links[&item("adapter")];

        assert_eq!(adapter.waits_on[0].state, NeedState::Done);
        assert_eq!(adapter.holds_up, [item("budget"), item("merges")]);
        assert_eq!(
            adapter.lines(),
            ["waits on port ✓", "holds up budget, merges"]
        );
        assert_eq!(adapter.summary(), None);
        assert_eq!(
            view.links[&item("budget")].summary().as_deref(),
            Some("waits on 1 item")
        );
    }

    #[test]
    fn a_card_waiting_on_a_withdrawn_item_is_blocked_until_it_is_put_back() {
        let view = view(vec![
            withdrawn(card("old", &[])),
            card("next", &["old"]),
            card("last", &["next", "old"]),
        ]);

        assert_eq!(
            view.links[&item("next")].lines(),
            [
                "waits on old: withdrawn, blocked until put back",
                "holds up last"
            ]
        );
        assert_eq!(
            view.links[&item("old")].lines(),
            ["holds up last, next: blocked until put back"]
        );
        assert_eq!(
            view.links[&item("last")].summary().as_deref(),
            Some("waits on 2 items")
        );
    }

    #[test]
    fn reworks_and_verifications_name_the_work_they_follow() {
        let rework = Card {
            reworks: Some(item("built")),
            ..card("fix-built", &[])
        };
        let check = Card {
            kind: ItemKind::Verification,
            verifies: Some(item("built")),
            decision: Some(Line::parse("Merge verified work").unwrap()),
            ..card("verify-built", &[])
        };
        let view = view(vec![card("built", &[]), rework, check]);

        assert_eq!(view.links[&item("fix-built")].lines(), ["reworks built"]);
        assert_eq!(
            view.links[&item("verify-built")].lines(),
            ["verifies built", "carries out: Merge verified work"]
        );
    }

    #[test]
    fn the_chain_runs_up_and_down_but_not_sideways() {
        let rework = Card {
            reworks: Some(item("middle")),
            ..card("fix-middle", &[])
        };
        let view = view(vec![
            card("root", &[]),
            card("middle", &["root"]),
            card("leaf", &["middle"]),
            card("sibling", &["root"]),
            rework,
            card("alone", &[]),
        ]);

        let chain: Vec<&str> = view.links[&item("middle")]
            .chain
            .iter()
            .map(ItemName::as_str)
            .collect();

        assert_eq!(chain, ["fix-middle", "leaf", "middle", "root"]);
        assert_eq!(view.links[&item("alone")].chain.len(), 1);
    }

    #[test]
    fn decisions_group_their_items_as_a_tree_of_needs() {
        let work = WorkId::parse("merging").unwrap();
        let first = DecisionId::of(&work, 1);
        let second = DecisionId::of(&work, 2);
        let decided = |card: Card, id: &DecisionId| Card {
            decided_in: Some(id.clone()),
            project: None,
            ..card
        };
        let view = view(vec![
            decided(card("port", &[]), &first),
            decided(card("adapter", &["port"]), &first),
            decided(card("budget", &["adapter"]), &first),
            decided(card("other", &[]), &second),
            card("loose", &[]),
        ]);

        let shape: Vec<(Option<String>, Vec<String>)> = view
            .decisions
            .iter()
            .map(|group| {
                let rows = group
                    .rows
                    .iter()
                    .map(|row| format!("{}@{}", row.name, row.depth))
                    .collect();
                (group.decision.as_ref().map(ToString::to_string), rows)
            })
            .collect();

        assert_eq!(
            shape,
            [
                (
                    Some(first.to_string()),
                    vec![
                        "port@0".to_owned(),
                        "adapter@1".to_owned(),
                        "budget@2".to_owned()
                    ]
                ),
                (Some(second.to_string()), vec!["other@0".to_owned()]),
                (None, vec!["loose@0".to_owned()]),
            ]
        );
    }

    #[test]
    fn each_project_groups_its_own_items_and_names_itself_on_them() {
        let work = WorkId::parse("merging").unwrap();
        let first = DecisionId::of(&work, 1);
        let within = |card: Card, project: &str, decided: Option<&DecisionId>| Card {
            decided_in: decided.cloned(),
            project: Some(ProjectId::parse(project).unwrap()),
            ..card
        };
        let view = view(vec![
            card("loose", &[]),
            within(card("song", &[]), "wren", Some(&first)),
            within(card("nest", &[]), "finch", Some(&first)),
            within(card("perch", &[]), "finch", None),
        ]);

        let shape: Vec<(Option<&str>, bool, &str)> = view
            .decisions
            .iter()
            .map(|group| {
                (
                    group.project.as_ref().map(ProjectId::as_str),
                    group.decision.is_some(),
                    group.rows[0].name.as_str(),
                )
            })
            .collect();

        assert_eq!(
            shape,
            [
                (Some("finch"), true, "nest"),
                (Some("finch"), false, "perch"),
                (Some("wren"), true, "song"),
                (None, false, "loose"),
            ]
        );
        assert_eq!(view.links[&item("nest")].lines(), ["in finch"]);
        assert_eq!(view.links[&item("loose")].lines(), Vec::<String>::new());
    }

    #[test]
    fn a_need_whose_rework_was_withdrawn_is_not_shown_as_finished() {
        let rework = Card {
            reworks: Some(item("x")),
            ..withdrawn(card("x-rework-1", &[]))
        };
        let view = view(vec![
            done(card("x", &[])),
            judged("verify-x", "x", Verdict::Fail),
            rework,
            card("on-x", &["x"]),
        ]);

        let links = &view.links[&item("on-x")];

        assert_eq!(links.waits_on[0].state, NeedState::Withdrawn);
        assert_eq!(
            links.lines(),
            ["waits on x: withdrawn, blocked until put back"]
        );
        assert_eq!(links.summary().as_deref(), Some("waits on 1 item"));
    }

    #[test]
    fn a_need_built_but_not_verified_says_so() {
        let view = view(vec![
            done(card("x", &[])),
            card("verify-x", &[]),
            card("on-x", &["x"]),
        ]);

        let links = &view.links[&item("on-x")];

        assert_eq!(links.waits_on[0].state, NeedState::Unverified);
        assert_eq!(links.lines(), ["waits on x: built, not verified yet"]);
        assert_eq!(links.summary().as_deref(), Some("waits on 1 item"));
    }

    #[test]
    fn a_need_whose_verification_failed_and_whose_rework_goes_on_says_so() {
        let rework = Card {
            reworks: Some(item("x")),
            ..card("x-rework-1", &[])
        };
        let view = view(vec![
            done(card("x", &[])),
            judged("verify-x", "x", Verdict::Fail),
            rework,
            card("on-x", &["x"]),
        ]);

        let links = &view.links[&item("on-x")];

        assert_eq!(links.waits_on[0].state, NeedState::Reworking);
        assert_eq!(links.lines(), ["waits on x: being reworked"]);
        assert_eq!(links.summary().as_deref(), Some("waits on 1 item"));
    }
}
