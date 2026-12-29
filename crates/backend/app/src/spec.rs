use plumage_backend_domain::{ItemState, Settled, Stage};
use plumage_kernel::{
    BuiltDifferently, DecisionId, Fault, Given, ItemName, Line, PlumeName, ProjectId, QuestionId,
    Settlement, Spec, SpecCause, SpecLine, SpecLineId, SpecWording, Unchanged, Verdict, WorkId,
};

use crate::{
    ChatStore, Clock, ItemStore, ItemStoreError, MAX_ATTEMPTS, PresenceStore, SpecStore,
    UpdateError, work_ideas,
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
            let answered = question.is_some_and(|question| question.given(&[]).is_some());
            if answered {
                return Ok(Ok(()));
            }
            Ok(Err(SpecCauseError::NoSuchAnswer(id.clone())))
        }
        SpecCause::FailedCheck(name) => {
            let detail = store.detail(name).await?;
            let failed = detail.is_some_and(|detail| {
                let ran_failing = detail.result.is_some_and(|result| {
                    result
                        .checked
                        .is_some_and(|checked| !checked.runs.all_passed())
                });
                ran_failing
                    || match &detail.item.state {
                        ItemState::Done(done) => done.verdict == Some(Verdict::Fail),
                        ItemState::Claimed(claim) => claim.failed_tries > 0,
                        ItemState::Open | ItemState::Waiting(_) => false,
                    }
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
                .spec(project, work)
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
            match self.store.add_spec_line(project, &line).await {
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
                .spec(project, id.work())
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
                .add_spec_rewrite(project, id, held_wordings, &wording)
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

impl<S: SpecStore + ChatStore + ItemStore + PresenceStore> ReadSpec<'_, S> {
    pub async fn run(&self, project: &ProjectId, work: &WorkId) -> Result<Spec, ReadSpecError> {
        if !in_project(self.store, project, work)
            .await
            .map_err(unavailable)?
        {
            return Err(ReadSpecError::UnknownWork(work.clone()));
        }
        let lines = self.store.spec(project, work).await.map_err(unavailable)?;
        let agents: Vec<PlumeName> = self
            .store
            .plumes()
            .await
            .map_err(unavailable)?
            .into_iter()
            .map(|presence| presence.plume)
            .collect();
        let built_differently = self
            .store
            .built_differently(project, work)
            .await
            .map_err(unavailable)?;
        let rewritten_by = lines
            .iter()
            .flat_map(SpecLine::wordings)
            .filter_map(|wording| match &wording.cause {
                SpecCause::Answered(id) => Some(id),
                SpecCause::Agreed(_) | SpecCause::FailedCheck(_) => None,
            });
        let asked_about = built_differently
            .iter()
            .filter_map(|note| match &note.settled {
                Settlement::Asked(id) => Some(id),
                Settlement::Agreed(_) => None,
            });
        let mut answers: Vec<Given> = Vec::new();
        for id in rewritten_by.chain(asked_about) {
            if answers.iter().any(|known| &known.question == id) {
                continue;
            }
            let question = self.store.question(id).await.map_err(unavailable)?;
            answers.extend(question.and_then(|question| question.given(&agents)));
        }
        Ok(Spec {
            lines,
            answers,
            built_differently,
        })
    }
}

/// An item's built-differently note was not kept.
#[derive(Debug, thiserror::Error)]
pub enum ReportBuiltDifferentlyError {
    #[error("the project has no work {0}")]
    UnknownWork(WorkId),
    #[error("the work has no spec line {0}")]
    UnknownLine(SpecLineId),
    #[error("there is no item with this name")]
    UnknownItem,
    #[error("the work has no decision {0}")]
    NoSuchDecision(DecisionId),
    #[error("item {item} has no question {question}")]
    NoSuchQuestion {
        item: ItemName,
        question: QuestionId,
    },
    #[error("question {question} of item {item} was withdrawn, so no person was asked")]
    QuestionWithdrawn {
        item: ItemName,
        question: QuestionId,
    },
    #[error("plumes kept writing this spec; try again")]
    Contended,
    #[error("the board is unavailable")]
    Unavailable(#[source] Fault),
}

impl ReportBuiltDifferentlyError {
    fn from_store(error: ItemStoreError) -> Self {
        match error {
            ItemStoreError::Unavailable(fault) => Self::Unavailable(fault),
        }
    }
}

/// A plume says that it built something other than a spec line says. That is a question for a
/// person unless a decision of the work agreed to it, so the note is only kept with the decision
/// that agreed or the question the plume asked about it. Saying it again of the same line for the
/// same item changes nothing and gives back what was kept.
pub struct ReportBuiltDifferently<'a, S, C> {
    pub store: &'a S,
    pub clock: &'a C,
}

impl<S: SpecStore + ChatStore + ItemStore, C: Clock> ReportBuiltDifferently<'_, S, C> {
    pub async fn run(
        &self,
        project: &ProjectId,
        item: &ItemName,
        by: &PlumeName,
        line: &SpecLineId,
        how: &Line,
        settled: &Settlement,
    ) -> Result<BuiltDifferently, ReportBuiltDifferentlyError> {
        let store = self.store;
        let from_store = ReportBuiltDifferentlyError::from_store;
        if !in_project(store, project, line.work())
            .await
            .map_err(from_store)?
        {
            return Err(ReportBuiltDifferentlyError::UnknownWork(
                line.work().clone(),
            ));
        }
        let held = store.spec(project, line.work()).await.map_err(from_store)?;
        if !held.iter().any(|known| &known.id == line) {
            return Err(ReportBuiltDifferentlyError::UnknownLine(line.clone()));
        }
        let detail = store
            .detail(item)
            .await
            .map_err(from_store)?
            .ok_or(ReportBuiltDifferentlyError::UnknownItem)?;
        match settled {
            Settlement::Agreed(decision) => {
                let ideas = work_ideas(store, project, line.work())
                    .await
                    .map_err(from_store)?;
                if !ideas.decisions.iter().any(|known| &known.id == decision) {
                    return Err(ReportBuiltDifferentlyError::NoSuchDecision(
                        decision.clone(),
                    ));
                }
            }
            Settlement::Asked(question) => {
                let Some(asked) = detail.questions.iter().find(|known| &known.id == question)
                else {
                    return Err(ReportBuiltDifferentlyError::NoSuchQuestion {
                        item: item.clone(),
                        question: question.clone(),
                    });
                };
                if let Stage::Settled(Settled::Withdrawn { .. }) = asked.stage() {
                    return Err(ReportBuiltDifferentlyError::QuestionWithdrawn {
                        item: item.clone(),
                        question: question.clone(),
                    });
                }
            }
        }
        let note = BuiltDifferently {
            line: line.clone(),
            item: item.clone(),
            by: by.clone(),
            at: self.clock.now(),
            how: how.clone(),
            settled: settled.clone(),
        };
        for _ in 0..MAX_ATTEMPTS {
            match store.add_built_differently(project, &note).await {
                Ok(()) => return Ok(note),
                Err(UpdateError::Stale) => {
                    let kept = store
                        .built_differently(project, line.work())
                        .await
                        .map_err(from_store)?;
                    if let Some(known) = kept
                        .into_iter()
                        .find(|known| &known.line == line && &known.item == item)
                    {
                        return Ok(known);
                    }
                }
                Err(UpdateError::Unavailable(fault)) => {
                    return Err(ReportBuiltDifferentlyError::Unavailable(fault));
                }
            }
        }
        Err(ReportBuiltDifferentlyError::Contended)
    }
}
