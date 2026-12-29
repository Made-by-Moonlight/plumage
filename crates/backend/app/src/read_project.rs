use plumage_backend_domain::{awaiting_sign_off, writing_designer};
use plumage_kernel::{
    ChatMessage, DesignVersion, Fault, PlumeName, Project, ProjectId, UnixMillis, Work, WorkId,
    WorkIdeas, WorkState,
};

use crate::waiting_questions::Placed;
use crate::{AskedQuestion, ChatStore, Clock, ItemStore, ItemStoreError};

/// A piece of work that is open, or archived when archived work was asked for, with the questions
/// of plumes that wait on a person for it, oldest first: the ones about the items it sent, the one
/// it waits on, and for the work for other questions those about items no other work sent.
/// Its chat is a thread: the first message starts it and every later one is a reply.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenWork {
    pub work: Work,
    pub asked: Vec<AskedQuestion>,
    /// The messages of the thread after the one that started it.
    pub replies: u32,
    /// The last of the replies; not set while there are none.
    pub latest_reply: Option<ChatMessage>,
    /// The designer that holds this work to write a reply now; not set when none does.
    pub designer: Option<PlumeName>,
    /// The latest version of each design made in this thread that waits for a person to sign it
    /// off: none of its versions is signed off, or a later one was drawn after the sign-off.
    pub awaiting_sign_off: Vec<DesignVersion>,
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
        let placed = Placed::find(self.store, now).await.map_err(unavailable)?;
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
        let open = open_work(self.store, project, all_work, &placed, now, archived).await?;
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
    project: &ProjectId,
    all_work: Vec<Work>,
    placed: &Placed,
    now: UnixMillis,
    archived: bool,
) -> Result<Vec<OpenWork>, ReadProjectError> {
    let versions = ChatStore::designs(store, project)
        .await
        .map_err(unavailable)?;
    let sign_offs = ChatStore::sign_offs(store, project)
        .await
        .map_err(unavailable)?;
    let unsigned = awaiting_sign_off(&versions, &sign_offs);
    let mut open = Vec::new();
    for mut work in all_work {
        work.archived &= !work.id.is_other_questions();
        let asked = placed.in_work(project, &work.id).to_vec();
        let thread = store
            .chat_messages(project, Some(&work.id))
            .await
            .map_err(unavailable)?;
        let shown = if work.id.is_other_questions() {
            !asked.is_empty() || !thread.is_empty()
        } else if work.archived {
            archived
        } else {
            work.state == WorkState::Open
        };
        if !shown {
            continue;
        }
        let replies = thread.len().saturating_sub(1);
        let latest_reply = thread.last().filter(|_| replies > 0).cloned();
        let designer = writing_designer(&work, now).cloned();
        let awaiting_sign_off = unsigned
            .iter()
            .filter(|version| {
                thread
                    .iter()
                    .any(|message| message.by == version.by && message.at == version.at)
            })
            .cloned()
            .collect();
        open.push(OpenWork {
            work,
            asked,
            replies: u32::try_from(replies).unwrap_or(u32::MAX),
            latest_reply,
            designer,
            awaiting_sign_off,
        });
    }
    Ok(open)
}
