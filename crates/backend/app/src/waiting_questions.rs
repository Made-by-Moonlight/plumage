use std::collections::BTreeMap;

use plumage_backend_domain::{Item, Stage};
use plumage_kernel::{
    Fault, ItemName, Project, ProjectId, Title, UnixMillis, Work, WorkId, WorkState,
};

use crate::list_questions::asked_about;
use crate::{AskedQuestion, ChatStore, ChatWriteError, ItemStore, ItemStoreError};

const OTHER_QUESTIONS_LABEL: &str = "Other questions";
const HOME_PROJECT_TITLE: &str = "Questions";

/// Where each question that waits on a person is shown: in the thread of the open work that sent
/// its item or that waits on it, or else in the work for other questions of the oldest project, which is started for them when
/// there is none.
/// Finding where they go makes that work when a question needs it.
#[derive(Debug, Default)]
pub(crate) struct Placed {
    by_work: BTreeMap<(ProjectId, WorkId), Vec<AskedQuestion>>,
}

impl Placed {
    pub(crate) fn in_work(&self, project: &ProjectId, work: &WorkId) -> &[AskedQuestion] {
        self.by_work
            .get(&(project.clone(), work.clone()))
            .map_or(&[], Vec::as_slice)
    }

    pub(crate) async fn find<S: ChatStore + ItemStore>(
        store: &S,
        now: UnixMillis,
    ) -> Result<Self, ItemStoreError> {
        let mut projects = ChatStore::projects(store).await?;
        let listed = store.list().await?;
        let items: BTreeMap<&ItemName, &Item> = listed
            .iter()
            .map(|stored| (&stored.item.name, &stored.item))
            .collect();
        let mut sent_from: BTreeMap<ItemName, (ProjectId, WorkId)> = BTreeMap::new();
        let mut waited_on = BTreeMap::new();
        for project in &projects {
            let shown: Vec<Work> = store
                .project_work(&project.id)
                .await?
                .into_iter()
                .filter(|work| work.state == WorkState::Open && !work.archived)
                .collect();
            for ideas in store.work_ideas(&project.id).await? {
                if shown.iter().any(|work| work.id == ideas.work) {
                    for sent in ideas.sent {
                        sent_from.insert(sent.draft.name, (project.id.clone(), ideas.work.clone()));
                    }
                }
            }
            for work in &shown {
                let named = ItemName::from_work(&work.id);
                let own = items.get(&named).is_some_and(|item| {
                    item.links.decided_in.is_none()
                        && item.links.project.as_ref() == Some(&project.id)
                });
                if own {
                    sent_from
                        .entry(named)
                        .or_insert_with(|| (project.id.clone(), work.id.clone()));
                }
            }
            for work in shown {
                if let Some(question) = work.waiting {
                    waited_on.insert(question, (project.id.clone(), work.id));
                }
            }
        }
        let mut placed = Self::default();
        let mut loose = Vec::new();
        for question in store.questions(0).await? {
            if !matches!(question.stage(), Stage::AwaitsPerson) {
                continue;
            }
            let place = waited_on
                .get(&question.id)
                .or_else(|| sent_from.get(&question.item))
                .cloned();
            let Some(asked) = asked_about(question, &items, &[], now) else {
                continue;
            };
            match place {
                Some(place) => placed.by_work.entry(place).or_default().push(asked),
                None => loose.push(asked),
            }
        }
        if !loose.is_empty() {
            if projects.is_empty() {
                projects.push(ensure_home_project(store, now).await?);
            }
            if let Some(home) = oldest(&projects) {
                ensure_other_questions(store, &home.id).await?;
                placed
                    .by_work
                    .insert((home.id.clone(), WorkId::other_questions()), loose);
            }
        }
        Ok(placed)
    }
}

fn oldest(projects: &[Project]) -> Option<&Project> {
    projects
        .iter()
        .min_by_key(|project| (project.created_at, project.id.clone()))
}

async fn ensure_home_project<S: ChatStore>(
    store: &S,
    now: UnixMillis,
) -> Result<Project, ItemStoreError> {
    let title = Title::parse(HOME_PROJECT_TITLE)
        .map_err(|error| ItemStoreError::Unavailable(Fault::new(error)))?;
    let project = Project {
        id: ProjectId::from_title(title.as_str(), 1),
        title,
        created_at: now,
        suspended: None,
    };
    match store.add_project(&project).await {
        Ok(()) | Err(ChatWriteError::AlreadyExists) => Ok(project),
        Err(
            error @ (ChatWriteError::UnknownProject
            | ChatWriteError::UnknownWork
            | ChatWriteError::Changed),
        ) => Err(ItemStoreError::Unavailable(Fault::new(error))),
        Err(ChatWriteError::Unavailable(fault)) => Err(ItemStoreError::Unavailable(fault)),
    }
}

async fn ensure_other_questions<S: ChatStore>(
    store: &S,
    project: &ProjectId,
) -> Result<(), ItemStoreError> {
    let label = Title::parse(OTHER_QUESTIONS_LABEL)
        .map_err(|error| ItemStoreError::Unavailable(Fault::new(error)))?;
    let work = Work {
        id: WorkId::other_questions(),
        project: project.clone(),
        label,
        state: WorkState::Open,
        waiting: None,
        archived: false,
        awaited: None,
    };
    match store.add_work(&work).await {
        Ok(()) | Err(ChatWriteError::AlreadyExists) => Ok(()),
        Err(
            error @ (ChatWriteError::UnknownProject
            | ChatWriteError::UnknownWork
            | ChatWriteError::Changed),
        ) => Err(ItemStoreError::Unavailable(Fault::new(error))),
        Err(ChatWriteError::Unavailable(fault)) => Err(ItemStoreError::Unavailable(fault)),
    }
}
