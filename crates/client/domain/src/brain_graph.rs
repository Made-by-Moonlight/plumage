use std::collections::{BTreeMap, BTreeSet};

use plumage_kernel::EntryName;

use crate::brain::{BrainEntry, BrainView, EntryKind};

pub const MOST_HOPS: usize = 3;
pub const DEFAULT_HOPS: usize = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ClusterBy {
    Repo,
    Tag,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Scope {
    Neighbourhood {
        focus: Option<EntryName>,
        hops: usize,
    },
    Clusters(ClusterBy),
    Everything,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Node {
    pub name: EntryName,
    pub kind: EntryKind,
    pub links: usize,
    pub group: Option<usize>,
}

impl Node {
    pub fn radius(&self) -> f32 {
        const REPO: f32 = 12.0;
        const LEAST: f32 = 5.0;
        const PER_LINK: f32 = 1.3;
        const MOST: f32 = 20.0;
        if self.kind == EntryKind::Repo {
            return REPO;
        }
        let links = u16::try_from(self.links).map_or(f32::from(u16::MAX), f32::from);
        links.mul_add(PER_LINK, LEAST).min(MOST)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Edge {
    pub from: usize,
    pub to: usize,
    pub shared: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Graph {
    pub nodes: Vec<Node>,
    pub edges: Vec<Edge>,
    pub groups: Vec<String>,
}

fn named_links(view: &BrainView) -> BTreeMap<&EntryName, BTreeSet<&EntryName>> {
    let mut links: BTreeMap<&EntryName, BTreeSet<&EntryName>> = BTreeMap::new();
    for entry in &view.entries {
        for target in &entry.links {
            if view.entry(target).is_some() && target != &entry.name {
                links.entry(&entry.name).or_default().insert(target);
                links.entry(target).or_default().insert(&entry.name);
            }
        }
    }
    links
}

fn within<'a>(
    links: &BTreeMap<&'a EntryName, BTreeSet<&'a EntryName>>,
    focus: &'a EntryName,
    hops: usize,
) -> BTreeSet<&'a EntryName> {
    let mut seen = BTreeSet::from([focus]);
    let mut edge = vec![focus];
    for _ in 0..hops {
        let next: Vec<&EntryName> = edge
            .iter()
            .filter_map(|name| links.get(name))
            .flatten()
            .copied()
            .filter(|name| seen.insert(name))
            .collect();
        edge = next;
    }
    seen
}

fn group_key(entry: &BrainEntry, by: ClusterBy) -> Option<String> {
    match by {
        ClusterBy::Repo => entry.repos.first().map(ToString::to_string),
        ClusterBy::Tag => entry.tags.first().map(ToString::to_string),
    }
}

fn shared_keys(entry: &BrainEntry) -> impl Iterator<Item = String> {
    entry
        .repos
        .iter()
        .map(|repo| format!("repo {repo}"))
        .chain(entry.tags.iter().map(|tag| format!("tag {tag}")))
}

pub fn build_graph(view: &BrainView, scope: &Scope) -> Graph {
    let links = named_links(view);
    let kept: Option<BTreeSet<&EntryName>> = match scope {
        Scope::Neighbourhood {
            focus: Some(focus),
            hops,
        } => view
            .entry(focus)
            .map(|entry| within(&links, &entry.name, (*hops).clamp(1, MOST_HOPS))),
        Scope::Neighbourhood { focus: None, .. } | Scope::Clusters(_) | Scope::Everything => None,
    };
    let shown: Vec<&BrainEntry> = view
        .entries
        .iter()
        .filter(|entry| kept.as_ref().is_none_or(|kept| kept.contains(&entry.name)))
        .collect();
    let by = match scope {
        Scope::Clusters(by) => Some(*by),
        Scope::Neighbourhood { .. } | Scope::Everything => None,
    };
    let groups: Vec<String> = by
        .map(|by| {
            shown
                .iter()
                .filter_map(|entry| group_key(entry, by))
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect()
        })
        .unwrap_or_default();
    let index: BTreeMap<&EntryName, usize> = shown
        .iter()
        .enumerate()
        .map(|(at, entry)| (&entry.name, at))
        .collect();
    let nodes = shown
        .iter()
        .map(|entry| Node {
            name: entry.name.clone(),
            kind: entry.kind,
            links: links.get(&entry.name).map_or(0, BTreeSet::len),
            group: by
                .and_then(|by| group_key(entry, by))
                .and_then(|key| groups.iter().position(|group| group == &key)),
        })
        .collect();
    let mut edges = Vec::new();
    let mut joined = BTreeSet::new();
    for (name, targets) in &links {
        for target in targets {
            if let (Some(&from), Some(&to)) = (index.get(name), index.get(target))
                && from < to
            {
                joined.insert((from, to));
                edges.push(Edge {
                    from,
                    to,
                    shared: false,
                });
            }
        }
    }
    let mut members: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (at, entry) in shown.iter().enumerate() {
        for key in shared_keys(entry) {
            members.entry(key).or_default().push(at);
        }
    }
    for chain in members.values() {
        for pair in chain.windows(2) {
            if let [from, to] = *pair
                && joined.insert((from, to))
            {
                edges.push(Edge {
                    from,
                    to,
                    shared: true,
                });
            }
        }
    }
    Graph {
        nodes,
        edges,
        groups,
    }
}

#[cfg(test)]
mod tests {
    use plumage_kernel::{EntryName, RepoName, Tag};

    use super::{ClusterBy, Scope, build_graph};
    use crate::brain::EntryKind;
    use crate::brain::tests::{entry, view};

    fn chain() -> crate::BrainView {
        view(vec![
            entry("a", EntryKind::Decision, &["b"]),
            entry("b", EntryKind::Feature, &["c"]),
            entry("c", EntryKind::Lesson, &["d"]),
            entry("d", EntryKind::Lesson, &[]),
            entry("e", EntryKind::Repo, &[]),
        ])
    }

    fn names(graph: &super::Graph) -> Vec<&str> {
        graph.nodes.iter().map(|n| n.name.as_str()).collect()
    }

    fn focus(name: &str, hops: usize) -> Scope {
        Scope::Neighbourhood {
            focus: Some(EntryName::parse(name).unwrap()),
            hops,
        }
    }

    #[test]
    fn a_neighbourhood_reaches_as_many_links_as_asked() {
        let brain = chain();
        assert_eq!(names(&build_graph(&brain, &focus("a", 1))), ["a", "b"]);
        assert_eq!(names(&build_graph(&brain, &focus("a", 2))), ["a", "b", "c"]);
        assert_eq!(names(&build_graph(&brain, &focus("c", 1))), ["b", "c", "d"]);
    }

    #[test]
    fn a_neighbourhood_stops_at_three_links_and_follows_them_both_ways() {
        let brain = chain();
        assert_eq!(
            names(&build_graph(&brain, &focus("a", 9))),
            ["a", "b", "c", "d"]
        );
        assert_eq!(names(&build_graph(&brain, &focus("d", 1))), ["c", "d"]);
    }

    #[test]
    fn a_neighbourhood_of_nothing_is_everything() {
        let brain = chain();
        let scope = Scope::Neighbourhood {
            focus: None,
            hops: 2,
        };
        assert_eq!(build_graph(&brain, &scope).nodes.len(), 5);
        assert_eq!(build_graph(&brain, &focus("gone", 2)).nodes.len(), 5);
    }

    #[test]
    fn links_are_edges_once_whichever_end_names_them() {
        let mut brain = chain();
        brain
            .entries
            .get_mut(1)
            .unwrap()
            .links
            .push(EntryName::parse("a").unwrap());
        let graph = build_graph(&brain, &Scope::Everything);
        let named: Vec<(usize, usize)> = graph
            .edges
            .iter()
            .filter(|edge| !edge.shared)
            .map(|edge| (edge.from, edge.to))
            .collect();
        assert_eq!(named, [(0, 1), (1, 2), (2, 3)]);
        assert_eq!(
            graph
                .nodes
                .iter()
                .map(|node| node.links)
                .collect::<Vec<_>>(),
            [1, 2, 2, 1, 0]
        );
    }

    #[test]
    fn a_link_to_an_entry_that_is_not_there_is_no_edge() {
        let brain = view(vec![entry("a", EntryKind::Decision, &["gone"])]);
        let graph = build_graph(&brain, &Scope::Everything);
        assert_eq!(graph.edges, []);
        assert_eq!(graph.nodes.first().map(|node| node.links), Some(0));
    }

    #[test]
    fn entries_sharing_a_repo_or_tag_are_chained_by_lighter_edges() {
        let graph = build_graph(&chain(), &Scope::Everything);
        let shared: Vec<(usize, usize)> = graph
            .edges
            .iter()
            .filter(|edge| edge.shared)
            .map(|edge| (edge.from, edge.to))
            .collect();
        assert_eq!(shared, [(3, 4)]);
    }

    #[test]
    fn the_edges_grow_with_the_entries_not_their_square() {
        let entries: Vec<_> = (0..200)
            .map(|at| entry(&format!("entry-{at}"), EntryKind::Lesson, &[]))
            .collect();
        let graph = build_graph(&view(entries), &Scope::Everything);
        assert!(graph.edges.len() <= 200 * 2);
    }

    #[test]
    fn clusters_gather_entries_by_their_first_repo_or_tag() {
        let mut brain = chain();
        brain.entries.get_mut(0).unwrap().repos = vec![RepoName::parse("infra").unwrap()];
        brain.entries.get_mut(1).unwrap().tags = vec![Tag::parse("gui").unwrap()];
        brain.entries.get_mut(2).unwrap().tags.clear();
        let by_repo = build_graph(&brain, &Scope::Clusters(ClusterBy::Repo));
        assert_eq!(by_repo.groups, ["infra", "plumage"]);
        assert_eq!(
            by_repo
                .nodes
                .iter()
                .map(|node| node.group)
                .collect::<Vec<_>>(),
            [Some(0), Some(1), Some(1), Some(1), Some(1)]
        );
        let by_tag = build_graph(&brain, &Scope::Clusters(ClusterBy::Tag));
        assert_eq!(by_tag.groups, ["brain", "gui"]);
        assert_eq!(
            by_tag
                .nodes
                .iter()
                .map(|node| node.group)
                .collect::<Vec<_>>(),
            [Some(0), Some(1), None, Some(0), Some(0)]
        );
    }

    #[test]
    fn other_scopes_have_no_clusters() {
        let graph = build_graph(&chain(), &Scope::Everything);
        assert_eq!(graph.groups, Vec::<String>::new());
        assert!(graph.nodes.iter().all(|node| node.group.is_none()));
    }

    #[test]
    fn nodes_grow_with_their_links_and_repos_are_large() {
        let graph = build_graph(&chain(), &Scope::Everything);
        let radii: Vec<f32> = graph.nodes.iter().map(super::Node::radius).collect();
        assert!(radii.first() < radii.get(1));
        assert!((radii.get(4).copied().unwrap_or_default() - 12.0).abs() < f32::EPSILON);
    }
}
