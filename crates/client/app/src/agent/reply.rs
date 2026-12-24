use std::path::PathBuf;

use plumage_client_domain::AskedQuestion;
use plumage_kernel::{
    AnswerText, DecisionId, MOST_REPLY, PlumeName, Prose, QuestionId, RepoName, Thread,
    ThreadFiling, ThreadId,
};

use super::session::{AgentSession, Stage, Standing, Whoami, WhoamiError};
use crate::{
    BoardApi, BoardApiError, BrainApi, BrainApiError, BrainBriefQuery, CheckoutError,
    DesignApiError, DesignerBrain, ReadOrder, Replies, Reply, RepoSource, Workspaces, full_reason,
};

const DESIGNER_LESSON_LIMIT: usize = 12;

/// Everything a designer's agent is told about the one reply it writes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DesignJob {
    pub plume: PlumeName,
    /// A fresh checkout of the latest default branch to read. Nothing written there is kept.
    pub folder: PathBuf,
    pub thread: Thread,
    /// Every repo the plume's roost holds. The agent reads any of them, each checked out when it
    /// first asks, and each draft names the one it changes.
    pub repos: Vec<RepoSource>,
    /// What plumes asked about the thread's items and nobody settled, oldest first. A person
    /// answers them in the thread, in their own words.
    pub questions: Vec<AskedQuestion>,
    /// Every recorded decision across threads, every feature with its board items' states, and
    /// every decision, feature, repo and relevant lesson from the brain.
    pub brain: DesignerBrain,
}

/// A designer's reply was not written in its thread.
#[derive(Debug, thiserror::Error)]
pub enum WriteReplyError {
    #[error("only a designer replies in a design thread")]
    NotADesigner,
    #[error("this session's reply is written")]
    SessionOver,
    #[error("the reply is no longer the plume's to write")]
    Lost,
    /// Something in it has to change before it can be written.
    #[error("the reply was refused")]
    Refused(#[source] DesignApiError),
    /// A person reads it at a glance, so it has to be said shorter, with the detail offered.
    #[error("the reply is over {max} characters")]
    TooLong { max: usize },
    /// In a work's chat the designer proposes a decision and drafts, and nothing else.
    #[error("a chat answer proposes no threads and no repos")]
    NoSplitInChat,
    /// A message written without naming work has to be filed under the work it is about.
    #[error("say which work the message goes under")]
    Unfiled,
    /// Only a message written without naming work is filed by the designer.
    #[error("this work's messages are filed already")]
    Filed,
    /// A reply that says nothing is no answer.
    #[error("the reply says nothing")]
    Placeholder,
    /// Sending the same again may work.
    #[error("the reply was not written")]
    NotWritten(#[source] DesignApiError),
}

/// A repo the designer asked to read was not checked out.
#[derive(Debug, thiserror::Error)]
pub enum ReadRepoError {
    #[error("only a designer reads repos this way")]
    NotADesigner,
    #[error("this session's reply is written")]
    SessionOver,
    /// The roost does not hold it. The designer may propose adding it.
    #[error("this roost holds no repo {0}")]
    NotHeld(RepoName),
    /// Asking again may work.
    #[error("{repo} could not be checked out")]
    NotReadable {
        repo: RepoName,
        #[source]
        source: CheckoutError,
    },
}

/// An answer the designer gave was not recorded on its question.
#[derive(Debug, thiserror::Error)]
pub enum RecordAnswerError {
    #[error("only a designer records answers in a design thread")]
    NotADesigner,
    #[error("this session's reply is written")]
    SessionOver,
    #[error("no open question in this thread is called {0}")]
    NotAsked(QuestionId),
    /// The thread's questions could not be read, so nothing was recorded. Asking again may work.
    #[error("the thread's questions could not be read")]
    Unread(#[source] DesignApiError),
    /// The question is settled, or the answer has to change.
    #[error("the answer was refused")]
    Refused(#[source] BoardApiError),
    /// Sending the same again may work.
    #[error("the answer was not recorded")]
    NotRecorded(#[source] BoardApiError),
}

impl<B: BoardApi + Replies, W: Workspaces> AgentSession<B, W> {
    /// Gives a designer's agent its thread, as it is now. The plume must still hold its reply.
    pub async fn designer_whoami(&mut self, thread: &ThreadId) -> Result<Whoami, WhoamiError>
    where
        B: BrainApi,
    {
        if let Stage::Over(_) = self.stage {
            return Ok(Whoami::Done);
        }
        let assignee = self.seat.assignee();
        let taken = match self.board.take_reply(&assignee).await {
            Ok(Some(held)) if &held.id == thread => {
                let asked = self.board.open_questions(thread).await;
                asked.map(|questions| Some((held, questions)))
            }
            Ok(Some(_) | None) => Ok(None),
            Err(error) => Err(error),
        };
        match taken {
            Ok(Some((held, questions))) => {
                let query = designer_query(&held);
                let brain = match self.board.designer_brain(&query).await {
                    Ok(brain) => {
                        for entry in &brain.entries {
                            self.seen_entries.insert(entry.name.clone(), entry.clone());
                        }
                        brain
                    }
                    Err(BrainApiError::Unimplemented) => DesignerBrain::default(),
                    Err(error) => {
                        let why = full_reason(&error);
                        self.stage = Stage::Waiting(match &self.stage {
                            Stage::Waiting(Standing::Designing { .. }) => Standing::Designing {
                                thread: thread.clone(),
                                unheard: Some(why),
                            },
                            Stage::Waiting(_) | Stage::Working { .. } | Stage::Over(_) => {
                                Standing::Unanswered { why }
                            }
                        });
                        return Err(WhoamiError::Brain(error));
                    }
                };
                self.stage = Stage::Waiting(Standing::Designing {
                    thread: thread.clone(),
                    unheard: None,
                });
                Ok(Whoami::Design(Box::new(DesignJob {
                    plume: self.seat.plume.clone(),
                    folder: self.folder().to_owned(),
                    thread: held,
                    repos: self.seat.repos.clone(),
                    questions,
                    brain,
                })))
            }
            Ok(None) => {
                self.stage = Stage::Over(Standing::NoWork);
                Ok(Whoami::NoWork)
            }
            Err(error) => {
                let why = full_reason(&error);
                self.stage = Stage::Waiting(match &self.stage {
                    Stage::Waiting(Standing::Designing { .. }) => Standing::Designing {
                        thread: thread.clone(),
                        unheard: Some(why),
                    },
                    Stage::Waiting(_) | Stage::Working { .. } | Stage::Over(_) => {
                        Standing::Unanswered { why }
                    }
                });
                Err(WhoamiError::Replying(error))
            }
        }
    }

    /// Checks out one of the roost's repos, read-only, for the designer to read, and returns its
    /// folder. The repo its own folder holds is not checked out again. Nothing written there is
    /// kept.
    pub async fn read_repo(&mut self, repo: &RepoName) -> Result<PathBuf, ReadRepoError> {
        if self.replying.is_none() && self.chatting.is_none() {
            return Err(ReadRepoError::NotADesigner);
        }
        if let Stage::Over(_) = self.stage {
            return Err(ReadRepoError::SessionOver);
        }
        if *repo == self.seat.repo.name {
            return Ok(self.folder().to_owned());
        }
        let source = self.seat.repos.iter().find(|held| held.name == *repo);
        let source = source.ok_or_else(|| ReadRepoError::NotHeld(repo.clone()))?;
        let order = ReadOrder {
            plume: self.seat.plume.clone(),
            beside: self.seat.repo.name.clone(),
            repo: source.clone(),
        };
        let opened = self.workspaces.open_read(&order).await;
        opened.map_err(|source| ReadRepoError::NotReadable {
            repo: repo.clone(),
            source,
        })
    }

    /// Names and files the designer's thread, as a person could. The session goes on: the reply
    /// is still to be written.
    pub async fn file_thread(&mut self, filing: &ThreadFiling) -> Result<Thread, WriteReplyError> {
        let Some(thread) = self.replying.clone() else {
            return Err(WriteReplyError::NotADesigner);
        };
        if let Stage::Over(_) = self.stage {
            return Err(WriteReplyError::SessionOver);
        }
        let filed = self.board.file_thread(&thread, filing).await;
        filed.map_err(|error| match error {
            DesignApiError::ThreadNotFound | DesignApiError::ThreadClosed { .. } => {
                self.stage = Stage::Over(Standing::NoWork);
                WriteReplyError::Lost
            }
            DesignApiError::InvalidFields(_) => WriteReplyError::Refused(error),
            DesignApiError::UnknownDecision(_)
            | DesignApiError::DecisionNotFound
            | DesignApiError::NameTaken(_)
            | DesignApiError::UnknownNeed(_)
            | DesignApiError::DraftedTwice(_)
            | DesignApiError::NoRepo(_)
            | DesignApiError::BigPicture
            | DesignApiError::ReplacesOtherDecision(_)
            | DesignApiError::TooLong { .. }
            | DesignApiError::ReplyNotAwaited { .. }
            | DesignApiError::Contended
            | DesignApiError::BoardUnavailable
            | DesignApiError::Unreachable(_)
            | DesignApiError::BadResponse(_)
            | DesignApiError::DraftNotFound(_)
            | DesignApiError::DraftSent(_)
            | DesignApiError::NothingToSend
            | DesignApiError::NotFromAThread
            | DesignApiError::QuestionNotFound
            | DesignApiError::AlreadyAnswered { .. }
            | DesignApiError::QuestionWithdrawn { .. }
            | DesignApiError::ProposalNotFound
            | DesignApiError::ProposalHandled { .. }
            | DesignApiError::OnlyProposes { .. } => WriteReplyError::NotWritten(error),
        })
    }

    /// Records an answer on an open question about one of the thread's items, under the
    /// designer's name, so the plume that asked carries on. The session goes on: the reply that
    /// says so is still to be written.
    pub async fn record_answer(
        &mut self,
        question: &QuestionId,
        answer: &AnswerText,
    ) -> Result<AskedQuestion, RecordAnswerError> {
        let Some(thread) = self.replying.clone() else {
            return Err(RecordAnswerError::NotADesigner);
        };
        if let Stage::Over(_) = self.stage {
            return Err(RecordAnswerError::SessionOver);
        }
        let open = self.board.open_questions(&thread).await;
        let open = open.map_err(RecordAnswerError::Unread)?;
        let Some(asked) = open
            .into_iter()
            .find(|asked| &asked.question.id == question)
        else {
            return Err(RecordAnswerError::NotAsked(question.clone()));
        };
        let recorded = self.board.answer(question, &self.seat.plume, answer).await;
        let question = recorded.map_err(answer_refused)?;
        Ok(AskedQuestion { question, ..asked })
    }

    /// Writes the designer's answer, with what it proposes for a person to accept. This is the
    /// session's one job, so it is over once this worked.
    pub async fn reply(&mut self, reply: Reply) -> Result<(), WriteReplyError> {
        let Some(thread) = self.replying.clone() else {
            return Err(WriteReplyError::NotADesigner);
        };
        if let Stage::Over(_) = self.stage {
            return Err(WriteReplyError::SessionOver);
        }
        says_something(&reply.text)?;
        let mut reply = reply;
        if reply.ruling.is_some() {
            for draft in &mut reply.drafts {
                draft.decision = DecisionId::of(&thread, 0);
            }
        }
        let written = self.board.reply(&thread, &self.seat.plume, &reply).await;
        let Err(error) = written else {
            self.stage = Stage::Over(Standing::Replied { thread });
            return Ok(());
        };
        match error {
            DesignApiError::ReplyNotAwaited { .. }
            | DesignApiError::ThreadNotFound
            | DesignApiError::ThreadClosed { .. } => {
                self.stage = Stage::Over(Standing::NoWork);
                Err(WriteReplyError::Lost)
            }
            DesignApiError::UnknownDecision(_)
            | DesignApiError::DecisionNotFound
            | DesignApiError::NameTaken(_)
            | DesignApiError::UnknownNeed(_)
            | DesignApiError::DraftedTwice(_)
            | DesignApiError::NoRepo(_)
            | DesignApiError::BigPicture
            | DesignApiError::ReplacesOtherDecision(_)
            | DesignApiError::InvalidFields(_) => Err(WriteReplyError::Refused(error)),
            DesignApiError::TooLong { max } => Err(WriteReplyError::TooLong { max }),
            DesignApiError::Contended
            | DesignApiError::BoardUnavailable
            | DesignApiError::Unreachable(_)
            | DesignApiError::BadResponse(_)
            | DesignApiError::DraftNotFound(_)
            | DesignApiError::DraftSent(_)
            | DesignApiError::NothingToSend
            | DesignApiError::NotFromAThread
            | DesignApiError::QuestionNotFound
            | DesignApiError::AlreadyAnswered { .. }
            | DesignApiError::QuestionWithdrawn { .. }
            | DesignApiError::ProposalNotFound
            | DesignApiError::ProposalHandled { .. }
            | DesignApiError::OnlyProposes { .. } => {
                self.stage = Stage::Waiting(Standing::Designing {
                    thread,
                    unheard: Some(full_reason(&error)),
                });
                Err(WriteReplyError::NotWritten(error))
            }
        }
    }
}

pub(super) fn says_something(text: &Prose) -> Result<(), WriteReplyError> {
    if text.is_placeholder() {
        Err(WriteReplyError::Placeholder)
    } else {
        Ok(())
    }
}

pub(super) fn reply_fits(text: &Prose) -> Result<(), WriteReplyError> {
    says_something(text)?;
    if text.as_str().chars().count() > MOST_REPLY {
        Err(WriteReplyError::TooLong { max: MOST_REPLY })
    } else {
        Ok(())
    }
}

fn answer_refused(error: BoardApiError) -> RecordAnswerError {
    match error {
        BoardApiError::QuestionNotFound
        | BoardApiError::AlreadyAnswered { .. }
        | BoardApiError::QuestionWithdrawn { .. }
        | BoardApiError::InvalidFields(_) => RecordAnswerError::Refused(error),
        BoardApiError::NotFound
        | BoardApiError::AlreadyExists
        | BoardApiError::UnknownVerifiedItem
        | BoardApiError::VerifiesAVerification
        | BoardApiError::MissingOutcome
        | BoardApiError::UnknownLinkedItem(_)
        | BoardApiError::ClaimedByOther { .. }
        | BoardApiError::ItemDone
        | BoardApiError::NeedsPerson
        | BoardApiError::AwaitsAnswer { .. }
        | BoardApiError::ContextAlreadyWanted { .. }
        | BoardApiError::QuestionOpen { .. }
        | BoardApiError::MissingVerdict
        | BoardApiError::VerdictOnWork
        | BoardApiError::MissingCommit
        | BoardApiError::WorkNotBuilt
        | BoardApiError::OtherCommit
        | BoardApiError::ChecksOnVerification
        | BoardApiError::NotSubmitted
        | BoardApiError::SplitRefused(_)
        | BoardApiError::ChecksDiffer
        | BoardApiError::NotVerified
        | BoardApiError::VerifiedTooOften
        | BoardApiError::Withdrawn { .. }
        | BoardApiError::NeedsItself
        | BoardApiError::OutcomeOnVerification
        | BoardApiError::HasHistory { .. }
        | BoardApiError::NeededBy { .. }
        | BoardApiError::TooLong { .. }
        | BoardApiError::NotClaimed
        | BoardApiError::LeaseExpired
        | BoardApiError::Contended
        | BoardApiError::BoardUnavailable
        | BoardApiError::Unreachable(_)
        | BoardApiError::BadResponse(_) => RecordAnswerError::NotRecorded(error),
    }
}

fn designer_query(thread: &Thread) -> BrainBriefQuery {
    let mut repos: Vec<RepoName> = thread.repo.iter().cloned().collect();
    for repo in &thread.reads {
        if !repos.contains(repo) {
            repos.push(repo.clone());
        }
    }
    let tags = thread.tags.iter().cloned().collect();
    let mut parts = vec![thread.title.as_str().to_owned()];
    for message in thread.messages.iter().rev().take(4) {
        parts.push(message.text.as_str().to_owned());
    }
    BrainBriefQuery {
        repos,
        paths: Vec::new(),
        tags,
        text: parts.join("\n"),
        limit: DESIGNER_LESSON_LIMIT,
    }
}
