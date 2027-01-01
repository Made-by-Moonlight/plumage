use plumage_kernel::{MOST_REPLY, Prose, RepoName};

use super::session::{AgentSession, Stage};
use crate::{CheckoutError, ProgramFinder, ReadOrder, Reading, Workspaces};

/// A designer's answer was not kept for its chat.
#[derive(Debug, thiserror::Error)]
pub enum WriteReplyError {
    #[error("only a designer answers in a project's chat")]
    NotADesigner,
    #[error("this session's answer is written")]
    SessionOver,
    /// A person reads it at a glance, so it has to be said shorter, with the detail offered.
    #[error("the answer is over {max} characters")]
    TooLong { max: usize },
    /// A thread started in the main chat has to be given its title.
    #[error("give the thread a title")]
    Unfiled,
    /// Only a thread without a title is given one.
    #[error("this thread has its title already")]
    Filed,
    /// An answer that says nothing is no answer.
    #[error("the answer says nothing")]
    Placeholder,
    /// A sentence run as a command fails, and finished work could then never pass.
    #[error("check `{check}` is a sentence, not a command")]
    NotACommand { check: String },
    /// Only what a person decided is settled, so a person must have written last.
    #[error("a person did not write last, so there is no decision of theirs to settle")]
    NotDecided,
}

/// A repo the designer asked to read was not checked out.
#[derive(Debug, thiserror::Error)]
pub enum ReadRepoError {
    #[error("only a designer reads repos this way")]
    NotADesigner,
    #[error("this session's answer is written")]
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

impl<B: crate::BoardApi, W: Workspaces> AgentSession<B, W> {
    /// Checks out one of the roost's repos, read-only, for the designer to read, and returns its
    /// folder and how current it is. The repo its own folder holds is not checked out again. Nothing written there is
    /// kept.
    pub async fn read_repo(&mut self, repo: &RepoName) -> Result<Reading, ReadRepoError> {
        if self.chatting.is_none() {
            return Err(ReadRepoError::NotADesigner);
        }
        if let Stage::Over(_) = self.stage {
            return Err(ReadRepoError::SessionOver);
        }
        if *repo == self.seat.repo.name {
            return Ok(Reading {
                path: self.folder().to_owned(),
                freshness: self.freshness.clone(),
            });
        }
        let source = self.seat.repos.iter().find(|held| held.name == *repo);
        let source = source.ok_or_else(|| ReadRepoError::NotHeld(repo.clone()))?;
        let order = ReadOrder {
            plume: self.seat.plume.clone(),
            beside: self.seat.repo.name.clone(),
            repo: source.clone(),
        };
        let opened = self.workspaces.open_reading_beside(&order).await;
        opened.map_err(|source| ReadRepoError::NotReadable {
            repo: repo.clone(),
            source,
        })
    }
}

pub(super) fn says_something(text: &Prose) -> Result<(), WriteReplyError> {
    if text.is_placeholder() {
        Err(WriteReplyError::Placeholder)
    } else {
        Ok(())
    }
}

const SHELL_WORDS: [&str; 14] = [
    "cd", "test", "[", "export", "source", ".", "set", "echo", "true", "false", "eval", "exec",
    "exit", "!",
];

/// The first command word of a check, past any leading `NAME=VALUE` assignments.
fn command_word(command: &str) -> Option<&str> {
    command.split_whitespace().find(|word| {
        let assigned = word.split_once('=').is_some_and(|(name, _)| {
            !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        });
        !assigned
    })
}

/// Whether a check names something a shell could start, rather than being a sentence.
pub(super) fn names_a_program(command: &str, programs: &dyn ProgramFinder) -> bool {
    let Some(word) = command_word(command) else {
        return false;
    };
    word.contains('/')
        || word.starts_with(['$', '(', '.'])
        || SHELL_WORDS.contains(&word)
        || programs.finds(word)
}

pub(super) fn reply_fits(text: &Prose) -> Result<(), WriteReplyError> {
    says_something(text)?;
    if text.as_str().chars().count() > MOST_REPLY {
        Err(WriteReplyError::TooLong { max: MOST_REPLY })
    } else {
        Ok(())
    }
}
