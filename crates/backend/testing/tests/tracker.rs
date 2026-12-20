use futures_executor::block_on;
use plumage_backend_app::{TrackedIssue, Tracker, TrackerError};
use plumage_backend_testing::InMemoryTracker;
use plumage_kernel::{IssueRef, IssueRefError};

fn issue() -> Result<IssueRef, IssueRefError> {
    IssueRef::parse("https://github.com/example/project/issues/42")
}

#[test]
fn reads_a_configured_issue() -> Result<(), IssueRefError> {
    let tracker = InMemoryTracker::new();
    let reference = issue()?;
    let expected = TrackedIssue {
        title: "Title".into(),
        body: "Body".into(),
        state: "open".into(),
    };
    tracker.set_issue(reference.clone(), expected.clone());
    assert!(matches!(block_on(tracker.read(&reference)), Ok(actual) if actual == expected));
    Ok(())
}

#[test]
fn missing_issue_is_not_found() -> Result<(), IssueRefError> {
    assert!(matches!(
        block_on(InMemoryTracker::new().read(&issue()?)),
        Err(TrackerError::NotFound)
    ));
    Ok(())
}

#[test]
fn inaccessible_issue_returns_no_access() -> Result<(), IssueRefError> {
    let tracker = InMemoryTracker::new();
    let reference = issue()?;
    tracker.set_error(reference.clone(), TrackerError::NoAccess);
    assert!(matches!(
        block_on(tracker.read(&reference)),
        Err(TrackerError::NoAccess)
    ));
    Ok(())
}

#[test]
fn unavailable_tracker_returns_unavailable() -> Result<(), IssueRefError> {
    let tracker = InMemoryTracker::new();
    let reference = issue()?;
    tracker.set_error(reference.clone(), TrackerError::Unavailable);
    assert!(matches!(
        block_on(tracker.read(&reference)),
        Err(TrackerError::Unavailable)
    ));
    Ok(())
}
