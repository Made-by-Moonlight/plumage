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

    fn decided(name: &str, task: Task, decision: &str, reworks: Option<&str>) -> Item {
        let mut made = item(name, task, &[]);
        made.links.decision = Some(plumage_kernel::Line::parse(decision).unwrap());
        made.links.reworks = reworks.map(|raw| ItemName::parse(raw).unwrap());
        made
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
    fn a_decision_that_is_an_issue_link_is_read_and_other_decisions_are_not() {
        let (store, tracker) = (InMemoryItemStore::new(), InMemoryTracker::new());
        tracker.set_issue(issue(7), tracked("Decided."));
        let reading = ReadLinkedIssues {
            store: &store,
            tracker: &tracker,
        };
        let linked = decided(
            "a",
            Task::Work,
            "https://github.com/acme/widgets/issues/7",
            None,
        );
        let said = decided("b", Task::Work, "Go with the second plan", None);

        assert_eq!(block_on(reading.run(&linked)).unwrap().len(), 1);
        assert!(block_on(reading.run(&said)).unwrap().is_empty());
    }

    #[test]
    fn a_rework_and_its_check_read_the_issue_of_the_work_that_failed() {
        let (store, tracker) = (InMemoryItemStore::new(), InMemoryTracker::new());
        tracker.set_issue(issue(7), tracked("Decided."));
        let url = "https://github.com/acme/widgets/issues/7";
        block_on(plumage_backend_app::ItemStore::insert(
            &store,
            &decided("a", Task::Work, url, None),
        ))
        .unwrap();
        block_on(plumage_backend_app::ItemStore::insert(
            &store,
            &decided("a-r1", Task::Work, "Fix it", Some("a")),
        ))
        .unwrap();
        let check = decided(
            "a-r1-v1",
            Task::Verify(ItemName::parse("a-r1").unwrap()),
            "Check it",
            None,
        );
        let reading = ReadLinkedIssues {
            store: &store,
            tracker: &tracker,
        };

        let read = block_on(reading.run(&check)).unwrap();

        assert_eq!(read.len(), 1);
        assert!(matches!(&read[0].read, Ok(found) if found.body == "Decided."));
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
