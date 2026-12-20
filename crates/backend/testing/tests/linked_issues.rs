#[cfg(test)]
mod linked_issues {
    use futures_executor::block_on;
    use plumage_backend_app::{
        ReadLinkedIssues, ReadLinkedIssuesError, TrackedIssue, TrackerError,
    };
    use plumage_backend_domain::{Brief, Item, Links, Task};
    use plumage_backend_testing::{InMemoryItemStore, InMemoryTracker};
    use plumage_kernel::{IssueRef, ItemName, Outcome, Title, UnixMillis};
    use std::collections::BTreeSet;

    fn issue(number: u32) -> IssueRef {
        IssueRef::parse(&format!("https://github.com/acme/widgets/issues/{number}")).unwrap()
    }

    fn item(name: &str, task: Task, issues: &[IssueRef]) -> Item {
        Item::new(
            ItemName::parse(name).unwrap(),
            Title::parse("Rotate plume tokens daily").unwrap(),
            task,
            BTreeSet::new(),
            Brief {
                outcome: Some(Outcome::parse("Tokens rotate.").unwrap()),
                ..Brief::default()
            },
            Links {
                issues: issues.iter().cloned().collect(),
                ..Links::default()
            },
            UnixMillis::new(0),
        )
        .unwrap()
    }

    fn tracked(body: &str) -> TrackedIssue {
        TrackedIssue {
            title: "Tokens".to_owned(),
            body: body.to_owned(),
            state: "open".to_owned(),
        }
    }

    #[test]
    fn reads_each_linked_issue_as_the_tracker_has_it_now() {
        let (store, tracker) = (InMemoryItemStore::new(), InMemoryTracker::new());
        tracker.set_issue(issue(1), tracked("Fine."));
        tracker.set_error(issue(2), TrackerError::NoAccess);
        let work = item("a", Task::Work, &[issue(1), issue(2)]);
        let reading = ReadLinkedIssues {
            store: &store,
            tracker: &tracker,
        };

        let read = block_on(reading.run(&work)).unwrap();

        assert_eq!(read.len(), 2);
        assert!(matches!(&read[0].read, Ok(found) if found.body == "Fine."));
        assert!(matches!(&read[1].read, Err(TrackerError::NoAccess)));
    }

    #[test]
    fn a_verification_reads_the_issues_of_its_work_too() {
        let (store, tracker) = (InMemoryItemStore::new(), InMemoryTracker::new());
        tracker.set_issue(issue(1), tracked("Of the work."));
        tracker.set_issue(issue(2), tracked("Of the check."));
        block_on(plumage_backend_app::ItemStore::insert(
            &store,
            &item("a", Task::Work, &[issue(1)]),
        ))
        .unwrap();
        let check = item(
            "a-v1",
            Task::Verify(ItemName::parse("a").unwrap()),
            &[issue(2)],
        );
        let reading = ReadLinkedIssues {
            store: &store,
            tracker: &tracker,
        };

        let read = block_on(reading.run(&check)).unwrap();

        assert_eq!(read.len(), 2);
    }

    #[test]
    fn a_board_that_cannot_be_read_fails_the_read() {
        let (store, tracker) = (InMemoryItemStore::new(), InMemoryTracker::new());
        store.set_unavailable(true);
        let check = item("a-v1", Task::Verify(ItemName::parse("a").unwrap()), &[]);
        let reading = ReadLinkedIssues {
            store: &store,
            tracker: &tracker,
        };

        assert!(matches!(
            block_on(reading.run(&check)),
            Err(ReadLinkedIssuesError::Unavailable(_))
        ));
    }
}
