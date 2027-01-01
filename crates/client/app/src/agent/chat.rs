use std::path::PathBuf;

use plumage_kernel::{AERIE_WAKER, ChatMessage, PlumeName, Prose, WorkId};

use super::reply::{WriteReplyError, names_a_program, reply_fits};
use super::session::{AgentSession, Stage, Standing, Whoami};
use crate::{
    BoardApi, Freshness, Proposing, Reply, RepoSource, WaitingOnPerson, WorkBrief, Workspaces,
};

/// Everything a designer's agent is told about the one piece of work it answers in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatJob {
    pub plume: PlumeName,
    /// A fresh checkout of the latest default branch to read. Nothing written there is kept.
    pub folder: PathBuf,
    pub brief: WorkBrief,
    /// Every repo the plume's roost holds.
    pub repos: Vec<RepoSource>,
    /// How current the folder is.
    pub freshness: Freshness,
    /// A few brain facts that match the message and a few lines on how the project stands, worked
    /// out without a model. At most `CONTEXT_LIMIT` characters.
    pub known: String,
    /// What waits on the person about the thread's items, with what builders handed over.
    pub waiting: Vec<WaitingOnPerson>,
}

impl<B: BoardApi, W: Workspaces> AgentSession<B, W> {
    /// Gives a designer's agent the work it answers in, as it was when the plume took it.
    pub(super) fn chat_whoami(&mut self) -> Whoami {
        let Some(brief) = self.chatting.as_deref().cloned() else {
            return Whoami::NoWork;
        };
        if let Stage::Over(_) = self.stage {
            return Whoami::Done;
        }
        self.stage = Stage::Waiting(Standing::Chatting {
            work: brief.work.id.clone(),
        });
        Whoami::Chat(Box::new(ChatJob {
            plume: self.seat.plume.clone(),
            folder: self.folder().to_owned(),
            brief,
            repos: self.seat.repos.clone(),
            freshness: self.freshness.clone(),
            known: self.known.clone(),
            waiting: self.waiting.clone(),
        }))
    }

    /// Keeps the designer's answer for the roost to write in the chat. This is the session's one
    /// job, so it is over once this worked.
    pub fn answer_in_chat(&mut self, reply: &Reply) -> Result<(), WriteReplyError> {
        let Some(brief) = &self.chatting else {
            return Err(WriteReplyError::NotADesigner);
        };
        if let Stage::Over(_) = self.stage {
            return Err(WriteReplyError::SessionOver);
        }
        reply_fits(&reply.text)?;
        if let Some(programs) = &self.programs {
            let sentence = reply
                .drafts
                .iter()
                .flat_map(|draft| &draft.checks)
                .find(|check| !names_a_program(check.as_str(), &**programs));
            if let Some(check) = sentence {
                return Err(WriteReplyError::NotACommand {
                    check: check.as_str().to_owned(),
                });
            }
        }
        let work: WorkId = brief.work.id.clone();
        match (work.is_unfiled(), &reply.filing) {
            (true, None) => return Err(WriteReplyError::Unfiled),
            (false, Some(_)) => return Err(WriteReplyError::Filed),
            (true, Some(_)) | (false, None) => {}
        }
        if reply.settling.is_some() && !decided_by_person(&brief.messages, &self.seat.plume) {
            return Err(WriteReplyError::NotDecided);
        }
        let text: Prose = reply.text.clone();
        let filing = reply.filing.clone();
        let proposing = Box::new(Proposing {
            ruling: reply.ruling.clone(),
            drafts: reply.drafts.clone(),
            settling: None,
        });
        self.stage = Stage::Over(Standing::Answered {
            work,
            text,
            filing,
            proposing,
            settling: reply.settling.clone().map(Box::new),
        });
        Ok(())
    }
}

fn decided_by_person(messages: &[ChatMessage], designer: &PlumeName) -> bool {
    messages.last().is_some_and(|last| {
        last.by != *designer && !last.by.is_acting_for() && last.by.as_str() != AERIE_WAKER
    })
}
