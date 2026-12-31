use std::time::Duration;

use plumage_backend_domain::ask_designer;
use plumage_kernel::{
    AnswerText, ChatImage, ChatMessage, Fault, PlumeName, ProjectId, Prose, QuestionId, TextError,
    Title, UnixMillis, Work, WorkId, WorkState,
};

use crate::waiting_questions::Placed;
use crate::{
    AnswerQuestion, AnswerQuestionError, ChatStore, ChatWriteError, Clock, ItemStore,
    ItemStoreError, MAX_ATTEMPTS, UsageStore,
};

const UNFILED_LABEL: &str = "Not filed yet";

#[derive(Debug, thiserror::Error)]
pub enum SayInProjectError {
    #[error("there is no project with this id")]
    UnknownProject,
    #[error("the project has no work with this id")]
    UnknownWork,
    #[error("the work is archived; bring it back to say more in it")]
    Archived,
    #[error(
        "the thread has a question waiting for this reply, and an answer is at most 5,000 characters"
    )]
    TooLongToAnswer(#[source] TextError),
    #[error("the chat is unavailable")]
    Unavailable(#[source] Fault),
}

/// A person says something in a thread of a project's chat, which then waits for the designer to
/// answer it unless the work is done. Said without naming a thread, it starts a new one, kept at
/// once under new untitled work, which waits for the designer to answer there and give it a title.
/// When the thread has a question waiting on a person, the reply answers the oldest of them instead,
/// and the designer is not asked.
pub struct SayInProject<'a, S, C> {
    pub store: &'a S,
    pub clock: &'a C,
}

impl<S: ChatStore + ItemStore + UsageStore, C: Clock> SayInProject<'_, S, C> {
    pub async fn run(
        &self,
        project: &ProjectId,
        work: Option<&WorkId>,
        by: &PlumeName,
        text: &Prose,
        images: Vec<ChatImage>,
    ) -> Result<ChatMessage, SayInProjectError> {
        self.run_answering(project, work, by, text, images, None)
            .await
    }

    /// Like `run`, but the message answers `question` when that one still waits in the thread, and
    /// no question when it does not. Without `question`, it answers the oldest that waits there.
    pub async fn run_answering(
        &self,
        project: &ProjectId,
        work: Option<&WorkId>,
        by: &PlumeName,
        text: &Prose,
        images: Vec<ChatImage>,
        question: Option<&QuestionId>,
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
                if stored.iter().any(|found| {
                    &found.id == work && found.archived && !found.id.is_other_questions()
                }) {
                    return Err(SayInProjectError::Archived);
                }
                work.clone()
            }
            None => self.unfiled(project, &stored, at).await?,
        };
        let work = &work;
        let waiting = Placed::find(self.store, at)
            .await
            .map_err(|error| match error {
                ItemStoreError::Unavailable(fault) => SayInProjectError::Unavailable(fault),
            })?
            .in_work(project, work)
            .iter()
            .find(|asked| question.is_none_or(|chosen| chosen == &asked.question.id))
            .map(|asked| asked.question.id.clone());
        let answer = match waiting {
            Some(_) => {
                Some(AnswerText::parse(text.as_str()).map_err(SayInProjectError::TooLongToAnswer)?)
            }
            None => None,
        };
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
        if let (Some(question), Some(answer)) = (waiting, answer) {
            self.answer(&question, by, &answer).await?;
        } else {
            self.mark_waiting(project, work, message.at).await?;
        }
        Ok(message)
    }

    async fn answer(
        &self,
        question: &QuestionId,
        by: &PlumeName,
        answer: &AnswerText,
    ) -> Result<(), SayInProjectError> {
        let answering = AnswerQuestion {
            store: self.store,
            clock: self.clock,
        };
        match answering.run(question, by, answer).await {
            Ok(_)
            | Err(
                AnswerQuestionError::NotFound
                | AnswerQuestionError::AlreadyAnswered { .. }
                | AnswerQuestionError::Withdrawn { .. },
            ) => Ok(()),
            Err(error @ AnswerQuestionError::Contended) => {
                Err(SayInProjectError::Unavailable(Fault::new(error)))
            }
            Err(AnswerQuestionError::Unavailable(fault)) => {
                Err(SayInProjectError::Unavailable(fault))
            }
        }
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
