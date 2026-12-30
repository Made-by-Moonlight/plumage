use std::future::{Future, ready};

use plumage_backend_app::{SeenIdeas, TrackedIssue, Tracker, TrackerError};
use plumage_kernel::{IdeaSource, IdeaTracker, IssueRef};

pub struct UnconfiguredTracker;

impl Tracker for UnconfiguredTracker {
    fn read(
        &self,
        _issue: &IssueRef,
    ) -> impl Future<Output = Result<TrackedIssue, TrackerError>> + Send {
        ready(Err(TrackerError::Unavailable))
    }
}

pub struct IssueTrackers<G, L, N> {
    pub github: Option<G>,
    pub gitlab: Option<L>,
    pub linear: Option<N>,
}

impl<G: Tracker, L: Tracker, N: Tracker> Tracker for IssueTrackers<G, L, N> {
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
            IssueRef::Linear { .. } => match &self.linear {
                Some(tracker) => tracker.read(issue).await,
                None => Err(TrackerError::Unavailable),
            },
        }
    }

    async fn ideas(
        &self,
        source: &IdeaSource,
        tag: Option<&str>,
    ) -> Result<SeenIdeas, TrackerError> {
        match source.tracker {
            IdeaTracker::GitHub => match &self.github {
                Some(tracker) => tracker.ideas(source, tag).await,
                None => Err(TrackerError::Unavailable),
            },
            IdeaTracker::Linear => match &self.linear {
                Some(tracker) => tracker.ideas(source, tag).await,
                None => Err(TrackerError::Unavailable),
            },
        }
    }

    async fn comment(
        &self,
        source: &IdeaSource,
        number: u64,
        text: &str,
    ) -> Result<(), TrackerError> {
        match source.tracker {
            IdeaTracker::GitHub => match &self.github {
                Some(tracker) => tracker.comment(source, number, text).await,
                None => Err(TrackerError::Unavailable),
            },
            IdeaTracker::Linear => match &self.linear {
                Some(tracker) => tracker.comment(source, number, text).await,
                None => Err(TrackerError::Unavailable),
            },
        }
    }

    async fn close(&self, source: &IdeaSource, number: u64) -> Result<(), TrackerError> {
        match source.tracker {
            IdeaTracker::GitHub => match &self.github {
                Some(tracker) => tracker.close(source, number).await,
                None => Err(TrackerError::Unavailable),
            },
            IdeaTracker::Linear => match &self.linear {
                Some(tracker) => tracker.close(source, number).await,
                None => Err(TrackerError::Unavailable),
            },
        }
    }
}
