use std::collections::BTreeSet;

use plumage_kernel::{
    ItemName, Line, Outcome, PlumeName, Prose, Remark, SmallDifference, Tag, Title, UnixMillis,
    WorkId,
};

use crate::{Backlog, Brief, Item, ItemState, Links, SCREEN_PIECE_TAG, Task};

pub const FOLLOW_UP_TAG: &str = "small-differences";

const LONGEST_SCREEN_IN_A_TITLE: usize = 120;

const SAYS_NOTHING_TO_CHANGE: [&str; 9] = [
    "either keep",
    "keep it",
    "keep as is",
    "no change",
    "nothing to change",
    "no need to change",
    "need not change",
    "fine as it is",
    "fine as is",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Filed {
    Opened(Item),
    Joined(Item),
}

impl Filed {
    pub fn item(&self) -> &Item {
        match self {
            Filed::Opened(item) | Filed::Joined(item) => item,
        }
    }
}

pub fn small_differences_filed<'a>(
    work: &Item,
    small: &[SmallDifference],
    board: impl IntoIterator<Item = &'a Item>,
    now: UnixMillis,
) -> Vec<Filed> {
    if ends_the_chain(work) {
        return Vec::new();
    }
    let board: Vec<&Item> = board.into_iter().collect();
    let mut taken: BTreeSet<ItemName> = board.iter().map(|item| item.name.clone()).collect();
    let mut filed = Vec::new();
    let small: Vec<SmallDifference> = small
        .iter()
        .filter(|difference| asks_for_a_change(difference))
        .cloned()
        .collect();
    let small = small.as_slice();
    for screen in screens(small) {
        let Ok(title) = Title::parse(&format!(
            "Small differences on {}",
            shortened(screen.as_str())
        )) else {
            continue;
        };
        let told: Vec<String> = small
            .iter()
            .filter(|difference| same_screen(difference.screen.as_str(), screen.as_str()))
            .map(|difference| told(difference, &work.name))
            .collect();
        let open = board.iter().find(|item| {
            is_follow_up(item)
                && same_screen(item.title.as_str(), title.as_str())
                && item.links.project == work.links.project
                && matches!(item.state, ItemState::Open)
                && item.withdrawn.is_none()
        });
        if let Some(open) = open {
            let kept = lines_of(open.brief.why.as_ref());
            let added: Vec<String> = told
                .into_iter()
                .filter(|line| !kept.contains(line))
                .collect();
            if added.is_empty() && open.links.needs.contains(&work.name) {
                continue;
            }
            let mut joined = (*open).clone();
            joined.links.needs.insert(work.name.clone());
            joined.brief.why = why(kept.into_iter().chain(added));
            filed.push(Filed::Joined(joined));
            continue;
        }

        let name = first_free(&title, &taken);
        taken.insert(name.clone());
        let Ok(outcome) = Outcome::parse(&format!(
            "{} matches its design in every small way listed under why",
            shortened(screen.as_str())
        )) else {
            continue;
        };
        let Ok(tag) = Tag::parse(FOLLOW_UP_TAG) else {
            continue;
        };
        let brief = Brief {
            outcome: Some(outcome),
            why: why(told),
            repo: work.brief.repo.clone(),
            checks: work.brief.checks.clone(),
            reads: work.brief.reads.clone(),
            ..Brief::default()
        };
        let links = Links {
            project: work.links.project.clone(),
            needs: BTreeSet::from([work.name.clone()]),
            ..Links::default()
        };
        let Ok(item) = Item::new(
            name,
            title,
            Task::Work,
            BTreeSet::from([tag]),
            brief,
            links,
            now,
        ) else {
            continue;
        };
        filed.push(Filed::Opened(item));
    }
    filed
}

fn is_follow_up(item: &Item) -> bool {
    matches!(item.task, Task::Work) && item.tags.iter().any(|tag| tag.as_str() == FOLLOW_UP_TAG)
}

fn ends_the_chain(item: &Item) -> bool {
    matches!(item.task, Task::Work)
        && item
            .tags
            .iter()
            .any(|tag| tag.as_str() == FOLLOW_UP_TAG || tag.as_str() == SCREEN_PIECE_TAG)
}

fn screens(small: &[SmallDifference]) -> Vec<&Line> {
    let mut screens: Vec<&Line> = Vec::new();
    for difference in small {
        if !screens
            .iter()
            .any(|seen| same_screen(seen.as_str(), difference.screen.as_str()))
        {
            screens.push(&difference.screen);
        }
    }
    screens
}

fn same_screen(first: &str, second: &str) -> bool {
    let key = |text: &str| {
        text.split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .to_lowercase()
    };
    key(first) == key(second)
}

fn asks_for_a_change(difference: &SmallDifference) -> bool {
    let what = difference.what.as_str().to_lowercase();
    !SAYS_NOTHING_TO_CHANGE
        .iter()
        .any(|phrase| what.contains(phrase))
}

pub fn follow_ups_without_their_work<'a>(
    board: impl IntoIterator<Item = &'a Item>,
    by: &PlumeName,
    now: UnixMillis,
) -> Vec<Item> {
    let board: Vec<&Item> = board.into_iter().collect();
    let backlog = Backlog::new(board.iter().copied(), now);
    let mut changed = Vec::new();
    for item in &board {
        if !is_follow_up(item) || item.withdrawn.is_some() || !matches!(item.state, ItemState::Open)
        {
            continue;
        }
        let gone: Vec<&ItemName> = item
            .links
            .needs
            .iter()
            .filter(|need| backlog.is_given_up(need))
            .collect();
        let Some(first) = gone.first() else {
            continue;
        };
        if gone.len() == item.links.needs.len() {
            let reason = Remark::follows_withdrawn(first);
            if let Ok(withdrawn) = item.withdraw_item(by, now, &reason) {
                changed.push(withdrawn);
            }
        } else {
            let mut kept = (*item).clone();
            for need in gone {
                kept.links.needs.remove(need);
            }
            changed.push(kept);
        }
    }
    changed
}

fn shortened(screen: &str) -> String {
    screen.chars().take(LONGEST_SCREEN_IN_A_TITLE).collect()
}

fn told(difference: &SmallDifference, work: &ItemName) -> String {
    let what: Vec<&str> = difference.what.as_str().split_whitespace().collect();
    format!("- {} (found checking {work})", what.join(" "))
}

fn lines_of(why: Option<&Prose>) -> Vec<String> {
    why.map(|why| why.as_str().lines().map(str::to_owned).collect())
        .unwrap_or_default()
}

fn why(lines: impl IntoIterator<Item = String>) -> Option<Prose> {
    let mut lines: Vec<String> = lines.into_iter().collect();
    loop {
        match Prose::parse(&lines.join("\n")) {
            Ok(why) => return Some(why),
            Err(_too_long) if lines.len() > 1 => {
                lines.remove(0);
            }
            Err(_unfit) => return None,
        }
    }
}

fn first_free(title: &Title, taken: &BTreeSet<ItemName>) -> ItemName {
    (1..u32::MAX)
        .map(|number| ItemName::from_work(&WorkId::from_title(title.as_str(), number)))
        .find(|name| !taken.contains(name))
        .unwrap_or_else(|| ItemName::from_work(&WorkId::from_title(title.as_str(), u32::MAX)))
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use plumage_kernel::{
        ItemName, Line, Outcome, PlumeName, Prose, SmallDifference, Tag, Title, UnixMillis,
    };

    use super::{FOLLOW_UP_TAG, Filed, follow_ups_without_their_work, small_differences_filed};
    use crate::{
        Assignee, Backlog, Brief, Completion, Item, ItemState, Lease, Links, SCREEN_PIECE_TAG, Task,
    };
    use plumage_kernel::{GateKind, MergeWait, Remark, RepoName, Verdict, Withdrawal};
    use std::time::Duration;

    const NOW: UnixMillis = UnixMillis::new(1_000);

    fn done(mut item: Item, verdict: Option<Verdict>) -> Item {
        item.state = ItemState::Done(Completion {
            by: PlumeName::parse("wren").unwrap(),
            at: UnixMillis::new(5),
            verdict,
            craft: None,
        });
        item
    }

    fn with_repo(mut item: Item) -> Item {
        item.brief.repo = Some(RepoName::parse("plumage").unwrap());
        item
    }

    fn verdict_on(work: &str, name: &str, verdict: Verdict) -> Item {
        done(
            Item {
                task: Task::Verify(ItemName::parse(work).unwrap()),
                ..work_named(name)
            },
            Some(verdict),
        )
    }

    fn work_named(name: &str) -> Item {
        with_repo(work(name))
    }

    fn rework_of(name: &str, of: &str) -> Item {
        let mut rework = work_named(name);
        rework.links.reworks = Some(ItemName::parse(of).unwrap());
        rework
    }

    fn withdrawn(mut item: Item) -> Item {
        item.withdrawn = Some(Withdrawal {
            by: PlumeName::parse("kit").unwrap(),
            at: UnixMillis::new(6),
            reason: Remark::parse("No.").unwrap(),
        });
        item
    }

    fn follow_up_of(work: &Item) -> Item {
        let Filed::Opened(item) = filed(work, &[small("Under way", "Grey.")], &[work]).remove(0)
        else {
            panic!("expected a new follow-up");
        };
        with_repo(item)
    }

    fn offered(board: &[Item], name: &ItemName) -> bool {
        let assignee = Assignee {
            plume: PlumeName::parse("tawny").unwrap(),
            repos: [RepoName::parse("plumage").unwrap()].into(),
            tags: BTreeSet::new(),
            explains_questions: true,
            craft: None,
        };
        let backlog = Backlog::new(board, NOW);
        board.iter().any(|item| {
            &item.name == name
                && backlog
                    .offer(
                        item,
                        &assignee,
                        Lease {
                            ttl: Duration::from_secs(60),
                        },
                    )
                    .is_some()
        })
    }

    fn work(name: &str) -> Item {
        Item::new(
            ItemName::parse(name).unwrap(),
            Title::parse("Build it").unwrap(),
            Task::Work,
            BTreeSet::new(),
            Brief {
                outcome: Some(Outcome::parse("It is built").unwrap()),
                ..Brief::default()
            },
            Links::default(),
            UnixMillis::new(1),
        )
        .unwrap()
    }

    fn small(screen: &str, what: &str) -> SmallDifference {
        SmallDifference {
            screen: Line::parse(screen).unwrap(),
            what: Prose::parse(what).unwrap(),
        }
    }

    fn filed(work: &Item, small: &[SmallDifference], board: &[&Item]) -> Vec<Filed> {
        small_differences_filed(work, small, board.iter().copied(), UnixMillis::new(9))
    }

    #[test]
    fn differences_on_one_screen_open_one_follow_up_of_ordinary_work() {
        let built = work("build-it");

        let all = filed(
            &built,
            &[
                small("Under way", "Gap is 8, not 12."),
                small("Under way", "Grey, not black."),
            ],
            &[&built],
        );

        let [Filed::Opened(item)] = all.as_slice() else {
            panic!("expected one new follow-up: {all:?}");
        };
        assert_eq!(item.title.as_str(), "Small differences on Under way");
        assert!(!item.priority);
        assert!(item.tags.contains(&Tag::parse(FOLLOW_UP_TAG).unwrap()));
        let why = item.brief.why.as_ref().unwrap().as_str();
        assert!(why.contains("Gap is 8, not 12."));
        assert!(why.contains("Grey, not black."));
    }

    #[test]
    fn each_screen_gets_its_own_follow_up() {
        let built = work("build-it");

        let all = filed(
            &built,
            &[small("Under way", "A."), small("Planned", "B.")],
            &[&built],
        );

        assert_eq!(all.len(), 2);
        assert_ne!(all[0].item().name, all[1].item().name);
    }

    #[test]
    fn a_second_set_joins_the_follow_up_that_is_still_open() {
        let built = work("build-it");
        let Filed::Opened(open) =
            filed(&built, &[small("Under way", "First.")], &[&built]).remove(0)
        else {
            panic!("expected a new follow-up");
        };
        let other = work("build-more");

        let all = filed(
            &other,
            &[small("Under way", "Second.")],
            &[&built, &open, &other],
        );

        let [Filed::Joined(joined)] = all.as_slice() else {
            panic!("expected to join: {all:?}");
        };
        assert_eq!(joined.name, open.name);
        let why = joined.brief.why.as_ref().unwrap().as_str();
        assert!(why.contains("First.") && why.contains("Second."));
    }

    #[test]
    fn the_same_difference_is_not_added_twice() {
        let built = work("build-it");
        let Filed::Opened(open) =
            filed(&built, &[small("Under way", "First.")], &[&built]).remove(0)
        else {
            panic!("expected a new follow-up");
        };

        assert_eq!(
            filed(&built, &[small("Under way", "First.")], &[&built, &open]),
            Vec::new()
        );
    }

    #[test]
    fn a_follow_up_that_is_done_is_not_joined() {
        let built = work("build-it");
        let Filed::Opened(mut done) =
            filed(&built, &[small("Under way", "First.")], &[&built]).remove(0)
        else {
            panic!("expected a new follow-up");
        };
        done.state = ItemState::Done(Completion {
            by: PlumeName::parse("wren").unwrap(),
            at: UnixMillis::new(5),
            verdict: None,
            craft: None,
        });

        let all = filed(&built, &[small("Under way", "Second.")], &[&built, &done]);

        let [Filed::Opened(item)] = all.as_slice() else {
            panic!("expected a new follow-up: {all:?}");
        };
        assert_ne!(item.name, done.name);
    }

    #[test]
    fn a_follow_up_makes_no_follow_up_of_its_own() {
        let built = work("build-it");
        let Filed::Opened(follow_up) =
            filed(&built, &[small("Under way", "First.")], &[&built]).remove(0)
        else {
            panic!("expected a new follow-up");
        };

        assert_eq!(
            filed(
                &follow_up,
                &[small("Under way", "Other.")],
                &[&built, &follow_up]
            ),
            Vec::new()
        );
    }

    #[test]
    fn a_screen_difference_piece_makes_no_follow_up() {
        let mut piece = work("screen-piece");
        piece.tags = BTreeSet::from([Tag::parse(SCREEN_PIECE_TAG).unwrap()]);

        assert_eq!(
            filed(&piece, &[small("Under way", "First.")], &[&piece]),
            Vec::new()
        );
    }

    #[test]
    fn nothing_found_files_nothing() {
        let built = work("build-it");
        assert_eq!(filed(&built, &[], &[&built]), Vec::new());
    }
    #[test]
    fn a_follow_up_is_offered_only_once_the_work_it_follows_has_landed() {
        let mut built = done(work_named("build-it"), None);
        let follow_up = follow_up_of(&built);
        assert_eq!(follow_up.links.needs, BTreeSet::from([built.name.clone()]));

        let mut board = vec![built.clone(), follow_up.clone()];
        assert!(!offered(&board, &follow_up.name));

        board.push(verdict_on("build-it", "verify-build-it", Verdict::Pass));
        assert!(offered(&board, &follow_up.name));

        built.merge_wait = Some(Box::new(MergeWait {
            why: Line::parse("a person must approve").unwrap(),
            pull_request: Line::parse("pull request #7").unwrap(),
            gate: Some(GateKind::YourApproval),
        }));
        board[0] = built;
        assert!(!offered(&board, &follow_up.name));
    }

    #[test]
    fn a_page_that_needs_a_rework_before_it_lands_holds_its_follow_up_until_the_rework_has() {
        let built = done(work_named("build-it"), None);
        let follow_up = follow_up_of(&built);
        let mut board = vec![
            built,
            verdict_on("build-it", "verify-build-it", Verdict::Fail),
            follow_up.clone(),
            rework_of("build-it-rework-1", "build-it"),
        ];
        assert!(!offered(&board, &follow_up.name));

        board[3] = done(board[3].clone(), None);
        assert!(!offered(&board, &follow_up.name));

        board.push(verdict_on(
            "build-it-rework-1",
            "verify-build-it-rework-1",
            Verdict::Pass,
        ));
        assert!(offered(&board, &follow_up.name));
    }

    #[test]
    fn a_second_set_joining_a_follow_up_makes_it_wait_for_that_work_too() {
        let built = work("build-it");
        let open = follow_up_of(&built);
        let other = work("build-more");

        let all = filed(
            &other,
            &[small("Under way", "Second.")],
            &[&built, &open, &other],
        );

        let [Filed::Joined(joined)] = all.as_slice() else {
            panic!("expected to join: {all:?}");
        };
        assert_eq!(
            joined.links.needs,
            BTreeSet::from([built.name.clone(), other.name.clone()])
        );
    }

    #[test]
    fn a_difference_that_says_nothing_has_to_change_makes_no_follow_up() {
        let built = work("build-it");

        assert_eq!(
            filed(
                &built,
                &[
                    small("Under way", "Gap is 8 or 12, either keep it."),
                    small("Planned", "Nothing to change here."),
                ],
                &[&built]
            ),
            Vec::new()
        );
        let all = filed(
            &built,
            &[
                small("Under way", "Gap is 8, not 12."),
                small("Under way", "Label could stay, no change needed."),
            ],
            &[&built],
        );
        let [Filed::Opened(item)] = all.as_slice() else {
            panic!("expected one follow-up: {all:?}");
        };
        let why = item.brief.why.as_ref().unwrap().as_str();
        assert!(why.contains("Gap is 8, not 12.") && !why.contains("Label"));
    }

    #[test]
    fn differences_on_one_page_found_by_two_checks_make_one_follow_up() {
        let built = work("build-it");
        let open = follow_up_of(&built);
        let other = work("build-more");

        let all = filed(
            &other,
            &[
                small("  under   WAY ", "Second."),
                small("Under way", "Third."),
            ],
            &[&built, &open, &other],
        );

        let [Filed::Joined(joined)] = all.as_slice() else {
            panic!("expected one joined follow-up: {all:?}");
        };
        assert_eq!(joined.name, open.name);
        let why = joined.brief.why.as_ref().unwrap().as_str();
        assert!(why.contains("Second.") && why.contains("Third."));
    }

    #[test]
    fn a_follow_up_is_withdrawn_with_work_withdrawn_and_not_replaced() {
        let built = work_named("build-it");
        let follow_up = follow_up_of(&built);
        let by = PlumeName::parse("kit").unwrap();

        assert_eq!(
            follow_ups_without_their_work(&[built.clone(), follow_up.clone()], &by, NOW),
            Vec::<Item>::new()
        );

        let gone = withdrawn(built.clone());
        let changed = follow_ups_without_their_work(&[gone.clone(), follow_up.clone()], &by, NOW);
        let [changed] = changed.as_slice() else {
            panic!("expected the follow-up to change: {changed:?}");
        };
        assert_eq!(changed.name, follow_up.name);
        assert_eq!(changed.withdrawn.as_ref().unwrap().by, by);

        let replaced = rework_of("build-it-rework-1", "build-it");
        assert_eq!(
            follow_ups_without_their_work(
                &[gone.clone(), replaced.clone(), follow_up.clone()],
                &by,
                NOW
            ),
            Vec::<Item>::new()
        );

        let both_gone =
            follow_ups_without_their_work(&[gone, withdrawn(replaced), follow_up], &by, NOW);
        assert!(both_gone[0].withdrawn.is_some());
    }

    #[test]
    fn a_follow_up_that_waits_for_other_work_too_only_stops_waiting_for_the_withdrawn() {
        let built = work_named("build-it");
        let mut follow_up = follow_up_of(&built);
        let other = work_named("build-more");
        follow_up.links.needs.insert(other.name.clone());
        let by = PlumeName::parse("kit").unwrap();

        let changed =
            follow_ups_without_their_work(&[withdrawn(built), other.clone(), follow_up], &by, NOW);

        let [changed] = changed.as_slice() else {
            panic!("expected the follow-up to change: {changed:?}");
        };
        assert!(changed.withdrawn.is_none());
        assert_eq!(changed.links.needs, BTreeSet::from([other.name]));
    }
}
