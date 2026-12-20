use std::collections::BTreeSet;

use plumage_backend_domain::{Item, Task};
use plumage_kernel::{Fault, IssueRef};

use crate::{ItemStore, ItemStoreError, TrackedIssue, Tracker, TrackerError};

/// One issue an item links, as the tracker answered when it was read.
#[derive(Debug)]
pub struct LinkedIssue {
    pub issue: IssueRef,
    pub read: Result<TrackedIssue, TrackerError>,
}

#[derive(Debug, thiserror::Error)]
pub enum ReadLinkedIssuesError {
    #[error("the board is unavailable")]
    Unavailable(#[source] Fault),
}

/// Reads the current text of every issue an item links, for a plume that has just been given it.
/// A verification also gets the issues of the work it verifies. An issue the tracker cannot give
/// is reported beside the others rather than failing the read.
pub struct ReadLinkedIssues<'a, S, T> {
    pub store: &'a S,
    pub tracker: &'a T,
}

impl<S: ItemStore, T: Tracker> ReadLinkedIssues<'_, S, T> {
    pub async fn run(&self, item: &Item) -> Result<Vec<LinkedIssue>, ReadLinkedIssuesError> {
        let mut issues: BTreeSet<IssueRef> = item.links.issues.clone();
        if let Task::Verify(work) = &item.task {
            let verified =
                self.store
                    .get(work)
                    .await
                    .map_err(|ItemStoreError::Unavailable(fault)| {
                        ReadLinkedIssuesError::Unavailable(fault)
                    })?;
            if let Some(verified) = verified {
                issues.extend(verified.item.links.issues);
            }
        }
        let mut read = Vec::with_capacity(issues.len());
        for issue in issues {
            let outcome = self.tracker.read(&issue).await;
            read.push(LinkedIssue {
                issue,
                read: outcome,
            });
        }
        Ok(read)
    }
}
