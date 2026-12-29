use std::collections::BTreeMap;
use std::future::{Future, ready};
use std::sync::RwLock;
use std::sync::atomic::{AtomicUsize, Ordering};

use plumage_backend_app::{SeenIdeas, TrackedIssue, Tracker, TrackerError};
use plumage_backend_domain::SeenIdea;
use plumage_kernel::{IdeaSource, IssueRef};

#[derive(Default)]
pub struct InMemoryTracker {
    issues: RwLock<BTreeMap<IssueRef, Result<TrackedIssue, TrackerError>>>,
    open: RwLock<Vec<SeenIdea>>,
    version: AtomicUsize,
    counted: AtomicUsize,
    unavailable: RwLock<bool>,
    comments: RwLock<Vec<(u64, String)>>,
    closed: RwLock<Vec<u64>>,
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
    pub fn set_open(&self, idea: SeenIdea) {
        let mut open = self
            .open
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        open.retain(|seen| seen.number != idea.number);
        open.push(idea);
        self.version.fetch_add(1, Ordering::SeqCst);
    }

    pub fn set_ideas_unavailable(&self, unavailable: bool) {
        *self
            .unavailable
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = unavailable;
    }
    pub fn counted_requests(&self) -> usize {
        self.counted.load(Ordering::SeqCst)
    }

    pub fn comments(&self) -> Vec<(u64, String)> {
        self.comments
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    pub fn closed(&self) -> Vec<u64> {
        self.closed
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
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

    fn ideas(
        &self,
        _source: &IdeaSource,
        tag: Option<&str>,
    ) -> impl Future<Output = Result<SeenIdeas, TrackerError>> + Send {
        let unavailable = *self
            .unavailable
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let now = self.version.load(Ordering::SeqCst).to_string();
        ready(if unavailable {
            Err(TrackerError::Unavailable)
        } else if tag == Some(now.as_str()) {
            Ok(SeenIdeas::Unchanged)
        } else {
            self.counted.fetch_add(1, Ordering::SeqCst);
            Ok(SeenIdeas::Fresh {
                tag: Some(now),
                ideas: self
                    .open
                    .read()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .clone(),
            })
        })
    }

    fn comment(
        &self,
        _source: &IdeaSource,
        number: u64,
        text: &str,
    ) -> impl Future<Output = Result<(), TrackerError>> + Send {
        self.comments
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push((number, text.to_owned()));
        ready(Ok(()))
    }

    fn close(
        &self,
        _source: &IdeaSource,
        number: u64,
    ) -> impl Future<Output = Result<(), TrackerError>> + Send {
        self.closed
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(number);
        ready(Ok(()))
    }
}
