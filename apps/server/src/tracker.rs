use std::future::{Future, ready};

use plumage_backend_app::{SeenIdeas, TrackedIssue, Tracker, TrackerError};
use plumage_kernel::{IdeaHost, IdeaSource, IssueRef};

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
        match source.host {
            IdeaHost::GitHub => match &self.github {
                Some(tracker) => tracker.ideas(source, tag).await,
                None => Err(TrackerError::Unavailable),
            },
            IdeaHost::GitLab => match &self.gitlab {
                Some(tracker) => tracker.ideas(source, tag).await,
                None => Err(TrackerError::Unavailable),
            },
            IdeaHost::Linear => match &self.linear {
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
        match source.host {
            IdeaHost::GitHub => match &self.github {
                Some(tracker) => tracker.comment(source, number, text).await,
                None => Err(TrackerError::Unavailable),
            },
            IdeaHost::GitLab => match &self.gitlab {
                Some(tracker) => tracker.comment(source, number, text).await,
                None => Err(TrackerError::Unavailable),
            },
            IdeaHost::Linear => match &self.linear {
                Some(tracker) => tracker.comment(source, number, text).await,
                None => Err(TrackerError::Unavailable),
            },
        }
    }

    async fn close(&self, source: &IdeaSource, number: u64) -> Result<(), TrackerError> {
        match source.host {
            IdeaHost::GitHub => match &self.github {
                Some(tracker) => tracker.close(source, number).await,
                None => Err(TrackerError::Unavailable),
            },
            IdeaHost::GitLab => match &self.gitlab {
                Some(tracker) => tracker.close(source, number).await,
                None => Err(TrackerError::Unavailable),
            },
            IdeaHost::Linear => match &self.linear {
                Some(tracker) => tracker.close(source, number).await,
                None => Err(TrackerError::Unavailable),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use std::future::{Future, ready};
    use std::sync::Mutex;

    use plumage_backend_app::{SeenIdeas, Tracker, TrackerError};
    use plumage_kernel::{IdeaHost, IdeaSource, TrackerName, UnixMillis};

    use super::IssueTrackers;

    struct Named(&'static str, Mutex<Vec<String>>);

    impl Named {
        fn new(name: &'static str) -> Self {
            Self(name, Mutex::new(Vec::new()))
        }

        fn heard(&self) -> Vec<String> {
            self.1
                .lock()
                .map_or_else(|_| Vec::new(), |heard| heard.clone())
        }

        fn note(&self, what: &str) {
            if let Ok(mut heard) = self.1.lock() {
                heard.push(format!("{} {what}", self.0));
            }
        }
    }

    impl Tracker for Named {
        fn read(
            &self,
            _issue: &plumage_kernel::IssueRef,
        ) -> impl Future<Output = Result<plumage_backend_app::TrackedIssue, TrackerError>> + Send
        {
            ready(Err(TrackerError::Unavailable))
        }

        fn ideas(
            &self,
            _source: &IdeaSource,
            _tag: Option<&str>,
        ) -> impl Future<Output = Result<SeenIdeas, TrackerError>> + Send {
            self.note("ideas");
            ready(Ok(SeenIdeas::Unchanged))
        }

        fn comment(
            &self,
            _source: &IdeaSource,
            number: u64,
            _text: &str,
        ) -> impl Future<Output = Result<(), TrackerError>> + Send {
            self.note(&format!("comment {number}"));
            ready(Ok(()))
        }

        fn close(
            &self,
            _source: &IdeaSource,
            number: u64,
        ) -> impl Future<Output = Result<(), TrackerError>> + Send {
            self.note(&format!("close {number}"));
            ready(Ok(()))
        }
    }

    fn source(host: IdeaHost) -> IdeaSource {
        IdeaSource {
            project: "shop".parse().unwrap(),
            host,
            owner: TrackerName::parse("moon").unwrap(),
            repo: TrackerName::parse("shop").unwrap(),
            people: vec![TrackerName::parse("ada").unwrap()],
            connected_at: UnixMillis::new(0),
        }
    }

    #[tokio::test]
    async fn each_source_is_asked_and_written_to_at_its_own_tracker() {
        let trackers = IssueTrackers {
            github: Some(Named::new("github")),
            gitlab: Some(Named::new("gitlab")),
            linear: Some(Named::new("linear")),
        };

        for host in IdeaHost::ALL {
            trackers.ideas(&source(host), None).await.unwrap();
            trackers.comment(&source(host), 3, "Hi").await.unwrap();
            trackers.close(&source(host), 4).await.unwrap();
        }

        assert_eq!(
            trackers.github.as_ref().map(Named::heard),
            Some(vec![
                "github ideas".to_owned(),
                "github comment 3".to_owned(),
                "github close 4".to_owned()
            ])
        );
        assert_eq!(
            trackers.gitlab.as_ref().map(Named::heard),
            Some(vec![
                "gitlab ideas".to_owned(),
                "gitlab comment 3".to_owned(),
                "gitlab close 4".to_owned()
            ])
        );
        assert_eq!(
            trackers.linear.as_ref().map(Named::heard),
            Some(vec![
                "linear ideas".to_owned(),
                "linear comment 3".to_owned(),
                "linear close 4".to_owned()
            ])
        );
    }

    #[tokio::test]
    async fn a_source_whose_tracker_is_not_configured_is_unavailable() {
        let trackers: IssueTrackers<Named, Named, Named> = IssueTrackers {
            github: Some(Named::new("github")),
            gitlab: None,
            linear: None,
        };

        assert!(matches!(
            trackers.ideas(&source(IdeaHost::GitLab), None).await,
            Err(TrackerError::Unavailable)
        ));
        assert!(matches!(
            trackers.comment(&source(IdeaHost::GitLab), 1, "Hi").await,
            Err(TrackerError::Unavailable)
        ));
        assert!(matches!(
            trackers.close(&source(IdeaHost::GitLab), 1).await,
            Err(TrackerError::Unavailable)
        ));
        assert!(matches!(
            trackers.ideas(&source(IdeaHost::Linear), None).await,
            Err(TrackerError::Unavailable)
        ));
        assert!(matches!(
            trackers.comment(&source(IdeaHost::Linear), 1, "Hi").await,
            Err(TrackerError::Unavailable)
        ));
        assert!(matches!(
            trackers.close(&source(IdeaHost::Linear), 1).await,
            Err(TrackerError::Unavailable)
        ));
        assert!(
            trackers
                .github
                .as_ref()
                .is_some_and(|g| g.heard().is_empty())
        );
    }
}
