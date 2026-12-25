use std::time::Duration;

use plumage_backend_domain::ask_designer;
use plumage_kernel::{
    ChatImage, ChatMessage, Fault, PlumeName, ProjectId, Prose, Title, UnixMillis, Work, WorkId,
    WorkState,
};

use crate::{ChatStore, ChatWriteError, Clock, ItemStoreError, MAX_ATTEMPTS};

const UNFILED_LABEL: &str = "Not filed yet";

#[derive(Debug, thiserror::Error)]
pub enum SayInProjectError {
    #[error("there is no project with this id")]
    UnknownProject,
    #[error("the project has no work with this id")]
    UnknownWork,
    #[error("the work is archived; bring it back to say more in it")]
    Archived,
    #[error("the chat is unavailable")]
    Unavailable(#[source] Fault),
}

/// A person says something in a thread of a project's chat, which then waits for the designer to
/// answer it unless the work is done. Said without naming a thread, it starts a new one, kept at
/// once under new untitled work, which waits for the designer to answer there and give it a title.
pub struct SayInProject<'a, S, C> {
    pub store: &'a S,
    pub clock: &'a C,
}

impl<S: ChatStore, C: Clock> SayInProject<'_, S, C> {
    pub async fn run(
        &self,
        project: &ProjectId,
        work: Option<&WorkId>,
        by: &PlumeName,
        text: &Prose,
        images: Vec<ChatImage>,
    ) -> Result<ChatMessage, SayInProjectError> {
        let at = self.clock.now();
        let projects = self.store.projects().await.map_err(|error| match error {
            ItemStoreError::Unavailable(fault) => SayInProjectError::Unavailable(fault),
        })?;
        if projects.iter().all(|known| &known.id != project) {
            return Err(SayInProjectError::UnknownProject);
        }
        let stored = self
            .store
            .project_work(project)
            .await
            .map_err(|error| match error {
                ItemStoreError::Unavailable(fault) => SayInProjectError::Unavailable(fault),
            })?;
        let work = match work {
            Some(work) => {
                if stored
                    .iter()
                    .any(|found| &found.id == work && found.archived)
                {
                    return Err(SayInProjectError::Archived);
                }
                work.clone()
            }
            None => self.unfiled(project, &stored, at).await?,
        };
        let work = &work;
        let message = ChatMessage {
            work: work.clone(),
            by: by.clone(),
            at,
            text: text.clone(),
            images,
        };
        self.store
            .file_message(project, &message)
            .await
            .map_err(|error| match error {
                ChatWriteError::UnknownProject => SayInProjectError::UnknownProject,
                ChatWriteError::UnknownWork => SayInProjectError::UnknownWork,
                ChatWriteError::Unavailable(fault) => SayInProjectError::Unavailable(fault),
                error @ (ChatWriteError::AlreadyExists | ChatWriteError::Changed) => {
                    SayInProjectError::Unavailable(Fault::new(error))
                }
            })?;
        self.mark_waiting(project, work, message.at).await?;
        Ok(message)
    }

    async fn unfiled(
        &self,
        project: &ProjectId,
        stored: &[Work],
        at: UnixMillis,
    ) -> Result<WorkId, SayInProjectError> {
        let label = Title::parse(UNFILED_LABEL)
            .map_err(|error| SayInProjectError::Unavailable(Fault::new(error)))?;
        for later in (0_u64..).take(MAX_ATTEMPTS) {
            let id = WorkId::unfiled(at.plus(Duration::from_millis(later)));
            if stored.iter().any(|found| found.id == id) {
                continue;
            }
            let work = Work {
                id: id.clone(),
                project: project.clone(),
                label: label.clone(),
                state: WorkState::Open,
                waiting: None,
                archived: false,
                awaited: None,
            };
            match self.store.add_work(&work).await {
                Ok(()) => return Ok(id),
                Err(ChatWriteError::AlreadyExists) => {}
                Err(ChatWriteError::UnknownProject) => {
                    return Err(SayInProjectError::UnknownProject);
                }
                Err(ChatWriteError::Unavailable(fault)) => {
                    return Err(SayInProjectError::Unavailable(fault));
                }
                Err(error @ (ChatWriteError::UnknownWork | ChatWriteError::Changed)) => {
                    return Err(SayInProjectError::Unavailable(Fault::new(error)));
                }
            }
        }
        Err(SayInProjectError::Unavailable(Fault::new(
            ChatWriteError::AlreadyExists,
        )))
    }

    async fn mark_waiting(
        &self,
        project: &ProjectId,
        work: &WorkId,
        at: UnixMillis,
    ) -> Result<(), SayInProjectError> {
        for _ in 0..MAX_ATTEMPTS {
            let stored = self
                .store
                .project_work(project)
                .await
                .map_err(|error| match error {
                    ItemStoreError::Unavailable(fault) => SayInProjectError::Unavailable(fault),
                })?;
            let Some(found) = stored.iter().find(|found| &found.id == work) else {
                return Err(SayInProjectError::UnknownWork);
            };
            if found.state == WorkState::Done {
                return Ok(());
            }
            let asked = ask_designer(found, at);
            match self
                .store
                .swap_awaited(project, work, found.awaited.as_ref(), Some(&asked))
                .await
            {
                Ok(()) => return Ok(()),
                Err(ChatWriteError::Changed) => {}
                Err(ChatWriteError::UnknownProject) => {
                    return Err(SayInProjectError::UnknownProject);
                }
                Err(ChatWriteError::UnknownWork) => return Err(SayInProjectError::UnknownWork),
                Err(ChatWriteError::Unavailable(fault)) => {
                    return Err(SayInProjectError::Unavailable(fault));
                }
                Err(error @ ChatWriteError::AlreadyExists) => {
                    return Err(SayInProjectError::Unavailable(Fault::new(error)));
                }
            }
        }
        Err(SayInProjectError::Unavailable(Fault::new(
            ChatWriteError::Changed,
        )))
    }
}
