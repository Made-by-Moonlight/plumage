#[cfg(test)]
mod files {
    use std::fs;
    use std::os::unix::fs::PermissionsExt;

    use plumage_client_app::{
        Conversation, Duty, LoadRecordError, Offered, PlumeRecord, PlumeRecords, PlumeSetup,
        RemoteAddress, RepoSource, Role, SaveRecordError, SessionId, Submission, full_reason,
    };
    use plumage_client_records::{PAUSED, RecordFiles};
    use plumage_client_testing::records_contract;
    use plumage_kernel::UnixMillis;
    use tempfile::TempDir;

    fn record(name: &str) -> PlumeRecord {
        PlumeRecord::new(PlumeSetup {
            plume: name.parse().unwrap(),
            harness: "claude".to_owned(),
            model: None,
            repo: RepoSource {
                name: "plumage".parse().unwrap(),
                remote: RemoteAddress::new("https://me:s3cret@example.com/x"),
            },
            tags: Vec::new(),
            role: Role::Builder,
        })
    }

    #[test]
    fn keeps_the_contract() {
        let home = TempDir::new().unwrap();
        let records = RecordFiles::new(home.path().join("a/plumes"));
        assert_eq!(records_contract::run(&records), Ok(()));
    }

    #[test]
    fn only_the_user_can_read_a_record_because_an_address_may_hold_a_password() {
        let home = TempDir::new().unwrap();
        let folder = home.path().join("plumes");
        RecordFiles::new(&folder).store(&record("tawny")).unwrap();
        let mode = |path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(folder.clone()), 0o700);
        assert_eq!(mode(folder.join("tawny.json")), 0o600);
    }

    #[test]
    fn a_damaged_record_is_named_and_left_alone() {
        let home = TempDir::new().unwrap();
        let records = RecordFiles::new(home.path());
        records.store(&record("tawny")).unwrap();
        let path = home.path().join("tawny.json");
        let good = fs::read_to_string(&path).unwrap();
        for (bad, reason) in [
            (good[..good.len() / 2].to_owned(), "EOF"),
            (String::new(), "EOF"),
            (
                good.replace("\"version\": 5", "\"version\": 6"),
                "another version",
            ),
            (
                good.replace("\"plume\": \"tawny\"", "\"plume\": \"T w\""),
                "plume",
            ),
            (
                good.replace("\"plume\": \"tawny\"", "\"plume\": \"snowy\""),
                "snowy",
            ),
            (good.replace("\"harness\"", "\"harnes\""), "harnes"),
        ] {
            fs::write(&path, &bad).unwrap();
            let loaded = records.load();
            let Err(error @ LoadRecordError::Damaged { .. }) = loaded else {
                panic!("{reason}: {loaded:?}");
            };
            assert!(error.to_string().contains(reason), "{error}");
            assert!(error.to_string().contains("tawny.json"), "{error}");
            assert_eq!(fs::read_to_string(&path).unwrap(), bad);
        }
    }

    #[test]
    fn a_record_from_version_1_still_loads() {
        let home = TempDir::new().unwrap();
        let old = r#"{
          "version": 1, "plume": "tawny", "harness": "claude", "model": null, "repo": "plumage",
          "remote": "https://me:s3cret@example.com/x", "tags": [], "session": null,
          "duty": { "state": "working", "item": "a", "submitted_before": null },
          "tally": { "never_asked": 0, "unfinished": 2, "given_back": 0, "lost": 0, "no_files": 0 },
          "faulty": null, "notices": []
        }"#;
        fs::write(home.path().join("tawny.json"), old).unwrap();
        let records = RecordFiles::new(home.path());
        let mut expected = record("tawny");
        expected.tally.unfinished = 2;
        expected.duty = Duty::Working {
            item: "a".parse().unwrap(),
            submitted_before: None,
        };
        assert_eq!(records.load().unwrap(), [expected.clone()]);
        records.store(&expected).unwrap();
        assert_eq!(records.load().unwrap(), [expected]);
    }

    #[test]
    fn records_from_version_2_still_load_with_work_to_check_and_a_pause() {
        let home = TempDir::new().unwrap();
        let old = |duty: &str| {
            format!(
                r#"{{
          "version": 2, "plume": "tawny", "harness": "claude", "model": null, "repo": "plumage",
          "remote": "https://me:s3cret@example.com/x", "tags": [], "session": null,
          "duty": {duty}, "conversation": {{ "session": "one", "item": "a" }},
          "tally": {{ "never_asked": 0, "unfinished": 0, "broken_off": 0, "given_back": 1,
                      "lost": 0, "no_files": 0 }},
          "faulty": null, "notices": []
        }}"#
            )
        };
        let records = RecordFiles::new(home.path());
        let mut expected = record("tawny");
        expected.tally.given_back = 1;
        expected.conversation = Some(Conversation {
            session: SessionId::new("one"),
            item: "a".parse().unwrap(),
            submitted: false,
        });
        for (duty, meaning) in [
            (
                r#"{ "state": "submitted", "item": "a" }"#,
                Duty::Submitted {
                    item: "a".parse().unwrap(),
                },
            ),
            (
                r#"{ "state": "working", "item": "a",
                     "submitted_before": { "summary": "Done.", "final_commit": null } }"#,
                Duty::Working {
                    item: "a".parse().unwrap(),
                    submitted_before: Some(Offered {
                        work: Submission {
                            summary: "Done.".parse().unwrap(),
                            final_commit: None,
                        },
                        checked: false,
                    }),
                },
            ),
        ] {
            fs::write(home.path().join("tawny.json"), old(duty)).unwrap();
            expected.duty = meaning;
            assert_eq!(records.load().unwrap(), [expected.clone()]);
        }
        fs::write(
            home.path().join(PAUSED),
            r#"{ "version": 2, "paused_since": 7 }"#,
        )
        .unwrap();
        assert_eq!(records.paused_since().unwrap(), Some(UnixMillis::new(7)));
    }

    #[test]
    fn a_record_from_version_3_still_loads_and_is_not_being_removed() {
        let home = TempDir::new().unwrap();
        let old = r#"{
          "version": 3, "plume": "tawny", "harness": "claude", "model": null, "repo": "plumage",
          "remote": "https://me:s3cret@example.com/x", "tags": [], "session": null,
          "duty": { "state": "submitted", "item": "a" }, "conversation": null,
          "tally": { "never_asked": 0, "unfinished": 0, "failed_checks": 1, "broken_off": 0,
                     "given_back": 0, "lost": 0, "no_files": 0 },
          "faulty": null, "notices": ["look"]
        }"#;
        fs::write(home.path().join("tawny.json"), old).unwrap();
        let mut expected = record("tawny");
        expected.tally.failed_checks = 1;
        expected.notices = vec!["look".to_owned()];
        expected.duty = Duty::Submitted {
            item: "a".parse().unwrap(),
        };
        assert_eq!(expected.removal, None);
        let records = RecordFiles::new(home.path());
        assert_eq!(records.load().unwrap(), [expected]);
    }

    #[test]
    fn a_write_that_was_cut_short_leaves_the_last_record_standing() {
        let home = TempDir::new().unwrap();
        let records = RecordFiles::new(home.path());
        records.store(&record("tawny")).unwrap();
        fs::write(home.path().join("tawny.draft"), "{\"ver").unwrap();
        assert_eq!(records.load().unwrap(), [record("tawny")]);
        records.store(&record("tawny")).unwrap();
        assert!(!home.path().join("tawny.draft").exists());
    }

    #[test]
    fn a_damaged_pause_is_not_taken_for_a_running_roost() {
        let home = TempDir::new().unwrap();
        let records = RecordFiles::new(home.path());
        records.set_paused(Some(UnixMillis::new(7))).unwrap();
        let path = home.path().join(PAUSED);
        let good = fs::read_to_string(&path).unwrap();
        for bad in [String::new(), good.replace('5', "9"), "{}".to_owned()] {
            fs::write(&path, &bad).unwrap();
            let Err(error @ LoadRecordError::Damaged { .. }) = records.paused_since() else {
                panic!("{bad:?} was believed");
            };
            assert!(error.to_string().contains(PAUSED), "{error}");
            assert_eq!(fs::read_to_string(&path).unwrap(), bad);
        }
    }

    #[test]
    fn a_folder_that_cannot_be_used_is_reported() {
        let home = TempDir::new().unwrap();
        let blocked = home.path().join("blocked");
        fs::write(&blocked, "a file").unwrap();
        let records = RecordFiles::new(&blocked);
        let unread = records.load().unwrap_err();
        assert!(matches!(unread, LoadRecordError::Unavailable(_)));
        assert!(full_reason(&unread).contains("blocked"));
        let unsaved = records.store(&record("tawny")).unwrap_err();
        assert!(matches!(unsaved, SaveRecordError::Unavailable(_)));
    }
}
