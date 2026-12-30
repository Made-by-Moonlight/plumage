#[cfg(test)]
mod forge {
    use futures_executor::block_on;
    use plumage_client_app::{
        CiState, Forge, MergeError, MergeMethod, OpenPullRequestError, ReadCiError, RemoteAddress,
        RepoSource,
    };
    use plumage_client_testing::forge_contract::{FakeStage, forge_contract};
    use plumage_client_testing::{FakeForge, InjectedFault};
    use plumage_kernel::{BranchName, CommitId, Fault, RepoName};

    fn repo() -> RepoSource {
        RepoSource {
            name: RepoName::parse("plumage").unwrap(),
            remote: RemoteAddress::new("fake"),
            checks: Vec::new(),
        }
    }

    fn branch() -> BranchName {
        BranchName::parse("plumage/token-rotation").unwrap()
    }

    fn commit(digit: &str) -> CommitId {
        CommitId::parse(&digit.repeat(40)).unwrap()
    }

    fn pushed() -> FakeForge {
        let forge = FakeForge::new();
        forge.push(&branch(), &commit("a"));
        forge
    }

    fn open(forge: &FakeForge) -> u64 {
        block_on(forge.find_or_open(&repo(), &branch(), "Token rotation"))
            .unwrap()
            .number
    }

    #[test]
    fn the_fake_keeps_the_forge_contract() {
        block_on(forge_contract(&mut FakeStage::new().unwrap())).unwrap();
    }

    #[test]
    fn a_pull_request_is_opened_once_and_found_after() {
        let forge = pushed();
        assert_eq!(open(&forge), open(&forge));
        assert_eq!(forge.pulls().len(), 1);
    }

    #[test]
    fn a_branch_that_was_not_pushed_has_no_pull_request() {
        let forge = FakeForge::new();
        let opened = block_on(forge.find_or_open(&repo(), &branch(), "x"));
        assert!(matches!(
            opened,
            Err(OpenPullRequestError::BranchNotPushed(named)) if named == branch()
        ));
    }

    #[test]
    fn opening_reports_an_unreachable_or_broken_forge() {
        let forge = pushed();
        forge.fail_next_open(OpenPullRequestError::ForgeUnreachable("down".to_owned()));
        forge.fail_next_open(OpenPullRequestError::Unavailable(Fault::new(InjectedFault)));
        let first = block_on(forge.find_or_open(&repo(), &branch(), "x"));
        let second = block_on(forge.find_or_open(&repo(), &branch(), "x"));
        assert!(matches!(
            first,
            Err(OpenPullRequestError::ForgeUnreachable(_))
        ));
        assert!(matches!(second, Err(OpenPullRequestError::Unavailable(_))));
    }

    #[test]
    fn checks_are_read_for_the_exact_commit() {
        let forge = pushed();
        assert_eq!(
            block_on(forge.ci_at(&repo(), &commit("a"))).unwrap(),
            CiState::Pending
        );
        forge.report_ci(&commit("a"), CiState::Passed);
        forge.push(&branch(), &commit("b"));
        forge.report_ci(&commit("b"), CiState::Failed);
        assert_eq!(
            block_on(forge.ci_at(&repo(), &commit("a"))).unwrap(),
            CiState::Passed
        );
        assert_eq!(
            block_on(forge.ci_at(&repo(), &commit("b"))).unwrap(),
            CiState::Failed
        );
    }

    #[test]
    fn reading_checks_reports_unknown_commits_and_a_broken_forge() {
        let forge = pushed();
        let unknown = block_on(forge.ci_at(&repo(), &commit("c")));
        assert!(matches!(unknown, Err(ReadCiError::UnknownCommit(id)) if id == commit("c")));
        forge.fail_next_ci(ReadCiError::ForgeUnreachable("down".to_owned()));
        forge.fail_next_ci(ReadCiError::Unavailable(Fault::new(InjectedFault)));
        let first = block_on(forge.ci_at(&repo(), &commit("a")));
        let second = block_on(forge.ci_at(&repo(), &commit("a")));
        assert!(matches!(first, Err(ReadCiError::ForgeUnreachable(_))));
        assert!(matches!(second, Err(ReadCiError::Unavailable(_))));
    }

    #[test]
    fn a_merge_names_the_head_and_the_method() {
        let forge = pushed();
        let number = open(&forge);
        let landed =
            block_on(forge.merge(&repo(), number, &commit("a"), MergeMethod::Rebase)).unwrap();
        let merges = forge.merges();
        assert_eq!(merges.len(), 1);
        assert_eq!(merges[0].head, commit("a"));
        assert_eq!(merges[0].merge_commit, landed);
        assert_eq!(merges[0].method, MergeMethod::Rebase);
        assert_ne!(landed, commit("a"));
    }

    #[test]
    fn a_branch_that_moved_is_not_merged() {
        let forge = pushed();
        let number = open(&forge);
        forge.push(&branch(), &commit("b"));
        let refused = block_on(forge.merge(&repo(), number, &commit("a"), MergeMethod::Rebase));
        assert!(matches!(
            refused,
            Err(MergeError::HeadMoved { now_at }) if now_at == commit("b")
        ));
        assert_eq!(forge.merges().len(), 0);
    }

    #[test]
    fn a_merged_pull_request_is_not_merged_again() {
        let forge = pushed();
        let number = open(&forge);
        block_on(forge.merge(&repo(), number, &commit("a"), MergeMethod::Rebase)).unwrap();
        let again = block_on(forge.merge(&repo(), number, &commit("a"), MergeMethod::Rebase));
        assert!(matches!(again, Err(MergeError::AlreadyMerged)));
        assert_eq!(forge.merges().len(), 1);
    }

    #[test]
    fn a_conflict_and_a_forbidden_method_stop_the_merge() {
        let forge = pushed();
        let number = open(&forge);
        forge.conflict(&branch());
        let conflict = block_on(forge.merge(&repo(), number, &commit("a"), MergeMethod::Rebase));
        assert!(matches!(conflict, Err(MergeError::Conflict)));
        let other = FakeForge::new();
        other.push(&branch(), &commit("a"));
        let number = open(&other);
        other.forbid_merging(&branch());
        let forbidden = block_on(other.merge(&repo(), number, &commit("a"), MergeMethod::Rebase));
        assert!(matches!(forbidden, Err(MergeError::MethodNotAllowed)));
        assert_eq!(forge.merges().len() + other.merges().len(), 0);
    }

    #[test]
    fn merging_reports_an_unreachable_or_broken_forge() {
        let forge = pushed();
        let number = open(&forge);
        forge.fail_next_merge(MergeError::ForgeUnreachable("down".to_owned()));
        forge.fail_next_merge(MergeError::Unavailable(Fault::new(InjectedFault)));
        let first = block_on(forge.merge(&repo(), number, &commit("a"), MergeMethod::Rebase));
        let second = block_on(forge.merge(&repo(), number, &commit("a"), MergeMethod::Rebase));
        assert!(matches!(first, Err(MergeError::ForgeUnreachable(_))));
        assert!(matches!(second, Err(MergeError::Unavailable(_))));
    }
}
