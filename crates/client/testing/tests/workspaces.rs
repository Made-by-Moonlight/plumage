#[cfg(test)]
mod workspaces {
    use futures_executor::block_on;
    use plumage_client_app::{
        CleanError, DeleteBranchError, DiscardError, Opening, Place, PrepareError, PublishError,
        RemoteAddress, ReplayError, ReplayOrder, RepoSource, ResumeError, ReviewError, ReviewOrder,
        SaveError, StartFrom, UnsavedWork, WorkOrder, Workspaces,
    };
    use plumage_client_testing::{FakeWorkspaces, InjectedFault, workspace_contract};
    use plumage_kernel::{BranchName, CommitId, Fault, ItemName, PlumeName, RepoName};

    fn repo() -> RepoSource {
        RepoSource {
            name: RepoName::parse("plumage").unwrap(),
            remote: RemoteAddress::new("fake"),
            checks: Vec::new(),
        }
    }

    fn plume() -> PlumeName {
        PlumeName::parse("tawny").unwrap()
    }

    fn item() -> ItemName {
        ItemName::parse("token-rotation").unwrap()
    }

    fn place() -> Place {
        Place {
            plume: plume(),
            repo: repo().name,
        }
    }

    fn commit() -> CommitId {
        CommitId::parse(&"a".repeat(40)).unwrap()
    }

    fn fault() -> Fault {
        Fault::new(InjectedFault)
    }

    #[test]
    fn the_fake_keeps_the_workspace_contract() {
        let fake = FakeWorkspaces::new();
        assert_eq!(
            block_on(workspace_contract::run(&fake, &fake, &repo())),
            Ok(())
        );
    }

    #[test]
    fn a_repo_without_commits_has_nothing_to_start_from() {
        let order = WorkOrder {
            plume: plume(),
            repo: repo(),
            item: item(),
            start: StartFrom::DefaultBranch,
            needs: Vec::new(),
        };
        assert!(matches!(
            block_on(FakeWorkspaces::new().prepare(&order)),
            Err(PrepareError::NoDefaultBranch)
        ));
    }

    macro_rules! comes_back {
        ($fake:ident.$inject:ident, $call:expr, [$($error:pat => $made:expr),+ $(,)?]) => {
            $(
                $fake.$inject($made);
                assert!(matches!(block_on($call), Err($error)));
            )+
        };
    }

    #[test]
    fn a_replay_can_fail_in_every_way() {
        let fake = FakeWorkspaces::new();
        let replay = ReplayOrder {
            plume: plume(),
            repo: repo(),
            needed: commit(),
            tip: commit(),
        };
        comes_back!(fake.fail_next_replay, fake.replay_onto_default(&replay), [
            ReplayError::UnknownCommit(_) => ReplayError::UnknownCommit(commit()),
            ReplayError::Unrelated { .. } =>
                ReplayError::Unrelated { needed: commit(), tip: commit() },
            ReplayError::Conflict(_) => ReplayError::Conflict(vec!["a".into()]),
            ReplayError::RemoteUnreachable(_) =>
                ReplayError::RemoteUnreachable("no route".to_owned()),
            ReplayError::NoDefaultBranch => ReplayError::NoDefaultBranch,
            ReplayError::Busy => ReplayError::Busy,
            ReplayError::Unavailable(_) => ReplayError::Unavailable(fault()),
        ]);
    }

    #[test]
    fn missing_large_files_stop_work_and_reviews() {
        let fake = FakeWorkspaces::new();
        let order = WorkOrder {
            plume: plume(),
            repo: repo(),
            item: item(),
            start: StartFrom::DefaultBranch,
            needs: Vec::new(),
        };
        let review = ReviewOrder {
            plume: plume(),
            repo: repo(),
            item: item(),
            commit: commit(),
        };
        comes_back!(fake.fail_next_prepare, fake.prepare(&order), [
            PrepareError::LargeFiles(_) => PrepareError::LargeFiles("no git-lfs".to_owned()),
        ]);
        comes_back!(fake.fail_next_review, fake.open_review(&review), [
            ReviewError::LargeFiles(_) => ReviewError::LargeFiles("no git-lfs".to_owned()),
        ]);
    }

    #[test]
    fn every_failure_can_be_injected() {
        let fake = FakeWorkspaces::new();
        let order = WorkOrder {
            plume: plume(),
            repo: repo(),
            item: item(),
            start: StartFrom::DefaultBranch,
            needs: Vec::new(),
        };
        let opening = Opening {
            plume: plume(),
            repo: repo(),
            holding: None,
        };
        let review = ReviewOrder {
            plume: plume(),
            repo: repo(),
            item: item(),
            commit: commit(),
        };
        let branch = BranchName::for_item(&item());
        comes_back!(fake.fail_next_open, fake.open(&opening), [
            PrepareError::Busy => PrepareError::Busy,
        ]);
        comes_back!(fake.fail_next_prepare, fake.prepare(&order), [
            PrepareError::NotSaved(SaveError::Damaged(_)) =>
                PrepareError::NotSaved(SaveError::Damaged("index".to_owned())),
            PrepareError::RemoteUnreachable(_) =>
                PrepareError::RemoteUnreachable("no route".to_owned()),
            PrepareError::UnknownCommit(_) => PrepareError::UnknownCommit(commit()),
            PrepareError::UnknownBranch(_) => PrepareError::UnknownBranch(branch.clone()),
            PrepareError::Busy => PrepareError::Busy,
            PrepareError::Unavailable(_) => PrepareError::Unavailable(fault()),
        ]);
        comes_back!(fake.fail_next_resume, fake.resume(&place(), &item()), [
            ResumeError::NotHeld { holds: None } => ResumeError::NotHeld { holds: None },
            ResumeError::InUse(_) => ResumeError::InUse(vec![7]),
            ResumeError::Busy => ResumeError::Busy,
            ResumeError::Damaged(_) => ResumeError::Damaged("gone".to_owned()),
            ResumeError::Unavailable(_) => ResumeError::Unavailable(fault()),
        ]);
        comes_back!(fake.fail_next_save, fake.save(&place()), [
            SaveError::InUse(_) => SaveError::InUse(vec![7]),
            SaveError::Busy => SaveError::Busy,
            SaveError::Unavailable(_) => SaveError::Unavailable(fault()),
        ]);
        comes_back!(fake.fail_next_save_submitted, fake.save_submitted(&place(), None), [
            SaveError::InUse(_) => SaveError::InUse(vec![7]),
            SaveError::Busy => SaveError::Busy,
            SaveError::Unavailable(_) => SaveError::Unavailable(fault()),
        ]);
        comes_back!(fake.fail_next_pack_up, fake.pack_up(&place(), None), [
            SaveError::Damaged(_) => SaveError::Damaged("index".to_owned()),
        ]);
        comes_back!(fake.fail_next_discard, fake.discard(&place(), UnsavedWork::Keep), [
            DiscardError::NotPackedUp => DiscardError::NotPackedUp,
            DiscardError::InUse(_) => DiscardError::InUse(vec![7]),
            DiscardError::Busy => DiscardError::Busy,
        ]);
        comes_back!(fake.fail_next_clean, fake.clear_build_output(&place()), [
            CleanError::Busy => CleanError::Busy,
            CleanError::InUse(_) => CleanError::InUse(vec![7]),
            CleanError::Unavailable(_) => CleanError::Unavailable(fault()),
        ]);
        comes_back!(fake.fail_next_discard_of_a_copy, fake.discard_copy(&repo().name), [
            DiscardError::Damaged(_) => DiscardError::Damaged("a link".to_owned()),
            DiscardError::Unavailable(_) => DiscardError::Unavailable(fault()),
        ]);
        comes_back!(fake.fail_next_publish, fake.publish(&plume(), &repo(), &item()), [
            PublishError::NotHeld { holds: None } => PublishError::NotHeld { holds: None },
            PublishError::UnknownBranch(_) => PublishError::UnknownBranch(branch.clone()),
            PublishError::RemoteMoved => PublishError::RemoteMoved,
            PublishError::Refused(_) => PublishError::Refused("protected".to_owned()),
            PublishError::RemoteUnreachable(_) =>
                PublishError::RemoteUnreachable("no route".to_owned()),
            PublishError::Damaged(_) => PublishError::Damaged("refs".to_owned()),
            PublishError::Busy => PublishError::Busy,
            PublishError::Unavailable(_) => PublishError::Unavailable(fault()),
        ]);
        comes_back!(fake.fail_next_delete, fake.delete_branch(&repo(), &item(), &commit()), [
            DeleteBranchError::RemoteMoved { .. } =>
                DeleteBranchError::RemoteMoved { now_at: commit() },
            DeleteBranchError::Refused(_) => DeleteBranchError::Refused("protected".to_owned()),
            DeleteBranchError::RemoteUnreachable(_) =>
                DeleteBranchError::RemoteUnreachable("no route".to_owned()),
            DeleteBranchError::Busy => DeleteBranchError::Busy,
            DeleteBranchError::Unavailable(_) => DeleteBranchError::Unavailable(fault()),
        ]);
        comes_back!(fake.fail_next_review, fake.open_review(&review), [
            ReviewError::UnknownCommit(_) => ReviewError::UnknownCommit(commit()),
            ReviewError::RemoteUnreachable(_) =>
                ReviewError::RemoteUnreachable("no route".to_owned()),
            ReviewError::NotSaved(_) => ReviewError::NotSaved(SaveError::InUse(vec![7])),
            ReviewError::Busy => ReviewError::Busy,
            ReviewError::Unavailable(_) => ReviewError::Unavailable(fault()),
        ]);
        assert_eq!(
            block_on(fake.open_review(&review)).map_err(|error| error.to_string()),
            Err(format!("the repo has no commit {}", commit()))
        );
    }
}
