use std::collections::BTreeMap;
use std::future::{Future, ready};
use std::sync::RwLock;

use plumage_backend_app::{TrackedIssue, Tracker, TrackerError};
use plumage_kernel::IssueRef;

#[derive(Default)]
pub struct InMemoryTracker {
    issues: RwLock<BTreeMap<IssueRef, Result<TrackedIssue, TrackerError>>>,
}

impl InMemoryTracker {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_issue(&self, issue: IssueRef, tracked: TrackedIssue) {
        self.issues
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(issue, Ok(tracked));
    }

    pub fn set_error(&self, issue: IssueRef, error: TrackerError) {
        self.issues
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(issue, Err(error));
    }
}

impl Tracker for InMemoryTracker {
    fn read(
        &self,
        issue: &IssueRef,
    ) -> impl Future<Output = Result<TrackedIssue, TrackerError>> + Send {
        ready(
            match self
                .issues
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .get(issue)
            {
                Some(Ok(tracked)) => Ok(tracked.clone()),
                Some(Err(TrackerError::NotFound)) | None => Err(TrackerError::NotFound),
                Some(Err(TrackerError::NoAccess)) => Err(TrackerError::NoAccess),
                Some(Err(TrackerError::Unavailable)) => Err(TrackerError::Unavailable),
            },
        )
    }
}
