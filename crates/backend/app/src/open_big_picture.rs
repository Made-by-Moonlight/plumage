use plumage_backend_domain::thread::{big_picture, big_picture_id};
use plumage_kernel::{Fault, PlumeName, Thread, ThreadKind};

use crate::{Clock, ItemStoreError, MAX_ATTEMPTS, ThreadChange, ThreadStore, UpdateError};

#[derive(Debug, thiserror::Error)]
pub enum OpenBigPictureError {
    #[error("other threads kept taking the names it could have; try again")]
    Contended,
    #[error("the board is unavailable")]
    Unavailable(#[source] Fault),
}

const MOST_NAMES: u32 = 100;

/// The standing big-picture thread, where the design as a whole is talked about with a designer.
/// It is started by whoever opens it first, and there is one.
pub struct OpenBigPicture<'a, S, C> {
    pub store: &'a S,
    pub clock: &'a C,
}

impl<S: ThreadStore, C: Clock> OpenBigPicture<'_, S, C> {
    pub async fn run(&self, by: &PlumeName) -> Result<Thread, OpenBigPictureError> {
        'names: for number in 1..=MOST_NAMES {
            let id = big_picture_id(number);
            for _ in 0..MAX_ATTEMPTS {
                let stored = self.store.thread(&id).await.map_err(unavailable)?;
                match stored {
                    Some(stored) if stored.thread.kind == ThreadKind::BigPicture => {
                        return Ok(stored.thread);
                    }
                    Some(_) => continue 'names,
                    None => {}
                }
                let change = ThreadChange {
                    thread: big_picture(id.clone(), by, self.clock.now()),
                    expected: None,
                };
                match self.store.write_thread(&change, &[]).await {
                    Ok(()) => return Ok(change.thread),
                    Err(UpdateError::Stale) => {}
                    Err(UpdateError::Unavailable(fault)) => {
                        return Err(OpenBigPictureError::Unavailable(fault));
                    }
                }
            }
            return Err(OpenBigPictureError::Contended);
        }
        Err(OpenBigPictureError::Contended)
    }
}

fn unavailable(error: ItemStoreError) -> OpenBigPictureError {
    match error {
        ItemStoreError::Unavailable(fault) => OpenBigPictureError::Unavailable(fault),
    }
}
