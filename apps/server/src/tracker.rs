use std::future::{Future, ready};

use plumage_backend_app::{TrackedIssue, Tracker, TrackerError};
use plumage_kernel::IssueRef;

pub struct UnconfiguredTracker;

impl Tracker for UnconfiguredTracker {
    fn read(
        &self,
        _issue: &IssueRef,
    ) -> impl Future<Output = Result<TrackedIssue, TrackerError>> + Send {
        ready(Err(TrackerError::Unavailable))
    }
}
