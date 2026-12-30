use std::collections::{BTreeMap, BTreeSet};

use std::time::Duration;

use plumage_kernel::{Craft, PlumeName, PlumePresence, PlumeRole, Tag, UnixMillis};

use crate::{Card, CardState};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Area {
    pub tag: Tag,
    pub items: usize,
    pub open: usize,
    pub waiting: usize,
    pub plumes: Vec<PlumeName>,
    pub crafts: BTreeMap<PlumeName, Craft>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AreaLink {
    pub first: Tag,
    pub second: Tag,
    pub shared: usize,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AreaGraph {
    pub areas: Vec<Area>,
    pub links: Vec<AreaLink>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Neighbour {
    pub area: Area,
    pub steps: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Focus {
    pub area: Area,
    pub neighbours: Vec<Neighbour>,
    pub links: Vec<AreaLink>,
}

pub const FOCUS_REACH: usize = 2;

pub const PLUME_PRESENT: Duration = Duration::from_secs(90);

impl AreaGraph {
    pub fn focus(&self, tag: &Tag) -> Option<Focus> {
        let area = self.areas.iter().find(|area| &area.tag == tag)?.clone();
        let mut steps: BTreeMap<&Tag, usize> = BTreeMap::new();
        steps.insert(tag, 0);
        let mut frontier = vec![tag];
        for step in 1..=FOCUS_REACH {
            let mut next = Vec::new();
            for from in frontier {
                for link in &self.links {
                    let other = if &link.first == from {
                        &link.second
                    } else if &link.second == from {
                        &link.first
                    } else {
                        continue;
                    };
                    if !steps.contains_key(other) {
                        steps.insert(other, step);
                        next.push(other);
                    }
                }
            }
            frontier = next;
        }
        let mut neighbours: Vec<Neighbour> = self
            .areas
            .iter()
            .filter_map(|other| {
                let reached = *steps.get(&other.tag)?;
                (reached > 0).then(|| Neighbour {
                    area: other.clone(),
                    steps: reached,
                })
            })
            .collect();
        neighbours.sort_by(|first, second| {
            (first.steps, &first.area.tag).cmp(&(second.steps, &second.area.tag))
        });
        let links = self
            .links
            .iter()
            .filter(|link| steps.contains_key(&link.first) && steps.contains_key(&link.second))
            .cloned()
            .collect();
        Some(Focus {
            area,
            neighbours,
            links,
        })
    }

    pub fn of(
        cards: &[Card],
        presence: &[PlumePresence],
        now: UnixMillis,
        window: Duration,
    ) -> Self {
        let mut areas: BTreeMap<Tag, Area> = BTreeMap::new();
        let mut links: BTreeMap<(Tag, Tag), usize> = BTreeMap::new();
        for card in cards {
            let tags: BTreeSet<&Tag> = card.tags.iter().collect();
            for tag in &tags {
                let area = areas.entry((*tag).clone()).or_insert_with(|| Area {
                    tag: (*tag).clone(),
                    items: 0,
                    open: 0,
                    waiting: 0,
                    plumes: Vec::new(),
                    crafts: BTreeMap::new(),
                });
                area.items += 1;
                match card.state {
                    CardState::Open => area.open += 1,
                    CardState::Waiting(_) => area.waiting += 1,
                    CardState::Claimed { .. } | CardState::Done { .. } => {}
                }
            }
            let ordered: Vec<&Tag> = tags.into_iter().collect();
            for (index, first) in ordered.iter().enumerate() {
                for second in ordered.iter().skip(index + 1) {
                    *links
                        .entry(((*first).clone(), (*second).clone()))
                        .or_insert(0) += 1;
                }
            }
        }
        for seen in presence
            .iter()
            .filter(|seen| seen.role == PlumeRole::Builder && now.since(seen.asked_at) <= window)
        {
            for tag in &seen.tags {
                if let Some(area) = areas.get_mut(tag) {
                    area.plumes.push(seen.plume.clone());
                    if let Some(craft) = &seen.craft {
                        area.crafts.insert(seen.plume.clone(), craft.clone());
                    }
                }
            }
        }
        for area in areas.values_mut() {
            area.plumes.sort();
            area.plumes.dedup();
        }
        Self {
            areas: areas.into_values().collect(),
            links: links
                .into_iter()
                .map(|((first, second), shared)| AreaLink {
                    first,
                    second,
                    shared,
                })
                .collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use plumage_kernel::{
        Choices, ItemKind, ItemName, Opening, PlumeName, Question, QuestionId, Statement, Tag,
        Title, UnixMillis,
    };
    use plumage_kernel::{Craft, PlumePresence, PlumeRole};
    use std::collections::BTreeSet;
    use std::time::Duration;

    use super::{AreaGraph, FOCUS_REACH};
    use crate::{Card, CardState};

    fn card(name: &str, tags: &[&str], state: CardState) -> Card {
        Card {
            given_up: Vec::new(),
            held_back: Vec::new(),
            after_merge: None,
            merge_wait: None,
            design: None,
            name: ItemName::parse(name).unwrap(),
            title: Title::parse("Rotate plume tokens daily").unwrap(),
            kind: ItemKind::Work,
            level: plumage_kernel::ItemLevel::Standard,
            verifies: None,
            tags: tags.iter().map(|tag| Tag::parse(tag).unwrap()).collect(),
            added_at: UnixMillis::new(0),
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
            priority: false,
        }
    }

    const NOW: UnixMillis = UnixMillis::new(1_000_000);
    const WINDOW: Duration = Duration::from_secs(90);

    fn graph_of(cards: &[Card]) -> AreaGraph {
        AreaGraph::of(cards, &[], NOW, WINDOW)
    }

    fn presence(plume: &str, tags: &[&str], asked_at: UnixMillis) -> PlumePresence {
        PlumePresence {
            craft: None,
            plume: PlumeName::parse(plume).unwrap(),
            role: PlumeRole::Builder,
            repos: BTreeSet::default(),
            tags: tags.iter().map(|tag| Tag::parse(tag).unwrap()).collect(),
            asked_at,
        }
    }

    fn present(graph: &AreaGraph) -> Vec<(&str, Vec<&str>)> {
        graph
            .areas
            .iter()
            .map(|area| {
                (
                    area.tag.as_str(),
                    area.plumes.iter().map(PlumeName::as_str).collect(),
                )
            })
            .collect()
    }

    fn counts(graph: &AreaGraph) -> Vec<(&str, usize, usize, usize)> {
        graph
            .areas
            .iter()
            .map(|area| (area.tag.as_str(), area.items, area.open, area.waiting))
            .collect()
    }

    fn links(graph: &AreaGraph) -> Vec<(&str, &str, usize)> {
        graph
            .links
            .iter()
            .map(|link| (link.first.as_str(), link.second.as_str(), link.shared))
            .collect()
    }

    #[test]
    fn cards_without_tags_make_no_areas() {
        let graph = graph_of(&[card("a", &[], CardState::Open)]);
        assert_eq!(graph, AreaGraph::default());
    }

    #[test]
    fn one_tag_makes_one_area_and_no_links() {
        let graph = graph_of(&[
            card("a", &["auth"], CardState::Open),
            card("b", &["auth"], CardState::Open),
        ]);
        assert_eq!(counts(&graph), [("auth", 2, 2, 0)]);
        assert_eq!(links(&graph), []);
    }

    #[test]
    fn many_tags_make_an_area_each_and_a_link_per_pair() {
        let graph = graph_of(&[card("a", &["ui", "auth", "api"], CardState::Open)]);
        assert_eq!(
            counts(&graph),
            [("api", 1, 1, 0), ("auth", 1, 1, 0), ("ui", 1, 1, 0)]
        );
        assert_eq!(
            links(&graph),
            [("api", "auth", 1), ("api", "ui", 1), ("auth", "ui", 1)]
        );
    }

    #[test]
    fn items_sharing_two_tags_strengthen_their_link() {
        let graph = graph_of(&[
            card("a", &["auth", "ui"], CardState::Open),
            card("b", &["ui", "auth"], CardState::Open),
            card("c", &["ui"], CardState::Open),
        ]);
        assert_eq!(counts(&graph), [("auth", 2, 2, 0), ("ui", 3, 3, 0)]);
        assert_eq!(links(&graph), [("auth", "ui", 2)]);
    }

    fn asking() -> CardState {
        let item = ItemName::parse("b").unwrap();
        let question = Question {
            id: QuestionId::of(&item, 1),
            item,
            opening: Opening {
                by: tawny(),
                at: UnixMillis::new(0),
                statement: Statement {
                    question: "Hello or hi?".parse().unwrap(),
                    why_it_matters: "Every page starts with it.".parse().unwrap(),
                    facts: "Both are used.".parse().unwrap(),
                    choices: Choices::default(),
                },
            },
            later: Vec::new(),
        };
        CardState::Waiting(Box::new(question))
    }

    fn tawny() -> PlumeName {
        PlumeName::parse("tawny").unwrap()
    }

    #[test]
    fn counts_open_and_waiting_apart_from_other_states() {
        let graph = graph_of(&[
            card("a", &["auth"], CardState::Open),
            card("b", &["auth"], asking()),
            card(
                "c",
                &["auth"],
                CardState::Done {
                    craft: None,
                    plume: tawny(),
                    at: UnixMillis::new(0),
                    verdict: None,
                },
            ),
            card(
                "d",
                &["auth"],
                CardState::Claimed {
                    craft: None,
                    plume: tawny(),
                    renewed_at: UnixMillis::new(0),
                    paused: None,
                    failed_tries: 0,
                },
            ),
        ]);
        assert_eq!(counts(&graph), [("auth", 4, 1, 1)]);
    }

    #[test]
    fn plumes_asking_within_the_window_are_present_in_their_tags() {
        let cards = [card("a", &["auth", "ui"], CardState::Open)];
        let seen = [
            presence("tawny", &["auth", "ui"], NOW),
            presence("wren", &["auth"], UnixMillis::new(NOW.get() - 90_000)),
        ];
        let graph = AreaGraph::of(&cards, &seen, NOW, WINDOW);
        assert_eq!(
            present(&graph),
            [("auth", vec!["tawny", "wren"]), ("ui", vec!["tawny"])]
        );
    }

    #[test]
    fn an_area_knows_what_each_present_plume_worked_with() {
        let cards = [card("a", &["auth"], CardState::Open)];
        let craft = Craft::parse("claude", Some("opus"), None).unwrap();
        let seen = [
            PlumePresence {
                craft: Some(craft.clone()),
                ..presence("tawny", &["auth"], NOW)
            },
            presence("wren", &["auth"], NOW),
        ];
        let graph = AreaGraph::of(&cards, &seen, NOW, WINDOW);
        let crafts = &graph.areas[0].crafts;
        assert_eq!(crafts.len(), 1);
        assert_eq!(
            crafts.get(&PlumeName::parse("tawny").unwrap()),
            Some(&craft)
        );
    }

    #[test]
    fn plumes_gone_quiet_or_in_other_tags_are_absent() {
        let cards = [card("a", &["auth"], CardState::Open)];
        let seen = [
            presence("tawny", &["auth"], UnixMillis::new(NOW.get() - 90_001)),
            presence("wren", &["docs"], NOW),
        ];
        let graph = AreaGraph::of(&cards, &seen, NOW, WINDOW);
        assert_eq!(present(&graph), [("auth", vec![])]);
    }

    fn reached(graph: &AreaGraph, tag: &str) -> Vec<(String, usize)> {
        graph
            .focus(&Tag::parse(tag).unwrap())
            .unwrap()
            .neighbours
            .iter()
            .map(|neighbour| (neighbour.area.tag.to_string(), neighbour.steps))
            .collect()
    }

    fn chain() -> AreaGraph {
        graph_of(&[
            card("a", &["one", "two"], CardState::Open),
            card("b", &["two", "three"], CardState::Open),
            card("c", &["three", "four"], CardState::Open),
            card("d", &["four", "five"], CardState::Open),
            card("e", &["lone"], CardState::Open),
        ])
    }

    #[test]
    fn focus_reaches_neighbours_two_steps_out_and_no_further() {
        assert_eq!(FOCUS_REACH, 2);
        assert_eq!(
            reached(&chain(), "two"),
            [
                ("one".to_owned(), 1),
                ("three".to_owned(), 1),
                ("four".to_owned(), 2)
            ]
        );
    }

    #[test]
    fn a_neighbour_is_as_near_as_its_shortest_way() {
        let graph = graph_of(&[
            card("a", &["x", "y"], CardState::Open),
            card("b", &["y", "z"], CardState::Open),
            card("c", &["x", "z"], CardState::Open),
        ]);
        assert_eq!(
            reached(&graph, "x"),
            [("y".to_owned(), 1), ("z".to_owned(), 1)]
        );
    }

    #[test]
    fn focus_keeps_only_links_between_the_areas_it_shows() {
        let focus = chain().focus(&Tag::parse("two").unwrap()).unwrap();
        assert_eq!(
            links(&AreaGraph {
                areas: Vec::new(),
                links: focus.links,
            }),
            [("four", "three", 1), ("one", "two", 1), ("three", "two", 1)]
        );
    }

    #[test]
    fn focus_on_an_area_alone_has_no_neighbours() {
        let focus = chain().focus(&Tag::parse("lone").unwrap()).unwrap();
        assert_eq!(focus.area.items, 1);
        assert_eq!(focus.neighbours, Vec::new());
        assert_eq!(focus.links, Vec::new());
    }

    #[test]
    fn focus_on_an_unknown_area_is_nothing() {
        assert_eq!(chain().focus(&Tag::parse("missing").unwrap()), None);
    }
}
