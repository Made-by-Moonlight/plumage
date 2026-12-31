use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use plumage_client_app::{
    Asking, Assigned, Assignee, BoardApi, BoardApiError, BoardChanges, BrainApi, BrainApiError,
    BrainAuthor, BrainBriefQuery, BrainSearch, BrainSearchHit, BrainWriteOutcome, BriefBrain,
    CheckReport, ClaimAction, Clock as _, Draft, Edited, ItemChanges, Judgement, MatchedBrainEntry,
    ModelPrice, PriceChange, ProgressNote, Questions, RunReport, Snapshot, SplitMade, Splitting,
    StatusSaid, Submission,
};
use plumage_client_domain::{
    AfterMerge, AskedQuestion, BrainEntry as BrainViewEntry, BrainView, BrokenPage, Card,
    CardState, CheckRun, Checked, Freshness, ItemDetail, ItemStep, LinkedIssue, Pausing,
    ProgressEntry, RepoWanted, WorkResult,
};
use plumage_kernel::{
    AnswerText, BrainEntry, BrainField, BrainFreshness, BrainOverlap, CheckCommand, CommitId,
    Decision, DesignVersion, DesignWait, EntryDraft, EntryName, Fault, FieldChange, ItemEdit,
    ItemField, ItemKind, ItemName, KeptDesign, Line, MergeWait, Opening, PlumeName, PlumePresence,
    PlumeRole, Prose, Question, QuestionId, Remark, RepoName, ReworkReason, Settled, Stage, Step,
    Suspension, UnixMillis, Verdict, VerifyAgainReason, Withdrawal, WorkId,
};

use crate::{FakeClock, InjectedFault};

pub const PAUSE_LIMIT: Duration = Duration::from_hours(8);

fn claimed(plume: &PlumeName, now: UnixMillis, before: &CardState) -> CardState {
    let (failed_tries, craft) = match before {
        CardState::Claimed {
            plume: by,
            failed_tries,
            craft,
            ..
        } if by == plume => (*failed_tries, craft.clone()),
        CardState::Claimed { .. }
        | CardState::Open
        | CardState::Waiting(_)
        | CardState::Done { .. } => (0, None),
    };
    CardState::Claimed {
        plume: plume.clone(),
        renewed_at: now,
        paused: None,
        failed_tries,
        craft,
    }
}

fn texts<T: ToString>(values: &[T]) -> Vec<String> {
    values.iter().map(ToString::to_string).collect()
}

fn done(
    before: &CardState,
    plume: &PlumeName,
    now: UnixMillis,
    verdict: Option<Verdict>,
) -> CardState {
    let craft = match before {
        CardState::Claimed { craft, .. } => craft.clone(),
        CardState::Open | CardState::Waiting(_) | CardState::Done { .. } => None,
    };
    CardState::Done {
        plume: plume.clone(),
        at: now,
        verdict,
        craft,
    }
}

fn paused(now: UnixMillis, state: &CardState, for_checks: bool) -> CardState {
    match state {
        CardState::Claimed {
            plume,
            renewed_at,
            paused,
            failed_tries,
            craft,
        } => CardState::Claimed {
            plume: plume.clone(),
            renewed_at: *renewed_at,
            failed_tries: *failed_tries,
            craft: craft.clone(),
            paused: Some(Pausing {
                since: paused.map_or(now, |pausing| pausing.since),
                until: paused.map_or_else(|| now.plus(PAUSE_LIMIT), |pausing| pausing.until),
                for_checks,
            }),
        },
        CardState::Open | CardState::Waiting(_) | CardState::Done { .. } => state.clone(),
    }
}

#[derive(Debug, Default)]
struct State {
    clock: FakeClock,
    lease: Option<Duration>,
    submissions: usize,
    submitters: HashMap<ItemName, PlumeName>,
    reports: usize,
    merged_commits: HashMap<ItemName, CommitId>,
    landed: HashMap<ItemName, Vec<Line>>,
    lost_replies: usize,
    lost_questions: usize,
    given_up: Vec<(ItemName, PlumeName)>,
    items: Vec<ItemDetail>,
    removed: Vec<ItemDetail>,
    issues: BTreeMap<ItemName, Vec<LinkedIssue>>,
    planned: VecDeque<Option<BoardApiError>>,
    heard: VecDeque<Result<(), BoardApiError>>,
    calls: Vec<&'static str>,
    statuses: BTreeMap<ItemName, StatusSaid>,
    offline: bool,
    takes: Duration,
    asked: BTreeMap<RepoName, UnixMillis>,
    plumes: BTreeMap<PlumeName, PlumePresence>,
    plumes_lost: bool,
    plume_costs: BTreeMap<PlumeName, plumage_kernel::ItemCost>,
    item_costs: BTreeMap<ItemName, plumage_kernel::ItemCost>,
    plume_costs_since: Option<UnixMillis>,
    usage: Vec<(ItemName, PlumeName, RunReport)>,
    prices: BTreeMap<String, ModelPrice>,
    design_usage: Vec<(WorkId, PlumeName, RunReport)>,
    brain: BTreeMap<EntryName, BrainEntry>,
    brain_freshness: Option<BrainFreshness>,
    brain_failures: VecDeque<BrainApiError>,
    brain_broken: Vec<BrokenPage>,
    signed_designs: BTreeMap<DesignWait, KeptDesign>,
    unsigned_designs: BTreeMap<DesignWait, DesignVersion>,
    design_failure: Option<BoardApiError>,
    unsigned_design_failure: Option<BoardApiError>,
}

fn change_rank(card: &mut Card, changes: &ItemChanges) -> Vec<FieldChange> {
    let mut edited = Vec::new();
    if let Some(level) = changes.level {
        let was = std::mem::replace(&mut card.level, level);
        if was != level {
            edited.push(FieldChange {
                field: ItemField::Level,
                was: vec![was.as_str().to_owned()],
            });
        }
    }
    if let Some(priority) = changes.priority {
        let was = std::mem::replace(&mut card.priority, priority);
        if was != priority {
            edited.push(FieldChange {
                field: ItemField::Priority,
                was: vec![was.to_string()],
            });
        }
    }
    edited
}

impl State {
    fn insert(&mut self, draft: &Draft, needs_person: bool) -> Result<Card, BoardApiError> {
        if draft.verifies.is_none() && draft.brief.outcome.is_none() {
            return Err(BoardApiError::MissingOutcome);
        }
        if self.items.iter().any(|item| item.card.name == draft.name) {
            return Err(BoardApiError::AlreadyExists);
        }
        let card = Card {
            name: draft.name.clone(),
            title: draft.title.clone(),
            kind: match draft.verifies {
                Some(_) => ItemKind::Verification,
                None => ItemKind::Work,
            },
            level: draft.level,
            priority: false,
            verifies: draft.verifies.clone(),
            tags: draft.tags.clone(),
            added_at: self.clock.now(),
            state: CardState::Open,
            needs_person,
            to_explain: None,
            withdrawn: None,
            waits_on_withdrawn: Vec::new(),
            suspended: None,
            waits_on_suspended: Vec::new(),
            repo_gap: None,
            needs: draft.links.needs.clone(),
            reworks: draft.links.reworks.clone(),
            decided_in: None,
            project: draft.links.project.clone(),
            decision: None,
            claimed_before: false,
            picked_up_at: None,
            given_up: Vec::new(),
            held_back: Vec::new(),
            after_merge: draft
                .brief
                .verify
                .reason()
                .cloned()
                .map(|reason| AfterMerge {
                    reason,
                    verified: false,
                }),
            merge_wait: None,
            design: None,
        };
        let now = self.clock.now();
        self.items.push(ItemDetail {
            sessions: Vec::new(),
            cost: plumage_kernel::ItemCost::default(),
            shared_design: Vec::new(),
            taking: None,
            steps: Vec::new(),
            now,
            card: card.clone(),
            brief: draft.brief.clone(),
            links: draft.links.clone(),
            progress: Vec::new(),
            reported: None,
            observed: None,
            result: None,
            questions: Vec::new(),
            answered_by: Vec::new(),
            decision: None,
            edits: Vec::new(),
            repos: Vec::new(),
        });
        Ok(card)
    }

    fn has_lapsed(&self, card: &Card) -> bool {
        match (&card.state, self.lease) {
            (
                CardState::Claimed {
                    paused: Some(pausing),
                    ..
                },
                Some(_),
            ) => pausing.until <= self.clock.now(),
            (CardState::Claimed { renewed_at, .. }, Some(lease)) => {
                renewed_at.plus(lease) <= self.clock.now()
            }
            (
                CardState::Claimed { .. }
                | CardState::Open
                | CardState::Waiting(_)
                | CardState::Done { .. },
                _,
            ) => false,
        }
    }

    fn as_seen(&self, card: &Card) -> Card {
        let mut card = card.clone();
        if self.has_lapsed(&card) {
            card.state = CardState::Open;
        }
        card
    }

    fn check_hold(&self, name: &ItemName, plume: &PlumeName) -> Result<(), BoardApiError> {
        let item = self.items.iter().find(|item| &item.card.name == name);
        let card = &item.ok_or(BoardApiError::NotFound)?.card;
        match &card.state {
            CardState::Claimed { plume: by, .. } if by == plume => {
                if self.has_lapsed(card) {
                    Err(BoardApiError::LeaseExpired)
                } else {
                    Ok(())
                }
            }
            CardState::Claimed { plume: by, .. } if !self.has_lapsed(card) => {
                Err(BoardApiError::ClaimedByOther { by: by.clone() })
            }
            CardState::Claimed { .. } | CardState::Open | CardState::Waiting(_) => {
                Err(BoardApiError::NotClaimed)
            }
            CardState::Done { .. } => Err(BoardApiError::ItemDone),
        }
    }

    fn called(&mut self, call: &'static str) -> Result<(), BoardApiError> {
        self.calls.push(call);
        if self.offline {
            return Err(BoardApiError::Unreachable(Fault::new(InjectedFault)));
        }
        match self.planned.pop_front().flatten() {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct FakeBoardApi(Arc<Mutex<State>>);

impl FakeBoardApi {
    pub fn new(now: UnixMillis) -> Self {
        let state = State {
            clock: FakeClock::at(now),
            ..State::default()
        };
        Self(Arc::new(Mutex::new(state)))
    }

    pub fn leasing(clock: &FakeClock, lease: Duration) -> Self {
        let state = State {
            clock: clock.clone(),
            lease: Some(lease),
            ..State::default()
        };
        Self(Arc::new(Mutex::new(state)))
    }

    pub fn finish(&self, name: &ItemName) {
        let mut state = self.state();
        let now = state.clock.now();
        for item in &mut state.items {
            if &item.card.name == name
                && let CardState::Claimed { plume, .. } = &item.card.state
            {
                item.card.state = done(&item.card.state, plume, now, None);
            }
        }
    }

    pub fn change_card(&self, name: &ItemName, change: impl FnOnce(&mut Card)) {
        for item in &mut self.state().items {
            if &item.card.name == name {
                change(&mut item.card);
                return;
            }
        }
    }

    pub fn set_steps(&self, name: &ItemName, steps: Vec<ItemStep>) {
        for item in &mut self.state().items {
            if &item.card.name == name {
                item.steps = steps;
                return;
            }
        }
    }

    pub fn suspend(&self, name: &ItemName, suspension: Option<&Suspension>) {
        for item in &mut self.state().items {
            if &item.card.name == name {
                item.card.suspended = suspension.cloned().map(Box::new);
            }
        }
    }

    pub fn carry_out(&self, name: &ItemName, decision: &Decision) {
        for item in &mut self.state().items {
            if &item.card.name == name {
                item.card.decided_in = Some(decision.id.clone());
                item.links.decided_in = Some(decision.id.clone());
                item.decision = Some(decision.clone());
            }
        }
    }

    pub fn set_linked_issues(&self, name: &ItemName, issues: Vec<LinkedIssue>) {
        self.state().issues.insert(name.clone(), issues);
    }

    pub fn submissions(&self) -> usize {
        self.state().submissions
    }

    pub fn reports(&self) -> usize {
        self.state().reports
    }

    pub fn landed_pictures(&self, item: &ItemName) -> Vec<Line> {
        self.state().landed.get(item).cloned().unwrap_or_default()
    }

    pub fn merged_commit(&self, item: &ItemName) -> Option<CommitId> {
        self.state().merged_commits.get(item).cloned()
    }

    pub fn lose_next_report(&self) {
        self.state().lost_replies += 1;
    }

    pub fn lose_next_question(&self) {
        self.state().lost_questions += 1;
    }

    pub fn is_lapsed(&self, name: &ItemName) -> bool {
        let state = self.state();
        state
            .items
            .iter()
            .any(|item| &item.card.name == name && state.has_lapsed(&item.card))
    }

    pub fn fail_next(&self, error: BoardApiError) {
        self.state().planned.push_back(Some(error));
    }

    pub fn fail_after(&self, calls: usize, error: BoardApiError) {
        let mut state = self.state();
        state.planned.extend((0..calls).map(|_| None));
        state.planned.push_back(Some(error));
    }

    pub fn go_offline(&self, offline: bool) {
        self.state().offline = offline;
    }

    pub fn answer_after(&self, delay: Duration) {
        self.state().takes = delay;
    }

    async fn answering(&self) {
        let (clock, delay) = {
            let state = self.state();
            (state.clock.clone(), state.takes)
        };
        if !delay.is_zero() {
            clock.sleep(delay).await;
        }
    }

    pub fn recover(&self) {
        self.state().planned.clear();
    }

    pub fn design_usage_reports(&self) -> Vec<(WorkId, PlumeName, RunReport)> {
        self.state().design_usage.clone()
    }

    pub fn usage_reports(&self) -> Vec<(ItemName, PlumeName, RunReport)> {
        self.state().usage.clone()
    }

    pub fn status_of(&self, name: &ItemName) -> Option<StatusSaid> {
        self.state().statuses.get(name).cloned()
    }

    pub fn calls(&self) -> Vec<&'static str> {
        self.state().calls.clone()
    }

    pub fn lose_plumes(&self, lost: bool) {
        self.state().plumes_lost = lost;
    }

    pub fn note_item_cost(&self, item: &ItemName, cost: plumage_kernel::ItemCost) {
        self.state().item_costs.insert(item.clone(), cost);
    }

    pub fn note_plume_cost(&self, plume: PlumeName, cost: plumage_kernel::ItemCost) {
        self.state().plume_costs.insert(plume, cost);
    }

    pub fn last_plume_costs_since(&self) -> Option<UnixMillis> {
        self.state().plume_costs_since
    }

    pub fn note_plume(&self, presence: PlumePresence) {
        self.state().plumes.insert(presence.plume.clone(), presence);
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn snapshot_now(&self) -> Result<Snapshot, BoardApiError> {
        let mut state = self.state();
        state.called("snapshot")?;
        Ok(Snapshot {
            now: state.clock.now(),
            cards: state
                .items
                .iter()
                .map(|item| state.as_seen(&item.card))
                .collect(),
            removed_after_closed_pull: state
                .removed
                .iter()
                .filter(|item| {
                    matches!(item.card.state, CardState::Done { .. })
                        && item.card.withdrawn.as_ref().is_some_and(|withdrawal| {
                            withdrawal.reason == Remark::pull_request_closed()
                        })
                })
                .map(|item| item.card.name.clone())
                .collect(),
        })
    }

    fn detail_now(&self, name: &ItemName) -> Result<ItemDetail, BoardApiError> {
        let mut state = self.state();
        state.called("detail")?;
        let now = state.clock.now();
        let item = state
            .items
            .iter()
            .chain(&state.removed)
            .find(|item| &item.card.name == name)
            .ok_or(BoardApiError::NotFound)?;
        let own = item.brief.repo.clone().or_else(|| {
            let work = item.card.verifies.as_ref()?;
            let work = state.items.iter().find(|one| one.card.name == *work)?;
            work.brief.repo.clone()
        });
        let repos = own
            .into_iter()
            .chain(item.brief.reads.iter().cloned())
            .map(|repo| RepoWanted {
                asked_at: state.asked.get(&repo).copied(),
                repo,
            })
            .collect();
        let sessions = state
            .usage
            .iter()
            .filter(|(reported, _, _)| reported == name)
            .map(|(reported, plume, run)| plumage_client_domain::RunCost {
                item: Some(reported.clone()),
                work: None,
                plume: plume.clone(),
                harness: run.harness.clone(),
                model: run.model.clone(),
                started_at: run.started_at,
                tokens: run.tokens,
                cost: plumage_kernel::SessionCost::NotReported,
            })
            .collect();
        let answered_by = item
            .questions
            .iter()
            .filter_map(|question| question.given(&[]))
            .map(|given| (given.question, given.giver))
            .collect();
        Ok(ItemDetail {
            sessions,
            answered_by,
            cost: state.item_costs.get(name).copied().unwrap_or_default(),
            now,
            card: state.as_seen(&item.card),
            repos,
            ..item.clone()
        })
    }

    fn add_now(&self, draft: &Draft) -> Result<Card, BoardApiError> {
        let mut state = self.state();
        state.called("add")?;
        state.insert(draft, false)
    }

    fn suggest_now(&self, draft: &Draft) -> Result<Card, BoardApiError> {
        let mut state = self.state();
        state.called("suggest")?;
        state.insert(draft, true)
    }

    fn split_now(
        &self,
        name: &ItemName,
        plume: &PlumeName,
        splitting: &Splitting,
    ) -> Result<SplitMade, BoardApiError> {
        let mut state = self.state();
        state.called("split")?;
        state.check_hold(name, plume)?;
        if splitting.parts.is_empty() {
            return Err(BoardApiError::SplitRefused(
                "a split makes at least one item".to_owned(),
            ));
        }
        let mut named = BTreeSet::new();
        for part in &splitting.parts {
            if part.verifies.is_some() {
                return Err(BoardApiError::SplitRefused(format!(
                    "{} is not work; a split makes work items",
                    part.name
                )));
            }
            if part.brief.outcome.is_none() {
                return Err(BoardApiError::SplitRefused(format!(
                    "{} needs an outcome",
                    part.name
                )));
            }
            if !named.insert(&part.name)
                || state.items.iter().any(|item| item.card.name == part.name)
            {
                return Err(BoardApiError::AlreadyExists);
            }
        }
        let mut parts = Vec::with_capacity(splitting.parts.len());
        for part in &splitting.parts {
            let mut part = part.clone();
            part.links.parent = Some(name.clone());
            parts.push(state.insert(&part, false)?);
        }
        let now = state.clock.now();
        let parent = state
            .items
            .iter_mut()
            .find(|item| &item.card.name == name)
            .ok_or(BoardApiError::NotFound)?;
        parent.progress.push(ProgressEntry {
            plume: plume.clone(),
            at: now,
            done: splitting.note.done.clone(),
            learned: splitting.note.learned.clone(),
            left: splitting.note.left.clone(),
            branch: splitting.note.branch.clone(),
            commit: splitting.note.commit.clone(),
        });
        parent.card.state = CardState::Open;
        Ok(SplitMade {
            parent: parent.card.clone(),
            parts,
        })
    }

    fn unheld(state: &State, name: &ItemName) -> Result<(), BoardApiError> {
        let item = state
            .items
            .iter()
            .find(|item| &item.card.name == name)
            .ok_or(BoardApiError::NotFound)?;
        match state.as_seen(&item.card).state {
            CardState::Open => Ok(()),
            CardState::Waiting(question) => Err(BoardApiError::AwaitsAnswer {
                question: question.id.clone(),
            }),
            CardState::Claimed { plume, .. } => Err(BoardApiError::ClaimedByOther { by: plume }),
            CardState::Done { .. } => Err(BoardApiError::ItemDone),
        }
    }

    fn holder_gives_checks(
        state: &State,
        name: &ItemName,
        by: &PlumeName,
        changes: &ItemChanges,
    ) -> bool {
        let Some(item) = state.items.iter().find(|item| &item.card.name == name) else {
            return false;
        };
        let held = matches!(&state.as_seen(&item.card).state, CardState::Claimed { plume, .. } if plume == by);
        let only_checks = ItemChanges {
            checks: changes.checks.clone(),
            ..ItemChanges::default()
        } == *changes;
        held && only_checks
            && changes.checks.as_ref().is_some_and(|checks| {
                checks.len() > item.brief.checks.len() && checks.starts_with(&item.brief.checks)
            })
    }

    fn withdraw_now(
        &self,
        name: &ItemName,
        by: &PlumeName,
        reason: &Remark,
    ) -> Result<Card, BoardApiError> {
        let mut state = self.state();
        state.called("withdraw")?;
        let merging = state.items.iter().any(|item| {
            &item.card.name == name
                && matches!(item.card.state, CardState::Done { .. })
                && (item.card.merge_wait.is_some() || item.card.withdrawn.is_some())
        });
        if !merging {
            Self::unheld(&state, name)?;
        }
        let now = state.clock.now();
        let card = state
            .items
            .iter_mut()
            .map(|item| &mut item.card)
            .find(|card| &card.name == name)
            .ok_or(BoardApiError::NotFound)?;
        if !merging {
            card.state = CardState::Open;
        }
        card.merge_wait = None;
        card.withdrawn.get_or_insert_with(|| Withdrawal {
            by: by.clone(),
            at: now,
            reason: reason.clone(),
        });
        Ok(card.clone())
    }

    fn can_need(
        state: &State,
        name: &ItemName,
        changes: &ItemChanges,
    ) -> Result<(), BoardApiError> {
        for need in changes.needs.iter().flatten() {
            if need == name {
                return Err(BoardApiError::NeedsItself);
            }
            if !state.items.iter().any(|item| &item.card.name == need) {
                return Err(BoardApiError::UnknownLinkedItem(need.clone()));
            }
        }
        Ok(())
    }

    fn moved_with_its_family(
        state: &mut State,
        name: &ItemName,
        by: &PlumeName,
        project: &plumage_kernel::ProjectId,
    ) -> Result<Edited, BoardApiError> {
        state.called("edit")?;
        let now = state.clock.now();
        let bonds: Vec<(ItemName, ItemName)> = state
            .items
            .iter()
            .flat_map(|item| {
                let origins = [&item.card.verifies, &item.links.reworks, &item.links.parent];
                let origins = origins.into_iter().flatten().cloned();
                origins.map(|origin| (item.card.name.clone(), origin))
            })
            .collect();
        let mut family = vec![name.clone()];
        let mut seen = 0;
        while let Some(next) = family.get(seen).cloned() {
            for (one, other) in &bonds {
                for (near, far) in [(one, other), (other, one)] {
                    if *near == next && !family.contains(far) {
                        family.push(far.clone());
                    }
                }
            }
            seen += 1;
        }
        let mut made = None;
        for item in &mut state.items {
            if !family.contains(&item.card.name) || item.links.project.as_ref() == Some(project) {
                continue;
            }
            let was = item.links.project.replace(project.clone());
            item.card.project = Some(project.clone());
            let edit = ItemEdit {
                by: by.clone(),
                at: now,
                changes: vec![FieldChange {
                    field: ItemField::Project,
                    was: was.iter().map(ToString::to_string).collect(),
                }],
            };
            item.edits.push(edit.clone());
            if item.card.name == *name {
                made = Some(edit);
            }
        }
        let moved = state.items.iter().find(|item| item.card.name == *name);
        moved
            .map(|item| Edited {
                card: item.card.clone(),
                edit: made,
            })
            .ok_or(BoardApiError::NotFound)
    }

    fn edit_now(
        &self,
        name: &ItemName,
        by: &PlumeName,
        changes: &ItemChanges,
    ) -> Result<Edited, BoardApiError> {
        let mut state = self.state();
        state.called("edit")?;
        let gives_back = match Self::unheld(&state, name) {
            Ok(()) => false,
            Err(BoardApiError::ClaimedByOther { .. }) if changes.give_back => true,
            Err(_) if Self::holder_gives_checks(&state, name, by, changes) => false,
            Err(refusal) => return Err(refusal),
        };
        Self::can_need(&state, name, changes)?;
        let now = state.clock.now();
        let item = state
            .items
            .iter_mut()
            .find(|item| &item.card.name == name)
            .ok_or(BoardApiError::NotFound)?;
        if let Some(withdrawal) = &item.card.withdrawn {
            return Err(BoardApiError::Withdrawn {
                by: withdrawal.by.clone(),
            });
        }
        let mut edited = Vec::new();
        let mut note = |field, was: Vec<String>, now: Vec<String>| {
            if was != now {
                edited.push(FieldChange { field, was });
            }
        };
        if let Some(outcome) = &changes.outcome {
            let was = item.brief.outcome.replace(outcome.clone());
            note(
                ItemField::Outcome,
                was.iter().map(ToString::to_string).collect(),
                vec![outcome.to_string()],
            );
        }
        if let Some(checks) = &changes.checks {
            let was = std::mem::replace(&mut item.brief.checks, checks.clone());
            note(ItemField::Checks, texts(&was), texts(checks));
        }
        if let Some(needs) = &changes.needs {
            let was = std::mem::replace(&mut item.links.needs, needs.clone());
            item.card.needs.clone_from(needs);
            note(ItemField::Needs, texts(&was), texts(needs));
        }
        if let Some(paths) = &changes.paths {
            let was = std::mem::replace(&mut item.brief.paths, paths.clone());
            note(ItemField::Paths, texts(&was), texts(paths));
        }
        if let Some(lines) = &changes.out_of_scope {
            let was = std::mem::replace(&mut item.brief.out_of_scope, lines.clone());
            note(ItemField::OutOfScope, texts(&was), texts(lines));
        }
        if let Some(priority) = changes.priority {
            item.card.priority = priority;
        }
        if let Some(tags) = &changes.tags {
            let was = std::mem::replace(&mut item.card.tags, tags.clone());
            note(ItemField::Tags, texts(&was), texts(tags));
        }
        if let Some(reads) = &changes.reads {
            let was = std::mem::replace(&mut item.brief.reads, reads.clone());
            note(ItemField::Reads, texts(&was), texts(reads));
        }
        if let Some(repo) = &changes.repo {
            let was = item.brief.repo.replace(repo.clone());
            note(
                ItemField::Repo,
                was.iter().map(ToString::to_string).collect(),
                vec![repo.to_string()],
            );
        }
        if let Some(project) = &changes.project {
            let was = item.links.project.replace(project.clone());
            item.card.project = Some(project.clone());
            note(
                ItemField::Project,
                was.iter().map(ToString::to_string).collect(),
                vec![project.to_string()],
            );
        }
        edited.extend(change_rank(&mut item.card, changes));
        if gives_back && !edited.is_empty() {
            item.card.state = CardState::Open;
        }
        let edit = (!edited.is_empty()).then(|| ItemEdit {
            by: by.clone(),
            at: now,
            changes: edited,
        });
        item.edits.extend(edit.clone());
        Ok(Edited {
            card: item.card.clone(),
            edit,
        })
    }

    fn delete_now(&self, names: &[ItemName]) -> Result<(), BoardApiError> {
        let mut state = self.state();
        state.called("delete")?;
        for name in names {
            let item = state
                .items
                .iter()
                .find(|item| &item.card.name == name)
                .ok_or(BoardApiError::NotFound)?;
            let kept = item.card.withdrawn.is_none();
            if kept && (item.card.claimed_before || item.card.state != CardState::Open) {
                return Err(BoardApiError::HasHistory { item: name.clone() });
            }
            let by: Vec<ItemName> = state
                .items
                .iter()
                .filter(|other| {
                    other.links.needs.contains(name) && !names.contains(&other.card.name)
                })
                .map(|other| other.card.name.clone())
                .collect();
            if !by.is_empty() {
                return Err(BoardApiError::NeededBy {
                    item: name.clone(),
                    by,
                });
            }
        }
        let (gone, kept): (Vec<ItemDetail>, Vec<ItemDetail>) = std::mem::take(&mut state.items)
            .into_iter()
            .partition(|item| names.contains(&item.card.name));
        state.items = kept;
        state.removed.extend(gone.into_iter().filter(|item| {
            item.card.withdrawn.is_some()
                && (item.card.claimed_before || item.card.state != CardState::Open)
        }));
        Ok(())
    }

    fn change(
        &self,
        call: &'static str,
        name: &ItemName,
        check: impl FnOnce(&State) -> Result<(), BoardApiError>,
        to: impl FnOnce(UnixMillis, &CardState) -> CardState,
    ) -> Result<Card, BoardApiError> {
        let mut state = self.state();
        state.called(call)?;
        check(&state)?;
        let now = state.clock.now();
        let card = state
            .items
            .iter_mut()
            .map(|item| &mut item.card)
            .find(|card| &card.name == name)
            .ok_or(BoardApiError::NotFound)?;
        card.state = to(now, &card.state);
        card.claimed_before |= matches!(card.state, CardState::Claimed { .. });
        Ok(card.clone())
    }

    fn record(
        &self,
        call: &'static str,
        name: &ItemName,
        plume: &PlumeName,
        apply: impl FnOnce(&mut ItemDetail, UnixMillis),
    ) -> Result<(), BoardApiError> {
        let mut state = self.state();
        state.called(call)?;
        state.check_hold(name, plume)?;
        let now = state.clock.now();
        let item = state
            .items
            .iter_mut()
            .find(|item| &item.card.name == name)
            .ok_or(BoardApiError::NotFound)?;
        apply(item, now);
        Ok(())
    }

    fn claim_now(&self, name: &ItemName, plume: &PlumeName) -> Result<Card, BoardApiError> {
        let free = |state: &State| {
            let mut items = state.items.iter();
            let item = items.find(|item| &item.card.name == name);
            if let Some(question) = item.and_then(|item| item.card.question()) {
                return Err(BoardApiError::AwaitsAnswer {
                    question: question.id.clone(),
                });
            }
            if let Some(withdrawal) = item.and_then(|item| item.card.withdrawn.as_ref()) {
                return Err(BoardApiError::Withdrawn {
                    by: withdrawal.by.clone(),
                });
            }
            if let Some(card) = item.map(|item| &item.card)
                && let Some(suspension) = &card.suspended
                && card.state == CardState::Open
            {
                return Err(BoardApiError::Suspended {
                    by: suspension.by.clone(),
                });
            }
            match state.check_hold(name, plume) {
                Ok(()) | Err(BoardApiError::LeaseExpired | BoardApiError::NotClaimed) => Ok(()),
                Err(error) => Err(error),
            }
        };
        self.change("claim", name, free, |now, state| claimed(plume, now, state))
    }

    fn assign_item_now(&self, assignee: &Assignee) -> Result<Option<Assigned>, BoardApiError> {
        let mut state = self.state();
        state.called("assign_item")?;
        let now = state.clock.now();
        for repo in &assignee.repos {
            state.asked.insert(repo.clone(), now);
        }
        state.plumes.insert(
            assignee.plume.clone(),
            PlumePresence {
                plume: assignee.plume.clone(),
                role: PlumeRole::Builder,
                repos: assignee.repos.iter().cloned().collect(),
                tags: assignee.tags.iter().cloned().collect(),
                asked_at: now,
                craft: assignee.craft.clone(),
            },
        );
        let plume = &assignee.plume;
        let seen: Vec<Card> = state
            .items
            .iter()
            .map(|item| state.as_seen(&item.card))
            .collect();
        if let Some(held) = seen.iter().find(|card| {
            matches!(
                &card.state,
                CardState::Claimed { plume: by, paused, .. }
                    if by == plume && !paused.is_some_and(|pausing| pausing.for_checks)
            )
        }) {
            let issues = state.issues.get(&held.name).cloned().unwrap_or_default();
            return Ok(Some(Assigned {
                card: held.clone(),
                issues,
            }));
        }
        let given_up = state.given_up.clone();
        let taken = state
            .items
            .iter_mut()
            .zip(seen)
            .find(|(item, seen)| {
                seen.state == CardState::Open
                    && seen.withdrawn.is_none()
                    && seen.suspended.is_none()
                    && item
                        .brief
                        .repo
                        .as_ref()
                        .is_some_and(|repo| assignee.repos.contains(repo))
                    && item
                        .brief
                        .reads
                        .iter()
                        .all(|read| assignee.repos.contains(read))
                    && !given_up.contains(&(seen.name.clone(), plume.clone()))
            })
            .map(|(item, _)| {
                item.card.state = claimed(plume, now, &item.card.state);
                if let CardState::Claimed { craft, .. } = &mut item.card.state {
                    craft.clone_from(&assignee.craft);
                }
                item.card.claimed_before = true;
                item.card.clone()
            });
        Ok(taken.map(|card| Assigned {
            issues: state.issues.get(&card.name).cloned().unwrap_or_default(),
            card,
        }))
    }

    fn act_now(
        &self,
        name: &ItemName,
        plume: &PlumeName,
        action: ClaimAction,
    ) -> Result<Card, BoardApiError> {
        let call = match action {
            ClaimAction::Renew => "renew",
            ClaimAction::Pause => "pause",
            ClaimAction::AwaitChecks => "await_checks",
            ClaimAction::Release(_) => "release",
        };
        let held = |state: &State| state.check_hold(name, plume);
        let card = self.change(call, name, held, |now, state| match action {
            ClaimAction::Renew => claimed(plume, now, state),
            ClaimAction::Pause => paused(now, state, false),
            ClaimAction::AwaitChecks => paused(now, state, true),
            ClaimAction::Release(_) => CardState::Open,
        })?;
        if matches!(action, ClaimAction::Release(reason) if reason.is_giving_up() || reason.is_holding_back())
        {
            self.state().given_up.push((name.clone(), plume.clone()));
        }
        Ok(card)
    }
}

fn reported(item: &ItemDetail, passed: bool) -> CheckReport {
    CheckReport {
        passed,
        failed_tries: match item.card.state {
            CardState::Claimed { failed_tries, .. } => failed_tries,
            CardState::Open | CardState::Waiting(_) | CardState::Done { .. } => 0,
        },
        verification: passed.then(|| ItemName::for_verification(&item.card.name, 1)),
    }
}

pub const MOST_VERIFICATIONS: usize = 3;
pub const MOST_REWORKS_TO_LAND: u32 = 2;

impl FakeBoardApi {
    fn verify_again_now(
        &self,
        work: &ItemName,
        commit: &CommitId,
        by: &PlumeName,
    ) -> Result<ItemName, BoardApiError> {
        let mut state = self.state();
        state.called("verify_again")?;
        let verified = state
            .items
            .iter()
            .find(|item| &item.card.name == work)
            .cloned()
            .ok_or(BoardApiError::NotFound)?;
        let verifications: Vec<&ItemDetail> = state
            .items
            .iter()
            .filter(|item| item.card.verifies.as_ref() == Some(work))
            .collect();
        if let Some(before) = verifications
            .iter()
            .find(|item| item.brief.base_commit.as_ref() == Some(commit))
        {
            return Ok(before.card.name.clone());
        }
        let passed = verifications.iter().any(|item| {
            matches!(
                item.card.state,
                CardState::Done {
                    verdict: Some(Verdict::Pass),
                    ..
                }
            )
        });
        let settled = verifications
            .iter()
            .all(|item| matches!(item.card.state, CardState::Done { .. }));
        if !passed || !settled {
            return Err(BoardApiError::NotVerified);
        }
        if verifications.len() >= MOST_VERIFICATIONS {
            return Err(BoardApiError::VerifiedTooOften);
        }
        let name = (1..=u32::try_from(MOST_VERIFICATIONS).unwrap_or(u32::MAX))
            .map(|number| ItemName::for_verification(work, number))
            .find(|name| state.items.iter().all(|item| &item.card.name != name))
            .ok_or(BoardApiError::Contended)?;
        let draft = Draft {
            name: name.clone(),
            title: verified.card.title.clone(),
            verifies: Some(work.clone()),
            level: verified.card.level,
            tags: verified.card.tags.clone(),
            brief: plumage_client_domain::Brief {
                repo: verified.brief.repo.clone(),
                base_commit: Some(commit.clone()),
                ..plumage_client_domain::Brief::default()
            },
            links: plumage_client_domain::Links::default(),
        };
        state.insert(&draft, false)?;
        let now = state.clock.now();
        let done = Prose::verification_opened_again(VerifyAgainReason::DiffChanged, commit);
        if let Some(item) = state.items.iter_mut().find(|item| item.card.name == name) {
            item.progress.push(note(by, now, done));
        }
        Ok(name)
    }

    fn open_rework_now(
        &self,
        work: &ItemName,
        commit: &CommitId,
        reason: ReworkReason,
        why: &Prose,
        by: &PlumeName,
    ) -> Result<ItemName, BoardApiError> {
        let mut state = self.state();
        state.called("open_rework")?;
        let verified = state
            .items
            .iter()
            .find(|item| &item.card.name == work)
            .cloned()
            .ok_or(BoardApiError::NotFound)?;
        let opened = Prose::rework_opened(reason);
        if let Some(before) = state.items.iter().find(|item| {
            item.links.reworks.as_ref() == Some(work)
                && item
                    .progress
                    .iter()
                    .any(|entry| entry.done == opened && entry.commit.as_ref() == Some(commit))
        }) {
            return Ok(before.card.name.clone());
        }
        let settled = matches!(verified.card.state, CardState::Done { .. })
            && state
                .items
                .iter()
                .all(|item| item.links.reworks.as_ref() != Some(work));
        if !settled {
            return Err(BoardApiError::NotVerified);
        }
        let mut root = verified.clone();
        let mut depth = 0;
        while let Some(earlier) = root.links.reworks.clone() {
            root = state
                .items
                .iter()
                .find(|item| item.card.name == earlier)
                .cloned()
                .ok_or(BoardApiError::NotFound)?;
            depth += 1;
        }
        if depth >= MOST_REWORKS_TO_LAND {
            return Err(BoardApiError::VerifiedTooOften);
        }
        let name = ItemName::for_rework(&root.card.name, depth + 1);
        let draft = Draft {
            name: name.clone(),
            title: verified.card.title.clone(),
            verifies: None,
            level: verified.card.level,
            tags: verified.card.tags.clone(),
            brief: plumage_client_domain::Brief {
                base_commit: Some(commit.clone()),
                ..verified.brief.clone()
            },
            links: plumage_client_domain::Links {
                reworks: Some(work.clone()),
                ..plumage_client_domain::Links::default()
            },
        };
        state.insert(&draft, false)?;
        let now = state.clock.now();
        if let Some(item) = state.items.iter_mut().find(|item| item.card.name == name) {
            item.progress.push(ProgressEntry {
                learned: Some(why.clone()),
                commit: Some(commit.clone()),
                ..note(by, now, opened)
            });
        }
        Ok(name)
    }

    fn report_checks_now(
        &self,
        name: &ItemName,
        plume: &PlumeName,
        commit: Option<&CommitId>,
        runs: &[CheckRun],
        merged_commit: Option<&CommitId>,
    ) -> Result<CheckReport, BoardApiError> {
        let mut state = self.state();
        state.called("report_checks")?;
        let held = state.check_hold(name, plume);
        let is_own = state.submitters.get(name).is_none_or(|by| by == plume);
        let now = state.clock.now();
        let mut items = state.items.iter_mut();
        let item = items
            .find(|item| &item.card.name == name)
            .ok_or(BoardApiError::NotFound)?;
        let own = item.result.as_ref().filter(|_| is_own);
        if let (CardState::Done { plume: by, .. }, Some(result)) = (&item.card.state, own)
            && by == plume
            && result.checked.is_some()
            && result.final_commit.as_ref() == commit
        {
            return Ok(reported(item, true));
        }
        held?;
        let result = own.ok_or(BoardApiError::NotSubmitted)?;
        if result.final_commit.as_ref() != commit {
            return Err(BoardApiError::OtherCommit);
        }
        if let Some(checked) = &result.checked {
            return Ok(reported(item, checked.runs.iter().all(|run| run.passed)));
        }
        let mut named: Vec<&str> = item.brief.checks.iter().map(CheckCommand::as_str).collect();
        let mut ran: Vec<&str> = runs.iter().map(|run| run.command.as_str()).collect();
        named.sort_unstable();
        ran.sort_unstable();
        if named != ran {
            return Err(BoardApiError::ChecksDiffer);
        }
        let passed = runs.iter().all(|run| run.passed);
        if let Some(result) = &mut item.result {
            result.checked = Some(Checked {
                at: now,
                runs: runs.to_vec(),
            });
        }
        match &mut item.card.state {
            CardState::Claimed { failed_tries, .. } if !passed => *failed_tries += 1,
            CardState::Claimed { .. }
            | CardState::Open
            | CardState::Waiting(_)
            | CardState::Done { .. } => {
                item.card.state = done(&item.card.state.clone(), plume, now, None);
            }
        }
        let report = reported(item, passed);
        if passed && let Some(merged) = merged_commit {
            state.merged_commits.insert(name.clone(), merged.clone());
        }
        state.reports += 1;
        if state.lost_replies > 0 {
            state.lost_replies -= 1;
            return Err(BoardApiError::Unreachable(Fault::new(InjectedFault)));
        }
        Ok(report)
    }
}

fn note(by: &PlumeName, at: UnixMillis, done: Prose) -> ProgressEntry {
    ProgressEntry {
        plume: by.clone(),
        at,
        done,
        learned: None,
        left: None,
        branch: None,
        commit: None,
    }
}

fn settled(settled: Settled) -> BoardApiError {
    match settled {
        Settled::Answered { by } => BoardApiError::AlreadyAnswered { by },
        Settled::Withdrawn { by } => BoardApiError::QuestionWithdrawn { by },
    }
}

fn keep(questions: &mut Vec<Question>, question: &Question) {
    questions.retain(|known| known.id != question.id);
    questions.push(question.clone());
}

impl FakeBoardApi {
    fn ask_now(
        &self,
        name: &ItemName,
        plume: &PlumeName,
        asking: &Asking,
    ) -> Result<Question, BoardApiError> {
        let mut state = self.state();
        state.called("ask")?;
        let held = state.check_hold(name, plume);
        let now = state.clock.now();
        let mut items = state.items.iter_mut();
        let item = items
            .find(|item| &item.card.name == name)
            .ok_or(BoardApiError::NotFound)?;
        let explained = asking.explains.as_ref();
        if let Some(known) = explained.and_then(|id| item.questions.iter().find(|q| &q.id == id)) {
            known.still_open().map_err(settled)?;
        }
        if let Err(refusal) = held {
            let last = item.questions.last();
            return last
                .filter(|known| known.was_put_by(plume, &asking.statement))
                .cloned()
                .ok_or(refusal);
        }
        let question = match item.card.to_explain.take() {
            Some(open) => open.followed_by(plume, now, Step::Stated(asking.statement.clone())),
            None => Question {
                id: QuestionId::of(
                    name,
                    u32::try_from(item.questions.len()).unwrap_or(u32::MAX - 1) + 1,
                ),
                item: name.clone(),
                opening: Opening {
                    by: plume.clone(),
                    at: now,
                    statement: asking.statement.clone(),
                },
                later: Vec::new(),
            },
        };
        item.progress.push(ProgressEntry {
            learned: Some(asking.statement.facts.clone()),
            branch: asking.branch.clone(),
            commit: asking.commit.clone(),
            ..note(
                plume,
                now,
                Prose::asked(&question.id, &asking.statement.question),
            )
        });
        keep(&mut item.questions, &question);
        item.card.state = CardState::Waiting(Box::new(question.clone()));
        if state.lost_questions > 0 {
            state.lost_questions -= 1;
            return Err(BoardApiError::Unreachable(Fault::new(InjectedFault)));
        }
        Ok(question)
    }

    fn nothing_to_explain(&self, name: &ItemName) -> Result<(), BoardApiError> {
        let state = self.state();
        let item = state.items.iter().find(|item| &item.card.name == name);
        match item.and_then(|item| item.card.to_explain.as_ref()) {
            None => Ok(()),
            Some(question) => Err(BoardApiError::QuestionOpen {
                question: question.id.clone(),
            }),
        }
    }

    fn turn_now(
        &self,
        call: &'static str,
        id: &QuestionId,
        by: &PlumeName,
        step: &Step,
    ) -> Result<Question, BoardApiError> {
        let mut state = self.state();
        state.called(call)?;
        let now = state.clock.now();
        let items = &mut state.items;
        let item = items
            .iter_mut()
            .find(|item| item.questions.iter().any(|known| &known.id == id))
            .ok_or(BoardApiError::QuestionNotFound)?;
        let known = item.questions.iter().find(|known| &known.id == id);
        let question = known.ok_or(BoardApiError::QuestionNotFound)?.clone();
        question.still_open().map_err(settled)?;
        let question = match (question.stage(), step) {
            (Stage::AwaitsPlume { wanted_by: by }, Step::MoreWanted(_)) => {
                return Err(BoardApiError::ContextAlreadyWanted { by });
            }
            _ => question.followed_by(by, now, step.clone()),
        };
        let asked = &question.statement().question;
        let said = match step {
            Step::Stated(_) => Prose::explained(id, asked),
            Step::MoreWanted(missing) => Prose::more_wanted(id, missing.as_ref()),
            Step::Answered(answer) => Prose::answered(id, asked, answer),
            Step::Withdrawn(reason) => Prose::withdrawn(id, reason),
        };
        item.progress.push(note(by, now, said));
        if matches!(item.card.state, CardState::Waiting(_)) {
            item.card.state = CardState::Open;
        }
        item.card.to_explain = match question.stage() {
            Stage::AwaitsPlume { .. } => Some(Box::new(question.clone())),
            Stage::AwaitsPerson | Stage::Settled(_) => None,
        };
        keep(&mut item.questions, &question);
        Ok(question)
    }

    fn questions_now(&self) -> Result<Questions, BoardApiError> {
        let mut state = self.state();
        state.called("questions")?;
        let asked = state.items.iter().flat_map(|item| {
            item.questions.iter().map(|question| AskedQuestion {
                question: question.clone(),
                title: item.card.title.clone(),
                outcome: item.brief.outcome.clone(),
                explainer: item.card.holder().cloned(),
                answered_by: question.given(&[]).map(|given| given.giver),
            })
        });
        Ok(Questions {
            now: state.clock.now(),
            asked: asked.collect(),
        })
    }

    fn offer_again_now(&self, plume: &PlumeName) -> Result<Vec<ItemName>, BoardApiError> {
        let mut state = self.state();
        state.called("offer_again")?;
        let mut offered = Vec::new();
        for item in &mut state.items {
            let before = item.card.given_up.len() + item.card.held_back.len();
            item.card.given_up.retain(|gave_up| &gave_up.plume != plume);
            item.card.held_back.retain(|held| &held.plume != plume);
            if item.card.given_up.len() + item.card.held_back.len() != before {
                offered.push(item.card.name.clone());
            }
        }
        offered.sort();
        Ok(offered)
    }

    fn plumes_now(&self) -> Result<Vec<PlumePresence>, BoardApiError> {
        let mut state = self.state();
        state.called("plumes")?;
        if state.plumes_lost {
            return Err(BoardApiError::Unreachable(Fault::new(InjectedFault)));
        }
        Ok(state.plumes.values().cloned().collect())
    }
}

#[derive(Debug)]
pub struct FakeChanges(FakeBoardApi);

impl FakeBoardApi {
    pub fn announce_change(&self) {
        self.state().heard.push_back(Ok(()));
    }

    pub fn announce_lost_connection(&self) {
        self.state()
            .heard
            .push_back(Err(BoardApiError::Unreachable(Fault::new(InjectedFault))));
    }
}

impl BoardChanges for FakeChanges {
    async fn next(&mut self) -> Result<(), BoardApiError> {
        let heard = self.0.state().heard.pop_front();
        match heard {
            Some(heard) => heard,
            None => std::future::pending().await,
        }
    }
}

impl BoardApi for FakeBoardApi {
    type Changes = FakeChanges;

    fn watch(&self) -> FakeChanges {
        FakeChanges(self.clone())
    }

    async fn snapshot(&self) -> Result<Snapshot, BoardApiError> {
        self.answering().await;
        self.snapshot_now()
    }

    async fn detail(&self, name: &ItemName) -> Result<ItemDetail, BoardApiError> {
        self.answering().await;
        self.detail_now(name)
    }

    async fn signed_design(&self, wait: &DesignWait) -> Result<Option<KeptDesign>, BoardApiError> {
        self.answering().await;
        let mut state = self.state();
        state.calls.push("signed_design");
        if let Some(error) = state.design_failure.take() {
            return Err(error);
        }
        Ok(state.signed_designs.get(wait).cloned())
    }

    async fn unsigned_design(
        &self,
        wait: &DesignWait,
    ) -> Result<Option<DesignVersion>, BoardApiError> {
        self.answering().await;
        let mut state = self.state();
        state.calls.push("unsigned_design");
        if let Some(error) = state.unsigned_design_failure.take() {
            return Err(error);
        }
        Ok(state.unsigned_designs.get(wait).cloned())
    }

    async fn add(&self, draft: &Draft) -> Result<Card, BoardApiError> {
        self.answering().await;
        self.add_now(draft)
    }

    async fn suggest(&self, draft: &Draft) -> Result<Card, BoardApiError> {
        self.answering().await;
        self.suggest_now(draft)
    }

    async fn split(
        &self,
        name: &ItemName,
        plume: &PlumeName,
        splitting: &Splitting,
    ) -> Result<SplitMade, BoardApiError> {
        self.answering().await;
        self.split_now(name, plume, splitting)
    }

    async fn claim(&self, name: &ItemName, plume: &PlumeName) -> Result<Card, BoardApiError> {
        self.answering().await;
        self.claim_now(name, plume)
    }

    async fn assign_item(&self, assignee: &Assignee) -> Result<Option<Assigned>, BoardApiError> {
        self.answering().await;
        self.assign_item_now(assignee)
    }

    async fn act(
        &self,
        name: &ItemName,
        plume: &PlumeName,
        action: ClaimAction,
    ) -> Result<Card, BoardApiError> {
        self.answering().await;
        self.act_now(name, plume, action)
    }

    async fn save_progress(
        &self,
        name: &ItemName,
        plume: &PlumeName,
        note: &ProgressNote,
    ) -> Result<(), BoardApiError> {
        self.answering().await;
        self.record("save_progress", name, plume, |item, now| {
            item.progress.push(ProgressEntry {
                plume: plume.clone(),
                at: now,
                done: note.done.clone(),
                learned: note.learned.clone(),
                left: note.left.clone(),
                branch: note.branch.clone(),
                commit: note.commit.clone(),
            });
        })
    }

    async fn report_status(
        &self,
        name: &ItemName,
        plume: &PlumeName,
        said: &StatusSaid,
    ) -> Result<(), BoardApiError> {
        self.answering().await;
        self.record("report_status", name, plume, |_item, _now| {})?;
        self.state().statuses.insert(name.clone(), said.clone());
        Ok(())
    }

    async fn submit(
        &self,
        name: &ItemName,
        plume: &PlumeName,
        submission: &Submission,
    ) -> Result<(), BoardApiError> {
        self.answering().await;
        self.nothing_to_explain(name)?;
        let submitted = self.record("submit", name, plume, |item, _now| {
            item.result = Some(WorkResult {
                summary: submission.summary.clone(),
                final_commit: submission.final_commit.clone(),
                checked: None,
            });
        });
        if submitted.is_ok() {
            let mut state = self.state();
            state.submissions += 1;
            state.submitters.insert(name.clone(), plume.clone());
        }
        submitted
    }

    async fn judge(
        &self,
        name: &ItemName,
        plume: &PlumeName,
        judgement: &Judgement,
    ) -> Result<Option<ItemName>, BoardApiError> {
        self.answering().await;
        self.nothing_to_explain(name)?;
        self.record("judge", name, plume, |item, now| {
            item.card.state = done(
                &item.card.state.clone(),
                plume,
                now,
                Some(judgement.verdict),
            );
            item.result = Some(WorkResult {
                summary: judgement.reasons.clone(),
                final_commit: judgement.commit.clone(),
                checked: None,
            });
        })?;
        Ok(match judgement.verdict {
            Verdict::Pass => None,
            Verdict::Fail => Some(ItemName::for_rework(name, 1)),
        })
    }

    async fn verify_again(
        &self,
        work: &ItemName,
        commit: &CommitId,
        reason: VerifyAgainReason,
        by: &PlumeName,
    ) -> Result<ItemName, BoardApiError> {
        self.answering().await;
        match reason {
            VerifyAgainReason::DiffChanged => self.verify_again_now(work, commit, by),
        }
    }

    async fn open_rework(
        &self,
        work: &ItemName,
        commit: &CommitId,
        reason: ReworkReason,
        why: &Prose,
        by: &PlumeName,
    ) -> Result<ItemName, BoardApiError> {
        self.answering().await;
        self.open_rework_now(work, commit, reason, why, by)
    }

    async fn report_merge(
        &self,
        work: &ItemName,
        wait: Option<&MergeWait>,
        pictures: &[Line],
    ) -> Result<(), BoardApiError> {
        self.answering().await;
        let mut state = self.state();
        state.called("report_merge")?;
        if wait.is_none() && !pictures.is_empty() {
            state
                .landed
                .entry(work.clone())
                .or_insert_with(|| pictures.to_vec());
        }
        if wait.is_some()
            && let Some(at) = state
                .removed
                .iter()
                .position(|item| &item.card.name == work)
        {
            let item = state.removed.remove(at);
            state.items.push(item);
        }
        let item = state
            .items
            .iter_mut()
            .find(|item| &item.card.name == work)
            .ok_or(BoardApiError::NotFound)?;
        if wait.is_some() && !matches!(item.card.state, CardState::Done { .. }) {
            return Err(BoardApiError::NotVerified);
        }
        if wait.is_some() {
            item.card.withdrawn = None;
        }
        item.card.merge_wait = wait.cloned();
        Ok(())
    }

    async fn report_checks(
        &self,
        name: &ItemName,
        plume: &PlumeName,
        commit: Option<&CommitId>,
        runs: &[CheckRun],
        merged_commit: Option<&CommitId>,
    ) -> Result<CheckReport, BoardApiError> {
        self.answering().await;
        self.report_checks_now(name, plume, commit, runs, merged_commit)
    }

    async fn ask(
        &self,
        name: &ItemName,
        plume: &PlumeName,
        asking: &Asking,
    ) -> Result<Question, BoardApiError> {
        self.answering().await;
        self.ask_now(name, plume, asking)
    }

    async fn answer(
        &self,
        id: &QuestionId,
        by: &PlumeName,
        answer: &AnswerText,
    ) -> Result<Question, BoardApiError> {
        self.answering().await;
        self.turn_now("answer", id, by, &Step::Answered(answer.clone()))
    }

    async fn request_context(
        &self,
        id: &QuestionId,
        by: &PlumeName,
        missing: Option<&Remark>,
    ) -> Result<Question, BoardApiError> {
        self.answering().await;
        let step = Step::MoreWanted(missing.cloned());
        self.turn_now("request_context", id, by, &step)
    }

    async fn withdraw_question(
        &self,
        id: &QuestionId,
        plume: &PlumeName,
        reason: &Remark,
    ) -> Result<Question, BoardApiError> {
        self.answering().await;
        let step = Step::Withdrawn(reason.clone());
        self.turn_now("withdraw_question", id, plume, &step)
    }

    async fn questions(&self) -> Result<Questions, BoardApiError> {
        self.answering().await;
        self.questions_now()
    }

    async fn allow(&self, name: &ItemName) -> Result<Card, BoardApiError> {
        self.answering().await;
        self.change("allow", name, |_| Ok(()), |_, state| state.clone())
    }

    async fn withdraw(
        &self,
        name: &ItemName,
        by: &PlumeName,
        reason: &Remark,
    ) -> Result<Card, BoardApiError> {
        self.answering().await;
        self.withdraw_now(name, by, reason)
    }

    async fn edit(
        &self,
        name: &ItemName,
        by: &PlumeName,
        changes: &ItemChanges,
    ) -> Result<Edited, BoardApiError> {
        self.answering().await;
        if let Some(project) = &changes.project {
            let only_moves = ItemChanges {
                project: Some(project.clone()),
                ..ItemChanges::default()
            };
            if *changes == only_moves {
                return Self::moved_with_its_family(&mut self.state(), name, by, project);
            }
        }
        self.edit_now(name, by, changes)
    }

    async fn delete(&self, names: &[ItemName]) -> Result<(), BoardApiError> {
        self.answering().await;
        self.delete_now(names)
    }

    async fn plumes(&self) -> Result<Vec<PlumePresence>, BoardApiError> {
        self.answering().await;
        self.plumes_now()
    }

    async fn plume_costs(
        &self,
        since: UnixMillis,
    ) -> Result<BTreeMap<PlumeName, plumage_kernel::ItemCost>, BoardApiError> {
        self.answering().await;
        let mut state = self.state();
        state.called("plume_costs")?;
        state.plume_costs_since = Some(since);
        if state.plumes_lost {
            return Err(BoardApiError::Unreachable(Fault::new(InjectedFault)));
        }
        Ok(state.plume_costs.clone())
    }

    async fn offer_again(&self, plume: &PlumeName) -> Result<Vec<ItemName>, BoardApiError> {
        self.answering().await;
        self.offer_again_now(plume)
    }

    async fn prices(&self) -> Result<Vec<ModelPrice>, BoardApiError> {
        self.answering().await;
        let mut state = self.state();
        state.called("prices")?;
        Ok(state.prices.values().cloned().collect())
    }

    async fn set_price(&self, change: &PriceChange) -> Result<ModelPrice, BoardApiError> {
        self.answering().await;
        let mut state = self.state();
        state.called("set_price")?;
        let price = ModelPrice {
            model: change.model.clone(),
            input: change.input,
            output: change.output,
            cache_read: change.cache_read,
            cache_write: change.cache_write,
            set_at: state.clock.now(),
        };
        state.prices.insert(price.model.clone(), price.clone());
        Ok(price)
    }

    async fn report_usage(
        &self,
        item: &ItemName,
        plume: &PlumeName,
        run: &RunReport,
    ) -> Result<(), BoardApiError> {
        self.answering().await;
        let mut state = self.state();
        state.called("report_usage")?;
        let same = |(kept_item, kept_plume, kept): &(ItemName, PlumeName, RunReport)| {
            (kept_item, kept_plume, &kept.session, kept.started_at)
                == (item, plume, &run.session, run.started_at)
        };
        match state.usage.iter_mut().find(|kept| same(kept)) {
            Some(kept) => kept.2 = run.clone(),
            None => state.usage.push((item.clone(), plume.clone(), run.clone())),
        }
        Ok(())
    }

    async fn report_design_usage(
        &self,
        work: &WorkId,
        plume: &PlumeName,
        run: &RunReport,
    ) -> Result<(), BoardApiError> {
        self.answering().await;
        let mut state = self.state();
        state.called("report_design_usage")?;
        let same = |(kept_work, kept_plume, kept): &(WorkId, PlumeName, RunReport)| {
            (kept_work, kept_plume, &kept.session, kept.started_at)
                == (work, plume, &run.session, run.started_at)
        };
        match state.design_usage.iter_mut().find(|kept| same(kept)) {
            Some(kept) => kept.2 = run.clone(),
            None => state
                .design_usage
                .push((work.clone(), plume.clone(), run.clone())),
        }
        Ok(())
    }
}

impl FakeBoardApi {
    pub fn fail_next_signed_design(&self, error: BoardApiError) {
        self.state().design_failure = Some(error);
    }

    pub fn fail_next_unsigned_design(&self, error: BoardApiError) {
        self.state().unsigned_design_failure = Some(error);
    }

    pub fn sign_off_design(&self, wait: DesignWait, kept: KeptDesign) {
        let mut state = self.state();
        state.unsigned_designs.remove(&wait);
        state.signed_designs.insert(wait, kept);
    }

    pub fn draw_again_unsigned(&self, wait: DesignWait, version: DesignVersion) {
        self.state().unsigned_designs.insert(wait, version);
    }

    pub fn put_brain_entry(&self, entry: BrainEntry) {
        self.state().brain.insert(entry.name.clone(), entry);
    }

    pub fn brain_entry(&self, name: &EntryName) -> Option<BrainEntry> {
        self.state().brain.get(name).cloned()
    }

    pub fn put_broken_brain_page(&self, name: EntryName, problem: &str) {
        self.state().brain_broken.push(BrokenPage {
            name,
            problem: problem.to_owned(),
        });
    }

    pub fn fail_next_brain(&self, error: BrainApiError) {
        self.state().brain_failures.push_back(error);
    }

    pub fn set_brain_freshness(&self, freshness: BrainFreshness) {
        self.state().brain_freshness = Some(freshness);
    }
}

impl State {
    fn take_brain_failure(&mut self) -> Result<(), BrainApiError> {
        if let Some(error) = self.brain_failures.pop_front() {
            return Err(error);
        }
        if self.offline {
            return Err(BrainApiError::Unreachable(Fault::new(InjectedFault)));
        }
        Ok(())
    }
}

fn fake_repo_matches(first: &RepoName, second: &RepoName) -> bool {
    let a = first.as_str().to_lowercase();
    let b = second.as_str().to_lowercase();
    if a == b {
        return true;
    }
    match (a.contains('/'), b.contains('/')) {
        (true, false) => a.rsplit('/').next() == Some(b.as_str()),
        (false, true) => b.rsplit('/').next() == Some(a.as_str()),
        (true, true) | (false, false) => false,
    }
}

fn fake_covers(entry_path: &str, wanted: &str) -> bool {
    let entry_path = entry_path.trim_end_matches('/');
    let wanted = wanted.trim_end_matches('/');
    wanted == entry_path
        || wanted
            .strip_prefix(entry_path)
            .is_some_and(|rest| rest.starts_with('/'))
}

fn fake_paths_overlap(a: &str, b: &str) -> bool {
    fake_covers(a, b) || fake_covers(b, a)
}

impl BrainApi for FakeBoardApi {
    async fn list_brain(&self) -> Result<BrainView, BrainApiError> {
        self.answering().await;
        let mut state = self.state();
        state.calls.push("list_brain");
        state.take_brain_failure()?;
        let entries = state
            .brain
            .values()
            .filter(|entry| !entry.retired)
            .map(|entry| {
                BrainViewEntry::of(entry)
                    .map_err(|source| BrainApiError::BadResponse(Fault::new(source)))
            })
            .collect::<Result<_, _>>()?;
        let freshness = match state.brain_freshness.unwrap_or(BrainFreshness::Local) {
            BrainFreshness::Local => Freshness::Local,
            BrainFreshness::NeverSynced => Freshness::NeverSynced,
            BrainFreshness::Synced(at) => Freshness::Synced {
                ago: state.clock.now().since(at),
            },
        };
        Ok(BrainView {
            entries,
            broken: state.brain_broken.clone(),
            freshness,
            limit: 600,
        })
    }

    async fn search_brain(&self, query: &str, limit: usize) -> Result<BrainSearch, BrainApiError> {
        self.answering().await;
        let mut state = self.state();
        state.calls.push("search_brain");
        state.take_brain_failure()?;
        let terms: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
        let mut hits = Vec::new();
        for entry in state.brain.values() {
            if entry.retired {
                continue;
            }
            let exact = terms.iter().any(|term| {
                entry.tags.iter().any(|tag| tag.as_str() == term.as_str())
                    || entry.repos.iter().any(|repo| {
                        let r = repo.as_str().to_lowercase();
                        r == *term || r.rsplit('/').next() == Some(term.as_str())
                    })
                    || entry.paths.iter().any(|p| fake_covers(p.as_str(), term))
            });
            let text_hit = terms
                .iter()
                .any(|term| entry.text.as_str().to_lowercase().contains(term.as_str()));
            if exact || text_hit {
                hits.push(BrainSearchHit {
                    entry: entry.clone(),
                    exact,
                });
            }
        }
        hits.sort_by(|a, b| b.exact.cmp(&a.exact).then(a.entry.name.cmp(&b.entry.name)));
        hits.truncate(limit);
        Ok(BrainSearch {
            hits,
            freshness: state.brain_freshness.unwrap_or(BrainFreshness::Local),
            by_meaning: false,
        })
    }

    async fn brief_brain(&self, query: &BrainBriefQuery) -> Result<BriefBrain, BrainApiError> {
        self.answering().await;
        let mut state = self.state();
        state.calls.push("brief_brain");
        state.take_brain_failure()?;
        let mut matched = Vec::new();
        for entry in state.brain.values() {
            if entry.retired {
                continue;
            }
            let repo_hits = query
                .repos
                .iter()
                .filter(|wanted| {
                    entry
                        .repos
                        .iter()
                        .any(|repo| fake_repo_matches(repo, wanted))
                })
                .count();
            let matches_repo = query.repos.is_empty() || repo_hits > 0;
            let path_hits = if matches_repo {
                query
                    .paths
                    .iter()
                    .filter(|wanted| {
                        entry
                            .paths
                            .iter()
                            .any(|path| fake_paths_overlap(path.as_str(), wanted.as_str()))
                    })
                    .count()
            } else {
                0
            };
            let tag_hits = query
                .tags
                .iter()
                .filter(|wanted| entry.tags.contains(wanted))
                .count();
            if path_hits > 0 || tag_hits > 0 || repo_hits > 0 {
                matched.push((
                    (path_hits, tag_hits, repo_hits),
                    MatchedBrainEntry {
                        entry: entry.clone(),
                        touches_paths: path_hits > 0,
                    },
                ));
            }
        }
        matched.sort_by(|(a, first), (b, second)| {
            b.cmp(a).then(first.entry.name.cmp(&second.entry.name))
        });
        let limit = if query.limit == 0 { 12 } else { query.limit };
        let mut entries = Vec::new();
        for (_, one) in matched {
            if entries.len() < limit || (one.touches_paths && one.entry.stale) {
                entries.push(one);
            }
        }
        Ok(BriefBrain {
            entries,
            freshness: state.brain_freshness.unwrap_or(BrainFreshness::Local),
        })
    }

    async fn write_entry(
        &self,
        name: &EntryName,
        draft: &EntryDraft,
        base: Option<&BrainEntry>,
        _author: &BrainAuthor,
    ) -> Result<BrainWriteOutcome, BrainApiError> {
        self.answering().await;
        let mut state = self.state();
        state.calls.push("write_entry");
        state.take_brain_failure()?;
        let length = draft.text.as_str().chars().count();
        if length > 600 {
            return Err(BrainApiError::TooLong { length, max: 600 });
        }
        if draft.repos.is_empty() {
            return Err(BrainApiError::NoRepo);
        }
        let current = state.brain.get(name).cloned();
        let mut overlap = None;
        let mut text = draft.text.clone();
        if let Some(current) = &current
            && base != Some(current)
            && current.text != draft.text
        {
            let joined = format!("{}\n\n---\n\n{}", draft.text, current.text);
            if let Ok(both) = Prose::parse(&joined) {
                text = both;
            }
            overlap = Some(BrainOverlap {
                name: name.clone(),
                fields: vec![BrainField::Text],
            });
        }
        let entry = BrainEntry {
            name: name.clone(),
            kind: draft.kind,
            over_limit: text.as_str().chars().count() > 600,
            text,
            repos: draft.repos.clone(),
            paths: draft.paths.clone(),
            tags: draft.tags.clone(),
            links: draft.links.clone(),
            confirmed_by: draft.confirmed_by.clone(),
            stale: false,
            retired: false,
        };
        state.brain.insert(name.clone(), entry.clone());
        Ok(BrainWriteOutcome { entry, overlap })
    }

    async fn confirm_entry(
        &self,
        name: &EntryName,
        commit: &CommitId,
        _author: &BrainAuthor,
    ) -> Result<BrainWriteOutcome, BrainApiError> {
        self.answering().await;
        let mut state = self.state();
        state.calls.push("confirm_entry");
        state.take_brain_failure()?;
        let Some(existing) = state.brain.get_mut(name) else {
            return Err(BrainApiError::NotFound(name.clone()));
        };
        existing.confirmed_by = Some(commit.clone());
        existing.stale = false;
        existing.retired = false;
        Ok(BrainWriteOutcome {
            entry: existing.clone(),
            overlap: None,
        })
    }

    async fn retire_entry(
        &self,
        name: &EntryName,
        commit: &CommitId,
        _author: &BrainAuthor,
    ) -> Result<BrainWriteOutcome, BrainApiError> {
        self.answering().await;
        let mut state = self.state();
        state.calls.push("retire_entry");
        state.take_brain_failure()?;
        let Some(existing) = state.brain.get_mut(name) else {
            return Err(BrainApiError::NotFound(name.clone()));
        };
        existing.confirmed_by = Some(commit.clone());
        existing.stale = false;
        existing.retired = true;
        Ok(BrainWriteOutcome {
            entry: existing.clone(),
            overlap: None,
        })
    }
}
