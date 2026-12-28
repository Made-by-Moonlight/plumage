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
/// The decision counts when it is a link to an issue. A verification also gets the issues of the work it
/// verifies, and a rework those of the work it reworks. An issue the tracker cannot give
/// is reported beside the others rather than failing the read.
pub struct ReadLinkedIssues<'a, S, T> {
    pub store: &'a S,
    pub tracker: &'a T,
}

impl<S: ItemStore, T: Tracker> ReadLinkedIssues<'_, S, T> {
    pub async fn run(&self, item: &Item) -> Result<Vec<LinkedIssue>, ReadLinkedIssuesError> {
        let mut issues = BTreeSet::new();
        let mut seen = BTreeSet::new();
        let mut next = Some(item.clone());
        while let Some(current) = next.take() {
            if !seen.insert(current.name.clone()) {
                break;
            }
            issues.extend(current.links.issues.iter().cloned());
            issues.extend(
                current
                    .links
                    .decision
                    .iter()
                    .flat_map(|decision| IssueRef::parse(decision.as_str())),
            );
            let origin = match &current.task {
                Task::Verify(work) => Some(work.clone()),
                Task::Work => current.links.reworks.clone(),
            };
            if let Some(origin) = origin {
                next = self
                    .store
                    .get(&origin)
                    .await
                    .map_err(|ItemStoreError::Unavailable(fault)| {
                        ReadLinkedIssuesError::Unavailable(fault)
                    })?
                    .map(|stored| stored.item);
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
