use std::collections::BTreeMap;

use plumage_backend_domain::{Item, Lease, take_work};
use plumage_kernel::{
    ChatMessage, Decision, Fault, FeatureItem, ItemName, PlumeName, Project, Question, Stage,
    ThreadId, Title, Work, WorkId, WorkState,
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
    /// In the order the work was added.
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
            return self.brief(project, work, &siblings).await.map(Some);
        }
        Err(TakeWorkError::Contended)
    }

    async fn brief(
        &self,
        project: Project,
        work: Work,
        siblings: &[Work],
    ) -> Result<WorkBrief, TakeWorkError> {
        let messages = self
            .store
            .chat_messages(&project.id, Some(&work.id))
            .await
            .map_err(unreadable)?;
        let thread = match ThreadId::parse(work.id.as_str()) {
            Ok(id) => self.store.thread(&id).await.map_err(unreadable)?,
            Err(_) => None,
        };
        let listed = self.store.list().await.map_err(unreadable)?;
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
        let mut questions: Vec<Question> = self
            .store
            .questions(0)
            .await
            .map_err(unreadable)?
            .into_iter()
            .filter(|question| {
                !matches!(question.stage(), Stage::Settled(_))
                    && featured.iter().any(|item| item.name == question.item)
            })
            .collect();
        if let Some(id) = &work.waiting
            && questions.iter().all(|question| &question.id != id)
            && let Some(question) = self.store.question(id).await.map_err(unreadable)?
        {
            questions.push(question);
        }
        let others = siblings
            .iter()
            .filter(|other| {
                other.id != work.id && other.state == WorkState::Open && !other.archived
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
}

fn unreadable(error: ItemStoreError) -> TakeWorkError {
    match error {
        ItemStoreError::Unavailable(fault) => TakeWorkError::Unavailable(fault),
    }
}
