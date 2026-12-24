use plumage_kernel::{Fault, Project, ProjectId, ThreadId, Title};

use crate::{ChatStore, ChatWriteError, Clock};

#[derive(Debug, thiserror::Error)]
pub enum StartProjectError {
    #[error("the chat is unavailable")]
    Unavailable(#[source] Fault),
}

/// Starts a project, named from its title in lowercase words joined by `-`, and by a number after
/// them when another project has that name.
pub struct StartProject<'a, S, C> {
    pub store: &'a S,
    pub clock: &'a C,
}

impl<S: ChatStore, C: Clock> StartProject<'_, S, C> {
    pub async fn run(&self, title: &Title) -> Result<Project, StartProjectError> {
        for number in 1.. {
            let name = ThreadId::from_title(title.as_str(), number);
            let id = ProjectId::parse(name.as_str())
                .map_err(|error| StartProjectError::Unavailable(Fault::new(error)))?;
            let project = Project {
                id,
                title: title.clone(),
                created_at: self.clock.now(),
            };
            match self.store.add_project(&project).await {
                Ok(()) => return Ok(project),
                Err(ChatWriteError::AlreadyExists) => {}
                Err(ChatWriteError::Unavailable(fault)) => {
                    return Err(StartProjectError::Unavailable(fault));
                }
                Err(
                    error @ (ChatWriteError::UnknownProject
                    | ChatWriteError::UnknownWork
                    | ChatWriteError::Changed),
                ) => {
                    return Err(StartProjectError::Unavailable(Fault::new(error)));
                }
            }
        }
        Err(StartProjectError::Unavailable(Fault::new(
            ChatWriteError::AlreadyExists,
        )))
    }
}
