#[cfg(test)]
mod files {
    use std::fs;
    use std::os::unix::fs::PermissionsExt;

    use plumage_client_app::{
        Conversation, Duty, LoadRecordError, Offered, PlumeRecord, PlumeRecords, PlumeSetup,
        RemoteAddress, RepoSource, Role, SaveRecordError, SessionId, Submission, full_reason,
    };
    use plumage_client_records::{PAUSED, REPOS, RecordFiles};
    use plumage_client_testing::records_contract;
    use plumage_kernel::UnixMillis;
    use tempfile::TempDir;

    fn record(name: &str) -> PlumeRecord {
        PlumeRecord::new(PlumeSetup {
            effort: None,
            plume: name.parse().unwrap(),
            harness: "claude".to_owned(),
            model: None,
            tags: Vec::new(),
            role: Role::Builder,
        })
    }

    fn repo(name: &str, remote: &str) -> RepoSource {
        RepoSource {
            name: name.parse().unwrap(),
            remote: RemoteAddress::new(remote),
            checks: Vec::new(),
        }
    }

    fn plumage() -> RepoSource {
        repo("plumage", "https://me:s3cret@example.com/x")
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
                good.replace("\"version\": 6", "\"version\": 7"),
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
    fn a_record_without_waiting_work_reads_as_before_and_is_written_as_before() {
        let home = TempDir::new().unwrap();
        let records = RecordFiles::new(home.path());
        let mut merging = record("tawny");
        merging.duty = Duty::Merging {
            item: "verify-a".parse().unwrap(),
            repo: "plumage".parse().unwrap(),
        };
        records.store(&merging).unwrap();
        let written = fs::read_to_string(home.path().join("tawny.json")).unwrap();
        assert!(!written.contains("waiting"), "{written}");
        assert_eq!(records.load().unwrap(), [merging]);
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
            repo: "plumage".parse().unwrap(),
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
                    repo: "plumage".parse().unwrap(),
                },
            ),
            (
                r#"{ "state": "working", "item": "a",
                     "submitted_before": { "summary": "Done.", "final_commit": null } }"#,
                Duty::Working {
                    item: "a".parse().unwrap(),
                    repo: "plumage".parse().unwrap(),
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
            repo: "plumage".parse().unwrap(),
        };
        assert_eq!(expected.removal, None);
        let records = RecordFiles::new(home.path());
        assert_eq!(records.load().unwrap(), [expected]);
    }

    const VERSION_5: &str = r#"{
      "version": 5, "plume": "PLUME", "harness": "claude", "model": "sonnet", "repo": "REPO",
      "remote": "REMOTE", "tags": ["auth"], "designer": false,
      "session": { "marker": "PLUMAGE_SESSION_1", "processes": [{ "id": 4000000, "started": 9 }] },
      "duty": { "state": "working", "item": "token-rotation",
                "submitted_before": { "summary": "Done.", "final_commit": null, "checked": true } },
      "conversation": { "session": "sess-1", "item": "token-rotation", "submitted": true },
      "tally": { "never_asked": 0, "unfinished": 0, "failed_checks": 0, "broken_off": 0,
                 "given_back": 0, "lost": 0, "no_files": 0 },
      "faulty": null, "notices": [], "removal": null
    }"#;

    fn version_5(plume: &str, repo: &str, remote: &str) -> String {
        VERSION_5
            .replace("PLUME", plume)
            .replace("REPO", repo)
            .replace("REMOTE", remote)
    }

    #[test]
    fn a_version_5_plume_holding_an_item_carries_it_on_and_its_repo_joins_the_roost() {
        let home = TempDir::new().unwrap();
        let remote = "https://me:s3cret@example.com/x";
        fs::write(
            home.path().join("tawny.json"),
            version_5("tawny", "plumage", remote),
        )
        .unwrap();
        fs::write(
            home.path().join("snowy.json"),
            version_5("snowy", "design", "/srv/design.git"),
        )
        .unwrap();
        fs::write(
            home.path().join("wren.json"),
            version_5("wren", "plumage", "/elsewhere.git"),
        )
        .unwrap();
        let records = RecordFiles::new(home.path());
        records
            .set_repos(&[repo("atlas", "/srv/atlas.git")])
            .unwrap();

        let loaded = records.load().unwrap();

        let names: Vec<&str> = loaded.iter().map(|one| one.setup.plume.as_str()).collect();
        assert_eq!(names, ["snowy", "tawny", "wren"]);
        let tawny = &loaded[1];
        assert_eq!(
            tawny.duty,
            Duty::Working {
                item: "token-rotation".parse().unwrap(),
                repo: "plumage".parse().unwrap(),
                submitted_before: Some(Offered {
                    work: Submission {
                        summary: "Done.".parse().unwrap(),
                        final_commit: None,
                    },
                    checked: true,
                }),
            }
        );
        assert_eq!(
            tawny.conversation,
            Some(Conversation {
                session: SessionId::new("sess-1"),
                item: "token-rotation".parse().unwrap(),
                submitted: true,
            })
        );
        assert_eq!(tawny.setup.model.as_deref(), Some("sonnet"));
        assert!(tawny.session.is_some());
        assert_eq!(
            loaded[0].duty.holding().map(|(_, repo)| repo.as_str()),
            Some("design")
        );
        assert_eq!(
            records.repos().unwrap(),
            [
                repo("atlas", "/srv/atlas.git"),
                repo("design", "/srv/design.git"),
                plumage(),
            ]
        );
        let rewritten = fs::read_to_string(home.path().join("tawny.json")).unwrap();
        assert!(rewritten.contains("\"version\": 6"), "{rewritten}");
        assert!(!rewritten.contains("s3cret"), "{rewritten}");
        assert_eq!(records.load().unwrap(), loaded);
        assert_eq!(records.repos().unwrap().len(), 3);
    }

    #[test]
    fn a_record_that_cannot_say_which_repo_it_holds_is_damaged() {
        let home = TempDir::new().unwrap();
        let path = home.path().join("tawny.json");
        let records = RecordFiles::new(home.path());
        let old = version_5("tawny", "plumage", "/x.git");
        for (bad, reason) in [
            (
                old.replace("\"version\": 5", "\"version\": 6")
                    .replace("\"repo\": \"plumage\",\n      \"remote\": \"/x.git\",", ""),
                "duty.repo",
            ),
            (old.replace("\"remote\": \"/x.git\",", ""), "remote"),
            (
                old.replace("\"repo\": \"plumage\",", ""),
                "a remote needs its repo",
            ),
            (
                old.replace("\"repo\": \"plumage\",", "")
                    .replace("\"remote\": \"/x.git\",", ""),
                "a record this old names its repo",
            ),
        ] {
            fs::write(&path, &bad).unwrap();
            let loaded = records.load();
            let Err(error @ LoadRecordError::Damaged { .. }) = loaded else {
                panic!("{reason}: {loaded:?}");
            };
            assert!(error.to_string().contains(reason), "{reason}: {error}");
            assert_eq!(fs::read_to_string(&path).unwrap(), bad);
        }
        assert_eq!(records.repos().unwrap(), []);
    }

    #[test]
    fn repos_keep_their_checks_and_ones_written_before_checks_still_load() {
        let home = TempDir::new().unwrap();
        let records = RecordFiles::new(home.path());
        let checked = RepoSource {
            checks: vec!["just check".parse().unwrap(), "just test".parse().unwrap()],
            ..plumage()
        };
        records
            .set_repos(&[checked.clone(), repo("design", "/srv/design.git")])
            .unwrap();
        assert_eq!(
            records.repos().unwrap(),
            [checked, repo("design", "/srv/design.git")]
        );

        let before = "{\"version\": 6, \"repos\": [{\"name\": \"plumage\", \"remote\": \"https://me:s3cret@example.com/x\"}]}";
        fs::write(home.path().join(REPOS), before).unwrap();
        assert_eq!(records.repos().unwrap(), [plumage()]);
        records.set_repos(&[plumage()]).unwrap();
        let written = fs::read_to_string(home.path().join(REPOS)).unwrap();
        assert!(!written.contains("checks"), "{written}");
    }

    #[test]
    fn damaged_repos_are_named_and_left_alone() {
        let home = TempDir::new().unwrap();
        let records = RecordFiles::new(home.path());
        records.set_repos(&[plumage()]).unwrap();
        let path = home.path().join(REPOS);
        let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        let good = fs::read_to_string(&path).unwrap();
        for bad in [
            String::new(),
            good.replace("\"version\": 6", "\"version\": 5"),
            good.replace("\"plumage\"", "\"\""),
            good.replace("\"remote\"", "\"checks\": [\"\"], \"remote\""),
        ] {
            fs::write(&path, &bad).unwrap();
            let Err(error @ LoadRecordError::Damaged { .. }) = records.repos() else {
                panic!("{bad:?} was believed");
            };
            assert!(error.to_string().contains(REPOS), "{error}");
            assert!(records.load().is_ok());
        }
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
        for bad in [String::new(), good.replace('6', "9"), "{}".to_owned()] {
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

#[cfg(test)]
mod update_file {
    use futures_executor::block_on;
    use plumage_client_app::{UpdateNotes, UpdateNotesError, UpdateOutcome};
    use plumage_client_records::{UPDATES, UpdateFile};
    use plumage_kernel::UnixMillis;

    #[test]
    fn keeps_whether_updates_are_on_and_what_came_of_the_last() {
        let home = tempfile::tempdir().unwrap();
        let file = UpdateFile::in_home(home.path());
        assert!(block_on(file.is_on()).unwrap());
        assert_eq!(block_on(file.last()).unwrap(), None);
        let rolled_back = UpdateOutcome::RolledBack {
            version: "0.9.0".to_owned(),
            kept: "0.8.2".to_owned(),
            why: "the board server did not answer within 90 seconds".to_owned(),
            at: UnixMillis::new(7),
        };
        block_on(file.write(&rolled_back)).unwrap();
        block_on(file.turn(false)).unwrap();
        let again = UpdateFile::in_home(home.path());
        assert!(!block_on(again.is_on()).unwrap());
        assert_eq!(block_on(again.last()).unwrap(), Some(rolled_back));
        let installed = UpdateOutcome::Installed {
            version: "0.9.1".to_owned(),
            at: UnixMillis::new(8),
        };
        block_on(again.write(&installed)).unwrap();
        assert_eq!(block_on(file.last()).unwrap(), Some(installed));

        std::fs::write(home.path().join(UPDATES), "{").unwrap();
        let damaged = block_on(file.is_on()).unwrap_err();
        assert!(matches!(damaged, UpdateNotesError::Unreadable(_)));
        block_on(file.turn(true)).unwrap();
        assert!(block_on(file.is_on()).unwrap());

        let blocked = tempfile::tempdir().unwrap();
        std::fs::write(blocked.path().join("file"), "").unwrap();
        let nowhere = UpdateFile::in_home(&blocked.path().join("file"));
        let refused = block_on(nowhere.turn(false)).unwrap_err();
        assert!(matches!(refused, UpdateNotesError::NotWritten(_)));
    }
}

#[cfg(test)]
mod fold_file {
    use futures_executor::block_on;
    use plumage_client_app::{ThreadFolds, ThreadFoldsError};
    use plumage_client_records::{FOLDS, FoldFile};

    #[test]
    fn keeps_which_threads_are_folded_per_project() {
        let home = tempfile::tempdir().unwrap();
        let file = FoldFile::in_home(home.path());
        assert_eq!(
            block_on(file.folded("plumage")).unwrap(),
            Vec::<String>::new()
        );
        block_on(file.fold("plumage", "fix-login", true)).unwrap();
        block_on(file.fold("plumage", "add-search", true)).unwrap();
        block_on(file.fold("other", "fix-login", true)).unwrap();
        block_on(file.fold("plumage", "add-search", false)).unwrap();
        let again = FoldFile::in_home(home.path());
        assert_eq!(block_on(again.folded("plumage")).unwrap(), ["fix-login"]);
        assert_eq!(block_on(again.folded("other")).unwrap(), ["fix-login"]);

        std::fs::write(home.path().join(FOLDS), "{").unwrap();
        let damaged = block_on(file.folded("plumage")).unwrap_err();
        assert!(matches!(damaged, ThreadFoldsError::Unreadable(_)));
        block_on(file.fold("plumage", "fix-login", true)).unwrap();
        assert_eq!(block_on(file.folded("plumage")).unwrap(), ["fix-login"]);

        let blocked = tempfile::tempdir().unwrap();
        std::fs::write(blocked.path().join("file"), "").unwrap();
        let nowhere = FoldFile::in_home(&blocked.path().join("file"));
        let refused = block_on(nowhere.fold("plumage", "fix-login", true)).unwrap_err();
        assert!(matches!(refused, ThreadFoldsError::NotWritten(_)));
    }
}
