use std::collections::{BTreeMap, BTreeSet};

use plumage_kernel::{ItemName, ProjectId};

use crate::{Item, Task};

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum BelongingError {
    #[error("this is bound to {item}, which belongs to {project}, so it belongs there too")]
    BoundElsewhere { item: ItemName, project: ProjectId },
}

pub fn bound_to(item: &Item) -> Option<&ItemName> {
    match &item.task {
        Task::Verify(work) => Some(work),
        Task::Work => item.links.reworks.as_ref().or(item.links.parent.as_ref()),
    }
}

pub fn belongs_to<'a>(
    item: &Item,
    board: impl IntoIterator<Item = &'a Item>,
) -> Result<Option<ProjectId>, BelongingError> {
    let board: BTreeMap<&ItemName, &Item> =
        board.into_iter().map(|item| (&item.name, item)).collect();
    let origin = bound_to(item)
        .and_then(|origin| board.get(origin))
        .and_then(|origin| Some((&origin.name, origin.links.project.as_ref()?)));
    match (origin, &item.links.project) {
        (Some((origin, project)), Some(asked)) if asked != project => {
            Err(BelongingError::BoundElsewhere {
                item: origin.clone(),
                project: project.clone(),
            })
        }
        (Some((_, project)), Some(_) | None) => Ok(Some(project.clone())),
        (None, Some(asked)) => Ok(Some(asked.clone())),
        (None, None) => Ok(only_user_of_its_repo(item, board.into_values())),
    }
}

fn only_user_of_its_repo<'a>(
    item: &Item,
    board: impl Iterator<Item = &'a Item>,
) -> Option<ProjectId> {
    let repo = item.brief.repo.as_ref()?;
    let users: BTreeSet<&ProjectId> = board
        .filter(|other| other.brief.repo.as_ref() == Some(repo) && other.withdrawn.is_none())
        .filter_map(|other| other.links.project.as_ref())
        .collect();
    match users.into_iter().collect::<Vec<_>>().as_slice() {
        [only] => Some((*only).clone()),
        [] | [_, _, ..] => None,
    }
}

pub fn family_of<'a>(
    name: &ItemName,
    board: impl IntoIterator<Item = &'a Item>,
) -> BTreeSet<&'a ItemName> {
    let mut near: BTreeMap<&'a ItemName, Vec<&'a ItemName>> = BTreeMap::new();
    for item in board {
        near.entry(&item.name).or_default();
        if let Some(origin) = bound_to(item) {
            near.entry(origin).or_default().push(&item.name);
            near.entry(&item.name).or_default().push(origin);
        }
    }
    let mut family = BTreeSet::new();
    let mut pending: Vec<&'a ItemName> = near
        .get_key_value(name)
        .map(|(name, _)| *name)
        .into_iter()
        .collect();
    while let Some(next) = pending.pop() {
        if family.insert(next) {
            pending.extend(near.get(next).into_iter().flatten().copied());
        }
    }
    family
}

#[cfg(test)]
mod tests {
    use plumage_kernel::{ItemName, Outcome, ProjectId, Remark, RepoName, Title, UnixMillis};

    use super::{BelongingError, belongs_to, family_of};
    use crate::{Brief, Item, Links, Task};

    fn project(raw: &str) -> ProjectId {
        ProjectId::parse(raw).unwrap()
    }

    fn name(raw: &str) -> ItemName {
        ItemName::parse(raw).unwrap()
    }

    fn item(raw: &str, repo: Option<&str>, of: Option<&str>) -> Item {
        Item::new(
            name(raw),
            Title::parse(raw).unwrap(),
            Task::Work,
            [].into(),
            Brief {
                outcome: Some(Outcome::parse("It works.").unwrap()),
                repo: repo.map(|repo| RepoName::parse(repo).unwrap()),
                ..Brief::default()
            },
            Links {
                project: of.map(project),
                ..Links::default()
            },
            UnixMillis::new(1),
        )
        .unwrap()
    }

    fn verifies(raw: &str, work: &str) -> Item {
        Item {
            task: Task::Verify(name(work)),
            ..item(raw, None, None)
        }
    }

    fn reworks(raw: &str, work: &str) -> Item {
        let mut rework = item(raw, None, None);
        rework.links.reworks = Some(name(work));
        rework
    }

    fn part(raw: &str, parent: &str) -> Item {
        let mut part = item(raw, Some("nest"), None);
        part.links.parent = Some(name(parent));
        part
    }

    #[test]
    fn work_goes_with_the_work_it_checks_reworks_or_splits() {
        let board = [
            item("built", Some("shell"), Some("finch")),
            item("other", Some("nest"), Some("heron")),
        ];
        for bound in [
            verifies("check", "built"),
            reworks("again", "built"),
            part("half", "built"),
        ] {
            assert_eq!(belongs_to(&bound, &board), Ok(Some(project("finch"))));
        }
    }

    #[test]
    fn bound_work_is_not_put_in_another_project() {
        let board = [item("built", Some("shell"), Some("finch"))];
        let mut check = verifies("check", "built");
        check.links.project = Some(project("heron"));
        assert_eq!(
            belongs_to(&check, &board),
            Err(BelongingError::BoundElsewhere {
                item: name("built"),
                project: project("finch"),
            })
        );
    }

    #[test]
    fn left_out_it_is_the_only_project_that_uses_the_repo() {
        let finch = item("one", Some("shell"), Some("finch"));
        let heron = item("two", Some("shell"), Some("heron"));
        let new = item("new", Some("shell"), None);

        assert_eq!(belongs_to(&new, [&finch]), Ok(Some(project("finch"))));
        assert_eq!(belongs_to(&new, [&finch, &heron]), Ok(None));
        assert_eq!(belongs_to(&new, []), Ok(None));
        assert_eq!(belongs_to(&item("new", None, None), [&finch]), Ok(None));

        let heron = heron
            .withdraw_item(
                &"ethan".parse().unwrap(),
                UnixMillis::new(2),
                &Remark::parse("filed by mistake").unwrap(),
            )
            .unwrap();
        assert_eq!(
            belongs_to(&new, [&finch, &heron]),
            Ok(Some(project("finch")))
        );
    }

    #[test]
    fn a_named_project_wins_over_the_repos_other_work() {
        let finch = item("one", Some("shell"), Some("finch"));
        let new = item("new", Some("shell"), Some("heron"));
        assert_eq!(belongs_to(&new, [&finch]), Ok(Some(project("heron"))));
    }

    #[test]
    fn a_family_is_everything_bound_together_and_no_more() {
        let board = [
            item("built", Some("shell"), None),
            verifies("check", "built"),
            reworks("again", "check"),
            part("half", "again"),
            item("other", Some("shell"), None),
        ];
        let whole: Vec<&str> = family_of(&name("again"), &board)
            .into_iter()
            .map(ItemName::as_str)
            .collect();
        assert_eq!(whole, ["again", "built", "check", "half"]);
    }
}
