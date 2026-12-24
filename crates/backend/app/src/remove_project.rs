use plumage_backend_domain::{EntryKind, ItemState, Task};
use plumage_kernel::{
    CommitId, EntryDraft, EntryName, Fault, Line, NameError, PlumeName, ProjectId, Prose, RepoName,
    TextError, ThreadId, WorkId, WorkState,
};

use crate::{
    Author, BrainStore, ChatStore, ChatWriteError, Clock, ItemStore, ItemStoreError, ThreadStore,
    WriteBrain, WriteBrainError,
};

/// Where and as whom what a removal keeps is written to the brain.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Keeping {
    repo: RepoName,
    commit: CommitId,
    author: Author,
}

/// The first repo with work on the board, confirmed by the commit of the latest work of it that
/// was merged, as the person who removes, whose model is not known.
async fn keeping_of<S: ItemStore>(store: &S) -> Result<Keeping, RemoveProjectError> {
    let listed = store.list().await.map_err(read_fault)?;
    let repo = listed
        .iter()
        .find_map(|stored| stored.item.brief.repo.clone())
        .ok_or(RemoveProjectError::NothingMerged)?;
    let mut latest = None;
    for stored in &listed {
        let item = &stored.item;
        let ItemState::Done(done) = &item.state else {
            continue;
        };
        if item.task != Task::Work || item.brief.repo.as_ref() != Some(&repo) {
            continue;
        }
        if latest.as_ref().is_some_and(|(at, _)| *at >= done.at) {
            continue;
        }
        let detail = store.detail(&item.name).await.map_err(read_fault)?;
        let commit = detail
            .and_then(|detail| detail.result)
            .and_then(|result| result.final_commit);
        if let Some(commit) = commit {
            latest = Some((done.at, (item.name.clone(), commit)));
        }
    }
    let (_, (item, commit)) = latest.ok_or(RemoveProjectError::NothingMerged)?;
    Ok(Keeping {
        repo,
        commit,
        author: Author {
            plume: PlumeName::for_person(""),
            item,
            model: Line::parse("unknown").map_err(RemoveProjectError::Unwordable)?,
        },
    })
}

#[derive(Debug, thiserror::Error)]
pub enum RemoveProjectError {
    #[error("there is no project with this id")]
    UnknownProject,
    #[error("the project has no work with this id")]
    UnknownWork,
    #[error("what the removal keeps cannot be named in the brain")]
    Unnameable(#[source] NameError),
    #[error("what the removal keeps cannot be worded for the brain")]
    Unwordable(#[source] TextError),
    #[error("the board has no merged work of a repo to confirm what the removal keeps")]
    NothingMerged,
    #[error("the brain refused what the removal keeps; nothing was removed")]
    Brain(#[source] WriteBrainError),
    #[error("the chat is unavailable")]
    Unavailable(#[source] Fault),
}

/// Removes a project with its work and chat. The decisions of each piece of work, which a thread of
/// the same id holds, and a summary of the project are written to the brain first, so a failure
/// there removes nothing.
pub struct RemoveProject<'a, S, B, C> {
    pub store: &'a S,
    pub brain: &'a B,
    pub clock: &'a C,
}

impl<S: ChatStore + ThreadStore + ItemStore, B: BrainStore, C: Clock> RemoveProject<'_, S, B, C> {
    pub async fn run(&self, project: &ProjectId) -> Result<(), RemoveProjectError> {
        let keeping = &keeping_of(self.store).await?;
        let found = known_project(self.store, project).await?;
        let work = self.store.project_work(project).await.map_err(read_fault)?;
        let messages = self
            .store
            .chat_messages(project, None)
            .await
            .map_err(read_fault)?;
        let done = work
            .iter()
            .filter(|work| work.state == WorkState::Done)
            .count();
        let summary = format!(
            "Project {} was removed. It had {} pieces of work, {} of them done, and {} messages.",
            found.title.as_str(),
            work.len(),
            done,
            messages.len()
        );
        let writer = WriteBrain {
            brain: self.brain,
            threads: self.store,
            clock: self.clock,
        };
        for removed in &work {
            keep_decisions(&writer, self.store, &removed.id, keeping).await?;
        }
        let name = EntryName::parse(&format!("{project}-summary"))
            .map_err(RemoveProjectError::Unnameable)?;
        keep(&writer, keeping, name, EntryKind::Feature, &summary).await?;
        self.store
            .remove_project(project)
            .await
            .map_err(write_fault)
    }
}

/// Removes one piece of work with its messages. Its decisions, which a thread of the same id holds,
/// and a summary of it are written to the brain first, so a failure there removes nothing.
pub struct RemoveWork<'a, S, B, C> {
    pub store: &'a S,
    pub brain: &'a B,
    pub clock: &'a C,
}

impl<S: ChatStore + ThreadStore + ItemStore, B: BrainStore, C: Clock> RemoveWork<'_, S, B, C> {
    pub async fn run(&self, project: &ProjectId, work: &WorkId) -> Result<(), RemoveProjectError> {
        let keeping = &keeping_of(self.store).await?;
        let found = known_project(self.store, project).await?;
        let all = self.store.project_work(project).await.map_err(read_fault)?;
        let Some(removed) = all.into_iter().find(|candidate| &candidate.id == work) else {
            return Err(RemoveProjectError::UnknownWork);
        };
        let messages = self
            .store
            .chat_messages(project, Some(work))
            .await
            .map_err(read_fault)?;
        let state = match removed.state {
            WorkState::Open => "open",
            WorkState::Done => "done",
        };
        let summary = format!(
            "Work {} of project {} was removed. It was {} and had {} messages.",
            removed.label.as_str(),
            found.title.as_str(),
            state,
            messages.len()
        );
        let writer = WriteBrain {
            brain: self.brain,
            threads: self.store,
            clock: self.clock,
        };
        keep_decisions(&writer, self.store, work, keeping).await?;
        let name = EntryName::parse(&format!("{project}-{work}-summary"))
            .map_err(RemoveProjectError::Unnameable)?;
        keep(&writer, keeping, name, EntryKind::Feature, &summary).await?;
        self.store
            .remove_work(project, work)
            .await
            .map_err(write_fault)
    }
}

async fn known_project<S: ChatStore>(
    store: &S,
    project: &ProjectId,
) -> Result<plumage_kernel::Project, RemoveProjectError> {
    let projects = store.projects().await.map_err(read_fault)?;
    projects
        .into_iter()
        .find(|found| &found.id == project)
        .ok_or(RemoveProjectError::UnknownProject)
}

async fn keep_decisions<B: BrainStore, S: ThreadStore, C: Clock>(
    writer: &WriteBrain<'_, B, S, C>,
    store: &S,
    work: &WorkId,
    keeping: &Keeping,
) -> Result<(), RemoveProjectError> {
    let id = ThreadId::parse(work.as_str()).map_err(RemoveProjectError::Unnameable)?;
    let Some(stored) = store.thread(&id).await.map_err(read_fault)? else {
        return Ok(());
    };
    for decision in &stored.thread.decisions {
        let name =
            EntryName::parse(&decision.id.to_string()).map_err(RemoveProjectError::Unnameable)?;
        let ruling = decision.ruling();
        let text = format!("{}: {}", ruling.decided, ruling.why);
        keep(writer, keeping, name, EntryKind::Decision, &text).await?;
    }
    Ok(())
}

async fn keep<B: BrainStore, T: ThreadStore, C: Clock>(
    writer: &WriteBrain<'_, B, T, C>,
    keeping: &Keeping,
    name: EntryName,
    kind: EntryKind,
    text: &str,
) -> Result<(), RemoveProjectError> {
    let draft = EntryDraft {
        kind,
        text: Prose::parse(text).map_err(RemoveProjectError::Unwordable)?,
        repos: vec![keeping.repo.clone()],
        paths: Vec::new(),
        tags: Vec::new(),
        links: Vec::new(),
        confirmed_by: Some(keeping.commit.clone()),
    };
    writer
        .write(&name, draft, None, keeping.author.clone())
        .await
        .map(|_| ())
        .map_err(RemoveProjectError::Brain)
}

fn read_fault(error: ItemStoreError) -> RemoveProjectError {
    match error {
        ItemStoreError::Unavailable(fault) => RemoveProjectError::Unavailable(fault),
    }
}

fn write_fault(error: ChatWriteError) -> RemoveProjectError {
    match error {
        ChatWriteError::UnknownProject => RemoveProjectError::UnknownProject,
        ChatWriteError::UnknownWork => RemoveProjectError::UnknownWork,
        ChatWriteError::Unavailable(fault) => RemoveProjectError::Unavailable(fault),
        error @ (ChatWriteError::AlreadyExists | ChatWriteError::Changed) => {
            RemoveProjectError::Unavailable(Fault::new(error))
        }
    }
}
