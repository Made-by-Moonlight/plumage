use std::collections::{BTreeMap, BTreeSet};

use plumage_kernel::{ItemName, Verdict};

use crate::{Item, ItemState, Task};

pub const MAX_SPLIT_WIDTH: usize = 5;
pub const MAX_SPLIT_DEPTH: usize = 3;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum LinkError {
    #[error("{}", wait_cycle_message(.chain))]
    WaitCycle { chain: Vec<ItemName> },
    #[error("{}", parent_cycle_message(.chain))]
    ParentCycle { chain: Vec<ItemName> },
}

fn format_chain(chain: &[ItemName]) -> String {
    chain
        .iter()
        .map(ItemName::as_str)
        .collect::<Vec<_>>()
        .join(" -> ")
}

fn wait_cycle_message(chain: &[ItemName]) -> String {
    match chain {
        [only] => format!("{only} cannot wait on itself"),
        [first, second] if first == second => format!("{first} cannot wait on itself"),
        [first, ..] => format!(
            "these links make {first} wait on itself: {}",
            format_chain(chain)
        ),
        [] => "these links make an item wait on itself".to_owned(),
    }
}

fn parent_cycle_message(chain: &[ItemName]) -> String {
    match chain {
        [only] => format!("{only} cannot be its own parent"),
        [first, second] if first == second => format!("{first} cannot be its own parent"),
        [_, ..] => format!(
            "these parent links loop back on themselves: {}",
            format_chain(chain)
        ),
        [] => "these parent links loop back on themselves".to_owned(),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Milestone<'a> {
    Built(&'a ItemName),
    Finished(&'a ItemName),
}

impl<'a> Milestone<'a> {
    fn item(self) -> &'a ItemName {
        match self {
            Milestone::Built(name) | Milestone::Finished(name) => name,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mark {
    Visiting,
    Visited,
}

struct WaitGraph<'a> {
    items: BTreeMap<&'a ItemName, &'a Item>,
    reworks: BTreeMap<&'a ItemName, Vec<&'a ItemName>>,
    verifications: BTreeMap<&'a ItemName, Vec<&'a ItemName>>,
    reworked_verifications: BTreeSet<&'a ItemName>,
}

impl<'a> WaitGraph<'a> {
    fn new(items: BTreeMap<&'a ItemName, &'a Item>) -> Self {
        let mut reworks: BTreeMap<&'a ItemName, Vec<&'a ItemName>> = BTreeMap::new();
        let mut verifications: BTreeMap<&'a ItemName, Vec<&'a ItemName>> = BTreeMap::new();
        let mut reworked_verifications: BTreeSet<&'a ItemName> = BTreeSet::new();

        for (&name, &item) in &items {
            if let Task::Verify(work) = &item.task
                && let Some((work, _)) = items.get_key_value(work)
            {
                verifications.entry(work).or_default().push(name);
            }
            if let Some(target) = &item.links.reworks
                && let Some((&target_name, &named)) = items.get_key_value(target)
            {
                match &named.task {
                    Task::Work => {
                        reworks.entry(target_name).or_default().push(name);
                    }
                    Task::Verify(work) => {
                        reworked_verifications.insert(target_name);
                        if let Some((work, _)) = items.get_key_value(work) {
                            reworks.entry(work).or_default().push(name);
                        }
                    }
                }
            }
        }

        Self {
            items,
            reworks,
            verifications,
            reworked_verifications,
        }
    }

    fn edges(&self, node: Milestone<'a>) -> Vec<Milestone<'a>> {
        let Some(&item) = self.items.get(node.item()) else {
            return Vec::new();
        };
        let mut edges = Vec::new();
        match node {
            Milestone::Built(_) => {
                for need in &item.links.needs {
                    if let Some((need, _)) = self.items.get_key_value(need) {
                        edges.push(Milestone::Finished(need));
                    }
                }
                if let Task::Verify(work) = &item.task
                    && let Some((work, _)) = self.items.get_key_value(work)
                {
                    edges.push(Milestone::Built(work));
                }
            }
            Milestone::Finished(name) => {
                edges.push(Milestone::Built(name));
                if item.links.reworks.as_ref() == Some(name) {
                    edges.push(Milestone::Finished(name));
                }
                match &item.task {
                    Task::Work => {
                        if let Some(reworks) = self.reworks.get(name) {
                            for &rework in reworks {
                                edges.push(Milestone::Finished(rework));
                            }
                        } else if let Some(verifications) = self.verifications.get(name) {
                            for &verification in verifications {
                                edges.push(Milestone::Built(verification));
                            }
                        }
                    }
                    Task::Verify(work) => {
                        let failed = matches!(
                            &item.state,
                            ItemState::Done(done) if done.verdict == Some(Verdict::Fail)
                        );
                        if (failed || self.reworked_verifications.contains(name))
                            && let Some((work, _)) = self.items.get_key_value(work)
                        {
                            edges.push(Milestone::Finished(work));
                        }
                    }
                }
            }
        }
        edges
    }
}

pub fn check_links<'a>(
    changes: &[&'a Item],
    board: impl IntoIterator<Item = &'a Item>,
) -> Result<(), LinkError> {
    let mut items: BTreeMap<&'a ItemName, &'a Item> =
        board.into_iter().map(|item| (&item.name, item)).collect();
    for &change in changes {
        items.insert(&change.name, change);
    }
    let starts: Vec<&'a ItemName> = changes.iter().map(|item| &item.name).collect();
    let graph = WaitGraph::new(items);
    find_wait_cycle(&starts, &graph)?;
    find_parent_cycle(&starts, &graph.items)?;
    Ok(())
}

fn find_wait_cycle<'a>(starts: &[&'a ItemName], graph: &WaitGraph<'a>) -> Result<(), LinkError> {
    let mut marks: BTreeMap<Milestone<'a>, Mark> = BTreeMap::new();
    let mut path: Vec<Milestone<'a>> = Vec::new();
    let mut frames: Vec<(Milestone<'a>, std::vec::IntoIter<Milestone<'a>>)> = Vec::new();

    for &name in starts {
        for start in [Milestone::Built(name), Milestone::Finished(name)] {
            if marks.contains_key(&start) {
                continue;
            }
            marks.insert(start, Mark::Visiting);
            path.push(start);
            frames.push((start, graph.edges(start).into_iter()));

            while let Some((_, edges)) = frames.last_mut() {
                if let Some(next) = edges.next() {
                    match marks.get(&next) {
                        Some(Mark::Visiting) => {
                            return Err(LinkError::WaitCycle {
                                chain: extract_cycle(&path, next),
                            });
                        }
                        Some(Mark::Visited) => {}
                        None => {
                            marks.insert(next, Mark::Visiting);
                            path.push(next);
                            frames.push((next, graph.edges(next).into_iter()));
                        }
                    }
                } else if let Some((done, _)) = frames.pop() {
                    path.pop();
                    marks.insert(done, Mark::Visited);
                }
            }
        }
    }
    Ok(())
}

fn extract_cycle(path: &[Milestone<'_>], repeat: Milestone<'_>) -> Vec<ItemName> {
    let start = path.iter().position(|&node| node == repeat).unwrap_or(0);
    let mut chain: Vec<ItemName> = Vec::new();
    for node in path
        .get(start..)
        .unwrap_or_default()
        .iter()
        .copied()
        .chain(std::iter::once(repeat))
    {
        let name = node.item();
        if chain.last() != Some(name) {
            chain.push(name.clone());
        }
    }
    if let [only] = chain.as_slice() {
        let again = only.clone();
        chain.push(again);
    }
    chain
}

fn find_parent_cycle<'a>(
    starts: &[&'a ItemName],
    items: &BTreeMap<&'a ItemName, &'a Item>,
) -> Result<(), LinkError> {
    let mut settled: BTreeSet<&'a ItemName> = BTreeSet::new();
    for &start in starts {
        if settled.contains(start) {
            continue;
        }
        let mut path: Vec<&'a ItemName> = Vec::new();
        let mut on_path: BTreeSet<&'a ItemName> = BTreeSet::new();
        let mut current = start;
        loop {
            if !on_path.insert(current) {
                let chain = path
                    .iter()
                    .position(|&name| name == current)
                    .and_then(|pos| path.get(pos..))
                    .unwrap_or_default()
                    .iter()
                    .copied()
                    .chain(std::iter::once(current))
                    .cloned()
                    .collect();
                return Err(LinkError::ParentCycle { chain });
            }
            path.push(current);
            let next = items
                .get(current)
                .and_then(|item| item.links.parent.as_ref());
            match next {
                Some(parent) if settled.contains(parent) => break,
                Some(parent) => current = parent,
                None => break,
            }
        }
        settled.extend(path);
    }
    Ok(())
}

pub fn split_depth<'a>(item: &Item, board: impl IntoIterator<Item = &'a Item>) -> usize {
    let mut items: BTreeMap<&ItemName, &Item> = board
        .into_iter()
        .map(|existing| (&existing.name, existing))
        .collect();
    items.insert(&item.name, item);
    depth_of(&item.name, &items)
}

pub fn split_width<'a>(parent: &ItemName, board: impl IntoIterator<Item = &'a Item>) -> usize {
    let items: BTreeMap<&ItemName, &Item> = board
        .into_iter()
        .map(|existing| (&existing.name, existing))
        .collect();
    width_of(parent, &items)
}

pub fn flag_splits<'a>(
    mut added: Vec<Item>,
    board: impl IntoIterator<Item = &'a Item>,
) -> Vec<Item> {
    let existing: Vec<&'a Item> = board.into_iter().collect();
    let flags: Vec<bool> = {
        let mut items: BTreeMap<&ItemName, &Item> = existing
            .iter()
            .copied()
            .map(|item| (&item.name, item))
            .collect();
        for item in &added {
            items.insert(&item.name, item);
        }
        added
            .iter()
            .map(|item| exceeds_split_limit(item, &items))
            .collect()
    };
    for (item, over) in added.iter_mut().zip(flags) {
        if over {
            item.needs_person = true;
        }
    }
    added
}

fn exceeds_split_limit(item: &Item, items: &BTreeMap<&ItemName, &Item>) -> bool {
    if item.links.reworks.is_some() {
        return false;
    }
    let Some(parent) = &item.links.parent else {
        return false;
    };
    depth_of(&item.name, items) > MAX_SPLIT_DEPTH || width_of(parent, items) > MAX_SPLIT_WIDTH
}

fn depth_of<'a>(name: &'a ItemName, items: &BTreeMap<&'a ItemName, &'a Item>) -> usize {
    let mut depth = 0;
    let mut current = name;
    let mut seen = BTreeSet::from([current]);
    while let Some(parent) = items
        .get(current)
        .and_then(|item| item.links.parent.as_ref())
    {
        depth += 1;
        if !seen.insert(parent) {
            break;
        }
        current = parent;
    }
    depth
}

fn width_of(parent: &ItemName, items: &BTreeMap<&ItemName, &Item>) -> usize {
    items
        .values()
        .filter(|item| item.links.reworks.is_none() && item.links.parent.as_ref() == Some(parent))
        .count()
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::time::Duration;

    use plumage_kernel::{ItemName, Outcome, PlumeName, RepoName, Title, UnixMillis, Verdict};

    use super::{
        LinkError, MAX_SPLIT_DEPTH, MAX_SPLIT_WIDTH, check_links, flag_splits, split_depth,
        split_width,
    };
    use crate::{
        Assignee, Backlog, Brief, ClaimError, Completion, Item, ItemState, Lease, Links, Task,
    };

    const LEASE: Lease = Lease {
        ttl: Duration::from_secs(60),
    };
    const NOW: UnixMillis = UnixMillis::new(1_000_000);
    const NOBODY: BTreeSet<PlumeName> = BTreeSet::new();

    fn name(raw: &str) -> ItemName {
        ItemName::parse(raw).unwrap()
    }

    fn plume(raw: &str) -> PlumeName {
        PlumeName::parse(raw).unwrap()
    }

    fn assignee() -> Assignee {
        Assignee {
            plume: plume("tawny"),
            repos: [RepoName::parse("plumage").unwrap()].into(),
            tags: BTreeSet::new(),
            explains_questions: true,
            craft: None,
        }
    }

    fn work(raw: &str) -> Item {
        Item::new(
            name(raw),
            Title::parse("Do a small piece of work").unwrap(),
            Task::Work,
            BTreeSet::new(),
            Brief {
                outcome: Some(Outcome::parse("The piece of work is done.").unwrap()),
                repo: Some(RepoName::parse("plumage").unwrap()),
                ..Brief::default()
            },
            Links::default(),
            UnixMillis::new(1),
        )
        .unwrap()
    }

    fn with_needs(mut item: Item, needs: &[&str]) -> Item {
        item.links.needs = needs.iter().map(|raw| name(raw)).collect();
        item
    }

    fn with_parent(mut item: Item, parent: &str) -> Item {
        item.links.parent = Some(name(parent));
        item
    }

    fn with_reworks(mut item: Item, reworks: &str) -> Item {
        item.links.reworks = Some(name(reworks));
        item
    }

    fn verify(raw: &str, target: &str) -> Item {
        Item {
            task: Task::Verify(name(target)),
            brief: Brief::default(),
            ..work(raw)
        }
    }

    fn failed_verify(raw: &str, target: &str) -> Item {
        Item {
            state: ItemState::Done(Completion {
                by: plume("barn"),
                at: NOW,
                verdict: Some(Verdict::Fail),
                craft: None,
            }),
            ..verify(raw, target)
        }
    }

    #[test]
    fn direct_self_wait_links_are_rejected() {
        let self_need = with_needs(work("a"), &["a"]);
        let error = check_links(&[&self_need], []).unwrap_err();
        assert_eq!(
            error,
            LinkError::WaitCycle {
                chain: vec![name("a"), name("a")],
            }
        );
        assert_eq!(error.to_string(), "a cannot wait on itself");

        let self_verify = verify("v", "v");
        assert_eq!(
            check_links(&[&self_verify], []),
            Err(LinkError::WaitCycle {
                chain: vec![name("v"), name("v")],
            })
        );

        let self_rework = with_reworks(work("r"), "r");
        assert_eq!(
            check_links(&[&self_rework], []),
            Err(LinkError::WaitCycle {
                chain: vec![name("r"), name("r")],
            })
        );
    }

    #[test]
    fn needs_chains_that_loop_back_are_rejected_and_dags_pass() {
        let a = with_needs(work("a"), &["b"]);
        let b = with_needs(work("b"), &["a"]);
        let pair = check_links(&[&a, &b], []).unwrap_err();
        assert_eq!(
            pair,
            LinkError::WaitCycle {
                chain: vec![name("a"), name("b"), name("a")],
            }
        );
        assert_eq!(
            pair.to_string(),
            "these links make a wait on itself: a -> b -> a"
        );

        let board = [
            work("a"),
            with_needs(work("b"), &["c"]),
            with_needs(work("c"), &["a"]),
        ];
        let edited_a = with_needs(work("a"), &["b"]);
        let triple = check_links(&[&edited_a], &board).unwrap_err();
        assert_eq!(
            triple,
            LinkError::WaitCycle {
                chain: vec![name("a"), name("b"), name("c"), name("a")],
            }
        );

        let entry = with_needs(work("x"), &["a"]);
        let existing_cycle = [a.clone(), b.clone()];
        assert_eq!(
            check_links(&[&entry], &existing_cycle),
            Err(LinkError::WaitCycle {
                chain: vec![name("a"), name("b"), name("a")],
            })
        );

        let unrelated = work("z");
        assert_eq!(check_links(&[&unrelated], &existing_cycle), Ok(()));

        let diamond = [
            with_needs(work("a"), &["b", "c"]),
            with_needs(work("b"), &["d"]),
            with_needs(work("c"), &["d"]),
            work("d"),
        ];
        let refs: Vec<&Item> = diamond.iter().collect();
        assert_eq!(check_links(&refs, []), Ok(()));

        let old_board = [with_needs(work("a"), &["b"]), work("b")];
        let flipped_a = work("a");
        let flipped_b = with_needs(work("b"), &["a"]);
        assert_eq!(check_links(&[&flipped_a, &flipped_b], &old_board), Ok(()));
    }

    #[test]
    fn verification_cycles_are_rejected_while_normal_verifications_pass() {
        let w = work("w");
        let v = verify("verify-w", "w");
        assert_eq!(check_links(&[&v], [&w]), Ok(()));

        let v2 = with_needs(verify("verify-w-2", "w"), &["verify-w"]);
        assert_eq!(check_links(&[&v2], [&w, &v]), Ok(()));

        let w_needs_v = with_needs(work("w"), &["verify-w"]);
        assert_eq!(
            check_links(&[&w_needs_v], [&w, &v]),
            Err(LinkError::WaitCycle {
                chain: vec![name("w"), name("verify-w"), name("w")],
            })
        );

        let x = with_needs(work("x"), &["verify-w"]);
        let w_via_x = with_needs(work("w"), &["x"]);
        assert_eq!(
            check_links(&[&w_via_x], [&w, &v, &x]),
            Err(LinkError::WaitCycle {
                chain: vec![name("w"), name("x"), name("verify-w"), name("w")],
            })
        );

        let v_needs_w = with_needs(verify("verify-w", "w"), &["w"]);
        assert_eq!(
            check_links(&[&v_needs_w], [&w]),
            Err(LinkError::WaitCycle {
                chain: vec![name("verify-w"), name("w"), name("verify-w")],
            })
        );

        let dep_on_w = with_needs(work("x"), &["w"]);
        let v_via_x = with_needs(verify("verify-w", "w"), &["x"]);
        assert_eq!(
            check_links(&[&v_via_x], [&w, &dep_on_w]),
            Err(LinkError::WaitCycle {
                chain: vec![name("verify-w"), name("x"), name("w"), name("verify-w")],
            })
        );
    }

    #[test]
    fn rework_cycles_are_rejected_while_normal_reworks_pass() {
        let dep = work("dep");
        let base = with_needs(work("w"), &["dep"]);
        let check = failed_verify("verify-w", "w");
        let rework = with_needs(with_reworks(work("w-rework-1"), "w"), &["dep"]);
        let rework_check = verify("verify-w-rework-1", "w-rework-1");
        assert_eq!(
            check_links(&[&rework, &rework_check], [&dep, &base, &check]),
            Ok(())
        );

        let first = with_reworks(work("a"), "b");
        let second = with_reworks(work("b"), "a");
        assert_eq!(
            check_links(&[&first, &second], []),
            Err(LinkError::WaitCycle {
                chain: vec![name("a"), name("b"), name("a")],
            })
        );

        let rework_needs_work = with_needs(with_reworks(work("w-rework-1"), "w"), &["w"]);
        assert_eq!(
            check_links(&[&rework_needs_work], [&base]),
            Err(LinkError::WaitCycle {
                chain: vec![name("w-rework-1"), name("w"), name("w-rework-1")],
            })
        );

        let middle = with_needs(work("x"), &["w"]);
        let rework_via_middle = with_needs(with_reworks(work("w-rework-1"), "w"), &["x"]);
        assert_eq!(
            check_links(&[&rework_via_middle], [&base, &middle]),
            Err(LinkError::WaitCycle {
                chain: vec![name("w-rework-1"), name("x"), name("w"), name("w-rework-1")],
            })
        );

        let rework_needs_failed_check =
            with_needs(with_reworks(work("w-rework-1"), "w"), &["verify-w"]);
        assert_eq!(
            check_links(&[&rework_needs_failed_check], [&base, &check]),
            Err(LinkError::WaitCycle {
                chain: vec![
                    name("w-rework-1"),
                    name("verify-w"),
                    name("w"),
                    name("w-rework-1"),
                ],
            })
        );

        let open_check = verify("verify-w", "w");
        let rework_targets_and_needs_check =
            with_needs(with_reworks(work("w-rework-1"), "verify-w"), &["verify-w"]);
        assert_eq!(
            check_links(&[&rework_targets_and_needs_check], [&base, &open_check]),
            Err(LinkError::WaitCycle {
                chain: vec![
                    name("w-rework-1"),
                    name("verify-w"),
                    name("w"),
                    name("w-rework-1"),
                ],
            })
        );
    }

    #[test]
    fn split_links_allow_parent_waiting_on_children_and_reject_cycles() {
        let p = work("p");
        let p_waiting = with_needs(work("p"), &["c1", "c2"]);
        let c1 = with_parent(work("c1"), "p");
        let c2 = with_needs(with_parent(work("c2"), "p"), &["c1"]);
        assert_eq!(check_links(&[&p_waiting, &c1, &c2], [&p]), Ok(()));

        let bad_child = with_needs(with_parent(work("c1"), "p"), &["p"]);
        let p_needs_c1 = with_needs(work("p"), &["c1"]);
        assert_eq!(
            check_links(&[&p_needs_c1, &bad_child], [&p]),
            Err(LinkError::WaitCycle {
                chain: vec![name("p"), name("c1"), name("p")],
            })
        );

        let mut_a = with_needs(with_parent(work("c1"), "p"), &["c2"]);
        let mut_b = with_needs(with_parent(work("c2"), "p"), &["c1"]);
        assert_eq!(
            check_links(&[&p_waiting, &mut_a, &mut_b], [&p]),
            Err(LinkError::WaitCycle {
                chain: vec![name("c1"), name("c2"), name("c1")],
            })
        );

        let downstream = with_needs(work("downstream"), &["p"]);
        let child_via_downstream = with_needs(with_parent(work("c1"), "p"), &["downstream"]);
        assert_eq!(
            check_links(&[&p_needs_c1, &child_via_downstream], [&p, &downstream]),
            Err(LinkError::WaitCycle {
                chain: vec![name("p"), name("c1"), name("downstream"), name("p")],
            })
        );
    }

    #[test]
    fn parent_cycles_are_rejected() {
        let self_parent = with_parent(work("a"), "a");
        let error = check_links(&[&self_parent], []).unwrap_err();
        assert_eq!(
            error,
            LinkError::ParentCycle {
                chain: vec![name("a"), name("a")],
            }
        );
        assert_eq!(error.to_string(), "a cannot be its own parent");

        let a = with_parent(work("a"), "b");
        let b = with_parent(work("b"), "a");
        let pair = check_links(&[&a, &b], []).unwrap_err();
        assert_eq!(
            pair,
            LinkError::ParentCycle {
                chain: vec![name("a"), name("b"), name("a")],
            }
        );
        assert_eq!(
            pair.to_string(),
            "these parent links loop back on themselves: a -> b -> a"
        );

        let c = with_parent(work("c"), "a");
        let b_to_c = with_parent(work("b"), "c");
        assert_eq!(
            check_links(&[&a, &b_to_c, &c], []),
            Err(LinkError::ParentCycle {
                chain: vec![name("a"), name("b"), name("c"), name("a")],
            })
        );
    }

    #[test]
    fn splits_over_five_items_are_flagged_for_a_person() {
        assert_eq!(MAX_SPLIT_WIDTH, 5);
        let root = work("root");
        let five: Vec<Item> = (1..=5)
            .map(|n| with_parent(work(&format!("c{n}")), "root"))
            .collect();
        let kept = flag_splits(five, [&root]);
        assert!(kept.iter().all(|item| !item.needs_person));
        assert_eq!(split_width(&root.name, kept.iter()), 5);

        let mut board_five = vec![root.clone()];
        board_five.extend(kept.clone());
        assert!(
            Backlog::new(&board_five, NOW)
                .offer(&kept[0], &assignee(), LEASE)
                .is_some()
        );

        let six: Vec<Item> = (1..=6)
            .map(|n| with_parent(work(&format!("c{n}")), "root"))
            .collect();
        let flagged = flag_splits(six, [&root]);
        assert!(flagged.iter().all(|item| item.needs_person));
        assert_eq!(split_width(&root.name, flagged.iter()), 6);

        let mut board_six = vec![root.clone()];
        board_six.extend(flagged.clone());
        let backlog = Backlog::new(&board_six, NOW);
        assert_eq!(backlog.offer(&flagged[0], &assignee(), LEASE), None);
        assert_eq!(
            flagged[0].claim(&plume("tawny"), NOW, LEASE, &NOBODY),
            Err(ClaimError::NeedsPerson)
        );
        assert!(
            flagged[0]
                .allowed()
                .claim(&plume("tawny"), NOW, LEASE, &NOBODY)
                .is_ok()
        );
    }

    #[test]
    fn split_width_counts_existing_children_but_not_reworks() {
        let root = work("root");
        let existing: Vec<Item> = (1..=3)
            .map(|n| with_parent(work(&format!("c{n}")), "root"))
            .collect();
        let mut board = vec![root.clone()];
        board.extend(existing);

        let two_more = vec![
            with_parent(work("c4"), "root"),
            with_parent(work("c5"), "root"),
        ];
        let fits = flag_splits(two_more, &board);
        assert!(fits.iter().all(|item| !item.needs_person));

        let three_more = vec![
            with_parent(work("c4"), "root"),
            with_parent(work("c5"), "root"),
            with_parent(work("c6"), "root"),
        ];
        let too_wide = flag_splits(three_more, &board);
        assert!(too_wide.iter().all(|item| item.needs_person));

        board.push(with_parent(work("c4"), "root"));
        let rework_of_c1 = with_reworks(with_parent(work("c1-rework-1"), "root"), "c1");
        let rework_of_c2 = with_reworks(with_parent(work("c2-rework-1"), "root"), "c2");
        board.push(rework_of_c1);
        board.push(rework_of_c2);
        assert_eq!(split_width(&root.name, &board), 4);

        let fifth = flag_splits(vec![with_parent(work("c5"), "root")], &board);
        assert!(!fifth[0].needs_person);

        let sixth_is_rework = flag_splits(
            vec![with_reworks(with_parent(work("c3-rework-1"), "root"), "c3")],
            &board,
        );
        assert!(!sixth_is_rework[0].needs_person);
    }

    #[test]
    fn splits_over_three_levels_are_flagged_for_a_person() {
        assert_eq!(MAX_SPLIT_DEPTH, 3);
        let root = work("root");
        let l1 = with_parent(work("l1"), "root");
        let l2 = with_parent(work("l2"), "l1");
        let l3 = with_parent(work("l3"), "l2");
        let l4 = with_parent(work("l4"), "l3");

        let board = [root.clone(), l1.clone(), l2.clone()];
        assert_eq!(split_depth(&root, &board), 0);
        assert_eq!(split_depth(&l1, &board), 1);
        assert_eq!(split_depth(&l2, &board), 2);
        assert_eq!(split_depth(&l3, &board), 3);

        let at_limit = flag_splits(vec![l3.clone()], &board);
        assert!(!at_limit[0].needs_person);

        let mut deeper_board = board.to_vec();
        deeper_board.push(l3.clone());
        assert_eq!(split_depth(&l4, &deeper_board), 4);

        let over_limit = flag_splits(vec![l4], &deeper_board);
        assert!(over_limit[0].needs_person);
        assert_eq!(
            Backlog::new(&over_limit, NOW).offer(&over_limit[0], &assignee(), LEASE),
            None
        );
        assert_eq!(
            over_limit[0].claim(&plume("tawny"), NOW, LEASE, &NOBODY),
            Err(ClaimError::NeedsPerson)
        );
        assert!(
            Backlog::new(&[over_limit[0].allowed()], NOW)
                .offer(&over_limit[0].allowed(), &assignee(), LEASE)
                .is_some()
        );

        let nested_batch = flag_splits(
            vec![with_parent(work("l3"), "l2"), with_parent(work("l4"), "l3")],
            &board,
        );
        assert!(!nested_batch[0].needs_person);
        assert!(nested_batch[1].needs_person);

        let top_level = flag_splits(vec![work("standalone")], &board);
        assert!(!top_level[0].needs_person);

        let already_flagged = Item {
            needs_person: true,
            ..with_parent(work("l1-held"), "root")
        };
        let preserved = flag_splits(vec![already_flagged], [&root]);
        assert!(preserved[0].needs_person);
    }
}
