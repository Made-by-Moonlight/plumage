use std::collections::BTreeMap;

use plumage_backend_domain::{Assignee, Item, Lease, take_work};
use plumage_kernel::{
    ChatMessage, Decision, Fault, FeatureItem, ItemName, PlumeName, PlumePresence, PlumeRole,
    Project, ProjectId, Question, Stage, Title, Work, WorkId, WorkState,
};

use crate::brain_brief::item_state;
use crate::{
    ChatStore, ChatWriteError, Clock, IdeaStore, ItemStore, ItemStoreError, MAX_ATTEMPTS,
    PresenceStore, work_ideas,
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
    /// Those recorded in the work, in the order they were recorded.
    pub decisions: Vec<Decision>,
    /// Oldest first.
    pub messages: Vec<ChatMessage>,
    /// The board items sent from the work, with where each stands.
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
/// is never taken. In a suspended project it only answers what a person wrote: an idea said from a
/// tracker before that waits. Asking is also how people see that a designer is around, so it is noted every
/// time, with the repos, tags and craft it asked with.
pub struct TakeWork<'a, S, C> {
    pub store: &'a S,
    pub clock: &'a C,
    pub lease: &'a Lease,
}

impl<S: ChatStore + ItemStore + PresenceStore + IdeaStore, C: Clock> TakeWork<'_, S, C> {
    async fn to_answer(
        &self,
        project: &Project,
        plume: &PlumeName,
    ) -> Result<Vec<Work>, ItemStoreError> {
        let mut work = self.store.project_work(&project.id).await?;
        if let Some(suspension) = &project.suspended {
            let ideas = self.store.ideas(&project.id).await?;
            for found in &mut work {
                let is_idea = ideas
                    .iter()
                    .any(|idea| idea.work.as_ref() == Some(&found.id));
                let waits = found.awaited.as_ref().is_some_and(|awaited| {
                    let answering = awaited.hold.as_ref().is_some_and(|hold| &hold.by == plume);
                    awaited.asked_at <= suspension.at && !answering
                });
                if is_idea && waits {
                    found.awaited = None;
                }
            }
        }
        Ok(work)
    }

    pub async fn run(&self, designer: &Assignee) -> Result<Option<WorkBrief>, TakeWorkError> {
        let now = self.clock.now();
        let plume = &designer.plume;
        let presence = PlumePresence {
            craft: designer.craft.clone(),
            plume: plume.clone(),
            role: PlumeRole::Designer,
            repos: designer.repos.clone(),
            tags: designer.tags.clone(),
            asked_at: now,
        };
        self.store.note_plume(&presence).await.map_err(unreadable)?;
        for _ in 0..MAX_ATTEMPTS {
            let projects = ChatStore::projects(self.store).await.map_err(unreadable)?;
            let mut stored = Vec::new();
            for project in &projects {
                stored.extend(self.to_answer(project, plume).await.map_err(unreadable)?);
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

pub(crate) async fn work_brief<S: ChatStore + ItemStore>(
    store: &S,
    project: Project,
    work: Work,
    siblings: &[Work],
) -> Result<WorkBrief, ItemStoreError> {
    let messages = store.chat_messages(&project.id, Some(&work.id)).await?;
    let ideas = work_ideas(store, &project.id, &work.id).await?;
    let listed = store.list().await?;
    let items: BTreeMap<&ItemName, &Item> = listed
        .iter()
        .map(|stored| (&stored.item.name, &stored.item))
        .collect();
    let mut featured: Vec<FeatureItem> = ideas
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
    let own = items.get(&ItemName::from_work(&work.id)).filter(|item| {
        item.links.decided_in.is_none() && item.links.project.as_ref() == Some(&project.id)
    });
    if let Some(item) = own
        && featured.iter().all(|sent| sent.name != item.name)
    {
        featured.push(FeatureItem {
            name: item.name.clone(),
            title: item.title.clone(),
            state: item_state(item),
        });
    }
    let decisions = ideas.decisions;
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

impl<S: ChatStore + ItemStore> ReadWorkBrief<'_, S> {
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
