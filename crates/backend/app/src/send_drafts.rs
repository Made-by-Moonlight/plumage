use plumage_backend_domain::{DefaultChecks, SendError, thread};
use plumage_kernel::{Fault, ItemName, PlumeName, RepoName, Thread, ThreadId};

use crate::draft_work::on_board;
use crate::rewrite::{Failed, Rewrite, rewrite};
use crate::{Change, Clock, ItemStore, ItemStoreError, ThreadStore};

#[derive(Debug, thiserror::Error)]
pub enum SendDraftsError {
    #[error("there is no thread with this id")]
    NotFound,
    #[error("{by} closed this thread; reopen it first")]
    Closed { by: PlumeName },
    #[error("{by} answers in this thread as its designer, so it may only propose")]
    OnlyProposes { by: PlumeName },
    #[error("this thread has no drafts to send")]
    NothingToSend,
    #[error("an item named {0} is on the board already")]
    NameTaken(ItemName),
    #[error("{0} is neither on the board nor drafted in this thread")]
    UnknownNeed(ItemName),
    /// Name the draft's checks, or have the server given default checks for its repo.
    #[error(
        "{item} names no checks and the server has no default checks for {repo}; name its checks"
    )]
    NoChecks { item: ItemName, repo: RepoName },
    /// Name the one repo the draft changes.
    #[error("{0} names no repo; name the one repo it changes")]
    NoRepo(ItemName),
    #[error("others kept writing in this thread or on the board; try again")]
    Contended,
    #[error("the board is unavailable")]
    Unavailable(#[source] Fault),
}

/// What sending a thread's drafts did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SentDrafts {
    pub thread: Thread,
    /// The items this put on the board; none if an earlier send already had.
    pub items: Vec<ItemName>,
}

/// Puts every draft of a thread on the board as open work, linked to its decision, or none of
/// them: the items and the thread are one write. Work in a repo that names no checks gets the
/// repo's default checks, as `AddItem` gives it, and if the repo has none nothing is sent. Every
/// draft names its own repo, and nothing is sent while one does not. Once sent, drafts are kept in the thread as sent,
/// so sending again adds nothing.
pub struct SendDrafts<'a, S, C> {
    pub store: &'a S,
    pub clock: &'a C,
    pub default_checks: &'a DefaultChecks,
}

impl<S: ItemStore + ThreadStore, C: Clock> SendDrafts<'_, S, C> {
    pub async fn run(&self, id: &ThreadId, by: &PlumeName) -> Result<SentDrafts, SendDraftsError> {
        let now = self.clock.now();
        let mut on_board = on_board(self.store).await.map_err(unavailable)?;
        let mut attempt = 0;
        loop {
            attempt += 1;
            let sent = rewrite(self.store, id, |current| {
                if current.drafts.is_empty() && !current.sent.is_empty() {
                    let thread = current.clone();
                    return Ok(Rewrite::Unchanged(SentDrafts {
                        thread,
                        items: Vec::new(),
                    }));
                }
                let (thread, items) =
                    thread::send(current, by, now, &on_board, self.default_checks)?;
                let names = items.iter().map(|item| item.name.clone()).collect();
                Ok(Rewrite::Write {
                    thread: Box::new(thread.clone()),
                    items: items
                        .into_iter()
                        .map(|item| Change::to(item, None))
                        .collect(),
                    then: SentDrafts {
                        thread,
                        items: names,
                    },
                })
            })
            .await;
            match sent {
                Err(Failed::Contended) if attempt < crate::MAX_ATTEMPTS => {
                    on_board = on_board_now(self.store).await?;
                }
                other => return other.map_err(failed),
            }
        }
    }
}

async fn on_board_now<S: ItemStore>(
    store: &S,
) -> Result<std::collections::BTreeSet<ItemName>, SendDraftsError> {
    on_board(store).await.map_err(unavailable)
}

fn unavailable(error: ItemStoreError) -> SendDraftsError {
    match error {
        ItemStoreError::Unavailable(fault) => SendDraftsError::Unavailable(fault),
    }
}

fn failed(failed: Failed<SendError>) -> SendDraftsError {
    match failed {
        Failed::NotFound => SendDraftsError::NotFound,
        Failed::Refused(refusal) => match refusal {
            SendError::Closed(closed) => SendDraftsError::Closed { by: closed.by },
            SendError::OnlyProposes(only) => SendDraftsError::OnlyProposes { by: only.by },
            SendError::NothingToSend => SendDraftsError::NothingToSend,
            SendError::NameTaken(name) => SendDraftsError::NameTaken(name),
            SendError::UnknownNeed(name) => SendDraftsError::UnknownNeed(name),
            SendError::NoChecks { item, repo } => SendDraftsError::NoChecks { item, repo },
            SendError::NoRepo(name) => SendDraftsError::NoRepo(name),
        },
        Failed::Contended => SendDraftsError::Contended,
        Failed::Unavailable(fault) => SendDraftsError::Unavailable(fault),
    }
}
