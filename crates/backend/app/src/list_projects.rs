use plumage_kernel::{Fault, Project, UnixMillis};

use crate::read_project::open_work;
use crate::waiting_questions::Placed;
use crate::{ChatStore, Clock, ItemStore, ItemStoreError, OpenWork, ReadProjectError};

/// A project with the work of it that is not done.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectOpen {
    pub project: Project,
    /// In the order the work was added.
    pub open: Vec<OpenWork>,
}

/// Every project with its open work, as of `now`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectList {
    pub now: UnixMillis,
    /// Ordered by id.
    pub projects: Vec<ProjectOpen>,
}

#[derive(Debug, thiserror::Error)]
pub enum ListProjectsError {
    #[error("the board is unavailable")]
    Unavailable(#[source] Fault),
}

/// Lists the projects with the open work of each and the questions waiting on a person for it.
/// Archived work is left out unless it is asked for.
pub struct ListProjects<'a, S, C> {
    pub store: &'a S,
    pub clock: &'a C,
}

impl<S: ChatStore + ItemStore, C: Clock> ListProjects<'_, S, C> {
    pub async fn run(&self, archived: bool) -> Result<ProjectList, ListProjectsError> {
        let now = self.clock.now();
        let placed = Placed::find(self.store, now).await.map_err(unavailable)?;
        let found = ChatStore::projects(self.store).await.map_err(unavailable)?;
        let mut projects = Vec::new();
        for project in found {
            let all_work = self
                .store
                .project_work(&project.id)
                .await
                .map_err(unavailable)?;
            let open = open_work(self.store, &project.id, all_work, &placed, now, archived)
                .await
                .map_err(|error| match error {
                    ReadProjectError::Unavailable(fault) => ListProjectsError::Unavailable(fault),
                    ReadProjectError::UnknownProject | ReadProjectError::UnknownWork => {
                        ListProjectsError::Unavailable(Fault::new(error))
                    }
                })?;
            projects.push(ProjectOpen { project, open });
        }
        Ok(ProjectList { now, projects })
    }
}

fn unavailable(error: ItemStoreError) -> ListProjectsError {
    match error {
        ItemStoreError::Unavailable(fault) => ListProjectsError::Unavailable(fault),
    }
}
