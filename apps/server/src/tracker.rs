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

pub struct IssueTrackers<G, L> {
    pub github: Option<G>,
    pub gitlab: Option<L>,
}

impl<G: Tracker, L: Tracker> Tracker for IssueTrackers<G, L> {
    async fn read(&self, issue: &IssueRef) -> Result<TrackedIssue, TrackerError> {
        match issue {
            IssueRef::GitHub { .. } => match &self.github {
                Some(tracker) => tracker.read(issue).await,
                None => Err(TrackerError::Unavailable),
            },
            IssueRef::GitLab { .. } => match &self.gitlab {
                Some(tracker) => tracker.read(issue).await,
                None => Err(TrackerError::Unavailable),
            },
            IssueRef::Linear { .. } => Err(TrackerError::Unavailable),
        }
    }
}
