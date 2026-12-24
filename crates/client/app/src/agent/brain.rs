use plumage_kernel::{
    CommitId, EntryDraft, EntryKind, EntryName, ItemName, Line, Prose, RepoName, Tag,
};

use super::assignment::Job;
use super::session::{AgentSession, Stage};
use crate::{
    BoardApi, BrainApi, BrainApiError, BrainAuthor, BrainSearch, BrainWriteOutcome, SaveError,
    Workspaces,
};

/// A brain entry an agent adds or updates.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrainLearn {
    pub name: EntryName,
    pub kind: EntryKind,
    pub text: Prose,
    pub repos: Vec<RepoName>,
    pub paths: Vec<Line>,
    pub tags: Vec<Tag>,
    pub links: Vec<Line>,
    pub confirmed_by: Option<CommitId>,
}

/// A brain tool call could not be carried out.
#[derive(Debug, thiserror::Error)]
pub enum BrainCallError {
    #[error("this session has no item yet")]
    NoItemYet,
    #[error("this session's work is behind it")]
    SessionOver,
    #[error("a commit id is needed; pass `confirmed_by`")]
    MissingCommit,
    #[error("the workspace commit could not be read")]
    FilesNotSaved(#[source] SaveError),
    #[error(
        "the entry is {length} characters and the limit is {max}; split it into smaller entries \
         that link to each other"
    )]
    TooLong { length: usize, max: usize },
    #[error("an entry needs at least one repo")]
    NoRepo,
    #[error("there is no brain entry named {0}")]
    NotFound(EntryName),
    #[error("the brain entry {0} is broken on disk and cannot be updated automatically")]
    BrokenPage(EntryName),
    #[error("the brain call was refused")]
    Refused(#[source] BrainApiError),
    #[error("the brain could not be reached")]
    Failed(#[source] BrainApiError),
}

enum Context {
    Build {
        item: ItemName,
        default_repo: RepoName,
    },
    Verify {
        item: ItemName,
        default_repo: RepoName,
        commit: CommitId,
    },
    Design {
        item: ItemName,
        default_repo: RepoName,
    },
}

impl<B: BoardApi + BrainApi, W: Workspaces> AgentSession<B, W> {
    /// Searches the brain and remembers every returned entry as a base for later edits.
    pub async fn recall(
        &mut self,
        query: &str,
        limit: usize,
    ) -> Result<BrainSearch, BrainCallError> {
        self.ensure_active()?;
        let found = self
            .board
            .search_brain(query, limit)
            .await
            .map_err(map_brain_error)?;
        for hit in &found.hits {
            self.seen_entries
                .insert(hit.entry.name.clone(), hit.entry.clone());
        }
        Ok(found)
    }

    /// Adds a new brain entry or updates an existing one, passing the version last shown to this
    /// session as its base so concurrent edits reconcile cleanly.
    pub async fn learn(&mut self, learn: BrainLearn) -> Result<BrainWriteOutcome, BrainCallError> {
        let context = self.active_context()?;
        let (item, default_repo, commit) = self.resolve_write(&context, learn.confirmed_by).await?;
        let repos = if learn.repos.is_empty() {
            vec![default_repo]
        } else {
            learn.repos
        };
        let draft = EntryDraft {
            kind: learn.kind,
            text: learn.text,
            repos,
            paths: learn.paths,
            tags: learn.tags,
            links: learn.links,
            confirmed_by: Some(commit),
        };
        let base = self.seen_entries.get(&learn.name).cloned();
        let author = self.brain_author(item);
        let outcome = self
            .board
            .write_entry(&learn.name, &draft, base.as_ref(), &author)
            .await
            .map_err(map_brain_error)?;
        self.seen_entries
            .insert(outcome.entry.name.clone(), outcome.entry.clone());
        Ok(outcome)
    }

    /// Confirms an existing brain entry is still true at a commit, clearing its stale flag.
    pub async fn confirm_entry(
        &mut self,
        name: &EntryName,
        confirmed_by: Option<CommitId>,
    ) -> Result<BrainWriteOutcome, BrainCallError> {
        let context = self.active_context()?;
        let (item, _, commit) = self.resolve_write(&context, confirmed_by).await?;
        let author = self.brain_author(item);
        let outcome = self
            .board
            .confirm_entry(name, &commit, &author)
            .await
            .map_err(map_brain_error)?;
        self.seen_entries
            .insert(outcome.entry.name.clone(), outcome.entry.clone());
        Ok(outcome)
    }

    /// Retires a brain entry that is no longer true so it stops appearing in briefs and searches.
    pub async fn retire_entry(
        &mut self,
        name: &EntryName,
        confirmed_by: Option<CommitId>,
    ) -> Result<BrainWriteOutcome, BrainCallError> {
        let context = self.active_context()?;
        let (item, _, commit) = self.resolve_write(&context, confirmed_by).await?;
        let author = self.brain_author(item);
        let outcome = self
            .board
            .retire_entry(name, &commit, &author)
            .await
            .map_err(map_brain_error)?;
        self.seen_entries.remove(name);
        Ok(outcome)
    }

    fn ensure_active(&self) -> Result<(), BrainCallError> {
        self.active_context().map(|_| ())
    }

    fn active_context(&self) -> Result<Context, BrainCallError> {
        if let Stage::Over(_) = self.stage {
            return Err(BrainCallError::SessionOver);
        }
        if let Some(thread) = &self.replying {
            return Ok(Context::Design {
                item: ItemName::from_thread(thread),
                default_repo: self.seat.repo.name.clone(),
            });
        }
        if let Some(brief) = &self.chatting {
            return Ok(Context::Design {
                item: ItemName::from_work(&brief.work.id),
                default_repo: self.seat.repo.name.clone(),
            });
        }
        match &self.stage {
            Stage::Working { assignment, .. } => {
                let item = assignment.item.card.name.clone();
                match &assignment.job {
                    Job::Build { .. } => Ok(Context::Build {
                        item,
                        default_repo: assignment
                            .item
                            .brief
                            .repo
                            .clone()
                            .unwrap_or_else(|| self.seat.repo.name.clone()),
                    }),
                    Job::Verify { commit, work, .. } => Ok(Context::Verify {
                        item,
                        default_repo: work
                            .brief
                            .repo
                            .clone()
                            .or_else(|| assignment.item.brief.repo.clone())
                            .unwrap_or_else(|| self.seat.repo.name.clone()),
                        commit: commit.clone(),
                    }),
                }
            }
            Stage::Waiting(_) => Err(BrainCallError::NoItemYet),
            Stage::Over(_) => Err(BrainCallError::SessionOver),
        }
    }

    async fn resolve_write(
        &self,
        context: &Context,
        given: Option<CommitId>,
    ) -> Result<(ItemName, RepoName, CommitId), BrainCallError> {
        match context {
            Context::Build { item, default_repo } => {
                let commit = if let Some(commit) = given {
                    commit
                } else {
                    let saved = self
                        .workspaces
                        .save(&self.place())
                        .await
                        .map_err(BrainCallError::FilesNotSaved)?;
                    saved.commit.ok_or(BrainCallError::MissingCommit)?
                };
                Ok((item.clone(), default_repo.clone(), commit))
            }
            Context::Verify {
                item,
                default_repo,
                commit,
            } => Ok((
                item.clone(),
                default_repo.clone(),
                given.unwrap_or_else(|| commit.clone()),
            )),
            Context::Design { item, default_repo } => {
                let commit = given.ok_or(BrainCallError::MissingCommit)?;
                Ok((item.clone(), default_repo.clone(), commit))
            }
        }
    }

    fn brain_author(&self, item: ItemName) -> BrainAuthor {
        let model = self.seat.model.clone().unwrap_or_else(Line::unknown);
        BrainAuthor {
            plume: self.seat.plume.clone(),
            item,
            model,
        }
    }
}

fn map_brain_error(error: BrainApiError) -> BrainCallError {
    match error {
        BrainApiError::TooLong { length, max } => BrainCallError::TooLong { length, max },
        BrainApiError::NoRepo => BrainCallError::NoRepo,
        BrainApiError::NotFound(name) => BrainCallError::NotFound(name),
        BrainApiError::BrokenPage(name) => BrainCallError::BrokenPage(name),
        BrainApiError::InvalidFields(_) => BrainCallError::Refused(error),
        BrainApiError::BrainUnreachable
        | BrainApiError::BrainUnavailable
        | BrainApiError::Unimplemented
        | BrainApiError::Unreachable(_)
        | BrainApiError::BadResponse(_) => BrainCallError::Failed(error),
    }
}
