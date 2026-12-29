use plumage_backend_domain::ItemState;
use plumage_kernel::{
    DecisionId, Fault, Given, ItemName, Line, PlumeName, ProjectId, QuestionId, SpecCause,
    SpecLine, SpecLineId, SpecWording, Unchanged, Verdict, WorkId,
};

use crate::{
    ChatStore, Clock, ItemStore, ItemStoreError, MAX_ATTEMPTS, SpecStore, UpdateError, work_ideas,
};

/// Why what a spec line points at cannot be the cause of its wording.
#[derive(Debug, thiserror::Error)]
pub enum SpecCauseError {
    #[error("the work has no decision {0}")]
    NoSuchDecision(DecisionId),
    #[error("there is no answered question {0}")]
    NoSuchAnswer(QuestionId),
    #[error("item {0} has not failed a check")]
    NoFailedCheck(ItemName),
}

async fn confirm<S: ChatStore + ItemStore>(
    store: &S,
    project: &ProjectId,
    work: &WorkId,
    cause: &SpecCause,
) -> Result<Result<(), SpecCauseError>, ItemStoreError> {
    match cause {
        SpecCause::Agreed(decision) => {
            let ideas = work_ideas(store, project, work).await?;
            if ideas.decisions.iter().any(|known| &known.id == decision) {
                return Ok(Ok(()));
            }
            Ok(Err(SpecCauseError::NoSuchDecision(decision.clone())))
        }
        SpecCause::Answered(id) => {
            let question = store.question(id).await?;
            let answered = question.is_some_and(|question| question.given().is_some());
            if answered {
                return Ok(Ok(()));
            }
            Ok(Err(SpecCauseError::NoSuchAnswer(id.clone())))
        }
        SpecCause::FailedCheck(name) => {
            let stored = store.get(name).await?;
            let failed = stored.is_some_and(|stored| match &stored.item.state {
                ItemState::Done(done) => done.verdict == Some(Verdict::Fail),
                ItemState::Claimed(claim) => claim.failed_tries > 0,
                ItemState::Open | ItemState::Waiting(_) => false,
            });
            if failed {
                return Ok(Ok(()));
            }
            Ok(Err(SpecCauseError::NoFailedCheck(name.clone())))
        }
    }
}

async fn in_project<S: ChatStore>(
    store: &S,
    project: &ProjectId,
    work: &WorkId,
) -> Result<bool, ItemStoreError> {
    let all = store.project_work(project).await?;
    Ok(all.iter().any(|known| &known.id == work))
}

/// A spec line was not written.
#[derive(Debug, thiserror::Error)]
pub enum WriteSpecLineError {
    #[error("the project has no work {0}")]
    UnknownWork(WorkId),
    #[error(transparent)]
    Cause(#[from] SpecCauseError),
    #[error("plumes kept writing this spec; try again")]
    Contended,
    #[error("the board is unavailable")]
    Unavailable(#[source] Fault),
}

impl WriteSpecLineError {
    fn from_store(error: ItemStoreError) -> Self {
        match error {
            ItemStoreError::Unavailable(fault) => Self::Unavailable(fault),
        }
    }
}

/// A designer adds a line to a piece of work's spec, saying what caused it.
pub struct WriteSpecLine<'a, S, C> {
    pub store: &'a S,
    pub clock: &'a C,
}

impl<S: SpecStore + ChatStore + ItemStore, C: Clock> WriteSpecLine<'_, S, C> {
    pub async fn run(
        &self,
        project: &ProjectId,
        work: &WorkId,
        by: &PlumeName,
        text: &Line,
        cause: &SpecCause,
    ) -> Result<SpecLine, WriteSpecLineError> {
        let known = in_project(self.store, project, work)
            .await
            .map_err(WriteSpecLineError::from_store)?;
        if !known {
            return Err(WriteSpecLineError::UnknownWork(work.clone()));
        }
        confirm(self.store, project, work, cause)
            .await
            .map_err(WriteSpecLineError::from_store)??;
        for _ in 0..MAX_ATTEMPTS {
            let held = self
                .store
                .spec(work)
                .await
                .map_err(WriteSpecLineError::from_store)?;
            let number = held.iter().map(|line| line.id.number()).max().unwrap_or(0) + 1;
            let line = SpecLine {
                id: SpecLineId::of(work, number),
                first: SpecWording {
                    by: by.clone(),
                    at: self.clock.now(),
                    text: text.clone(),
                    cause: cause.clone(),
                },
                rewrites: Vec::new(),
            };
            match self.store.add_spec_line(&line).await {
                Ok(()) => return Ok(line),
                Err(UpdateError::Stale) => {}
                Err(UpdateError::Unavailable(fault)) => {
                    return Err(WriteSpecLineError::Unavailable(fault));
                }
            }
        }
        Err(WriteSpecLineError::Contended)
    }
}

/// A spec line was not rewritten.
#[derive(Debug, thiserror::Error)]
pub enum RewriteSpecLineError {
    #[error("the work has no spec line {0}")]
    UnknownLine(SpecLineId),
    #[error(transparent)]
    Unchanged(#[from] Unchanged),
    #[error(transparent)]
    Cause(#[from] SpecCauseError),
    #[error("plumes kept writing this spec; try again")]
    Contended,
    #[error("the board is unavailable")]
    Unavailable(#[source] Fault),
}

impl RewriteSpecLineError {
    fn from_store(error: ItemStoreError) -> Self {
        match error {
            ItemStoreError::Unavailable(fault) => Self::Unavailable(fault),
        }
    }
}

/// A designer rewrites a line because an answer or a failed check changed what is built. The old
/// wording stays, and the new one links what caused it.
pub struct RewriteSpecLine<'a, S, C> {
    pub store: &'a S,
    pub clock: &'a C,
}

impl<S: SpecStore + ChatStore + ItemStore, C: Clock> RewriteSpecLine<'_, S, C> {
    pub async fn run(
        &self,
        project: &ProjectId,
        id: &SpecLineId,
        by: &PlumeName,
        text: &Line,
        cause: &SpecCause,
    ) -> Result<SpecLine, RewriteSpecLineError> {
        confirm(self.store, project, id.work(), cause)
            .await
            .map_err(RewriteSpecLineError::from_store)??;
        for _ in 0..MAX_ATTEMPTS {
            let held = self
                .store
                .spec(id.work())
                .await
                .map_err(RewriteSpecLineError::from_store)?;
            let line = held
                .into_iter()
                .find(|line| &line.id == id)
                .ok_or_else(|| RewriteSpecLineError::UnknownLine(id.clone()))?;
            let wording = SpecWording {
                by: by.clone(),
                at: self.clock.now(),
                text: text.clone(),
                cause: cause.clone(),
            };
            let rewritten = line.rewritten(wording.clone())?;
            let held_wordings = line.rewrites.len();
            match self
                .store
                .add_spec_rewrite(id, held_wordings, &wording)
                .await
            {
                Ok(()) => return Ok(rewritten),
                Err(UpdateError::Stale) => {}
                Err(UpdateError::Unavailable(fault)) => {
                    return Err(RewriteSpecLineError::Unavailable(fault));
                }
            }
        }
        Err(RewriteSpecLineError::Contended)
    }
}

/// An answer that caused a wording, with who gave it.
pub type AnswerOnSpec = Given;

/// A spec as it is now, with what is needed to read each line's causes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpecView {
    pub lines: Vec<SpecLine>,
    /// The answers that caused any wording of any line, each with who gave it.
    pub answers: Vec<AnswerOnSpec>,
}

/// The spec could not be read.
#[derive(Debug, thiserror::Error)]
pub enum ReadSpecError {
    #[error("the project has no work {0}")]
    UnknownWork(WorkId),
    #[error("the board is unavailable")]
    Unavailable(#[source] Fault),
}

fn unavailable(error: ItemStoreError) -> ReadSpecError {
    match error {
        ItemStoreError::Unavailable(fault) => ReadSpecError::Unavailable(fault),
    }
}

/// Reads a piece of work's spec, with the answers behind its rewrites.
pub struct ReadSpec<'a, S> {
    pub store: &'a S,
}

impl<S: SpecStore + ChatStore + ItemStore> ReadSpec<'_, S> {
    pub async fn run(&self, project: &ProjectId, work: &WorkId) -> Result<SpecView, ReadSpecError> {
        if !in_project(self.store, project, work)
            .await
            .map_err(unavailable)?
        {
            return Err(ReadSpecError::UnknownWork(work.clone()));
        }
        let lines = self.store.spec(work).await.map_err(unavailable)?;
        let mut answers: Vec<Given> = Vec::new();
        for line in &lines {
            for wording in line.wordings() {
                let SpecCause::Answered(id) = &wording.cause else {
                    continue;
                };
                if answers.iter().any(|known| &known.question == id) {
                    continue;
                }
                let question = self.store.question(id).await.map_err(unavailable)?;
                answers.extend(question.and_then(|question| question.given()));
            }
        }
        Ok(SpecView { lines, answers })
    }
}
