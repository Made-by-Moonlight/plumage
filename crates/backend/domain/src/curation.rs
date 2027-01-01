use std::collections::{BTreeMap, BTreeSet};

use plumage_kernel::{
    CheckCommand, FieldChange, ItemEdit, ItemField, ItemLevel, ItemName, Line, Outcome, PlumeName,
    ProjectId, QuestionId, Remark, RepoName, Tag, UnixMillis, Withdrawal,
};

use crate::{Item, ItemState, Listing, Task};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ItemChanges {
    pub outcome: Option<Outcome>,
    pub checks: Option<Vec<CheckCommand>>,
    pub needs: Option<BTreeSet<ItemName>>,
    pub paths: Option<Vec<Line>>,
    pub out_of_scope: Option<Vec<Line>>,
    pub tags: Option<BTreeSet<Tag>>,
    pub reads: Option<BTreeSet<RepoName>>,
    pub repo: Option<RepoName>,
    pub level: Option<ItemLevel>,
    pub priority: Option<bool>,
    pub project: Option<ProjectId>,
    pub hold_for_approval: Option<bool>,
    pub gives_back: bool,
}

impl ItemChanges {
    pub fn only_holds_it(&self) -> bool {
        self.hold_for_approval.is_some()
            && *self
                == Self {
                    hold_for_approval: self.hold_for_approval,
                    ..Self::default()
                }
    }

    pub fn only_moves_it(&self) -> bool {
        self.project.is_some()
            && *self
                == Self {
                    project: self.project.clone(),
                    ..Self::default()
                }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TakenError {
    #[error("{by} holds this item; it can be changed once nobody does")]
    HeldBy { by: PlumeName },
    #[error("this item waits for a person to answer {question}")]
    AwaitsAnswer { question: QuestionId },
    #[error("this item is done")]
    AlreadyDone,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CurateError {
    #[error(transparent)]
    Taken(TakenError),
    #[error("{by} withdrew this item")]
    Withdrawn { by: PlumeName },
    #[error("an item cannot need itself")]
    NeedsItself,
    #[error("a verification is finished by its verdict and has no checks")]
    ChecksOnVerification,
    #[error("a verification is judged against the outcome of its work and has none of its own")]
    OutcomeOnVerification,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DeleteError {
    #[error("{item} was claimed before, so what was done on it would be lost; withdraw it instead")]
    HasHistory { item: ItemName },
    #[error("{} {item}; delete them together, or withdraw it instead", needing(.by))]
    NeededBy { item: ItemName, by: Vec<ItemName> },
}

fn needing(items: &[ItemName]) -> String {
    let named: Vec<&str> = items.iter().map(ItemName::as_str).collect();
    let verb = if named.len() == 1 { "needs" } else { "need" };
    format!("{} {verb}", named.join(", "))
}

pub fn hold_word(hold: bool) -> &'static str {
    if hold { "held" } else { "not held" }
}

pub fn priority_word(priority: bool) -> &'static str {
    if priority { "priority" } else { "ordinary" }
}

impl Item {
    fn unheld(&self, now: UnixMillis) -> Result<(), TakenError> {
        match self.state_at(now) {
            ItemState::Open => Ok(()),
            ItemState::Waiting(question) => Err(TakenError::AwaitsAnswer {
                question: question.id,
            }),
            ItemState::Claimed(claim) => Err(TakenError::HeldBy { by: claim.plume }),
            ItemState::Done(_) => Err(TakenError::AlreadyDone),
        }
    }

    pub fn withdraw_item(
        &self,
        by: &PlumeName,
        now: UnixMillis,
        reason: &Remark,
    ) -> Result<Item, TakenError> {
        if self.withdrawn.is_some() {
            return Ok(self.clone());
        }
        if let ItemState::Done(_) = self.state_at(now) {
            if self.merge_wait.is_none() {
                return Err(TakenError::AlreadyDone);
            }
            return Ok(Item {
                withdrawn: Some(Withdrawal {
                    by: by.clone(),
                    at: now,
                    reason: reason.clone(),
                }),
                merge_wait: None,
                ..self.clone()
            });
        }
        self.unheld(now)?;
        Ok(Item {
            withdrawn: Some(Withdrawal {
                by: by.clone(),
                at: now,
                reason: reason.clone(),
            }),
            ..self.stopped(now).with_state(ItemState::Open)
        })
    }

    pub fn moved_to(
        &self,
        by: &PlumeName,
        now: UnixMillis,
        project: &ProjectId,
    ) -> Option<(Item, ItemEdit)> {
        let was = self.links.project.as_ref();
        if was == Some(project) {
            return None;
        }
        let change = FieldChange {
            field: ItemField::Project,
            was: texts(was.into_iter().map(ProjectId::as_str)),
        };
        let item = self.put_in(project, now);
        let edit = ItemEdit {
            by: by.clone(),
            at: now,
            changes: vec![change],
        };
        Some((item, edit))
    }

    fn put_in(&self, project: &ProjectId, now: UnixMillis) -> Item {
        let mut item = self.taken_up_again(now);
        item.links.project = Some(project.clone());
        item
    }

    pub fn edit(
        &self,
        by: &PlumeName,
        now: UnixMillis,
        changes: &ItemChanges,
    ) -> Result<(Item, Option<ItemEdit>), CurateError> {
        let keeps_claim = self.editable(by, now, changes)?;
        let mut item = self.clone();
        let mut made = Vec::new();
        let mut note = |field, was: Vec<String>| made.push(FieldChange { field, was });
        if let Some(outcome) = changes
            .outcome
            .as_ref()
            .filter(|new| item.brief.outcome.as_ref() != Some(*new))
        {
            let was = item.brief.outcome.replace(outcome.clone());
            note(
                ItemField::Outcome,
                was.iter().map(|one| one.as_str().to_owned()).collect(),
            );
        }
        if let Some(checks) = changes
            .checks
            .as_ref()
            .filter(|new| **new != item.brief.checks)
        {
            let was = std::mem::replace(&mut item.brief.checks, checks.clone());
            note(
                ItemField::Checks,
                texts(was.iter().map(CheckCommand::as_str)),
            );
        }
        if let Some(needs) = changes
            .needs
            .as_ref()
            .filter(|new| **new != item.links.needs)
        {
            let was = std::mem::replace(&mut item.links.needs, needs.clone());
            note(ItemField::Needs, texts(was.iter().map(ItemName::as_str)));
        }
        if let Some(paths) = changes
            .paths
            .as_ref()
            .filter(|new| **new != item.brief.paths)
        {
            let was = std::mem::replace(&mut item.brief.paths, paths.clone());
            note(ItemField::Paths, texts(was.iter().map(Line::as_str)));
        }
        if let Some(lines) = changes
            .out_of_scope
            .as_ref()
            .filter(|new| **new != item.brief.out_of_scope)
        {
            let was = std::mem::replace(&mut item.brief.out_of_scope, lines.clone());
            note(ItemField::OutOfScope, texts(was.iter().map(Line::as_str)));
        }
        if let Some(tags) = changes.tags.as_ref().filter(|new| **new != item.tags) {
            let was = std::mem::replace(&mut item.tags, tags.clone());
            note(ItemField::Tags, texts(was.iter().map(Tag::as_str)));
        }
        if let Some(reads) = changes
            .reads
            .as_ref()
            .filter(|new| **new != item.brief.reads)
        {
            let was = std::mem::replace(&mut item.brief.reads, reads.clone());
            note(ItemField::Reads, texts(was.iter().map(RepoName::as_str)));
        }
        if let Some(repo) = changes
            .repo
            .as_ref()
            .filter(|new| item.brief.repo.as_ref() != Some(*new))
        {
            let was = item.brief.repo.replace(repo.clone());
            note(ItemField::Repo, texts(was.iter().map(RepoName::as_str)));
        }
        for setting in item.changed_settings(changes) {
            note(setting.field, setting.was);
        }
        let own = self.links.project.as_ref();
        if let Some(project) = changes.project.as_ref().filter(|new| own != Some(*new)) {
            item = item.put_in(project, now);
            note(
                ItemField::Project,
                texts(own.map(ProjectId::as_str).into_iter()),
            );
        }
        if made.is_empty() {
            return Ok((self.clone(), None));
        }
        let edit = ItemEdit {
            by: by.clone(),
            at: now,
            changes: made,
        };
        let edited = if keeps_claim {
            item
        } else {
            item.stopped(now).with_state(ItemState::Open).allowed()
        };
        Ok((edited, Some(edit)))
    }

    fn changed_settings(&mut self, changes: &ItemChanges) -> Vec<FieldChange> {
        let mut made = Vec::new();
        let mut note = |field, was: Vec<String>| made.push(FieldChange { field, was });
        if let Some(level) = changes.level.filter(|new| *new != self.level) {
            let was = std::mem::replace(&mut self.level, level);
            note(ItemField::Level, vec![was.as_str().to_owned()]);
        }
        if let Some(priority) = changes.priority.filter(|new| *new != self.priority) {
            let was = std::mem::replace(&mut self.priority, priority);
            note(ItemField::Priority, vec![priority_word(was).to_owned()]);
        }
        if let Some(hold) = changes
            .hold_for_approval
            .filter(|new| *new != self.brief.hold_for_approval)
        {
            let was = std::mem::replace(&mut self.brief.hold_for_approval, hold);
            note(ItemField::HoldForApproval, vec![hold_word(was).to_owned()]);
        }
        made
    }

    fn editable(
        &self,
        by: &PlumeName,
        now: UnixMillis,
        changes: &ItemChanges,
    ) -> Result<bool, CurateError> {
        if changes.only_moves_it() || changes.only_holds_it() {
            return Ok(true);
        }
        if let Some(withdrawal) = &self.withdrawn {
            return Err(CurateError::Withdrawn {
                by: withdrawal.by.clone(),
            });
        }
        let keeps_claim = self.editable_keeping_claim(by, now, changes)?;
        if changes
            .needs
            .as_ref()
            .is_some_and(|needs| needs.contains(&self.name))
        {
            return Err(CurateError::NeedsItself);
        }
        let verifies = matches!(self.task, Task::Verify(_));
        if verifies
            && changes
                .checks
                .as_ref()
                .is_some_and(|checks| !checks.is_empty())
        {
            return Err(CurateError::ChecksOnVerification);
        }
        if verifies && changes.outcome.is_some() {
            return Err(CurateError::OutcomeOnVerification);
        }
        Ok(keeps_claim)
    }

    fn editable_keeping_claim(
        &self,
        by: &PlumeName,
        now: UnixMillis,
        changes: &ItemChanges,
    ) -> Result<bool, CurateError> {
        let keeps_claim = self.holder_gives_checks(by, now, changes);
        if keeps_claim {
            return Ok(true);
        }
        match self.unheld(now) {
            Ok(()) => Ok(false),
            Err(TakenError::HeldBy { .. }) if changes.gives_back => Ok(false),
            Err(taken) => Err(CurateError::Taken(taken)),
        }
    }

    fn holder_gives_checks(&self, by: &PlumeName, now: UnixMillis, changes: &ItemChanges) -> bool {
        let held = matches!(self.state_at(now), ItemState::Claimed(claim) if claim.plume == *by);
        let only_checks = *changes
            == ItemChanges {
                checks: changes.checks.clone(),
                ..ItemChanges::default()
            };
        held && only_checks
            && changes.checks.as_ref().is_some_and(|checks| {
                checks.len() > self.brief.checks.len() && checks.starts_with(&self.brief.checks)
            })
    }

    #[must_use]
    pub fn removed_from_board(&self) -> Item {
        Item {
            listing: Listing::Removed,
            ..self.clone()
        }
    }

    pub fn has_history(&self) -> bool {
        self.claimed_before
            || !self.built_by.is_empty()
            || !self.given_up_by.is_empty()
            || !self.held_back_by.is_empty()
            || self.to_explain.is_some()
            || !matches!(self.state, ItemState::Open)
    }

    fn links_to(&self, other: &ItemName) -> bool {
        let verifies = match &self.task {
            Task::Verify(work) => Some(work),
            Task::Work => None,
        };
        self.links
            .items()
            .chain(verifies)
            .any(|linked| linked == other)
    }
}

fn texts<'a>(all: impl Iterator<Item = &'a str>) -> Vec<String> {
    all.map(ToOwned::to_owned).collect()
}

pub fn removal<'a>(
    doomed: &[&'a Item],
    board: impl IntoIterator<Item = &'a Item>,
) -> Result<BTreeSet<ItemName>, DeleteError> {
    if let Some(item) = doomed
        .iter()
        .find(|item| item.has_history() && item.withdrawn.is_none())
    {
        return Err(DeleteError::HasHistory {
            item: item.name.clone(),
        });
    }
    let board: Vec<&Item> = board.into_iter().collect();
    let mut going: BTreeMap<&ItemName, &Item> =
        doomed.iter().map(|item| (&item.name, *item)).collect();
    loop {
        let finished_checks: Vec<&Item> = board
            .iter()
            .copied()
            .filter(|other| {
                other.listing == Listing::Listed
                    && matches!(other.state, ItemState::Done(_))
                    && !going.contains_key(&other.name)
                    && going.values().any(|item| {
                        item.has_history() && other.task == Task::Verify(item.name.clone())
                    })
            })
            .collect();
        if finished_checks.is_empty() {
            break;
        }
        going.extend(finished_checks.into_iter().map(|item| (&item.name, item)));
    }
    for item in going.values() {
        let by: Vec<ItemName> = board
            .iter()
            .filter(|other| !going.contains_key(&other.name) && other.links_to(&item.name))
            .filter(|other| {
                !item.has_history()
                    || (other.listing == Listing::Listed
                        && !matches!(other.state, ItemState::Done(_)))
            })
            .map(|other| other.name.clone())
            .collect();
        if !by.is_empty() {
            return Err(DeleteError::NeededBy {
                item: item.name.clone(),
                by,
            });
        }
    }
    Ok(going.into_keys().cloned().collect())
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::time::Duration;

    use plumage_kernel::{
        CheckCommand, ItemName, Line, Opening, Outcome, PlumeName, Question, QuestionId,
        ReleaseReason, Remark, Statement, Title, UnixMillis,
    };

    use super::{
        CurateError, DeleteError, FieldChange, ItemChanges, ItemField, TakenError, removal,
    };
    use crate::{
        Assignee, Backlog, Brief, ClaimError, Completion, Item, ItemState, Lease, Links, Listing,
        Task,
    };

    const LEASE: Lease = Lease {
        ttl: Duration::from_secs(60),
    };
    fn at(secs: i64) -> UnixMillis {
        UnixMillis::new(secs * 1000)
    }

    fn plume(raw: &str) -> PlumeName {
        raw.parse().unwrap()
    }

    fn name(raw: &str) -> ItemName {
        raw.parse().unwrap()
    }

    fn reason() -> Remark {
        "Its checks cannot run here.".parse().unwrap()
    }

    fn work(raw: &str, needs: &[&str]) -> Item {
        Item::new(
            name(raw),
            Title::parse("Greet the reader").unwrap(),
            Task::Work,
            BTreeSet::new(),
            Brief {
                outcome: Some(Outcome::parse("The greeting exists.").unwrap()),
                repo: Some("plumage".parse().unwrap()),
                checks: vec![CheckCommand::parse("just test").unwrap()],
                ..Brief::default()
            },
            Links {
                needs: needs.iter().map(|need| name(need)).collect(),
                ..Links::default()
            },
            at(0),
        )
        .unwrap()
    }

    fn claimed(item: &Item) -> Item {
        item.claim(&plume("tawny"), at(1), LEASE).unwrap()
    }

    fn waiting(item: &Item) -> Item {
        let question = Question {
            id: QuestionId::of(&item.name, 1),
            item: item.name.clone(),
            opening: Opening {
                by: plume("tawny"),
                at: at(1),
                statement: Statement {
                    question: "Hello or hi?".parse().unwrap(),
                    why_it_matters: "It shows first.".parse().unwrap(),
                    facts: "Both are used.".parse().unwrap(),
                    choices: plumage_kernel::Choices::new(Vec::new()).unwrap(),
                },
            },
            later: Vec::new(),
        };
        item.with_state(ItemState::Waiting(Box::new(question)))
    }

    fn done(item: &Item) -> Item {
        item.with_state(ItemState::Done(Completion {
            craft: None,
            by: plume("tawny"),
            at: at(2),
            verdict: None,
        }))
    }

    #[test]
    fn done_work_waiting_to_be_merged_can_be_withdrawn_and_put_back_by_its_wait() {
        let finished = done(&work("greet", &[]));
        let waiting = finished
            .waiting_to_merge(plumage_kernel::MergeWait {
                why: "guarded".parse().unwrap(),
                pull_request: "https://forge.test/pull/1".parse().unwrap(),
                gate: None,
            })
            .unwrap();
        let withdrawn = waiting
            .withdraw_item(&plume("kit"), at(3), &reason())
            .unwrap();
        assert_eq!(withdrawn.state, finished.state);
        assert_eq!(withdrawn.merge_wait, None);
        assert_eq!(withdrawn.withdrawn.as_ref().unwrap().by, plume("kit"));
        assert_eq!(
            withdrawn.withdraw_item(&plume("snowy"), at(4), &reason()),
            Ok(withdrawn.clone())
        );
        assert!(
            !Backlog::new(std::slice::from_ref(&withdrawn), at(5)).is_finished(&withdrawn.name)
        );
        let back = withdrawn.waiting_to_merge(waiting.merge_wait.map(|wait| *wait).unwrap());
        assert_eq!(back.unwrap().withdrawn, None);
    }

    #[test]
    fn work_whose_pull_request_is_reopened_is_listed_again_though_it_was_removed() {
        let waiting = done(&work("greet", &[]))
            .waiting_to_merge(plumage_kernel::MergeWait {
                why: "guarded".parse().unwrap(),
                pull_request: "https://forge.test/pull/1".parse().unwrap(),
                gate: None,
            })
            .unwrap();
        let removed = waiting
            .withdraw_item(&plume("kit"), at(3), &reason())
            .unwrap()
            .removed_from_board();
        assert_eq!(removed.listing, Listing::Removed);
        let reopened = removed
            .waiting_to_merge(waiting.merge_wait.map(|wait| *wait).unwrap())
            .unwrap();
        assert_eq!(reopened.listing, Listing::Listed);
        assert!(reopened.merge_wait.is_some());
    }

    #[test]
    fn nobody_may_withdraw_or_edit_an_item_that_is_held_waits_or_is_done() {
        let open = work("greet", &[]);
        let changes = ItemChanges {
            tags: Some(["web".parse().unwrap()].into()),
            ..ItemChanges::default()
        };
        let question = QuestionId::of(&open.name, 1);
        for (item, refusal) in [
            (claimed(&open), TakenError::HeldBy { by: plume("tawny") }),
            (waiting(&open), TakenError::AwaitsAnswer { question }),
            (done(&open), TakenError::AlreadyDone),
        ] {
            let by_holder = item.withdraw_item(&plume("tawny"), at(2), &reason());
            assert_eq!(by_holder, Err(refusal.clone()));
            let edited = item
                .edit(&plume("kit"), at(2), &changes)
                .map(|(item, _)| item);
            assert_eq!(edited, Err(CurateError::Taken(refusal)));
        }
        let lapsed = claimed(&open);
        assert!(
            lapsed
                .withdraw_item(&plume("kit"), at(120), &reason())
                .is_ok()
        );
        let given_back = claimed(&open)
            .release(&plume("tawny"), at(2), ReleaseReason::GaveUp)
            .unwrap();
        let withdrawn = given_back
            .withdraw_item(&plume("kit"), at(3), &reason())
            .unwrap();
        assert_eq!(withdrawn.state, ItemState::Open);
        assert_eq!(withdrawn.withdrawn.as_ref().unwrap().by, plume("kit"));
    }

    #[test]
    fn a_withdrawn_item_stays_and_nobody_is_offered_it_or_what_needs_it() {
        let first = work("first", &[]);
        let second = work("second", &["first"]);
        let withdrawn = first
            .withdraw_item(&plume("kit"), at(2), &reason())
            .unwrap();
        let again = withdrawn
            .withdraw_item(&plume("snowy"), at(3), &"Other.".parse().unwrap())
            .unwrap();
        assert_eq!(again, withdrawn, "the first reason stands");
        assert_eq!(
            withdrawn.claim(&plume("tawny"), at(3), LEASE),
            Err(ClaimError::Withdrawn { by: plume("kit") })
        );
        let assignee = Assignee {
            craft: None,
            plume: plume("tawny"),
            repos: ["plumage".parse().unwrap()].into(),
            tags: BTreeSet::new(),
            explains_questions: true,
        };
        let board = [withdrawn.clone(), second.clone()];
        let backlog = Backlog::new(&board, at(3));
        assert_eq!(backlog.offer(&withdrawn, &assignee, LEASE), None);
        assert_eq!(backlog.offer(&second, &assignee, LEASE), None);
        assert!(!backlog.is_finished(&withdrawn.name));
        assert_eq!(
            withdrawn.edit(&plume("kit"), at(4), &ItemChanges::default()),
            Err(CurateError::Withdrawn { by: plume("kit") })
        );
    }

    #[test]
    fn an_edit_is_something_new_so_the_item_is_offered_to_all_again() {
        let given_back = claimed(&work("greet", &[]))
            .release(&plume("tawny"), at(2), ReleaseReason::GaveUp)
            .unwrap();
        let held = Item {
            needs_person: true,
            ..given_back
        };
        let changes = ItemChanges {
            paths: Some(vec![Line::parse("README.md").unwrap()]),
            ..ItemChanges::default()
        };
        let (edited, _) = held.edit(&plume("kit"), at(5), &changes).unwrap();
        assert!(edited.is_allowed());
        let (unchanged, edit) = held
            .edit(&plume("kit"), at(5), &ItemChanges::default())
            .unwrap();
        assert_eq!((unchanged, edit), (held, None));
    }

    #[test]
    fn an_edit_records_what_each_changed_field_said_before() {
        let item = waiting(&work("greet", &["old"])).with_state(ItemState::Open);
        let changes = ItemChanges {
            outcome: Some(Outcome::parse("Readers are greeted.").unwrap()),
            checks: Some(vec![CheckCommand::parse("mise exec -- just test").unwrap()]),
            needs: Some(BTreeSet::new()),
            paths: Some(vec![Line::parse("README.md").unwrap()]),
            out_of_scope: Some(vec![Line::parse("the footer").unwrap()]),
            tags: Some(["docs".parse().unwrap()].into()),
            reads: Some(["design".parse().unwrap()].into()),
            repo: Some("notes".parse().unwrap()),
            level: Some(plumage_kernel::ItemLevel::Deep),
            gives_back: false,
            priority: Some(true),
            hold_for_approval: Some(true),
            project: Some("finch".parse().unwrap()),
        };
        let (edited, edit) = item.edit(&plume("kit"), at(5), &changes).unwrap();
        let edit = edit.unwrap();
        assert_eq!((edit.by.as_str(), edit.at), ("kit", at(5)));
        let was = |field, was: &[&str]| FieldChange {
            field,
            was: was.iter().map(|one| (*one).to_owned()).collect(),
        };
        assert_eq!(
            edit.changes,
            [
                was(ItemField::Outcome, &["The greeting exists."]),
                was(ItemField::Checks, &["just test"]),
                was(ItemField::Needs, &["old"]),
                was(ItemField::Paths, &[]),
                was(ItemField::OutOfScope, &[]),
                was(ItemField::Tags, &[]),
                was(ItemField::Reads, &[]),
                was(ItemField::Repo, &["plumage"]),
                was(ItemField::Level, &["standard"]),
                was(ItemField::Priority, &["ordinary"]),
                was(ItemField::HoldForApproval, &["not held"]),
                was(ItemField::Project, &[]),
            ]
        );
        assert_eq!(edited.level, plumage_kernel::ItemLevel::Deep);
        assert!(edited.priority);
        assert!(edited.brief.hold_for_approval);
        assert_eq!(edited.brief.reads, changes.reads.clone().unwrap());
        assert_eq!(edited.brief.checks, changes.checks.clone().unwrap());
        assert_eq!(edited.links.needs, BTreeSet::new());
        let (same, none) = edited.edit(&plume("kit"), at(6), &changes).unwrap();
        assert_eq!(
            (same, none),
            (edited, None),
            "sending it again changes nothing"
        );
    }

    #[test]
    fn holding_work_for_approval_is_allowed_whoever_holds_it_and_keeps_the_claim() {
        let holds = ItemChanges {
            hold_for_approval: Some(true),
            ..ItemChanges::default()
        };
        assert!(holds.only_holds_it());
        assert!(
            !ItemChanges {
                priority: Some(true),
                ..holds.clone()
            }
            .only_holds_it()
        );
        let held = claimed(&work("greet", &[]));
        let (edited, edit) = held.edit(&plume("kit"), at(5), &holds).unwrap();
        assert!(edited.brief.hold_for_approval);
        assert_eq!(edited.state, held.state);
        assert_eq!(edit.unwrap().changes[0].field, ItemField::HoldForApproval);
        let (released, undone) = edited
            .edit(
                &plume("kit"),
                at(6),
                &ItemChanges {
                    hold_for_approval: Some(false),
                    ..ItemChanges::default()
                },
            )
            .unwrap();
        assert!(!released.brief.hold_for_approval);
        assert_eq!(undone.unwrap().changes[0].was, ["held"]);
    }

    #[test]
    fn a_held_item_moves_to_another_repo_only_by_being_given_back() {
        let held = claimed(&work("greet", &[]));
        let moving = ItemChanges {
            repo: Some("notes".parse().unwrap()),
            ..ItemChanges::default()
        };
        assert_eq!(
            held.edit(&plume("kit"), at(2), &moving)
                .map(|(item, _)| item),
            Err(CurateError::Taken(TakenError::HeldBy {
                by: plume("tawny")
            }))
        );
        let confirmed = ItemChanges {
            gives_back: true,
            ..moving
        };
        let (moved, edit) = held.edit(&plume("kit"), at(2), &confirmed).unwrap();
        assert_eq!(moved.state, ItemState::Open);
        assert_eq!(moved.brief.repo, confirmed.repo);
        assert_eq!(edit.unwrap().changes[0].field, ItemField::Repo);
        assert_eq!(
            waiting(&work("greet", &[]))
                .edit(&plume("kit"), at(2), &confirmed)
                .map(|(item, _)| item),
            Err(CurateError::Taken(TakenError::AwaitsAnswer {
                question: QuestionId::of(&name("greet"), 1)
            }))
        );
    }

    #[test]
    fn the_plume_holding_work_without_checks_may_give_it_checks_and_nothing_else() {
        let mut unchecked = work("greet", &[]);
        unchecked.brief.checks.clear();
        let held = unchecked.claim(&plume("tawny"), at(1), LEASE).unwrap();
        let defaults = ItemChanges {
            checks: Some(vec![CheckCommand::parse("just check").unwrap()]),
            ..ItemChanges::default()
        };
        let (checked, edit) = held.edit(&plume("tawny"), at(2), &defaults).unwrap();
        assert_eq!(checked.brief.checks, defaults.checks.clone().unwrap());
        assert_eq!(checked.state, held.state, "the claim stays");
        assert_eq!(edit.unwrap().by, plume("tawny"));

        let taken = Err(CurateError::Taken(TakenError::HeldBy {
            by: plume("tawny"),
        }));
        assert_eq!(held.edit(&plume("snowy"), at(2), &defaults), taken);
        let more = ItemChanges {
            tags: Some(["docs".parse().unwrap()].into()),
            ..defaults.clone()
        };
        assert_eq!(held.edit(&plume("tawny"), at(2), &more), taken);
        assert_eq!(checked.edit(&plume("tawny"), at(3), &defaults), taken);

        let appended = ItemChanges {
            checks: Some(vec![
                CheckCommand::parse("just check").unwrap(),
                CheckCommand::parse("just test").unwrap(),
            ]),
            ..ItemChanges::default()
        };
        let (more_checked, _) = checked.edit(&plume("tawny"), at(3), &appended).unwrap();
        assert_eq!(more_checked.brief.checks, appended.checks.clone().unwrap());
        let replaced = ItemChanges {
            checks: Some(vec![
                CheckCommand::parse("just lint").unwrap(),
                CheckCommand::parse("just test").unwrap(),
            ]),
            ..ItemChanges::default()
        };
        assert_eq!(checked.edit(&plume("tawny"), at(3), &replaced), taken);
    }

    #[test]
    fn an_edit_keeps_an_item_from_needing_itself_and_a_verification_without_checks() {
        let item = work("greet", &[]);
        let needs_itself = ItemChanges {
            needs: Some([name("greet")].into()),
            ..ItemChanges::default()
        };
        assert_eq!(
            item.edit(&plume("kit"), at(1), &needs_itself),
            Err(CurateError::NeedsItself)
        );
        let verification = Item {
            task: Task::Verify(name("other")),
            ..item
        };
        let checks = ItemChanges {
            checks: Some(vec![CheckCommand::parse("just test").unwrap()]),
            ..ItemChanges::default()
        };
        assert_eq!(
            verification.edit(&plume("kit"), at(1), &checks),
            Err(CurateError::ChecksOnVerification)
        );
        let outcome = ItemChanges {
            outcome: Some(Outcome::parse("Something.").unwrap()),
            ..ItemChanges::default()
        };
        assert_eq!(
            verification.edit(&plume("kit"), at(1), &outcome),
            Err(CurateError::OutcomeOnVerification)
        );
    }

    #[test]
    fn only_items_never_claimed_and_needed_by_nothing_else_go() {
        let first = work("first", &[]);
        let second = work("second", &["first"]);
        let board = [first.clone(), second.clone()];
        assert_eq!(
            removal(&[&first], &board),
            Err(DeleteError::NeededBy {
                item: name("first"),
                by: vec![name("second")],
            })
        );
        assert_eq!(
            removal(&[&first, &second], &board),
            Ok([name("first"), name("second")].into())
        );
        assert_eq!(removal(&[&second], &board), Ok([name("second")].into()));
        let given_back = claimed(&second)
            .release(&plume("tawny"), at(2), ReleaseReason::WorkspaceFailed)
            .unwrap();
        assert_eq!(given_back.state, ItemState::Open);
        assert_eq!(
            removal(&[&given_back], &board),
            Err(DeleteError::HasHistory {
                item: name("second"),
            })
        );
        let withdrawn = given_back
            .withdraw_item(&plume("kit"), at(3), &Remark::parse("Not needed.").unwrap())
            .unwrap();
        assert_eq!(removal(&[&withdrawn], &board), Ok([name("second")].into()));
        assert_eq!(withdrawn.removed_from_board().listing, Listing::Removed);
        let verification = Item {
            task: Task::Verify(name("first")),
            ..work("verify-first", &[])
        };
        let checked = [first.clone(), verification];
        assert!(matches!(
            removal(&[&first], &checked),
            Err(DeleteError::NeededBy { .. })
        ));
    }

    fn withdrawn_after_claim(raw: &str, needs: &[&str]) -> Item {
        claimed(&work(raw, needs))
            .release(&plume("tawny"), at(2), ReleaseReason::WorkspaceFailed)
            .unwrap()
            .withdraw_item(&plume("kit"), at(3), &reason())
            .unwrap()
    }

    #[test]
    fn what_was_already_removed_never_stops_an_item_with_history_from_going() {
        let first = withdrawn_after_claim("first", &[]);
        let second = withdrawn_after_claim("second", &["first"]).removed_from_board();
        assert_eq!(
            removal(&[&first], [&first, &second]),
            Ok([name("first")].into())
        );
        let listed = withdrawn_after_claim("second", &["first"]);
        assert_eq!(
            removal(&[&first], [&first, &listed]),
            Err(DeleteError::NeededBy {
                item: name("first"),
                by: vec![name("second")],
            })
        );
    }

    #[test]
    fn finished_items_never_stop_an_item_with_history_and_a_finished_check_goes_with_it() {
        let first = withdrawn_after_claim("first", &[]);
        let check = done(&Item {
            task: Task::Verify(name("first")),
            ..work("verify-first", &[])
        });
        let rework = done(&work("first-rework", &["first"]));
        let board = [first.clone(), check, rework];
        assert_eq!(
            removal(&[&first], &board),
            Ok([name("first"), name("verify-first")].into())
        );
        let open_check = Item {
            task: Task::Verify(name("first")),
            ..work("verify-first", &[])
        };
        assert!(matches!(
            removal(&[&first], [&first, &open_check]),
            Err(DeleteError::NeededBy { .. })
        ));
    }

    #[test]
    fn an_item_deleted_outright_is_still_needed_by_what_was_removed() {
        let first = work("first", &[]);
        let second = withdrawn_after_claim("second", &["first"]).removed_from_board();
        assert!(matches!(
            removal(&[&first], [&first, &second]),
            Err(DeleteError::NeededBy { .. })
        ));
    }
}
