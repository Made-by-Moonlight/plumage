use std::collections::BTreeMap;

use plumage_backend_domain::{Item, Lease, take_work};
use plumage_kernel::{
    ChatMessage, Decision, Fault, FeatureItem, ItemName, PlumeName, Project, ProjectId, Question,
    Stage, ThreadId, Title, Work, WorkId, WorkState,
};

use crate::brain_brief::item_state;
use crate::{
    ChatStore, ChatWriteError, Clock, ItemStore, ItemStoreError, MAX_ATTEMPTS, ThreadStore,
};

/// One line about a piece of work the designer is not answering in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OtherWork {
    pub id: WorkId,
    pub label: Title,
}

/// What a designer needs to answer in one piece of work: its decisions, messages, items and open
/// questions, and a line for each other piece of work that is open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkBrief {
    pub project: Project,
    pub work: Work,
    /// Those of the thread that shares the work's id, in the order they were recorded.
    pub decisions: Vec<Decision>,
    /// Oldest first.
    pub messages: Vec<ChatMessage>,
    /// The board items sent from that thread, with where each stands.
    pub items: Vec<FeatureItem>,
    /// The questions about those items that are not settled, and the one the work waits on.
    pub questions: Vec<Question>,
    /// In the order the work was added, leaving out work that keeps a message not filed yet.
    pub others: Vec<OtherWork>,
}

#[derive(Debug, thiserror::Error)]
pub enum TakeWorkError {
    #[error("other plumes kept taking work; try again")]
    Contended,
    #[error("the chat is unavailable")]
    Unavailable(#[source] Fault),
}

/// Gives a designer plume the one piece of work it answers in now, held for it on a lease: the
/// one it holds, or else the one that waited longest, in any project. Archived and finished work
/// is never taken.
pub struct TakeWork<'a, S, C> {
    pub store: &'a S,
    pub clock: &'a C,
    pub lease: &'a Lease,
}

impl<S: ChatStore + ItemStore + ThreadStore, C: Clock> TakeWork<'_, S, C> {
    pub async fn run(&self, plume: &PlumeName) -> Result<Option<WorkBrief>, TakeWorkError> {
        let now = self.clock.now();
        for _ in 0..MAX_ATTEMPTS {
            let projects = ChatStore::projects(self.store).await.map_err(unreadable)?;
            let mut stored = Vec::new();
            for project in &projects {
                stored.extend(
                    self.store
                        .project_work(&project.id)
                        .await
                        .map_err(unreadable)?,
                );
            }
            let Some((taken, awaited)) = take_work(&stored, plume, now, self.lease) else {
                return Ok(None);
            };
            let swapped = self
                .store
                .swap_awaited(
                    &taken.project,
                    &taken.id,
                    taken.awaited.as_ref(),
                    Some(&awaited),
                )
                .await;
            match swapped {
                Ok(()) => {}
                Err(ChatWriteError::Changed) => continue,
                Err(ChatWriteError::Unavailable(fault)) => {
                    return Err(TakeWorkError::Unavailable(fault));
                }
                Err(
                    error @ (ChatWriteError::AlreadyExists
                    | ChatWriteError::UnknownProject
                    | ChatWriteError::UnknownWork),
                ) => return Err(TakeWorkError::Unavailable(Fault::new(error))),
            }
            let mut work = taken.clone();
            work.awaited = Some(awaited);
            let Some(project) = projects.into_iter().find(|found| found.id == work.project) else {
                return Ok(None);
            };
            let siblings: Vec<Work> = stored
                .into_iter()
                .filter(|found| found.project == work.project)
                .collect();
            return work_brief(self.store, project, work, &siblings)
                .await
                .map(Some)
                .map_err(unreadable);
        }
        Err(TakeWorkError::Contended)
    }
}

fn unreadable(error: ItemStoreError) -> TakeWorkError {
    match error {
        ItemStoreError::Unavailable(fault) => TakeWorkError::Unavailable(fault),
    }
}

pub(crate) async fn work_brief<S: ChatStore + ItemStore + ThreadStore>(
    store: &S,
    project: Project,
    work: Work,
    siblings: &[Work],
) -> Result<WorkBrief, ItemStoreError> {
    let messages = store.chat_messages(&project.id, Some(&work.id)).await?;
    let thread = match ThreadId::parse(work.id.as_str()) {
        Ok(id) => store.thread(&id).await?,
        Err(_) => None,
    };
    let listed = store.list().await?;
    let items: BTreeMap<&ItemName, &Item> = listed
        .iter()
        .map(|stored| (&stored.item.name, &stored.item))
        .collect();
    let mut decisions = Vec::new();
    let mut featured = Vec::new();
    if let Some(stored) = thread {
        decisions = stored.thread.decisions;
        featured = stored
            .thread
            .sent
            .iter()
            .map(|sent| FeatureItem {
                name: sent.draft.name.clone(),
                title: sent.draft.title.clone(),
                state: items
                    .get(&sent.draft.name)
                    .map_or(plumage_kernel::FeatureItemState::Open, |item| {
                        item_state(item)
                    }),
            })
            .collect();
    }
    let mut questions: Vec<Question> = store
        .questions(0)
        .await?
        .into_iter()
        .filter(|question| {
            !matches!(question.stage(), Stage::Settled(_))
                && featured.iter().any(|item| item.name == question.item)
        })
        .collect();
    if let Some(id) = &work.waiting
        && questions.iter().all(|question| &question.id != id)
        && let Some(question) = store.question(id).await?
    {
        questions.push(question);
    }
    let others = siblings
        .iter()
        .filter(|other| {
            other.id != work.id
                && !other.id.is_unfiled()
                && other.state == WorkState::Open
                && !other.archived
        })
        .map(|other| OtherWork {
            id: other.id.clone(),
            label: other.label.clone(),
        })
        .collect();
    Ok(WorkBrief {
        project,
        work,
        decisions,
        messages,
        items: featured,
        questions,
        others,
    })
}

#[derive(Debug, thiserror::Error)]
pub enum ReadWorkBriefError {
    #[error("there is no project with this id")]
    UnknownProject,
    #[error("the project has no work with this id")]
    UnknownWork,
    #[error("the chat is unavailable")]
    Unavailable(#[source] Fault),
}

/// Reads the brief of one piece of work, without taking it or changing anything.
pub struct ReadWorkBrief<'a, S> {
    pub store: &'a S,
}

impl<S: ChatStore + ItemStore + ThreadStore> ReadWorkBrief<'_, S> {
    pub async fn run(
        &self,
        project: &ProjectId,
        work: &WorkId,
    ) -> Result<WorkBrief, ReadWorkBriefError> {
        let found = ChatStore::projects(self.store)
            .await
            .map_err(read_unavailable)?
            .into_iter()
            .find(|found| &found.id == project)
            .ok_or(ReadWorkBriefError::UnknownProject)?;
        let siblings = self
            .store
            .project_work(project)
            .await
            .map_err(read_unavailable)?;
        let this = siblings
            .iter()
            .find(|sibling| &sibling.id == work)
            .cloned()
            .ok_or(ReadWorkBriefError::UnknownWork)?;
        work_brief(self.store, found, this, &siblings)
            .await
            .map_err(read_unavailable)
    }
}

fn read_unavailable(error: ItemStoreError) -> ReadWorkBriefError {
    match error {
        ItemStoreError::Unavailable(fault) => ReadWorkBriefError::Unavailable(fault),
    }
}
