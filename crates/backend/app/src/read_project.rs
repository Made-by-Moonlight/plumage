use std::collections::{BTreeMap, BTreeSet};

use plumage_backend_domain::Item;
use plumage_kernel::{
    ChatMessage, Fault, ItemName, Project, ProjectId, ThreadId, UnixMillis, Work, WorkId,
    WorkIdeas, WorkState,
};

use crate::list_questions::asked_about;
use crate::{AskedQuestion, ChatStore, Clock, ItemStore, ItemStoreError};

/// A piece of work that is open, or archived when archived work was asked for, with the question of a plume that waits on a person for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenWork {
    pub work: Work,
    pub asked: Option<AskedQuestion>,
}

/// What a person sees of a project: its open work with the questions waiting, and its chat.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectView {
    pub now: UnixMillis,
    pub project: Project,
    /// In the order the work was added.
    pub open: Vec<OpenWork>,
    /// Oldest first; of one piece of work when the view was filtered by it.
    pub messages: Vec<ChatMessage>,
    /// The decisions, proposals and sent items of the work the view shows, where it has any.
    pub ideas: Vec<WorkIdeas>,
}

#[derive(Debug, thiserror::Error)]
pub enum ReadProjectError {
    #[error("there is no project with this id")]
    UnknownProject,
    #[error("the project has no work with this id")]
    UnknownWork,
    #[error("the board is unavailable")]
    Unavailable(#[source] Fault),
}

/// Lists a project's open work and the questions waiting on a person, with its chat, whole or
/// filtered by one piece of work. Work that is done can be filtered by too. Archived work, with its
/// messages, is left out of the whole chat and of the work unless it is asked for; filtering by it
/// shows its messages either way.
pub struct ReadProject<'a, S, C> {
    pub store: &'a S,
    pub clock: &'a C,
}

impl<S: ChatStore + ItemStore, C: Clock> ReadProject<'_, S, C> {
    pub async fn run(
        &self,
        project: &ProjectId,
        only: Option<&WorkId>,
        archived: bool,
    ) -> Result<ProjectView, ReadProjectError> {
        let now = self.clock.now();
        let projects = ChatStore::projects(self.store).await.map_err(unavailable)?;
        let Some(found) = projects.into_iter().find(|found| &found.id == project) else {
            return Err(ReadProjectError::UnknownProject);
        };
        let all_work = self
            .store
            .project_work(project)
            .await
            .map_err(unavailable)?;
        if only.is_some_and(|only| all_work.iter().all(|work| &work.id != only)) {
            return Err(ReadProjectError::UnknownWork);
        }
        let messages = self
            .store
            .chat_messages(project, only)
            .await
            .map_err(unavailable)?
            .into_iter()
            .filter(|message| {
                only.is_some()
                    || archived
                    || all_work
                        .iter()
                        .any(|work| work.id == message.work && !work.archived)
            })
            .collect();
        let ideas = self
            .store
            .work_ideas(project)
            .await
            .map_err(unavailable)?
            .into_iter()
            .filter(|ideas| match only {
                Some(only) => &ideas.work == only,
                None => {
                    archived
                        || all_work
                            .iter()
                            .any(|work| work.id == ideas.work && !work.archived)
                }
            })
            .collect();
        let open = open_work(self.store, all_work, now, archived).await?;
        Ok(ProjectView {
            now,
            project: found,
            open,
            messages,
            ideas,
        })
    }
}

fn unavailable(error: ItemStoreError) -> ReadProjectError {
    match error {
        ItemStoreError::Unavailable(fault) => ReadProjectError::Unavailable(fault),
    }
}

pub(crate) async fn open_work<S: ChatStore + ItemStore>(
    store: &S,
    all_work: Vec<Work>,
    now: UnixMillis,
    archived: bool,
) -> Result<Vec<OpenWork>, ReadProjectError> {
    let listed = store.list().await.map_err(unavailable)?;
    let items: BTreeMap<&ItemName, &Item> = listed
        .iter()
        .map(|stored| (&stored.item.name, &stored.item))
        .collect();
    let mut open = Vec::new();
    for work in all_work.into_iter().filter(|work| {
        if work.archived {
            archived
        } else {
            work.state == WorkState::Open
        }
    }) {
        let mut asked = None;
        if let Some(id) = &work.waiting {
            let question = store.question(id).await.map_err(unavailable)?;
            asked = question.and_then(|question| asked_about(question, &items, now));
        }
        open.push(OpenWork { work, asked });
    }
    Ok(open)
}

/// The threads whose work is archived, which designers and counts leave out. Work and its thread
/// share an id.
pub(crate) async fn archived_threads<S: ChatStore>(
    store: &S,
) -> Result<BTreeSet<ThreadId>, ItemStoreError> {
    let mut archived = BTreeSet::new();
    for project in ChatStore::projects(store).await? {
        for work in store.project_work(&project.id).await? {
            if work.archived
                && let Ok(id) = ThreadId::parse(work.id.as_str())
            {
                archived.insert(id);
            }
        }
    }
    Ok(archived)
}
