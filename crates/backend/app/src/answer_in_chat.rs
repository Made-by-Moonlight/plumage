use plumage_backend_domain::{
    AnswerError, ChatProposed, FilingError, ProposeError, answered_wait, filed_under, own_hold,
    propose,
};
use plumage_kernel::{
    ChatFiling, ChatMessage, Design, DesignVersion, Fault, PlumeName, ProjectId, Prose, Settling,
    ToldBuilder, Work, WorkId, WorkIdeas,
};

use crate::chat_ideas::on_board;
use crate::{
    ChatStore, ChatWriteError, Clock, IdeasWrite, ItemStore, ItemStoreError, MAX_ATTEMPTS,
    PresenceStore, SettleInChat, SettleInChatError, SpecStore, UsageStore,
    following::{design_drawn, designs_awaiting},
    work_ideas,
};

#[derive(Debug, thiserror::Error)]
pub enum AnswerInChatError {
    #[error("there is no project with this id")]
    UnknownProject,
    #[error("the project has no work with this id")]
    UnknownWork,
    #[error("nobody waits for the designer in this work")]
    NotAwaited,
    #[error("the work is not held by anyone; take it first")]
    NotHeld,
    #[error("{by} answers in this work")]
    HeldByOther { by: PlumeName },
    #[error("only a thread without a title is given one")]
    AlreadyFiled,
    #[error("the proposal cannot be kept: {0}")]
    BadProposal(ProposeError),
    #[error("what waited on a person was not settled: {0}")]
    NotSettled(#[source] SettleInChatError),
    #[error("others kept writing in this work; try again")]
    Contended,
    #[error("the chat is unavailable")]
    Unavailable(#[source] Fault),
}

/// The designer that holds a piece of work answers in its chat, which clears the mark that the
/// work waits for the designer. If a person wrote in it since the designer took it, the mark stays,
/// free for the next take. A thread that a person started in the main chat is first given its title
/// by the designer, in one step, and the answer goes there; the designer never moves a message to
/// other work. The answer may propose a decision and drafts for the work, which count once a person accepts them.
pub struct AnswerInChat<'a, S, C> {
    pub store: &'a S,
    pub clock: &'a C,
}

/// What a designer says in one answer.
pub struct Reply<'a> {
    pub text: &'a Prose,
    pub filing: Option<&'a ChatFiling>,
    pub proposed: Option<&'a ChatProposed>,
    /// Pages the answer attaches. Each is kept unchanged as the next version of the design of its
    /// name, with the answer, or none of them and no answer is kept.
    pub designs: Vec<Design>,
    /// What the person decided, settled with the answer: the answer keeps what the builder was
    /// told. Nothing is written if it cannot be settled.
    pub settling: Option<&'a Settling>,
}

/// An answer that was kept, and the design versions it made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Answered {
    pub message: ChatMessage,
    pub designs: Vec<DesignVersion>,
}

impl<S, C> AnswerInChat<'_, S, C>
where
    S: ChatStore + ItemStore + UsageStore + SpecStore + PresenceStore,
    C: Clock,
{
    pub async fn run(
        &self,
        plume: &PlumeName,
        project: &ProjectId,
        work: &WorkId,
        text: &Prose,
        filing: Option<&ChatFiling>,
        proposed: Option<&ChatProposed>,
    ) -> Result<ChatMessage, AnswerInChatError> {
        let reply = Reply {
            text,
            filing,
            proposed,
            designs: Vec::new(),
            settling: None,
        };
        self.run_reply(plume, project, work, &reply)
            .await
            .map(|answered| answered.message)
    }

    pub async fn run_reply(
        &self,
        plume: &PlumeName,
        project: &ProjectId,
        work: &WorkId,
        reply: &Reply<'_>,
    ) -> Result<Answered, AnswerInChatError> {
        let (text, filing, proposed, designs) = (
            reply.text,
            reply.filing,
            reply.proposed,
            reply.designs.as_slice(),
        );
        let stored = self.find(project, work).await?;
        own_hold(&stored, plume).map_err(answer_refused)?;
        if let (Some(_), Some(proposed)) = (filing, proposed) {
            self.check_proposal(plume, work, proposed).await?;
        }
        let work = &match filing {
            Some(filing) => self.file(plume, project, work, filing).await?,
            None => work.clone(),
        };
        if let Some(proposed) = proposed {
            self.keep_proposal(plume, project, work, proposed).await?;
        }
        if let Some(settling) = reply.settling {
            SettleInChat {
                store: self.store,
                clock: self.clock,
            }
            .run(plume, project, work, settling)
            .await
            .map_err(AnswerInChatError::NotSettled)?;
        }
        let message = ChatMessage {
            work: work.clone(),
            by: plume.clone(),
            at: self.clock.now(),
            text: text.clone(),
            images: Vec::new(),
            told: reply.settling.map(|settling| ToldBuilder {
                decided: settling.decided.clone(),
                told: settling.told.clone(),
            }),
        };
        let awaiting = designs_awaiting(self.store, project)
            .await
            .map_err(unreadable)?;
        let made = self
            .store
            .file_designed_message(project, &message, designs)
            .await
            .map_err(written)?;
        design_drawn(self.store, message.at, project, &awaiting)
            .await
            .map_err(unreadable)?;
        for _ in 0..MAX_ATTEMPTS {
            let current = self.find(project, work).await?;
            let hold = own_hold(&current, plume).map_err(answer_refused)?;
            let next = current
                .awaited
                .as_ref()
                .and_then(|awaited| answered_wait(awaited, hold));
            match self
                .store
                .swap_awaited(project, work, current.awaited.as_ref(), next.as_ref())
                .await
            {
                Ok(()) => {
                    return Ok(Answered {
                        message,
                        designs: made,
                    });
                }
                Err(ChatWriteError::Changed) => {}
                Err(error) => return Err(written(error)),
            }
        }
        Err(AnswerInChatError::Contended)
    }

    async fn check_proposal(
        &self,
        plume: &PlumeName,
        unfiled: &WorkId,
        proposed: &ChatProposed,
    ) -> Result<(), AnswerInChatError> {
        let ideas = WorkIdeas::none(unfiled);
        let board = on_board(self.store).await.map_err(unreadable)?;
        propose(&ideas, plume, self.clock.now(), proposed, &board)
            .map_err(AnswerInChatError::BadProposal)?;
        Ok(())
    }

    async fn keep_proposal(
        &self,
        plume: &PlumeName,
        project: &ProjectId,
        work: &WorkId,
        proposed: &ChatProposed,
    ) -> Result<(), AnswerInChatError> {
        for _ in 0..MAX_ATTEMPTS {
            let ideas = work_ideas(self.store, project, work)
                .await
                .map_err(unreadable)?;
            let board = on_board(self.store).await.map_err(unreadable)?;
            let made = propose(&ideas, plume, self.clock.now(), proposed, &board)
                .map_err(AnswerInChatError::BadProposal)?;
            let Some(made) = made else {
                return Ok(());
            };
            match self
                .store
                .write_ideas(project, work, &IdeasWrite::Propose(made), &[])
                .await
            {
                Ok(()) => return Ok(()),
                Err(ChatWriteError::Changed) => {}
                Err(error) => return Err(written(error)),
            }
        }
        Err(AnswerInChatError::Contended)
    }

    async fn file(
        &self,
        plume: &PlumeName,
        project: &ProjectId,
        unfiled: &WorkId,
        filing: &ChatFiling,
    ) -> Result<WorkId, AnswerInChatError> {
        for _ in 0..MAX_ATTEMPTS {
            let all = self.store.project_work(project).await.map_err(unreadable)?;
            let current = all
                .iter()
                .find(|found| &found.id == unfiled)
                .ok_or(AnswerInChatError::UnknownWork)?;
            own_hold(current, plume).map_err(answer_refused)?;
            let into = filed_under(&all, current, filing).map_err(|error| match error {
                FilingError::AlreadyFiled => AnswerInChatError::AlreadyFiled,
            })?;
            match self.store.refile_work(project, unfiled, &into).await {
                Ok(()) => return Ok(into.id),
                Err(ChatWriteError::Changed) => {}
                Err(error) => return Err(written(error)),
            }
        }
        Err(AnswerInChatError::Contended)
    }

    async fn find(&self, project: &ProjectId, work: &WorkId) -> Result<Work, AnswerInChatError> {
        let projects = self.store.projects().await.map_err(unreadable)?;
        if projects.iter().all(|known| &known.id != project) {
            return Err(AnswerInChatError::UnknownProject);
        }
        self.store
            .project_work(project)
            .await
            .map_err(unreadable)?
            .into_iter()
            .find(|found| &found.id == work)
            .ok_or(AnswerInChatError::UnknownWork)
    }
}

fn answer_refused(error: AnswerError) -> AnswerInChatError {
    match error {
        AnswerError::NotAwaited => AnswerInChatError::NotAwaited,
        AnswerError::NotHeld => AnswerInChatError::NotHeld,
        AnswerError::HeldByOther { by } => AnswerInChatError::HeldByOther { by },
    }
}

fn unreadable(error: ItemStoreError) -> AnswerInChatError {
    match error {
        ItemStoreError::Unavailable(fault) => AnswerInChatError::Unavailable(fault),
    }
}

fn written(error: ChatWriteError) -> AnswerInChatError {
    match error {
        ChatWriteError::UnknownProject => AnswerInChatError::UnknownProject,
        ChatWriteError::UnknownWork => AnswerInChatError::UnknownWork,
        ChatWriteError::Unavailable(fault) => AnswerInChatError::Unavailable(fault),
        error @ (ChatWriteError::AlreadyExists | ChatWriteError::Changed) => {
            AnswerInChatError::Unavailable(Fault::new(error))
        }
    }
}
