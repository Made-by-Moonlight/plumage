use std::cmp::Reverse;
use std::collections::BTreeMap;
use std::future::{Future, ready};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};

use plumage_backend_app::{
    AerieStore, Change, ChatStore, ChatWriteError, Detail, IdeaStore, IdeasWrite, InsertError,
    ItemStore, ItemStoreError, PresenceStore, Revision, SpecStore, Stored, SuspensionWrite,
    TakeError, UpdateError, UsageStore, WorkAsked, WorkWaitStore,
};
use plumage_backend_domain::{
    DesignUsage, Item, ItemState, LandedPictures, MarkedStep, ModelPrice, ProgressEntry, Question,
    SessionUsage, StatusReport, WorkResult,
};
use plumage_kernel::{
    AerieAct, AerieKind, AerieSwitches, AerieWake, Awaited, BuiltDifferently, ChatMessage,
    DEFAULT_WAKES_A_DAY, DecisionId, Design, DesignPreview, DesignVersion, Fault, GateRecord, Idea,
    IdeaSource, ItemName, KeptDesign, Line, MergeGates, PastSuspension, PlumeName, PlumePresence,
    Previewed, Project, ProjectId, QuestionId, RepoName, Settlement, SignOff, SpecCause, SpecLine,
    SpecLineId, SpecWording, Suspension, UnixMillis, Work, WorkId, WorkIdeas, WorkRef, WorkWait,
};
use plumage_kernel::{ItemEdit, StepKind};

use crate::InjectedFault;

#[derive(Debug, Clone)]
struct Entry {
    revision: Revision,
    item: Item,
    progress: Vec<ProgressEntry>,
    status: Option<StatusReport>,
    observed: Option<StatusReport>,
    result: Option<WorkResult>,
    questions: Vec<Question>,
    edits: Vec<ItemEdit>,
}

impl Entry {
    fn stored(&self, chats: &Chats) -> Stored {
        Stored {
            item: chats.seen(&self.item),
            revision: self.revision,
        }
    }

    fn detail(&self, chats: &Chats) -> Detail {
        Detail {
            item: chats.seen(&self.item),
            progress: self.progress.clone(),
            status: self.status.clone(),
            observed: self.observed.clone(),
            result: self.result.clone(),
            questions: self.questions.clone(),
            edits: self.edits.clone(),
        }
    }
}

#[derive(Debug, Default)]
struct Chats {
    projects: BTreeMap<ProjectId, Project>,
    work: Vec<Work>,
    messages: Vec<(ProjectId, ChatMessage)>,
    designs: Vec<(ProjectId, KeptDesign)>,
    previews: Vec<(ProjectId, DesignPreview)>,
    sign_offs: Vec<(ProjectId, SignOff)>,
    gates: BTreeMap<ProjectId, MergeGates>,
    gate_changes: Vec<(ProjectId, GateRecord)>,
    suspensions: Vec<(ProjectId, PastSuspension)>,
    ideas: BTreeMap<(ProjectId, WorkId), WorkIdeas>,
}

impl Chats {
    fn suspension(&self, project: &ProjectId) -> Option<&Suspension> {
        self.suspensions
            .iter()
            .find(|(of, past)| of == project && past.ended.is_none())
            .map(|(_, past)| &past.suspension)
    }

    fn seen(&self, item: &Item) -> Item {
        let project = item.links.project.as_ref();
        Item {
            suspended: project.and_then(|id| self.suspension(id)).cloned(),
            ..item.clone()
        }
    }

    fn has_work(&self, project: &ProjectId, work: &WorkId) -> bool {
        self.work
            .iter()
            .any(|stored| &stored.project == project && &stored.id == work)
    }
}

#[derive(Debug, Default)]
pub struct InMemoryItemStore {
    chats: Mutex<Chats>,
    items: Mutex<BTreeMap<ItemName, Entry>>,
    asked: Mutex<BTreeMap<RepoName, UnixMillis>>,
    plumes: Mutex<BTreeMap<PlumeName, PlumePresence>>,
    usages: Mutex<Vec<SessionUsage>>,
    design_usages: Mutex<Vec<DesignUsage>>,
    steps: Mutex<Vec<(ItemName, MarkedStep)>>,
    pictures: Mutex<Vec<LandedPictures>>,
    specs: Mutex<Vec<(ProjectId, SpecLine)>>,
    waits: Mutex<Vec<WorkWait>>,
    aerie_off: Mutex<Vec<(ProjectId, AerieKind)>>,
    aerie_acts: Mutex<Vec<(ProjectId, AerieAct)>>,
    aerie_wakes: Mutex<Vec<(ProjectId, AerieWake)>>,
    aerie_limits: Mutex<Vec<(ProjectId, u32)>>,
    idea_sources: Mutex<BTreeMap<ProjectId, (IdeaSource, Option<String>)>>,
    ideas: Mutex<Vec<Idea>>,
    built: Mutex<Vec<(ProjectId, BuiltDifferently)>>,
    prices: Mutex<BTreeMap<String, ModelPrice>>,
    unavailable: AtomicBool,
    stale_updates: AtomicUsize,
    stale_suspensions: AtomicUsize,
}

impl InMemoryItemStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_unavailable(&self, unavailable: bool) {
        self.unavailable.store(unavailable, Ordering::SeqCst);
    }

    pub fn lose_next_updates(&self, count: usize) {
        self.stale_updates.store(count, Ordering::SeqCst);
    }

    pub fn lose_next_suspensions(&self, count: usize) {
        self.stale_suspensions.store(count, Ordering::SeqCst);
    }

    pub fn set_price(&self, price: ModelPrice) {
        self.prices
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(price.model.clone(), price);
    }

    fn items(&self) -> MutexGuard<'_, BTreeMap<ItemName, Entry>> {
        self.items.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn available(&self) -> Result<(), ItemStoreError> {
        match self.fault() {
            Some(fault) => Err(ItemStoreError::Unavailable(fault)),
            None => Ok(()),
        }
    }

    fn chats(&self) -> MutexGuard<'_, Chats> {
        self.chats.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn chat_read<T>(&self, read: impl FnOnce(&Chats) -> T) -> Result<T, ItemStoreError> {
        match self.fault() {
            Some(fault) => Err(ItemStoreError::Unavailable(fault)),
            None => Ok(read(&self.chats())),
        }
    }

    fn move_waits(
        &self,
        project: &ProjectId,
        from: &WorkId,
        into: &WorkId,
    ) -> Result<(), ChatWriteError> {
        let mut waits = self.waits.lock().unwrap_or_else(PoisonError::into_inner);
        *waits = WorkWait::joined(&waits, project, from, into)
            .map_err(|_looped| ChatWriteError::Changed)?;
        Ok(())
    }

    fn drop_waits(&self, of: impl Fn(&WorkRef) -> bool) {
        self.waits
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .retain(|link| !of(&link.work) && !of(&link.needs));
    }

    fn move_spec(&self, project: &ProjectId, from: &WorkId, into: &WorkId, decisions: u32) {
        let mut specs = self.specs.lock().unwrap_or_else(PoisonError::into_inner);
        let held = specs
            .iter()
            .filter(|(of, line)| of == project && line.id.work() == into)
            .map(|(_, line)| line.id.number())
            .max()
            .unwrap_or(0);
        let carried = |wording: &SpecWording| {
            let cause = match &wording.cause {
                SpecCause::Agreed(id) if id.work() == from => {
                    SpecCause::Agreed(DecisionId::of(into, id.number().saturating_add(decisions)))
                }
                cause @ (SpecCause::Agreed(_)
                | SpecCause::Answered(_)
                | SpecCause::FailedCheck(_)) => cause.clone(),
            };
            SpecWording {
                cause,
                ..wording.clone()
            }
        };
        let mut built = self.built.lock().unwrap_or_else(PoisonError::into_inner);
        for (of, note) in built.iter_mut() {
            if of == project && note.line.work() == from {
                note.line = SpecLineId::of(into, note.line.number().saturating_add(held));
                if let Settlement::Agreed(id) = &note.settled {
                    note.settled = Settlement::Agreed(DecisionId::of(
                        into,
                        id.number().saturating_add(decisions),
                    ));
                }
            }
        }
        for (of, line) in specs.iter_mut() {
            if of == project && line.id.work() == from {
                line.id = SpecLineId::of(into, line.id.number().saturating_add(held));
                line.first = carried(&line.first);
                line.rewrites = line.rewrites.iter().map(carried).collect();
            }
        }
    }

    fn chat_write<T>(
        &self,
        write: impl FnOnce(&mut Chats) -> Result<T, ChatWriteError>,
    ) -> Result<T, ChatWriteError> {
        match self.fault() {
            Some(fault) => Err(ChatWriteError::Unavailable(fault)),
            None => write(&mut self.chats()),
        }
    }

    fn write_ideas_now(
        &self,
        project: &ProjectId,
        work: &WorkId,
        write: &IdeasWrite,
        changes: &[Change],
    ) -> Result<(), ChatWriteError> {
        if let Some(fault) = self.fault() {
            return Err(ChatWriteError::Unavailable(fault));
        }
        let mut chats = self.chats();
        if !chats.projects.contains_key(project) {
            return Err(ChatWriteError::UnknownProject);
        }
        if !chats.has_work(project, work) {
            return Err(ChatWriteError::UnknownWork);
        }
        if self.take_stale() {
            return Err(ChatWriteError::Changed);
        }
        let key = (project.clone(), work.clone());
        let mut ideas = chats
            .ideas
            .get(&key)
            .cloned()
            .unwrap_or_else(|| WorkIdeas::none(work));
        match write {
            IdeasWrite::Propose(proposal) => {
                if proposal.id != ideas.next_proposal() {
                    return Err(ChatWriteError::Changed);
                }
                ideas.proposals.push(proposal.clone());
            }
            IdeasWrite::Accept {
                proposal,
                decision,
                sent,
                handled,
            } => {
                let stored = ideas
                    .proposals
                    .iter_mut()
                    .find(|stored| &stored.id == proposal)
                    .filter(|stored| stored.handled.is_none())
                    .ok_or(ChatWriteError::Changed)?;
                stored.handled = Some(handled.clone());
                for draft in &mut stored.drafts {
                    if let Some(carried) = sent.iter().find(|it| it.draft.name == draft.name) {
                        draft.clone_from(&carried.draft);
                    }
                }
                ideas.decisions.extend(decision.clone());
                ideas.sent.extend(sent.iter().cloned());
            }
            IdeasWrite::Discard { proposal, handled } => {
                let stored = ideas
                    .proposals
                    .iter_mut()
                    .find(|stored| &stored.id == proposal)
                    .filter(|stored| stored.handled.is_none())
                    .ok_or(ChatWriteError::Changed)?;
                stored.handled = Some(handled.clone());
            }
        }
        let mut items = self.items();
        *items = applied(&items, changes).map_err(|error| match error {
            UpdateError::Stale => ChatWriteError::Changed,
            UpdateError::Unavailable(fault) => ChatWriteError::Unavailable(fault),
        })?;
        chats.ideas.insert(key, ideas);
        Ok(())
    }

    fn write_suspension_now(
        &self,
        project: &ProjectId,
        expected: Option<&Suspension>,
        write: &SuspensionWrite,
        changes: &[Change],
    ) -> Result<(), ChatWriteError> {
        if let Some(fault) = self.fault() {
            return Err(ChatWriteError::Unavailable(fault));
        }
        let mut chats = self.chats();
        if !chats.projects.contains_key(project) {
            return Err(ChatWriteError::UnknownProject);
        }
        let lost = self
            .stale_suspensions
            .try_update(Ordering::SeqCst, Ordering::SeqCst, |left| {
                left.checked_sub(1)
            })
            .is_ok();
        if lost || chats.suspension(project) != expected {
            return Err(ChatWriteError::Changed);
        }
        let mut items = self.items();
        *items = applied(&items, changes).map_err(|error| match error {
            UpdateError::Stale => ChatWriteError::Changed,
            UpdateError::Unavailable(fault) => ChatWriteError::Unavailable(fault),
        })?;
        for entry in items.values_mut() {
            if entry.item.links.project.as_ref() == Some(project) {
                entry.revision = entry.revision.next();
            }
        }
        let current = chats
            .suspensions
            .iter_mut()
            .find(|(of, past)| of == project && past.ended.is_none())
            .map(|(_, past)| past);
        match (write, current) {
            (SuspensionWrite::Begin(suspension), _) => chats.suspensions.push((
                project.clone(),
                PastSuspension {
                    suspension: suspension.clone(),
                    ended: None,
                },
            )),
            (SuspensionWrite::EndSessions, Some(past)) => past.suspension.ends_sessions = true,
            (SuspensionWrite::TakeUp { by, at }, Some(past)) => {
                past.ended = Some((by.clone(), *at));
            }
            (SuspensionWrite::EndSessions | SuspensionWrite::TakeUp { .. }, None) => {}
        }
        Ok(())
    }

    fn fault(&self) -> Option<Fault> {
        self.unavailable
            .load(Ordering::SeqCst)
            .then(|| Fault::new(InjectedFault))
    }

    fn take_stale(&self) -> bool {
        self.stale_updates
            .try_update(Ordering::SeqCst, Ordering::SeqCst, |left| {
                left.checked_sub(1)
            })
            .is_ok()
    }
}

impl InMemoryItemStore {
    fn get_now(&self, name: &ItemName) -> Result<Option<Stored>, ItemStoreError> {
        if let Some(fault) = self.fault() {
            return Err(ItemStoreError::Unavailable(fault));
        }
        let chats = self.chats();
        Ok(self.items().get(name).map(|entry| entry.stored(&chats)))
    }

    fn detail_now(&self, name: &ItemName) -> Result<Option<Detail>, ItemStoreError> {
        if let Some(fault) = self.fault() {
            return Err(ItemStoreError::Unavailable(fault));
        }
        let chats = self.chats();
        Ok(self.items().get(name).map(|entry| entry.detail(&chats)))
    }

    fn list_now(&self) -> Result<Vec<Stored>, ItemStoreError> {
        if let Some(fault) = self.fault() {
            return Err(ItemStoreError::Unavailable(fault));
        }
        let chats = self.chats();
        let items = self.items();
        Ok(items.values().map(|entry| entry.stored(&chats)).collect())
    }

    fn questions_now(&self) -> Result<Vec<Question>, ItemStoreError> {
        if let Some(fault) = self.fault() {
            return Err(ItemStoreError::Unavailable(fault));
        }
        let items = self.items();
        let questions = items.values().flat_map(|entry| entry.questions.clone());
        Ok(questions.collect())
    }

    fn latest_questions(&self, most_settled: usize) -> Result<Vec<Question>, ItemStoreError> {
        let (mut open, mut settled): (Vec<_>, Vec<_>) = self
            .questions_now()?
            .into_iter()
            .partition(|question| question.settled_at().is_none());
        open.sort_by(|a, b| (a.opening.at, &a.id).cmp(&(b.opening.at, &b.id)));
        settled.sort_by_key(|question| (Reverse(question.settled_at()), question.id.clone()));
        settled.truncate(most_settled);
        open.append(&mut settled);
        Ok(open)
    }

    fn insert_now(&self, item: &Item) -> Result<(), InsertError> {
        if let Some(fault) = self.fault() {
            return Err(InsertError::Unavailable(fault));
        }
        let mut items = self.items();
        if items.contains_key(&item.name) {
            return Err(InsertError::AlreadyExists);
        }
        items.insert(
            item.name.clone(),
            Entry {
                revision: Revision::FIRST,
                item: item.clone(),
                progress: Vec::new(),
                status: None,
                observed: None,
                result: None,
                questions: Vec::new(),
                edits: Vec::new(),
            },
        );
        Ok(())
    }

    fn delete_now(
        &self,
        changes: &[Change],
        doomed: &[(ItemName, Revision)],
    ) -> Result<(), UpdateError> {
        if let Some(fault) = self.fault() {
            return Err(UpdateError::Unavailable(fault));
        }
        if self.take_stale() {
            return Err(UpdateError::Stale);
        }
        let mut items = self.items();
        let mut written = applied(&items, changes)?;
        let all_there = doomed.iter().all(|(name, revision)| {
            items
                .get(name)
                .is_some_and(|entry| entry.revision == *revision)
        });
        if !all_there {
            return Err(UpdateError::Stale);
        }
        for (name, _) in doomed {
            written.remove(name);
        }
        *items = written;
        self.usages
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .retain(|run| !doomed.iter().any(|(name, _)| name == &run.item));
        self.steps
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .retain(|(item, _)| !doomed.iter().any(|(name, _)| name == item));
        Ok(())
    }

    fn apply_now(&self, changes: &[Change]) -> Result<(), UpdateError> {
        if let Some(fault) = self.fault() {
            return Err(UpdateError::Unavailable(fault));
        }
        if self.take_stale() {
            return Err(UpdateError::Stale);
        }
        let mut items = self.items();
        *items = applied(&items, changes)?;
        Ok(())
    }

    fn take_now(
        &self,
        item: &Item,
        plume: &PlumeName,
        now: UnixMillis,
        expected: Revision,
    ) -> Result<(), TakeError> {
        if let Some(fault) = self.fault() {
            return Err(TakeError::Unavailable(fault));
        }
        if self.take_stale() {
            return Err(TakeError::Stale);
        }
        let mut items = self.items();
        let holding = items.values().any(|entry| {
            matches!(entry.item.state_at(now), ItemState::Claimed(claim) if &claim.plume == plume && claim.keeps_from_other_work())
        });
        if holding {
            return Err(TakeError::AlreadyHolding);
        }
        match items.get_mut(&item.name) {
            Some(entry) if entry.revision == expected => {
                entry.item = item.clone();
                entry.revision = expected.next();
                Ok(())
            }
            Some(_) | None => Err(TakeError::Stale),
        }
    }
}

fn applied(
    items: &BTreeMap<ItemName, Entry>,
    changes: &[Change],
) -> Result<BTreeMap<ItemName, Entry>, UpdateError> {
    let mut written = items.clone();
    for change in changes {
        let before = written.remove(&change.item.name);
        if before.as_ref().map(|entry| entry.revision) != change.expected {
            return Err(UpdateError::Stale);
        }
        let (progress, status, observed, result, mut questions, edits) =
            before.map_or_else(Default::default, |entry| {
                (
                    entry.progress,
                    entry.status,
                    entry.observed,
                    entry.result,
                    entry.questions,
                    entry.edits,
                )
            });
        if let Some(question) = &change.question {
            questions.retain(|known| known.id != question.id);
            questions.push(question.clone());
        }
        let revision = change.expected.map_or(Revision::FIRST, Revision::next);
        written.insert(
            change.item.name.clone(),
            Entry {
                revision,
                item: change.item.clone(),
                progress: progress
                    .into_iter()
                    .chain(change.progress.clone())
                    .collect(),
                status: change.status.clone().or(status),
                observed: change.observed.clone().or(observed),
                result: change.result.clone().or(result),
                questions,
                edits: edits.into_iter().chain(change.edit.clone()).collect(),
            },
        );
    }
    Ok(written)
}

impl ChatStore for InMemoryItemStore {
    fn projects(&self) -> impl Future<Output = Result<Vec<Project>, ItemStoreError>> {
        ready(self.chat_read(|chats| {
            chats
                .projects
                .values()
                .map(|project| Project {
                    suspended: chats.suspension(&project.id).cloned(),
                    ..project.clone()
                })
                .collect()
        }))
    }

    fn project_work(
        &self,
        project: &ProjectId,
    ) -> impl Future<Output = Result<Vec<Work>, ItemStoreError>> {
        ready(self.chat_read(|chats| {
            chats
                .work
                .iter()
                .filter(|work| &work.project == project)
                .cloned()
                .collect()
        }))
    }

    fn chat_messages(
        &self,
        project: &ProjectId,
        only: Option<&WorkId>,
    ) -> impl Future<Output = Result<Vec<ChatMessage>, ItemStoreError>> {
        ready(self.chat_read(|chats| {
            chats
                .messages
                .iter()
                .filter(|(of, message)| {
                    of == project && only.is_none_or(|work| &message.work == work)
                })
                .map(|(_, message)| message.clone())
                .collect()
        }))
    }

    fn work_ideas(
        &self,
        project: &ProjectId,
    ) -> impl Future<Output = Result<Vec<WorkIdeas>, ItemStoreError>> {
        ready(self.chat_read(|chats| {
            chats
                .work
                .iter()
                .filter(|work| &work.project == project)
                .filter_map(|work| {
                    chats
                        .ideas
                        .get(&(project.clone(), work.id.clone()))
                        .cloned()
                })
                .collect()
        }))
    }

    fn write_ideas(
        &self,
        project: &ProjectId,
        work: &WorkId,
        write: &IdeasWrite,
        items: &[Change],
    ) -> impl Future<Output = Result<(), ChatWriteError>> {
        ready(self.write_ideas_now(project, work, write, items))
    }

    fn add_project(&self, project: &Project) -> impl Future<Output = Result<(), ChatWriteError>> {
        ready(self.chat_write(|chats| {
            if chats.projects.contains_key(&project.id) {
                return Err(ChatWriteError::AlreadyExists);
            }
            chats.projects.insert(project.id.clone(), project.clone());
            Ok(())
        }))
    }

    fn add_work(&self, work: &Work) -> impl Future<Output = Result<(), ChatWriteError>> {
        ready(self.chat_write(|chats| {
            if !chats.projects.contains_key(&work.project) {
                return Err(ChatWriteError::UnknownProject);
            }
            if chats.has_work(&work.project, &work.id) {
                return Err(ChatWriteError::AlreadyExists);
            }
            chats.work.push(work.clone());
            Ok(())
        }))
    }

    fn replace_work(&self, work: &Work) -> impl Future<Output = Result<(), ChatWriteError>> {
        ready(self.chat_write(|chats| {
            let stored = chats
                .work
                .iter_mut()
                .find(|stored| stored.project == work.project && stored.id == work.id)
                .ok_or(ChatWriteError::UnknownWork)?;
            let archived = stored.archived;
            let awaited = stored.awaited.take();
            *stored = work.clone();
            stored.archived = archived;
            stored.awaited = awaited;
            Ok(())
        }))
    }

    fn swap_awaited(
        &self,
        project: &ProjectId,
        work: &WorkId,
        expected: Option<&Awaited>,
        next: Option<&Awaited>,
    ) -> impl Future<Output = Result<(), ChatWriteError>> {
        ready(self.chat_write(|chats| {
            let stored = chats
                .work
                .iter_mut()
                .find(|stored| &stored.project == project && &stored.id == work)
                .ok_or(ChatWriteError::UnknownWork)?;
            if self.take_stale() || stored.awaited.as_ref() != expected {
                return Err(ChatWriteError::Changed);
            }
            stored.awaited = next.cloned();
            Ok(())
        }))
    }

    fn file_message(
        &self,
        project: &ProjectId,
        message: &ChatMessage,
    ) -> impl Future<Output = Result<(), ChatWriteError>> {
        ready(self.chat_write(|chats| {
            if !chats.has_work(project, &message.work) {
                return Err(ChatWriteError::UnknownWork);
            }
            chats.messages.push((project.clone(), message.clone()));
            Ok(())
        }))
    }

    fn file_designed_message(
        &self,
        project: &ProjectId,
        message: &ChatMessage,
        designs: &[Design],
    ) -> impl Future<Output = Result<Vec<DesignVersion>, ChatWriteError>> {
        ready(self.chat_write(|chats| {
            if !chats.has_work(project, &message.work) {
                return Err(ChatWriteError::UnknownWork);
            }
            chats.messages.push((project.clone(), message.clone()));
            let mut made = Vec::with_capacity(designs.len());
            for design in designs {
                let before = chats
                    .designs
                    .iter()
                    .filter(|(of, kept)| of == project && kept.version.name == design.name)
                    .count();
                let version = DesignVersion {
                    name: design.name.clone(),
                    version: u32::try_from(before)
                        .map_or(u32::MAX, |count| count.saturating_add(1)),
                    by: message.by.clone(),
                    at: message.at,
                };
                chats.designs.push((
                    project.clone(),
                    KeptDesign {
                        version: version.clone(),
                        html: design.html.clone(),
                    },
                ));
                made.push(version);
            }
            Ok(made)
        }))
    }

    fn designs(
        &self,
        project: &ProjectId,
    ) -> impl Future<Output = Result<Vec<DesignVersion>, ItemStoreError>> {
        ready(self.chat_read(|chats| {
            let mut found: Vec<DesignVersion> = chats
                .designs
                .iter()
                .filter(|(of, _)| of == project)
                .map(|(_, kept)| kept.version.clone())
                .collect();
            found.sort_by(|a, b| {
                a.name
                    .as_str()
                    .cmp(b.name.as_str())
                    .then(a.version.cmp(&b.version))
            });
            found
        }))
    }

    fn design(
        &self,
        project: &ProjectId,
        name: &Line,
        version: Option<u32>,
    ) -> impl Future<Output = Result<Option<KeptDesign>, ItemStoreError>> {
        ready(self.chat_read(|chats| {
            chats
                .designs
                .iter()
                .filter(|(of, kept)| {
                    of == project
                        && &kept.version.name == name
                        && version.is_none_or(|wanted| kept.version.version == wanted)
                })
                .map(|(_, kept)| kept)
                .max_by_key(|kept| kept.version.version)
                .cloned()
        }))
    }

    fn keep_preview(
        &self,
        project: &ProjectId,
        preview: &DesignPreview,
    ) -> impl Future<Output = Result<(), ChatWriteError>> {
        ready(self.chat_write(|chats| {
            let exists = chats.designs.iter().any(|(of, kept)| {
                of == project
                    && kept.version.name == preview.name
                    && kept.version.version == preview.version
            });
            if !exists {
                return Err(ChatWriteError::UnknownWork);
            }
            chats.previews.retain(|(of, kept)| {
                !(of == project && kept.name == preview.name && kept.version == preview.version)
            });
            chats.previews.push((project.clone(), preview.clone()));
            Ok(())
        }))
    }

    fn previewed(
        &self,
        project: &ProjectId,
    ) -> impl Future<Output = Result<Vec<Previewed>, ItemStoreError>> {
        ready(self.chat_read(|chats| {
            let mut found: Vec<Previewed> = chats
                .previews
                .iter()
                .filter(|(of, _)| of == project)
                .map(|(_, kept)| Previewed {
                    name: kept.name.clone(),
                    version: kept.version,
                })
                .collect();
            found.sort_by(|a, b| {
                a.name
                    .as_str()
                    .cmp(b.name.as_str())
                    .then(a.version.cmp(&b.version))
            });
            found
        }))
    }

    fn preview(
        &self,
        project: &ProjectId,
        name: &Line,
        version: u32,
    ) -> impl Future<Output = Result<Option<DesignPreview>, ItemStoreError>> {
        ready(self.chat_read(|chats| {
            chats
                .previews
                .iter()
                .find(|(of, kept)| of == project && &kept.name == name && kept.version == version)
                .map(|(_, kept)| kept.clone())
        }))
    }

    fn sign_off(
        &self,
        project: &ProjectId,
        sign_off: &SignOff,
    ) -> impl Future<Output = Result<(), ChatWriteError>> {
        ready(self.chat_write(|chats| {
            let exists = chats.designs.iter().any(|(of, kept)| {
                of == project
                    && kept.version.name == sign_off.name
                    && kept.version.version == sign_off.version
            });
            if !exists {
                return Err(ChatWriteError::UnknownWork);
            }
            chats
                .sign_offs
                .retain(|(of, kept)| !(of == project && kept.name == sign_off.name));
            chats.sign_offs.push((project.clone(), sign_off.clone()));
            Ok(())
        }))
    }

    fn sign_offs(
        &self,
        project: &ProjectId,
    ) -> impl Future<Output = Result<Vec<SignOff>, ItemStoreError>> {
        ready(self.chat_read(|chats| {
            let mut found: Vec<SignOff> = chats
                .sign_offs
                .iter()
                .filter(|(of, _)| of == project)
                .map(|(_, kept)| kept.clone())
                .collect();
            found.sort_by(|a, b| a.name.as_str().cmp(b.name.as_str()));
            found
        }))
    }

    fn merge_gates(
        &self,
        project: &ProjectId,
    ) -> impl Future<Output = Result<Option<MergeGates>, ItemStoreError>> {
        ready(self.chat_read(|chats| {
            chats.projects.contains_key(project).then(|| {
                chats
                    .gates
                    .get(project)
                    .cloned()
                    .unwrap_or_else(MergeGates::standard)
            })
        }))
    }

    fn suspensions(
        &self,
        project: &ProjectId,
    ) -> impl Future<Output = Result<Vec<PastSuspension>, ItemStoreError>> {
        ready(self.chat_read(|chats| {
            chats
                .suspensions
                .iter()
                .filter(|(of, _)| of == project)
                .map(|(_, past)| past.clone())
                .collect()
        }))
    }

    fn write_suspension(
        &self,
        project: &ProjectId,
        expected: Option<&Suspension>,
        write: &SuspensionWrite,
        items: &[Change],
    ) -> impl Future<Output = Result<(), ChatWriteError>> {
        ready(self.write_suspension_now(project, expected, write, items))
    }

    fn change_merge_gates(
        &self,
        project: &ProjectId,
        expected: &MergeGates,
        gates: &MergeGates,
        record: &GateRecord,
    ) -> impl Future<Output = Result<(), ChatWriteError>> {
        ready(self.chat_write(|chats| {
            if !chats.projects.contains_key(project) {
                return Err(ChatWriteError::UnknownProject);
            }
            let now = chats
                .gates
                .get(project)
                .cloned()
                .unwrap_or_else(MergeGates::standard);
            if &now != expected {
                return Err(ChatWriteError::Changed);
            }
            chats.gates.insert(project.clone(), gates.clone());
            chats.gate_changes.push((project.clone(), record.clone()));
            Ok(())
        }))
    }

    fn merge_gate_changes(
        &self,
        project: &ProjectId,
    ) -> impl Future<Output = Result<Vec<GateRecord>, ItemStoreError>> {
        ready(self.chat_read(|chats| {
            chats
                .gate_changes
                .iter()
                .filter(|(of, _)| of == project)
                .map(|(_, record)| record.clone())
                .collect()
        }))
    }

    fn refile_work(
        &self,
        project: &ProjectId,
        from: &WorkId,
        into: &Work,
    ) -> impl Future<Output = Result<(), ChatWriteError>> {
        ready(self.chat_write(|chats| {
            if !chats.has_work(project, from) || into.project != *project {
                return Err(ChatWriteError::UnknownWork);
            }
            if chats.has_work(project, &into.id) {
                return Err(ChatWriteError::Changed);
            }
            chats.work.push(into.clone());
            for (of, message) in &mut chats.messages {
                if of == project && &message.work == from {
                    message.work = into.id.clone();
                }
            }
            chats
                .work
                .retain(|stored| !(&stored.project == project && &stored.id == from));
            self.move_spec(project, from, &into.id, 0);
            self.move_waits(project, from, &into.id)?;
            Ok(())
        }))
    }

    fn join_work(
        &self,
        project: &ProjectId,
        from: &WorkId,
        into: &WorkId,
    ) -> impl Future<Output = Result<(), ChatWriteError>> {
        ready(self.chat_write(|chats| {
            if !chats.has_work(project, from) || !chats.has_work(project, into) {
                return Err(ChatWriteError::UnknownWork);
            }
            if self.take_stale() {
                return Err(ChatWriteError::Changed);
            }
            self.move_waits(project, from, into)?;
            let gone = chats
                .work
                .iter()
                .find(|stored| &stored.project == project && &stored.id == from)
                .cloned()
                .ok_or(ChatWriteError::UnknownWork)?;
            if let Some(kept) = chats
                .work
                .iter_mut()
                .find(|stored| &stored.project == project && &stored.id == into)
            {
                kept.waiting = kept.waiting.take().or(gone.waiting);
                kept.awaited = kept.awaited.take().or(gone.awaited);
            }
            chats
                .work
                .retain(|stored| !(&stored.project == project && &stored.id == from));
            for (of, message) in &mut chats.messages {
                if of == project && &message.work == from {
                    message.work = into.clone();
                }
            }
            let moved = chats.ideas.remove(&(project.clone(), from.clone()));
            let kept = chats
                .ideas
                .remove(&(project.clone(), into.clone()))
                .unwrap_or_else(|| WorkIdeas::none(into));
            let decisions = u32::try_from(kept.decisions.len()).unwrap_or(u32::MAX);
            let joined = match moved {
                Some(moved) => kept.joined(moved),
                None => kept,
            };
            if !joined.decisions.is_empty() || !joined.proposals.is_empty() {
                chats.ideas.insert((project.clone(), into.clone()), joined);
            }
            self.move_spec(project, from, into, decisions);
            for entry in self.items().values_mut() {
                let moved = entry
                    .item
                    .links
                    .decided_in
                    .as_ref()
                    .filter(|id| id.work() == from)
                    .map(|id| DecisionId::of(into, id.number().saturating_add(decisions)));
                if moved.is_some() {
                    entry.item.links.decided_in = moved;
                    entry.revision = entry.revision.next();
                }
            }
            Ok(())
        }))
    }

    fn set_archived(
        &self,
        project: &ProjectId,
        work: &[WorkId],
        archived: bool,
    ) -> impl Future<Output = Result<(), ChatWriteError>> {
        ready(self.chat_write(|chats| {
            if work.iter().any(|id| !chats.has_work(project, id)) {
                return Err(ChatWriteError::UnknownWork);
            }
            for stored in &mut chats.work {
                if &stored.project == project && work.contains(&stored.id) {
                    stored.archived = archived;
                }
            }
            Ok(())
        }))
    }

    fn remove_work(
        &self,
        project: &ProjectId,
        work: &WorkId,
    ) -> impl Future<Output = Result<(), ChatWriteError>> {
        ready(self.chat_write(|chats| {
            if !chats.has_work(project, work) {
                return Err(ChatWriteError::UnknownWork);
            }
            chats
                .work
                .retain(|stored| !(&stored.project == project && &stored.id == work));
            chats
                .messages
                .retain(|(of, message)| !(of == project && &message.work == work));
            chats.ideas.remove(&(project.clone(), work.clone()));
            self.drop_waits(|feature| &feature.project == project && &feature.work == work);
            self.specs
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .retain(|(of, line)| !(of == project && line.id.work() == work));
            self.built
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .retain(|(of, note)| !(of == project && note.line.work() == work));
            Ok(())
        }))
    }

    fn remove_project(
        &self,
        project: &ProjectId,
    ) -> impl Future<Output = Result<(), ChatWriteError>> {
        ready(self.chat_write(|chats| {
            chats
                .projects
                .remove(project)
                .ok_or(ChatWriteError::UnknownProject)?;
            chats.suspensions.retain(|(of, _)| of != project);
            for entry in self.items().values_mut() {
                if entry.item.links.project.as_ref() == Some(project) {
                    entry.item.links.project = None;
                    entry.revision = entry.revision.next();
                }
            }
            chats.work.retain(|stored| &stored.project != project);
            chats.messages.retain(|(of, _)| of != project);
            chats.designs.retain(|(of, _)| of != project);
            chats.previews.retain(|(of, _)| of != project);
            chats.sign_offs.retain(|(of, _)| of != project);
            chats.gates.remove(project);
            chats.gate_changes.retain(|(of, _)| of != project);
            chats.ideas.retain(|(of, _), _| of != project);
            self.drop_waits(|feature| &feature.project == project);
            self.ideas
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .retain(|idea| &idea.project != project);
            self.idea_sources
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .remove(project);
            self.specs
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .retain(|(of, _)| of != project);
            self.built
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .retain(|(of, _)| of != project);
            self.aerie_off
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .retain(|(of, _)| of != project);
            self.aerie_acts
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .retain(|(of, _)| of != project);
            self.aerie_wakes
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .retain(|(of, _)| of != project);
            self.aerie_limits
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .retain(|(of, _)| of != project);
            Ok(())
        }))
    }
}

impl PresenceStore for InMemoryItemStore {
    fn note_plume(
        &self,
        presence: &PlumePresence,
    ) -> impl Future<Output = Result<(), ItemStoreError>> {
        let noted = self.available().map(|()| {
            self.plumes
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .insert(presence.plume.clone(), presence.clone());
        });
        ready(noted)
    }

    fn plumes(&self) -> impl Future<Output = Result<Vec<PlumePresence>, ItemStoreError>> {
        let noted = self.available().map(|()| {
            let plumes = self.plumes.lock().unwrap_or_else(PoisonError::into_inner);
            plumes.values().cloned().collect()
        });
        ready(noted)
    }
}

impl AerieStore for InMemoryItemStore {
    fn aerie_switches(
        &self,
        project: &ProjectId,
    ) -> impl Future<Output = Result<AerieSwitches, ItemStoreError>> {
        ready(self.available().map(|()| {
            let off = self
                .aerie_off
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            AerieSwitches::turned_off(
                off.iter()
                    .filter(|(held, _)| held == project)
                    .map(|(_, kind)| *kind),
            )
        }))
    }

    fn set_aerie_allowed(
        &self,
        project: &ProjectId,
        kind: AerieKind,
        allowed: bool,
    ) -> impl Future<Output = Result<(), ItemStoreError>> {
        ready(self.available().map(|()| {
            let mut off = self
                .aerie_off
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            off.retain(|(held, turned)| !(held == project && *turned == kind));
            if !allowed {
                off.push((project.clone(), kind));
            }
        }))
    }

    fn record_aerie_act(
        &self,
        project: &ProjectId,
        act: &AerieAct,
    ) -> impl Future<Output = Result<bool, ItemStoreError>> {
        ready(self.available().map(|()| {
            let off = self
                .aerie_off
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            if off.contains(&(project.clone(), act.kind)) {
                return false;
            }
            self.aerie_acts
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push((project.clone(), act.clone()));
            true
        }))
    }

    fn aerie_limit(
        &self,
        project: &ProjectId,
    ) -> impl Future<Output = Result<u32, ItemStoreError>> {
        ready(self.available().map(|()| {
            let limits = self
                .aerie_limits
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            limits
                .iter()
                .find(|(held, _)| held == project)
                .map_or(DEFAULT_WAKES_A_DAY, |(_, limit)| *limit)
        }))
    }

    fn set_aerie_limit(
        &self,
        project: &ProjectId,
        wakes_a_day: u32,
    ) -> impl Future<Output = Result<(), ItemStoreError>> {
        ready(self.available().map(|()| {
            let mut limits = self
                .aerie_limits
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            limits.retain(|(held, _)| held != project);
            limits.push((project.clone(), wakes_a_day));
        }))
    }

    fn aerie_wakes(
        &self,
        project: &ProjectId,
    ) -> impl Future<Output = Result<Vec<AerieWake>, ItemStoreError>> {
        ready(self.available().map(|()| {
            let wakes = self
                .aerie_wakes
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            let mut kept: Vec<AerieWake> = wakes
                .iter()
                .filter(|(held, _)| held == project)
                .map(|(_, wake)| wake.clone())
                .collect();
            kept.sort_by(|a, b| (a.at, &a.key).cmp(&(b.at, &b.key)));
            kept
        }))
    }

    fn keep_aerie_wake(
        &self,
        project: &ProjectId,
        wake: &AerieWake,
    ) -> impl Future<Output = Result<bool, ItemStoreError>> {
        ready(self.available().map(|()| {
            let mut wakes = self
                .aerie_wakes
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            let known = wakes
                .iter()
                .any(|(held, kept)| held == project && kept.key == wake.key);
            if !known {
                wakes.push((project.clone(), wake.clone()));
            }
            !known
        }))
    }

    fn aerie_acts(
        &self,
        project: &ProjectId,
        most: usize,
    ) -> impl Future<Output = Result<Vec<AerieAct>, ItemStoreError>> {
        ready(self.available().map(|()| {
            let acts = self
                .aerie_acts
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            acts.iter()
                .rev()
                .filter(|(held, _)| held == project)
                .map(|(_, act)| act.clone())
                .take(most)
                .collect()
        }))
    }
}

impl WorkWaitStore for InMemoryItemStore {
    fn work_waits(&self) -> impl Future<Output = Result<Vec<WorkWait>, ItemStoreError>> {
        ready(self.available().map(|()| {
            self.waits
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clone()
        }))
    }

    fn add_work_wait(
        &self,
        wait: &WorkWait,
        held: &[WorkWait],
    ) -> impl Future<Output = Result<(), UpdateError>> {
        let result = match self.available() {
            Err(ItemStoreError::Unavailable(fault)) => Err(UpdateError::Unavailable(fault)),
            Ok(()) if self.take_stale() => Err(UpdateError::Stale),
            Ok(()) => {
                let mut waits = self.waits.lock().unwrap_or_else(PoisonError::into_inner);
                let unchanged =
                    waits.len() == held.len() && held.iter().all(|link| waits.contains(link));
                if unchanged {
                    if !waits.contains(wait) {
                        waits.push(wait.clone());
                    }
                    Ok(())
                } else {
                    Err(UpdateError::Stale)
                }
            }
        };
        ready(result)
    }

    fn remove_work_wait(
        &self,
        wait: &WorkWait,
    ) -> impl Future<Output = Result<bool, ItemStoreError>> {
        ready(self.available().map(|()| {
            let mut waits = self.waits.lock().unwrap_or_else(PoisonError::into_inner);
            let before = waits.len();
            waits.retain(|link| link != wait);
            waits.len() != before
        }))
    }
}

impl SpecStore for InMemoryItemStore {
    fn spec(
        &self,
        project: &ProjectId,
        work: &WorkId,
    ) -> impl Future<Output = Result<Vec<SpecLine>, ItemStoreError>> {
        let read = self.available().map(|()| {
            let specs = self.specs.lock().unwrap_or_else(PoisonError::into_inner);
            let mut own: Vec<SpecLine> = specs
                .iter()
                .filter(|(of, line)| of == project && line.id.work() == work)
                .map(|(_, line)| line.clone())
                .collect();
            own.sort_by_key(|line| line.id.number());
            own
        });
        ready(read)
    }

    fn add_spec_line(
        &self,
        project: &ProjectId,
        line: &SpecLine,
    ) -> impl Future<Output = Result<(), UpdateError>> {
        let written = match self.available() {
            Err(ItemStoreError::Unavailable(fault)) => Err(UpdateError::Unavailable(fault)),
            Ok(()) => {
                let mut specs = self.specs.lock().unwrap_or_else(PoisonError::into_inner);
                if self.take_stale()
                    || specs
                        .iter()
                        .any(|(of, held)| of == project && held.id == line.id)
                {
                    Err(UpdateError::Stale)
                } else {
                    specs.push((project.clone(), line.clone()));
                    Ok(())
                }
            }
        };
        ready(written)
    }

    fn add_spec_rewrite(
        &self,
        project: &ProjectId,
        line: &SpecLineId,
        held: usize,
        wording: &SpecWording,
    ) -> impl Future<Output = Result<(), UpdateError>> {
        let written = match self.available() {
            Err(ItemStoreError::Unavailable(fault)) => Err(UpdateError::Unavailable(fault)),
            Ok(()) if self.take_stale() => Err(UpdateError::Stale),
            Ok(()) => {
                let mut specs = self.specs.lock().unwrap_or_else(PoisonError::into_inner);
                match specs.iter_mut().find(|(of, known)| {
                    of == project && &known.id == line && known.rewrites.len() == held
                }) {
                    Some((_, known)) => {
                        known.rewrites.push(wording.clone());
                        Ok(())
                    }
                    None => Err(UpdateError::Stale),
                }
            }
        };
        ready(written)
    }

    fn built_differently(
        &self,
        project: &ProjectId,
        work: &WorkId,
    ) -> impl Future<Output = Result<Vec<BuiltDifferently>, ItemStoreError>> {
        let read = self.available().map(|()| {
            let built = self.built.lock().unwrap_or_else(PoisonError::into_inner);
            let mut own: Vec<BuiltDifferently> = built
                .iter()
                .filter(|(of, note)| of == project && note.line.work() == work)
                .map(|(_, note)| note.clone())
                .collect();
            own.sort_by_key(|note| note.at);
            own
        });
        ready(read)
    }

    fn add_built_differently(
        &self,
        project: &ProjectId,
        built: &BuiltDifferently,
    ) -> impl Future<Output = Result<(), UpdateError>> {
        let written = match self.available() {
            Err(ItemStoreError::Unavailable(fault)) => Err(UpdateError::Unavailable(fault)),
            Ok(()) => {
                let mut notes = self.built.lock().unwrap_or_else(PoisonError::into_inner);
                if self.take_stale()
                    || notes.iter().any(|(of, held)| {
                        of == project && held.line == built.line && held.item == built.item
                    })
                {
                    Err(UpdateError::Stale)
                } else {
                    notes.push((project.clone(), built.clone()));
                    Ok(())
                }
            }
        };
        ready(written)
    }
}

impl UsageStore for InMemoryItemStore {
    fn begin_step(
        &self,
        item: &ItemName,
        kind: StepKind,
        at: UnixMillis,
    ) -> impl Future<Output = Result<(), ItemStoreError>> {
        let begun = self.available().map(|()| {
            let mut steps = self.steps.lock().unwrap_or_else(PoisonError::into_inner);
            let open = steps
                .iter()
                .any(|(named, step)| named == item && step.kind == kind && step.ended_at.is_none());
            if !open {
                steps.push((
                    item.clone(),
                    MarkedStep {
                        kind,
                        started_at: at,
                        ended_at: None,
                    },
                ));
            }
        });
        ready(begun)
    }

    fn end_steps(
        &self,
        item: &ItemName,
        kind: StepKind,
        at: UnixMillis,
    ) -> impl Future<Output = Result<(), ItemStoreError>> {
        let ended = self.available().map(|()| {
            let mut steps = self.steps.lock().unwrap_or_else(PoisonError::into_inner);
            for (_, step) in steps
                .iter_mut()
                .filter(|(named, step)| named == item && step.kind == kind)
                .filter(|(_, step)| step.ended_at.is_none())
            {
                step.ended_at = Some(at);
            }
        });
        ready(ended)
    }

    fn marked_steps(
        &self,
        item: &ItemName,
    ) -> impl Future<Output = Result<Vec<MarkedStep>, ItemStoreError>> {
        let found = self.available().map(|()| {
            let steps = self.steps.lock().unwrap_or_else(PoisonError::into_inner);
            let mut mine: Vec<MarkedStep> = steps
                .iter()
                .filter(|(named, _)| named == item)
                .map(|(_, step)| step.clone())
                .collect();
            mine.sort_by_key(|step| (step.started_at, step.kind));
            mine
        });
        ready(found)
    }

    fn keep_pictures(
        &self,
        item: &ItemName,
        at: UnixMillis,
        pictures: &[Line],
    ) -> impl Future<Output = Result<(), ItemStoreError>> {
        let kept = self.available().map(|()| {
            let mut landed = self.pictures.lock().unwrap_or_else(PoisonError::into_inner);
            if !landed.iter().any(|one| &one.item == item) && !pictures.is_empty() {
                let mut sorted = pictures.to_vec();
                sorted.sort();
                sorted.dedup();
                landed.push(LandedPictures {
                    item: item.clone(),
                    at,
                    pictures: sorted,
                });
            }
        });
        ready(kept)
    }

    fn landed_pictures(
        &self,
        since: UnixMillis,
    ) -> impl Future<Output = Result<Vec<LandedPictures>, ItemStoreError>> {
        let found = self.available().map(|()| {
            let landed = self.pictures.lock().unwrap_or_else(PoisonError::into_inner);
            let mut recent: Vec<LandedPictures> = landed
                .iter()
                .filter(|one| one.at >= since)
                .cloned()
                .collect();
            recent.sort_by(|a, b| (a.at, &a.item).cmp(&(b.at, &b.item)));
            recent
        });
        ready(found)
    }

    fn record_usage(
        &self,
        usage: &SessionUsage,
    ) -> impl Future<Output = Result<(), ItemStoreError>> {
        let recorded = self.available().map(|()| {
            let mut runs = self.usages.lock().unwrap_or_else(PoisonError::into_inner);
            let same = |run: &SessionUsage| {
                (&run.item, &run.plume, &run.session, run.started_at)
                    == (&usage.item, &usage.plume, &usage.session, usage.started_at)
            };
            match runs.iter_mut().find(|run| same(run)) {
                Some(run) => *run = usage.clone(),
                None => runs.push(usage.clone()),
            }
        });
        ready(recorded)
    }

    fn usages(
        &self,
        item: &ItemName,
    ) -> impl Future<Output = Result<Vec<SessionUsage>, ItemStoreError>> {
        let found = self.available().map(|()| {
            let runs = self.usages.lock().unwrap_or_else(PoisonError::into_inner);
            let mut mine: Vec<SessionUsage> = runs
                .iter()
                .filter(|run| &run.item == item)
                .cloned()
                .collect();
            mine.sort_by_key(|run| run.started_at);
            mine
        });
        ready(found)
    }

    fn record_design_usage(
        &self,
        usage: &DesignUsage,
    ) -> impl Future<Output = Result<(), ItemStoreError>> {
        let recorded = self.available().map(|()| {
            let mut runs = self
                .design_usages
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            let same = |run: &DesignUsage| {
                (&run.work, &run.plume, &run.session, run.started_at)
                    == (&usage.work, &usage.plume, &usage.session, usage.started_at)
            };
            match runs.iter_mut().find(|run| same(run)) {
                Some(run) => *run = usage.clone(),
                None => runs.push(usage.clone()),
            }
        });
        ready(recorded)
    }

    fn design_usages(
        &self,
        work: &WorkId,
    ) -> impl Future<Output = Result<Vec<DesignUsage>, ItemStoreError>> {
        let found = self.available().map(|()| {
            let runs = self
                .design_usages
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            let mut mine: Vec<DesignUsage> = runs
                .iter()
                .filter(|run| &run.work == work)
                .cloned()
                .collect();
            mine.sort_by_key(|run| run.started_at);
            mine
        });
        ready(found)
    }

    fn usages_since(
        &self,
        since: UnixMillis,
    ) -> impl Future<Output = Result<Vec<SessionUsage>, ItemStoreError>> {
        let found = self.available().map(|()| {
            let runs = self.usages.lock().unwrap_or_else(PoisonError::into_inner);
            let mut recent: Vec<SessionUsage> = runs
                .iter()
                .filter(|run| run.started_at >= since)
                .cloned()
                .collect();
            recent.sort_by_key(|run| run.started_at);
            recent
        });
        ready(found)
    }

    fn design_usages_since(
        &self,
        since: UnixMillis,
    ) -> impl Future<Output = Result<Vec<DesignUsage>, ItemStoreError>> {
        let found = self.available().map(|()| {
            let runs = self
                .design_usages
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            let mut recent: Vec<DesignUsage> = runs
                .iter()
                .filter(|run| run.started_at >= since)
                .cloned()
                .collect();
            recent.sort_by_key(|run| run.started_at);
            recent
        });
        ready(found)
    }

    fn prices(&self) -> impl Future<Output = Result<Vec<ModelPrice>, ItemStoreError>> {
        let found = self.available().map(|()| {
            let prices = self.prices.lock().unwrap_or_else(PoisonError::into_inner);
            prices.values().cloned().collect()
        });
        ready(found)
    }

    fn replace_price(
        &self,
        price: &ModelPrice,
    ) -> impl Future<Output = Result<(), ItemStoreError>> {
        let kept = self.available().map(|()| {
            self.prices
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .insert(price.model.clone(), price.clone());
        });
        ready(kept)
    }
}

impl ItemStore for InMemoryItemStore {
    fn get(&self, name: &ItemName) -> impl Future<Output = Result<Option<Stored>, ItemStoreError>> {
        ready(self.get_now(name))
    }

    fn detail(
        &self,
        name: &ItemName,
    ) -> impl Future<Output = Result<Option<Detail>, ItemStoreError>> {
        ready(self.detail_now(name))
    }

    fn list(&self) -> impl Future<Output = Result<Vec<Stored>, ItemStoreError>> {
        ready(self.list_now())
    }

    fn question(
        &self,
        id: &QuestionId,
    ) -> impl Future<Output = Result<Option<Question>, ItemStoreError>> {
        let questions = self.questions_now();
        ready(questions.map(|all| all.into_iter().find(|question| &question.id == id)))
    }

    fn questions(
        &self,
        most_settled: usize,
    ) -> impl Future<Output = Result<Vec<Question>, ItemStoreError>> {
        ready(self.latest_questions(most_settled))
    }

    fn insert(&self, item: &Item) -> impl Future<Output = Result<(), InsertError>> {
        ready(self.insert_now(item))
    }

    fn update(
        &self,
        item: &Item,
        expected: Revision,
    ) -> impl Future<Output = Result<(), UpdateError>> {
        ready(self.apply_now(&[Change::to(item.clone(), Some(expected))]))
    }

    fn take(
        &self,
        item: &Item,
        plume: &PlumeName,
        now: UnixMillis,
        expected: Revision,
    ) -> impl Future<Output = Result<(), TakeError>> {
        ready(self.take_now(item, plume, now, expected))
    }

    fn apply(&self, changes: &[Change]) -> impl Future<Output = Result<(), UpdateError>> {
        ready(self.apply_now(changes))
    }

    fn delete(
        &self,
        changes: &[Change],
        items: &[(ItemName, Revision)],
    ) -> impl Future<Output = Result<(), UpdateError>> {
        ready(self.delete_now(changes, items))
    }

    fn asked_for_work(
        &self,
        asked: &[WorkAsked],
    ) -> impl Future<Output = Result<(), ItemStoreError>> {
        let noted = self.available().map(|()| {
            let mut known = self.asked.lock().unwrap_or_else(PoisonError::into_inner);
            for one in asked {
                known.insert(one.repo.clone(), one.at);
            }
        });
        ready(noted)
    }

    fn work_asked(&self) -> impl Future<Output = Result<Vec<WorkAsked>, ItemStoreError>> {
        let seen = self.available().map(|()| {
            let known = self.asked.lock().unwrap_or_else(PoisonError::into_inner);
            known
                .iter()
                .map(|(repo, at)| WorkAsked {
                    repo: repo.clone(),
                    at: *at,
                })
                .collect()
        });
        ready(seen)
    }
}

impl IdeaStore for InMemoryItemStore {
    fn idea_sources(
        &self,
    ) -> impl Future<Output = Result<Vec<(IdeaSource, Option<String>)>, ItemStoreError>> {
        ready(self.available().map(|()| {
            self.idea_sources
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .values()
                .cloned()
                .collect()
        }))
    }

    fn keep_idea_source(
        &self,
        source: &IdeaSource,
    ) -> impl Future<Output = Result<bool, ItemStoreError>> {
        ready(self.available().and_then(|()| {
            let known = self.chat_read(|chats| chats.projects.contains_key(&source.project))?;
            if known {
                self.idea_sources
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .insert(source.project.clone(), (source.clone(), None));
                self.ideas
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .retain(|idea| idea.project != source.project);
            }
            Ok(known)
        }))
    }

    fn drop_idea_source(
        &self,
        project: &ProjectId,
    ) -> impl Future<Output = Result<bool, ItemStoreError>> {
        ready(self.available().map(|()| {
            self.ideas
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .retain(|idea| &idea.project != project);
            self.idea_sources
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .remove(project)
                .is_some()
        }))
    }

    fn keep_idea_tag(
        &self,
        project: &ProjectId,
        tag: Option<&str>,
    ) -> impl Future<Output = Result<(), ItemStoreError>> {
        ready(self.available().map(|()| {
            if let Some((_, kept)) = self
                .idea_sources
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .get_mut(project)
            {
                *kept = tag.map(str::to_owned);
            }
        }))
    }

    fn ideas(
        &self,
        project: &ProjectId,
    ) -> impl Future<Output = Result<Vec<Idea>, ItemStoreError>> {
        ready(self.available().map(|()| {
            let mut ideas: Vec<Idea> = self
                .ideas
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .iter()
                .filter(|idea| &idea.project == project)
                .cloned()
                .collect();
            ideas.sort_by_key(|idea| idea.number);
            ideas
        }))
    }

    fn swap_idea(
        &self,
        previous: Option<&Idea>,
        next: &Idea,
    ) -> impl Future<Output = Result<(), UpdateError>> {
        let result = match self.available() {
            Err(ItemStoreError::Unavailable(fault)) => Err(UpdateError::Unavailable(fault)),
            Ok(()) if self.take_stale() => Err(UpdateError::Stale),
            Ok(()) => {
                let mut ideas = self.ideas.lock().unwrap_or_else(PoisonError::into_inner);
                let at = ideas
                    .iter_mut()
                    .find(|idea| idea.project == next.project && idea.number == next.number);
                match (at, previous) {
                    (None, None) => {
                        ideas.push(next.clone());
                        Ok(())
                    }
                    (Some(kept), Some(previous)) if &*kept == previous => {
                        *kept = next.clone();
                        Ok(())
                    }
                    (None | Some(_), Some(_)) | (Some(_), None) => Err(UpdateError::Stale),
                }
            }
        };
        ready(result)
    }
}
