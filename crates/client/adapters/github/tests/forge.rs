#[cfg(test)]
mod forge {
    use std::fs::{Permissions, read_to_string, set_permissions, write};
    use std::os::unix::fs::PermissionsExt;
    use std::time::Duration;

    use plumage_client_app::{
        Allowance, CiState, Forge, HostLogin, MergeError, MergeMethod, OpenPullRequestError,
        PullLook, PullRequest, PullState, ReadCiError, RemoteAddress, RepoLookup, RepoSource,
    };
    use plumage_client_github::GithubForge;
    use plumage_client_testing::forge_contract::{
        BRANCH, HEAD, MOVED, NUMBER, Scene, Stage, forge_contract,
    };
    use plumage_kernel::{BranchName, CommitId, RepoName, UnixMillis};
    use tempfile::TempDir;

    struct RecordedReply {
        stdout: String,
        stderr: String,
        code: i32,
    }

    impl RecordedReply {
        fn ok(stdout: &str) -> Self {
            Self {
                stdout: stdout.to_owned(),
                stderr: String::new(),
                code: 0,
            }
        }

        fn err(code: i32, stdout: &str, stderr: &str) -> Self {
            Self {
                stdout: stdout.to_owned(),
                stderr: stderr.to_owned(),
                code,
            }
        }
    }

    struct FakeGh {
        folder: TempDir,
        forge: GithubForge,
    }

    impl FakeGh {
        fn replaying(replies: &[RecordedReply]) -> Self {
            let folder = tempfile::tempdir().unwrap();
            let root = folder.path();
            write(root.join("step"), "0\n").unwrap();
            for (index, reply) in replies.iter().enumerate() {
                write(root.join(format!("stdout.{index}")), &reply.stdout).unwrap();
                write(root.join(format!("stderr.{index}")), &reply.stderr).unwrap();
                write(
                    root.join(format!("code.{index}")),
                    format!("{}\n", reply.code),
                )
                .unwrap();
            }
            let script = root.join("gh");
            let body = format!(
                "#!/bin/sh\n\
                 set -eu\n\
                 dir=\"{}\"\n\
                 idx=$(cat \"$dir/step\")\n\
                 echo $((idx + 1)) > \"$dir/step\"\n\
                 first=1\n\
                 for arg in \"$@\"; do\n\
                   if [ \"$first\" -eq 1 ]; then\n\
                     printf '%s' \"$arg\" >> \"$dir/calls\"\n\
                     first=0\n\
                   else\n\
                     printf '\\t%s' \"$arg\" >> \"$dir/calls\"\n\
                   fi\n\
                 done\n\
                 printf '\\n' >> \"$dir/calls\"\n\
                 if [ ! -f \"$dir/code.$idx\" ]; then\n\
                   echo \"unexpected gh call #$idx\" >&2\n\
                   exit 99\n\
                 fi\n\
                 cat \"$dir/stdout.$idx\"\n\
                 cat \"$dir/stderr.$idx\" >&2\n\
                 exit \"$(cat \"$dir/code.$idx\")\"\n",
                root.display()
            );
            write(&script, body).unwrap();
            set_permissions(&script, Permissions::from_mode(0o755)).unwrap();
            let forge = GithubForge::with_program(&script);
            Self { folder, forge }
        }

        fn merging(replies: &[RecordedReply]) -> Self {
            let clean = pr_detail_json(42, "open", false, Some(true), "clean", &sha("a"));
            let mut all = vec![RecordedReply::ok(&clean)];
            all.extend(replies.iter().map(|reply| RecordedReply {
                stdout: reply.stdout.clone(),
                stderr: reply.stderr.clone(),
                code: reply.code,
            }));
            Self::replaying(&all)
        }

        fn sleeping() -> Self {
            let folder = tempfile::tempdir().unwrap();
            let script = folder.path().join("gh");
            write(&script, "#!/bin/sh\nsleep 5\n").unwrap();
            set_permissions(&script, Permissions::from_mode(0o755)).unwrap();
            let forge = GithubForge::with_program(&script).with_timeout(Duration::from_millis(80));
            Self { folder, forge }
        }

        fn calls(&self) -> Vec<Vec<String>> {
            let log = read_to_string(self.folder.path().join("calls")).unwrap();
            log.lines()
                .map(|line| line.split('\t').map(ToOwned::to_owned).collect())
                .collect()
        }
    }

    fn unrequired_at(at: usize, mut replies: Vec<RecordedReply>) -> Vec<RecordedReply> {
        let none = [
            RecordedReply::ok(r#"{"default_branch":"main"}"#),
            RecordedReply::ok(r#"{"protected":false}"#),
            RecordedReply::ok("[]"),
        ];
        for (offset, reply) in none.into_iter().enumerate() {
            replies.insert(at + offset, reply);
        }
        replies
    }

    fn repo() -> RepoSource {
        RepoSource {
            name: RepoName::parse("plumage").unwrap(),
            remote: RemoteAddress::new("git@github.com:plumage-dev/plumage.git"),
            checks: Vec::new(),
        }
    }

    fn enterprise_repo() -> RepoSource {
        RepoSource {
            name: RepoName::parse("plumage").unwrap(),
            remote: RemoteAddress::new("https://github.example.com/team/plumage.git"),
            checks: Vec::new(),
        }
    }

    fn branch() -> BranchName {
        BranchName::parse("plumage/token-rotation").unwrap()
    }

    fn sha(digit: &str) -> String {
        digit.repeat(40)
    }

    fn commit(digit: &str) -> CommitId {
        CommitId::parse(&sha(digit)).unwrap()
    }

    fn pr_json(number: u64, state: &str, merged_at: Option<&str>, head_sha: &str) -> String {
        let merged_at_json = match merged_at {
            Some(ts) => format!("\"{ts}\""),
            None => "null".to_owned(),
        };
        format!(
            r#"{{"number":{number},"html_url":"https://github.test/o/r/pull/{number}","state":"{state}","merged_at":{merged_at_json},"head":{{"ref":"plumage/token-rotation","sha":"{head_sha}"}}}}"#
        )
    }

    fn pull_node(state: &str, head_sha: &str, owner: &str, rollup: &str) -> String {
        format!(
            r#"{{"state":"{state}","headRefOid":"{head_sha}","mergeable":"MERGEABLE","headRepositoryOwner":{{"login":"{owner}"}},"commits":{{"nodes":[{{"commit":{{"statusCheckRollup":{rollup}}}}}]}}}}"#
        )
    }

    fn graphql(repos: &str) -> String {
        format!(
            r#"{{"data":{{"rateLimit":{{"limit":5000,"remaining":1200,"resetAt":"2027-01-01T01:00:00Z"}},{repos}}}}}"#
        )
    }

    fn looked_json(states: &[&str]) -> String {
        let nodes: Vec<String> = states
            .iter()
            .filter(|state| !state.is_empty())
            .map(|state| pull_node(state, HEAD, "acme", "null"))
            .collect();
        graphql(&format!(
            r#""r0":{{"b0":{{"nodes":[{}]}}}}"#,
            nodes.join(",")
        ))
    }

    fn lookup(repo: RepoSource, branches: &[&str], open_ones: bool) -> RepoLookup {
        RepoLookup {
            repo,
            branches: branches
                .iter()
                .map(|name| BranchName::parse(name).unwrap())
                .collect(),
            open_ones,
        }
    }

    fn pr_detail_json(
        number: u64,
        state: &str,
        merged: bool,
        mergeable: Option<bool>,
        mergeable_state: &str,
        head_sha: &str,
    ) -> String {
        let mergeable_json = match mergeable {
            Some(value) => value.to_string(),
            None => "null".to_owned(),
        };
        let merged_at = if merged {
            "\"2026-12-20T01:00:00Z\""
        } else {
            "null"
        };
        format!(
            r#"{{"number":{number},"state":"{state}","merged":{merged},"merged_at":{merged_at},"mergeable":{mergeable_json},"mergeable_state":"{mergeable_state}","head":{{"ref":"plumage/token-rotation","sha":"{head_sha}"}}}}"#
        )
    }

    #[tokio::test]
    async fn find_or_open_returns_existing_open_pull_request() {
        let list = format!("[{}]", pr_json(17, "open", None, &sha("a")));
        let fake = FakeGh::replaying(&[RecordedReply::ok(&list)]);

        let found = fake
            .forge
            .find_or_open(&repo(), &branch(), "Token rotation")
            .await
            .unwrap();

        assert_eq!(
            found,
            PullRequest {
                number: 17,
                name: "pull request #17".to_owned(),
                branch: branch(),
                head: commit("a"),
                merged: false,
                closed: false,
                merge_commit: None,
                url: "https://github.test/o/r/pull/17".to_owned(),
            }
        );
        assert_eq!(
            fake.calls(),
            vec![vec![
                "api",
                "--hostname",
                "github.com",
                "-X",
                "GET",
                "repos/plumage-dev/plumage/pulls",
                "-f",
                "head=plumage-dev:plumage/token-rotation",
                "-f",
                "state=all",
                "-f",
                "per_page=100",
            ]]
        );
    }

    #[tokio::test]
    async fn find_or_open_makes_a_plain_title_semantic_and_leaves_a_semantic_one() {
        let titled = |title: &str| {
            let pull = pr_json(17, "open", None, &sha("a"));
            format!(
                "[{}]",
                pull.replacen('{', &format!(r#"{{"title":"{title}","#), 1)
            )
        };
        let plain = FakeGh::replaying(&[
            RecordedReply::ok(&titled("Token rotation")),
            RecordedReply::ok("{}"),
        ]);
        let found = plain
            .forge
            .find_or_open(&repo(), &branch(), "feat: Token rotation")
            .await
            .unwrap();
        assert_eq!(found.number, 17);
        let calls = plain.calls();
        assert_eq!(calls.len(), 2);
        assert!(calls[1].contains(&"PATCH".to_owned()));
        assert!(calls[1].contains(&"repos/plumage-dev/plumage/pulls/17".to_owned()));
        assert!(calls[1].contains(&"title=feat: Token rotation".to_owned()));

        for (is, wanted) in [
            ("fix: Tokens", "feat: Tokens"),
            ("Tokens", "Token rotation"),
        ] {
            let left = FakeGh::replaying(&[RecordedReply::ok(&titled(is))]);
            left.forge
                .find_or_open(&repo(), &branch(), wanted)
                .await
                .unwrap();
            assert_eq!(left.calls().len(), 1);
        }
    }

    #[tokio::test]
    async fn find_or_open_returns_existing_merged_pull_request() {
        let list = format!(
            "[{},{}]",
            pr_json(18, "closed", None, &sha("b")),
            pr_json(12, "closed", Some("2026-12-19T22:00:00Z"), &sha("a"))
        );
        let fake = FakeGh::replaying(&[RecordedReply::ok(&list)]);

        let found = fake
            .forge
            .find_or_open(&repo(), &branch(), "Token rotation")
            .await
            .unwrap();

        assert_eq!(
            found,
            PullRequest {
                number: 12,
                name: "pull request #12".to_owned(),
                branch: branch(),
                head: commit("a"),
                merged: true,
                closed: false,
                merge_commit: None,
                url: "https://github.test/o/r/pull/12".to_owned(),
            }
        );
        assert_eq!(fake.calls().len(), 1);
    }

    #[tokio::test]
    async fn one_aliased_query_reads_every_branch_of_a_host_with_the_allowance_left() {
        let own = |state: &str, rollup: &str| pull_node(state, &sha("a"), "plumage-dev", rollup);
        let answer = graphql(&format!(
            r#""r0":{{"b0":{{"nodes":[{},{}]}},"b1":{{"nodes":[{}]}},"b2":{{"nodes":[]}},"b3":{{"nodes":[{}]}},"open":{{"nodes":[{{"headRefName":"plumage/reopened"}},{{"headRefName":"not a branch"}}]}}}},"r1":{{"b0":{{"nodes":[{}]}}}}"#,
            own("CLOSED", "null"),
            own("OPEN", r#"{"state":"FAILURE"}"#),
            own("MERGED", r#"{"state":"SUCCESS"}"#),
            own("CLOSED", "null"),
            pull_node("OPEN", &sha("b"), "team", r#"{"state":"PENDING"}"#),
        ));
        let fake = FakeGh::replaying(&[RecordedReply::ok(&answer)]);
        let other = RepoSource {
            name: RepoName::parse("tools").unwrap(),
            remote: RemoteAddress::new("git@github.com:team/tools.git"),
            checks: Vec::new(),
        };
        let branches = [
            "plumage/open",
            "plumage/merged",
            "plumage/missing",
            "plumage/closed",
        ];

        let found = fake
            .forge
            .look_at_pulls(&[
                lookup(repo(), &branches, true),
                lookup(other.clone(), &["plumage/tool"], false),
            ])
            .await
            .unwrap();

        let calls = fake.calls();
        assert_eq!(calls.len(), 1, "{calls:?}");
        assert_eq!(
            calls[0][..5],
            ["api", "--hostname", "github.com", "graphql", "-f"]
        );
        let query = &calls[0][5];
        assert!(
            query.contains("rateLimit { limit remaining resetAt }"),
            "{query}"
        );
        assert!(
            query.contains(r#"r0: repository(owner: "plumage-dev", name: "plumage")"#),
            "{query}"
        );
        assert!(
            query.contains(r#"b3: pullRequests(headRefName: "plumage/closed""#),
            "{query}"
        );
        assert!(query.contains("open: pullRequests(states: OPEN"), "{query}");
        assert_eq!(query.matches("open: ").count(), 1, "{query}");
        let state = |repo: &RepoSource, name: &str| {
            found.looks[&(repo.name.clone(), BranchName::parse(name).unwrap())].clone()
        };
        assert_eq!(
            state(&repo(), "plumage/open"),
            PullLook {
                state: PullState::Open,
                head: Some(commit("a")),
                checks: Some(CiState::Failed),
                mergeable: Some(true),
            }
        );
        assert_eq!(state(&repo(), "plumage/merged").state, PullState::Merged);
        assert_eq!(
            state(&repo(), "plumage/merged").checks,
            Some(CiState::Passed)
        );
        assert_eq!(state(&repo(), "plumage/missing").state, PullState::Missing);
        assert_eq!(state(&repo(), "plumage/closed").state, PullState::Closed);
        assert_eq!(state(&other, "plumage/tool").checks, Some(CiState::Pending));
        assert_eq!(
            found.open[&repo().name],
            [BranchName::parse("plumage/reopened").unwrap()]
        );
        assert!(!found.open.contains_key(&other.name));
        assert_eq!(
            found.allowance,
            Some(Allowance {
                remaining: 1200,
                limit: 5000,
                resets_at: UnixMillis::new(1_798_765_200_000),
            })
        );
    }

    #[tokio::test]
    async fn each_host_is_asked_once_and_a_pull_request_from_a_fork_is_not_the_branchs_own() {
        let fork = graphql(&format!(
            r#""r0":{{"b0":{{"nodes":[{}]}}}}"#,
            pull_node("OPEN", &sha("a"), "someone-else", "null")
        ));
        let fake = FakeGh::replaying(&[RecordedReply::ok(&fork), RecordedReply::ok(&fork)]);

        let found = fake
            .forge
            .look_at_pulls(&[
                lookup(repo(), &["plumage/token-rotation"], false),
                lookup(enterprise_repo(), &["plumage/token-rotation"], false),
            ])
            .await
            .unwrap();

        let calls = fake.calls();
        let hosts: Vec<&str> = calls.iter().map(|call| call[2].as_str()).collect();
        assert_eq!(hosts, ["github.com", "github.example.com"]);
        assert_eq!(
            found.looks[&(repo().name, branch())].state,
            PullState::Missing
        );
    }

    #[tokio::test]
    async fn a_look_refused_for_the_allowance_says_so_and_not_that_the_forge_is_unreachable() {
        for reply in [
            RecordedReply::err(
                1,
                r#"{"message":"API rate limit exceeded for user ID 1.","status":"403"}"#,
                "gh: API rate limit exceeded for user ID 1. (HTTP 403)\n",
            ),
            RecordedReply::err(
                1,
                r#"{"data":null,"errors":[{"type":"RATE_LIMITED","message":"API rate limit already exceeded for user ID 1."}]}"#,
                "gh: API rate limit already exceeded for user ID 1.\n",
            ),
        ] {
            let fake = FakeGh::replaying(&[reply]);
            let looked = fake
                .forge
                .look_at_pulls(&[lookup(repo(), &["plumage/token-rotation"], false)])
                .await;
            assert!(
                matches!(looked, Err(OpenPullRequestError::OutOfAllowance(_))),
                "{looked:?}"
            );
        }
    }

    #[tokio::test]
    async fn close_comments_on_and_closes_only_the_open_pull_request_and_leaves_the_branch() {
        let list = format!(
            "[{},{}]",
            pr_json(17, "open", None, &sha("a")),
            pr_json(12, "closed", Some("2026-12-19T22:00:00Z"), &sha("b"))
        );
        let fake = FakeGh::replaying(&[
            RecordedReply::ok(&list),
            RecordedReply::ok("{}"),
            RecordedReply::ok("{}"),
        ]);

        fake.forge
            .close(&repo(), &branch(), "Replaced by x.")
            .await
            .unwrap();

        let calls = fake.calls();
        assert_eq!(calls.len(), 3);
        assert!(calls[1].contains(&"repos/plumage-dev/plumage/issues/17/comments".to_owned()));
        assert!(calls[1].contains(&"body=Replaced by x.".to_owned()));
        assert!(calls[2].contains(&"repos/plumage-dev/plumage/pulls/17".to_owned()));
        assert!(calls[2].contains(&"state=closed".to_owned()));
        assert!(
            calls
                .iter()
                .all(|call| !call.contains(&"DELETE".to_owned()))
        );
    }

    #[tokio::test]
    async fn close_does_nothing_where_no_pull_request_is_open() {
        let merged = format!(
            "[{}]",
            pr_json(12, "closed", Some("2026-12-19T22:00:00Z"), &sha("b"))
        );
        let fake = FakeGh::replaying(&[RecordedReply::ok(&merged)]);

        fake.forge
            .close(&repo(), &branch(), "Replaced by x.")
            .await
            .unwrap();

        assert_eq!(fake.calls().len(), 1);
    }

    #[tokio::test]
    async fn find_or_open_reads_merge_commit_only_for_merged_pull_requests() {
        let open = format!(
            r#"[{{"number":17,"state":"open","merged_at":null,"merge_commit_sha":"{}","head":{{"ref":"plumage/token-rotation","sha":"{}"}}}}]"#,
            sha("e"),
            sha("a")
        );
        let merged = format!(
            r#"[{{"number":12,"state":"closed","merged_at":"2026-12-19T22:00:00Z","merge_commit_sha":"{}","head":{{"ref":"plumage/token-rotation","sha":"{}"}}}}]"#,
            sha("f"),
            sha("a")
        );
        let fake = FakeGh::replaying(&[RecordedReply::ok(&open), RecordedReply::ok(&merged)]);

        let first = fake
            .forge
            .find_or_open(&repo(), &branch(), "Token rotation")
            .await
            .unwrap();
        let second = fake
            .forge
            .find_or_open(&repo(), &branch(), "Token rotation")
            .await
            .unwrap();

        assert_eq!(first.merge_commit, None);
        assert_eq!(second.merge_commit, Some(commit("f")));
    }

    #[tokio::test]
    async fn find_or_open_opens_pull_request_against_default_branch_on_enterprise_host() {
        let closed_only = format!("[{}]", pr_json(5, "closed", None, &sha("1")));
        let repo_info = r#"{"default_branch":"trunk"}"#;
        let created = pr_json(23, "open", None, &sha("a"));
        let fake = FakeGh::replaying(&[
            RecordedReply::ok(&closed_only),
            RecordedReply::ok(repo_info),
            RecordedReply::ok(&created),
        ]);

        let opened = fake
            .forge
            .find_or_open(&enterprise_repo(), &branch(), "Rotate tokens")
            .await
            .unwrap();

        assert_eq!(opened.number, 23);
        assert!(!opened.merged);
        assert_eq!(opened.head, commit("a"));
        assert_eq!(
            fake.calls(),
            vec![
                vec![
                    "api",
                    "--hostname",
                    "github.example.com",
                    "-X",
                    "GET",
                    "repos/team/plumage/pulls",
                    "-f",
                    "head=team:plumage/token-rotation",
                    "-f",
                    "state=all",
                    "-f",
                    "per_page=100",
                ],
                vec![
                    "api",
                    "--hostname",
                    "github.example.com",
                    "-X",
                    "GET",
                    "repos/team/plumage",
                ],
                vec![
                    "api",
                    "--hostname",
                    "github.example.com",
                    "-X",
                    "POST",
                    "repos/team/plumage/pulls",
                    "-f",
                    "title=Rotate tokens",
                    "-f",
                    "head=plumage/token-rotation",
                    "-f",
                    "base=trunk",
                    "-f",
                    "body=",
                ],
            ]
        );
    }

    #[tokio::test]
    async fn find_or_open_recovers_when_another_caller_opened_the_pr_first() {
        let already_exists = r#"{"message":"Validation Failed","errors":[{"resource":"PullRequest","code":"custom","message":"A pull request already exists for plumage-dev:plumage/token-rotation."}],"status":"422"}"#;
        let list_after = format!("[{}]", pr_json(31, "open", None, &sha("a")));
        let fake = FakeGh::replaying(&[
            RecordedReply::ok("[]"),
            RecordedReply::ok(r#"{"default_branch":"main"}"#),
            RecordedReply::err(1, already_exists, "gh: Validation Failed (HTTP 422)\n"),
            RecordedReply::ok(&list_after),
        ]);

        let found = fake
            .forge
            .find_or_open(&repo(), &branch(), "Token rotation")
            .await
            .unwrap();

        assert_eq!(found.number, 31);
    }

    #[tokio::test]
    async fn find_or_open_maps_branch_not_pushed_error() {
        let head_invalid = r#"{"message":"Validation Failed","errors":[{"resource":"PullRequest","field":"head","code":"invalid"}],"documentation_url":"https://docs.github.com/rest/pulls/pulls#create-a-pull-request","status":"422"}"#;
        let fake = FakeGh::replaying(&[
            RecordedReply::ok("[]"),
            RecordedReply::ok(r#"{"default_branch":"main"}"#),
            RecordedReply::err(1, head_invalid, "gh: Validation Failed (HTTP 422)\n"),
        ]);

        let error = fake
            .forge
            .find_or_open(&repo(), &branch(), "Token rotation")
            .await
            .unwrap_err();

        assert!(matches!(
            error,
            OpenPullRequestError::BranchNotPushed(named) if named == branch()
        ));
    }

    #[tokio::test]
    async fn find_or_open_maps_unreachable_and_unavailable_errors() {
        let dns_down = FakeGh::replaying(&[RecordedReply::err(
            1,
            "",
            "error connecting to api.github.com\ncheck your internet connection or https://githubstatus.com\n",
        )]);
        assert!(matches!(
            dns_down.forge.find_or_open(&repo(), &branch(), "x").await,
            Err(OpenPullRequestError::ForgeUnreachable(_))
        ));

        let bad_gateway = FakeGh::replaying(&[RecordedReply::err(
            1,
            "<html>502 Bad Gateway</html>",
            "gh: HTTP 502: Bad Gateway\n",
        )]);
        assert!(matches!(
            bad_gateway
                .forge
                .find_or_open(&repo(), &branch(), "x")
                .await,
            Err(OpenPullRequestError::ForgeUnreachable(_))
        ));

        let timed_out = FakeGh::sleeping();
        assert!(matches!(
            timed_out.forge.find_or_open(&repo(), &branch(), "x").await,
            Err(OpenPullRequestError::ForgeUnreachable(_))
        ));

        let not_logged_in = FakeGh::replaying(&[RecordedReply::err(
            4,
            "",
            "To get started with GitHub CLI, please run:  gh auth login\n",
        )]);
        assert!(matches!(
            not_logged_in
                .forge
                .find_or_open(&repo(), &branch(), "x")
                .await,
            Err(OpenPullRequestError::Unavailable(_))
        ));

        let missing_gh = GithubForge::with_program("/nowhere/gh");
        assert!(matches!(
            missing_gh.find_or_open(&repo(), &branch(), "x").await,
            Err(OpenPullRequestError::Unavailable(_))
        ));

        let bad_json = FakeGh::replaying(&[RecordedReply::ok("not-json")]);
        assert!(matches!(
            bad_json.forge.find_or_open(&repo(), &branch(), "x").await,
            Err(OpenPullRequestError::Unavailable(_))
        ));

        let bad_remote = RepoSource {
            name: RepoName::parse("plumage").unwrap(),
            remote: RemoteAddress::new("/tmp/local-only"),
            checks: Vec::new(),
        };
        let unused = FakeGh::replaying(&[]);
        assert!(matches!(
            unused.forge.find_or_open(&bad_remote, &branch(), "x").await,
            Err(OpenPullRequestError::Unavailable(_))
        ));
    }

    #[tokio::test]
    async fn ci_at_reads_check_runs_for_exact_commit() {
        let empty_checks = r#"[{"total_count":0,"check_runs":[]}]"#;
        let empty_status = r#"{"state":"pending","total_count":0,"statuses":[]}"#;
        let nothing_yet = FakeGh::replaying(&[
            RecordedReply::ok(empty_checks),
            RecordedReply::ok(empty_status),
            RecordedReply::ok(r#"{"total_count":2,"workflows":[]}"#),
        ]);
        assert_eq!(
            nothing_yet
                .forge
                .ci_at(&repo(), &commit("a"))
                .await
                .unwrap(),
            CiState::Unreported
        );
        assert_eq!(
            nothing_yet.calls(),
            vec![
                vec![
                    "api",
                    "--hostname",
                    "github.com",
                    "--paginate",
                    "--slurp",
                    "-X",
                    "GET",
                    &format!("repos/plumage-dev/plumage/commits/{}/check-runs", sha("a")),
                    "-f",
                    "filter=latest",
                    "-f",
                    "per_page=100",
                ],
                vec![
                    "api",
                    "--hostname",
                    "github.com",
                    "-X",
                    "GET",
                    &format!("repos/plumage-dev/plumage/commits/{}/status", sha("a")),
                ],
                vec![
                    "api",
                    "--hostname",
                    "github.com",
                    "-X",
                    "GET",
                    "repos/plumage-dev/plumage/actions/workflows",
                ],
            ]
        );

        let passed_paginated = r#"[{"total_count":3,"check_runs":[{"status":"completed","conclusion":"success"},{"status":"completed","conclusion":"neutral"}]},{"total_count":3,"check_runs":[{"status":"completed","conclusion":"skipped"}]}]"#;
        let passed = FakeGh::replaying(&[
            RecordedReply::ok(passed_paginated),
            RecordedReply::ok(empty_status),
        ]);
        assert_eq!(
            passed.forge.ci_at(&repo(), &commit("a")).await.unwrap(),
            CiState::Passed
        );

        let in_progress = r#"[{"total_count":2,"check_runs":[{"status":"completed","conclusion":"success"},{"status":"in_progress","conclusion":null}]}]"#;
        let pending = FakeGh::replaying(&unrequired_at(
            2,
            vec![
                RecordedReply::ok(in_progress),
                RecordedReply::ok(empty_status),
            ],
        ));
        assert_eq!(
            pending.forge.ci_at(&repo(), &commit("a")).await.unwrap(),
            CiState::Pending
        );

        let failed_and_running = r#"[{"total_count":2,"check_runs":[{"status":"completed","conclusion":"failure"},{"status":"queued","conclusion":null}]}]"#;
        let failed = FakeGh::replaying(&unrequired_at(
            2,
            vec![
                RecordedReply::ok(failed_and_running),
                RecordedReply::ok(empty_status),
            ],
        ));
        assert_eq!(
            failed.forge.ci_at(&repo(), &commit("a")).await.unwrap(),
            CiState::Failed
        );
    }

    #[tokio::test]
    async fn ci_is_absent_only_if_the_repo_has_no_workflow_and_its_default_branch_no_check() {
        let none = r#"{"total_count":0}"#;
        let some = r#"{"total_count":1}"#;
        for (found, state) in [
            (vec![none, none, none], CiState::Absent),
            (vec![some], CiState::Unreported),
            (vec![none, some], CiState::Unreported),
            (vec![none, none, some], CiState::Unreported),
        ] {
            let mut replies = vec![
                RecordedReply::ok(r#"[{"total_count":0,"check_runs":[]}]"#),
                RecordedReply::ok(r#"{"state":"pending","total_count":0,"statuses":[]}"#),
            ];
            replies.extend(found.into_iter().map(RecordedReply::ok));
            let gh = FakeGh::replaying(&replies);
            assert_eq!(gh.forge.ci_at(&repo(), &commit("a")).await.unwrap(), state);
        }
    }

    #[tokio::test]
    async fn ci_at_combines_check_runs_with_commit_statuses() {
        let empty_checks = r#"[{"total_count":0,"check_runs":[]}]"#;
        let passed_checks =
            r#"[{"total_count":1,"check_runs":[{"status":"completed","conclusion":"success"}]}]"#;

        let status_failed =
            r#"{"state":"failure","total_count":1,"statuses":[{"state":"failure"}]}"#;
        let failed_by_status = FakeGh::replaying(&unrequired_at(
            2,
            vec![
                RecordedReply::ok(passed_checks),
                RecordedReply::ok(status_failed),
            ],
        ));
        assert_eq!(
            failed_by_status
                .forge
                .ci_at(&repo(), &commit("a"))
                .await
                .unwrap(),
            CiState::Failed
        );

        let status_pending =
            r#"{"state":"pending","total_count":1,"statuses":[{"state":"pending"}]}"#;
        let pending_by_status = FakeGh::replaying(&unrequired_at(
            2,
            vec![
                RecordedReply::ok(passed_checks),
                RecordedReply::ok(status_pending),
            ],
        ));
        assert_eq!(
            pending_by_status
                .forge
                .ci_at(&repo(), &commit("a"))
                .await
                .unwrap(),
            CiState::Pending
        );

        let status_passed =
            r#"{"state":"success","total_count":1,"statuses":[{"state":"success"}]}"#;
        let passed_by_status_only = FakeGh::replaying(&[
            RecordedReply::ok(empty_checks),
            RecordedReply::ok(status_passed),
        ]);
        assert_eq!(
            passed_by_status_only
                .forge
                .ci_at(&repo(), &commit("a"))
                .await
                .unwrap(),
            CiState::Passed
        );
    }

    fn required_by_protection(contexts: &str) -> Vec<RecordedReply> {
        vec![
            RecordedReply::ok(r#"{"default_branch":"main"}"#),
            RecordedReply::ok(&format!(
                r#"{{"protected":true,"protection":{{"enabled":true,"required_status_checks":{{"contexts":{contexts},"checks":[]}}}}}}"#
            )),
            RecordedReply::ok("[]"),
        ]
    }

    const OPTIONAL_FAILED_REQUIRED_GREEN: &str = r#"[{"total_count":2,"check_runs":[{"name":"ci","status":"completed","conclusion":"success"},{"name":"review","status":"completed","conclusion":"failure","details_url":"https://github.com/plumage-dev/plumage/actions/runs/900/job/5"}]}]"#;
    const NO_STATUS: &str = r#"{"state":"pending","total_count":0,"statuses":[]}"#;

    #[tokio::test]
    async fn ci_at_ignores_a_failed_check_the_branch_does_not_require() {
        let mut replies = vec![
            RecordedReply::ok(OPTIONAL_FAILED_REQUIRED_GREEN),
            RecordedReply::ok(NO_STATUS),
        ];
        replies.extend(required_by_protection(r#"["ci"]"#));
        let gh = FakeGh::replaying(&replies);

        assert_eq!(
            gh.forge.ci_at(&repo(), &commit("a")).await.unwrap(),
            CiState::Passed
        );
    }

    #[tokio::test]
    async fn ci_at_waits_for_a_required_check_that_has_not_been_reported_yet() {
        let mut replies = vec![
            RecordedReply::ok(OPTIONAL_FAILED_REQUIRED_GREEN),
            RecordedReply::ok(NO_STATUS),
        ];
        replies.extend(required_by_protection(r#"["ci","try"]"#));
        let gh = FakeGh::replaying(&replies);

        assert_eq!(
            gh.forge.ci_at(&repo(), &commit("a")).await.unwrap(),
            CiState::Pending
        );
    }

    #[tokio::test]
    async fn ci_at_takes_the_required_checks_of_a_ruleset_too() {
        let replies = vec![
            RecordedReply::ok(OPTIONAL_FAILED_REQUIRED_GREEN),
            RecordedReply::ok(NO_STATUS),
            RecordedReply::ok(r#"{"default_branch":"main"}"#),
            RecordedReply::ok(r#"{"protected":false}"#),
            RecordedReply::ok(
                r#"[{"type":"pull_request"},{"type":"required_status_checks","parameters":{"required_status_checks":[{"context":"ci"}]}}]"#,
            ),
        ];
        let gh = FakeGh::replaying(&replies);

        assert_eq!(
            gh.forge.ci_at(&repo(), &commit("a")).await.unwrap(),
            CiState::Passed
        );
    }

    #[tokio::test]
    async fn ci_at_fails_when_a_required_check_failed() {
        let mut replies = vec![
            RecordedReply::ok(OPTIONAL_FAILED_REQUIRED_GREEN),
            RecordedReply::ok(NO_STATUS),
        ];
        replies.extend(required_by_protection(r#"["review"]"#));
        let gh = FakeGh::replaying(&replies);

        assert_eq!(
            gh.forge.ci_at(&repo(), &commit("a")).await.unwrap(),
            CiState::Failed
        );
    }

    #[tokio::test]
    async fn ci_at_ignores_a_failed_status_the_branch_does_not_require() {
        let mut replies = vec![
            RecordedReply::ok(
                r#"[{"total_count":1,"check_runs":[{"name":"ci","status":"completed","conclusion":"success"}]}]"#,
            ),
            RecordedReply::ok(
                r#"{"state":"failure","total_count":1,"statuses":[{"context":"coverage","state":"failure"}]}"#,
            ),
        ];
        replies.extend(required_by_protection(r#"["ci"]"#));
        let gh = FakeGh::replaying(&replies);

        assert_eq!(
            gh.forge.ci_at(&repo(), &commit("a")).await.unwrap(),
            CiState::Passed
        );
    }

    #[tokio::test]
    async fn ci_at_counts_every_check_where_none_is_required() {
        let mut replies = vec![
            RecordedReply::ok(OPTIONAL_FAILED_REQUIRED_GREEN),
            RecordedReply::ok(NO_STATUS),
        ];
        replies.extend(required_by_protection("[]"));
        let gh = FakeGh::replaying(&replies);

        assert_eq!(
            gh.forge.ci_at(&repo(), &commit("a")).await.unwrap(),
            CiState::Failed
        );
    }

    #[tokio::test]
    async fn ci_at_does_not_guess_when_the_required_checks_cannot_be_read() {
        let replies = vec![
            RecordedReply::ok(OPTIONAL_FAILED_REQUIRED_GREEN),
            RecordedReply::ok(NO_STATUS),
            RecordedReply::ok(r#"{"default_branch":"main"}"#),
            RecordedReply::ok(r#"{"protected":true}"#),
        ];
        let gh = FakeGh::replaying(&replies);
        assert!(matches!(
            gh.forge.ci_at(&repo(), &commit("a")).await,
            Err(ReadCiError::Unavailable(_))
        ));

        let replies = vec![
            RecordedReply::ok(OPTIONAL_FAILED_REQUIRED_GREEN),
            RecordedReply::ok(NO_STATUS),
            RecordedReply::ok(r#"{"default_branch":"main"}"#),
            RecordedReply::err(
                1,
                r#"{"message":"Forbidden","status":"403"}"#,
                "gh: Forbidden (HTTP 403)\n",
            ),
        ];
        let gh = FakeGh::replaying(&replies);
        assert!(matches!(
            gh.forge.ci_at(&repo(), &commit("a")).await,
            Err(ReadCiError::Unavailable(_))
        ));
    }

    #[tokio::test]
    async fn failures_at_and_rerun_failed_leave_out_checks_that_are_not_required() {
        let mut replies = vec![RecordedReply::ok(OPTIONAL_FAILED_REQUIRED_GREEN)];
        replies.extend(required_by_protection(r#"["ci"]"#));
        let gh = FakeGh::replaying(&replies);
        assert_eq!(
            gh.forge.failures_at(&repo(), &commit("a")).await.unwrap(),
            []
        );

        let mut replies = vec![RecordedReply::ok(OPTIONAL_FAILED_REQUIRED_GREEN)];
        replies.extend(required_by_protection(r#"["ci"]"#));
        let gh = FakeGh::replaying(&replies);
        gh.forge.rerun_failed(&repo(), &commit("a")).await.unwrap();
        assert_eq!(gh.calls().len(), 4);
    }

    #[tokio::test]
    async fn ci_at_reruns_jobs_cancelled_for_want_of_a_runner_and_keeps_waiting() {
        let runs = r#"[{"total_count":2,"check_runs":[{"id":5,"status":"completed","conclusion":"cancelled","details_url":"https://github.com/plumage-dev/plumage/actions/runs/900/job/1"},{"id":6,"status":"completed","conclusion":"cancelled","details_url":"https://github.com/plumage-dev/plumage/actions/runs/900/job/2"}]}]"#;
        let stranded = r#"[{"message":"The job was not acquired by Runner of type hosted even after multiple attempts"}]"#;
        let gh = FakeGh::replaying(&unrequired_at(
            5,
            vec![
                RecordedReply::ok(runs),
                RecordedReply::ok(stranded),
                RecordedReply::ok(stranded),
                RecordedReply::ok("{}"),
                RecordedReply::ok(r#"{"state":"pending","total_count":0,"statuses":[]}"#),
            ],
        ));

        assert_eq!(
            gh.forge.ci_at(&repo(), &commit("a")).await.unwrap(),
            CiState::Pending
        );

        let calls = gh.calls();
        assert_eq!(
            calls[3],
            vec![
                "api".to_owned(),
                "--hostname".to_owned(),
                "github.com".to_owned(),
                "-X".to_owned(),
                "POST".to_owned(),
                "repos/plumage-dev/plumage/actions/runs/900/rerun-failed-jobs".to_owned(),
            ]
        );
    }

    #[tokio::test]
    async fn ci_at_counts_a_job_cancelled_for_another_reason_as_failed() {
        let runs = r#"[{"total_count":1,"check_runs":[{"id":5,"status":"completed","conclusion":"cancelled","details_url":"https://github.com/plumage-dev/plumage/actions/runs/900/job/1"}]}]"#;
        let gh = FakeGh::replaying(&unrequired_at(
            3,
            vec![
                RecordedReply::ok(runs),
                RecordedReply::ok(
                    r#"[{"message":"Canceling since a higher priority run exists"}]"#,
                ),
                RecordedReply::ok(r#"{"state":"pending","total_count":0,"statuses":[]}"#),
            ],
        ));

        assert_eq!(
            gh.forge.ci_at(&repo(), &commit("a")).await.unwrap(),
            CiState::Failed
        );
        assert_eq!(gh.calls().len(), 6);
    }

    #[tokio::test]
    async fn failures_at_names_each_failed_job_and_step_with_the_end_of_its_log() {
        let runs = r#"[{"total_count":2,"check_runs":[{"name":"build","status":"completed","conclusion":"failure","details_url":"https://github.com/plumage-dev/plumage/actions/runs/900/job/55"},{"name":"lint","status":"completed","conclusion":"success","details_url":"https://github.com/plumage-dev/plumage/actions/runs/900/job/56"}]}]"#;
        let job = r#"{"steps":[{"name":"checkout","conclusion":"success"},{"name":"cargo test","conclusion":"failure"}]}"#;
        let log = (0..100)
            .map(|n| format!("line {n}"))
            .collect::<Vec<_>>()
            .join("\n");
        let gh = FakeGh::replaying(&unrequired_at(
            1,
            vec![
                RecordedReply::ok(runs),
                RecordedReply::ok(job),
                RecordedReply::ok(&log),
            ],
        ));

        let failures = gh.forge.failures_at(&repo(), &commit("a")).await.unwrap();

        assert_eq!(failures.len(), 1);
        assert_eq!(failures[0].job, "build");
        assert_eq!(failures[0].step.as_deref(), Some("cargo test"));
        assert_eq!(
            failures[0].log_tail.last().map(String::as_str),
            Some("line 99")
        );
        assert!(failures[0].log_tail.len() < 100);
        let calls = gh.calls();
        assert_eq!(
            calls[5].last().map(String::as_str),
            Some("repos/plumage-dev/plumage/actions/jobs/55/logs")
        );
    }

    #[tokio::test]
    async fn failures_at_shows_the_failed_step_and_not_the_cleanup_after_it() {
        let runs = r#"[{"total_count":1,"check_runs":[{"name":"build","status":"completed","conclusion":"failure","details_url":"https://github.com/plumage-dev/plumage/actions/runs/900/job/55"}]}]"#;
        let job = r#"{"steps":[{"name":"cargo test","conclusion":"failure"}]}"#;
        let mut lines = vec!["error: test failed".to_owned()];
        lines.extend((0..50).map(|n| format!("cleanup {n}")));
        lines.insert(1, "Post job cleanup.".to_owned());
        let gh = FakeGh::replaying(&unrequired_at(
            1,
            vec![
                RecordedReply::ok(runs),
                RecordedReply::ok(job),
                RecordedReply::ok(&lines.join("\n")),
            ],
        ));

        let failures = gh.forge.failures_at(&repo(), &commit("a")).await.unwrap();

        assert_eq!(failures[0].log_tail, vec!["error: test failed".to_owned()]);
    }

    #[tokio::test]
    async fn failures_at_gives_the_first_error_of_the_step_though_clean_up_follows_it() {
        let runs = r#"[{"total_count":1,"check_runs":[{"name":"build","status":"completed","conclusion":"failure","details_url":"https://github.com/plumage-dev/plumage/actions/runs/900/job/55"}]}]"#;
        let job = r#"{"steps":[{"name":"cargo test","conclusion":"failure"}]}"#;
        let mut lines = vec![
            "2026-12-24T04:24:56.0000000Z running 3 tests".to_owned(),
            "2026-12-24T04:24:57.0000000Z \u{1b}[31mtest a failed\u{1b}[0m".to_owned(),
            "2026-12-24T04:24:58.0000000Z ##[error]Process completed with exit code 101."
                .to_owned(),
        ];
        lines.extend((0..100).map(|n| format!("2026-12-24T04:24:59.0000000Z cleanup {n}")));
        let gh = FakeGh::replaying(&unrequired_at(
            1,
            vec![
                RecordedReply::ok(runs),
                RecordedReply::ok(job),
                RecordedReply::ok(&lines.join("\n")),
            ],
        ));

        let failures = gh.forge.failures_at(&repo(), &commit("a")).await.unwrap();

        assert_eq!(
            failures[0].first_error,
            [
                "running 3 tests",
                "test a failed",
                "##[error]Process completed with exit code 101."
            ]
        );
        assert_eq!(failures[0].step.as_deref(), Some("cargo test"));
        assert_eq!(
            failures[0].log_tail.last().map(String::as_str),
            Some("cleanup 99")
        );
        assert!(failures[0].log_tail.len() <= 57);
    }

    #[tokio::test]
    async fn failures_at_keeps_the_job_and_step_when_its_log_cannot_be_read() {
        let runs = r#"[{"total_count":1,"check_runs":[{"name":"build","status":"completed","conclusion":"cancelled","details_url":"https://github.com/plumage-dev/plumage/actions/runs/900/job/55"}]}]"#;
        let job = r#"{"steps":[{"name":"cargo test","conclusion":"failure"}]}"#;
        let gh = FakeGh::replaying(&unrequired_at(
            1,
            vec![
                RecordedReply::ok(runs),
                RecordedReply::ok(job),
                RecordedReply::err(
                    1,
                    r#"{"message":"Not Found","status":"404"}"#,
                    "gh: Not Found (HTTP 404)\n",
                ),
            ],
        ));

        let failures = gh.forge.failures_at(&repo(), &commit("a")).await.unwrap();

        assert_eq!(failures[0].job, "build");
        assert_eq!(failures[0].step.as_deref(), Some("cargo test"));
        assert_eq!(failures[0].log_tail, Vec::<String>::new());
    }

    #[tokio::test]
    async fn failures_at_names_a_failed_check_that_keeps_no_log() {
        let runs = r#"[{"total_count":1,"check_runs":[{"name":"external","status":"completed","conclusion":"failure"}]}]"#;
        let gh = FakeGh::replaying(&unrequired_at(1, vec![RecordedReply::ok(runs)]));

        let failures = gh.forge.failures_at(&repo(), &commit("a")).await.unwrap();

        assert_eq!(failures.len(), 1);
        assert_eq!(failures[0].job, "external");
        assert_eq!(failures[0].step, None);
        assert_eq!(failures[0].log_tail, Vec::<String>::new());
    }

    #[tokio::test]
    async fn rerun_failed_requests_each_failed_check_suite_once() {
        let runs = r#"[{"total_count":3,"check_runs":[{"status":"completed","conclusion":"failure","check_suite":{"id":77}},{"status":"completed","conclusion":"failure","check_suite":{"id":77}},{"status":"completed","conclusion":"success","check_suite":{"id":78}},{"status":"completed","conclusion":"timed_out","check_suite":{"id":79}}]}]"#;
        let gh = FakeGh::replaying(&unrequired_at(
            1,
            vec![
                RecordedReply::ok(runs),
                RecordedReply::ok("{}"),
                RecordedReply::ok("{}"),
            ],
        ));

        gh.forge.rerun_failed(&repo(), &commit("a")).await.unwrap();

        let calls = gh.calls();
        assert_eq!(calls.len(), 6);
        for (call, suite) in calls[4..].iter().zip([77, 79]) {
            assert_eq!(
                call,
                &vec![
                    "api".to_owned(),
                    "--hostname".to_owned(),
                    "github.com".to_owned(),
                    "-X".to_owned(),
                    "POST".to_owned(),
                    format!("repos/plumage-dev/plumage/check-suites/{suite}/rerequest"),
                ]
            );
        }
    }

    #[tokio::test]
    async fn rerun_failed_reruns_the_failed_jobs_of_each_workflow_run_once() {
        let runs = r#"[{"total_count":2,"check_runs":[{"status":"completed","conclusion":"failure","details_url":"https://github.com/plumage-dev/plumage/actions/runs/900/job/1","check_suite":{"id":77}},{"status":"completed","conclusion":"cancelled","details_url":"https://github.com/plumage-dev/plumage/actions/runs/900/job/2","check_suite":{"id":77}}]}]"#;
        let gh = FakeGh::replaying(&unrequired_at(
            1,
            vec![RecordedReply::ok(runs), RecordedReply::ok("{}")],
        ));

        gh.forge.rerun_failed(&repo(), &commit("a")).await.unwrap();

        let calls = gh.calls();
        assert_eq!(calls.len(), 5);
        assert_eq!(
            calls[4].last().map(String::as_str),
            Some("repos/plumage-dev/plumage/actions/runs/900/rerun-failed-jobs")
        );
    }

    #[tokio::test]
    async fn rerun_failed_maps_unknown_unreachable_and_unavailable_errors() {
        let no_commit_422 = format!(
            r#"{{"message":"No commit found for SHA: {}","status":"422"}}"#,
            sha("c")
        );
        let unknown = FakeGh::replaying(&[RecordedReply::err(
            1,
            &no_commit_422,
            "gh: No commit found (HTTP 422)\n",
        )]);
        assert!(matches!(
            unknown.forge.rerun_failed(&repo(), &commit("c")).await,
            Err(ReadCiError::UnknownCommit(id)) if id == commit("c")
        ));

        let offline = FakeGh::replaying(&[RecordedReply::err(
            1,
            "",
            "error connecting to api.github.com\n",
        )]);
        assert!(matches!(
            offline.forge.rerun_failed(&repo(), &commit("a")).await,
            Err(ReadCiError::ForgeUnreachable(_))
        ));

        let runs = r#"[{"total_count":1,"check_runs":[{"status":"completed","conclusion":"failure","check_suite":{"id":77}}]}]"#;
        let refused = FakeGh::replaying(&unrequired_at(
            1,
            vec![
                RecordedReply::ok(runs),
                RecordedReply::err(
                    1,
                    r#"{"message":"This workflow run cannot be retried","status":"403"}"#,
                    "gh: This workflow run cannot be retried (HTTP 403)\n",
                ),
            ],
        ));
        assert!(
            refused
                .forge
                .rerun_failed(&repo(), &commit("a"))
                .await
                .is_ok()
        );

        let broken = FakeGh::replaying(&unrequired_at(
            1,
            vec![
                RecordedReply::ok(runs),
                RecordedReply::err(
                    1,
                    r#"{"message":"Not Found","status":"404"}"#,
                    "gh: Not Found (HTTP 404)\n",
                ),
            ],
        ));
        assert!(matches!(
            broken.forge.rerun_failed(&repo(), &commit("a")).await,
            Err(ReadCiError::Unavailable(_))
        ));
    }

    #[tokio::test]
    async fn ci_at_maps_unknown_commit_unreachable_and_unavailable_errors() {
        let no_commit_422 = format!(
            r#"{{"message":"No commit found for SHA: {}","status":"422"}}"#,
            sha("c")
        );
        let unknown = FakeGh::replaying(&[RecordedReply::err(
            1,
            &no_commit_422,
            &format!("gh: No commit found for SHA: {} (HTTP 422)\n", sha("c")),
        )]);
        assert!(matches!(
            unknown.forge.ci_at(&repo(), &commit("c")).await,
            Err(ReadCiError::UnknownCommit(id)) if id == commit("c")
        ));

        let rate_limited = FakeGh::replaying(&[RecordedReply::err(
            1,
            r#"{"message":"API rate limit exceeded for user ID 1.","status":"403"}"#,
            "gh: API rate limit exceeded for user ID 1. (HTTP 403)\n",
        )]);
        assert!(matches!(
            rate_limited.forge.ci_at(&repo(), &commit("a")).await,
            Err(ReadCiError::OutOfAllowance(_))
        ));

        let service_down = FakeGh::replaying(&[RecordedReply::err(
            1,
            "",
            "gh: 503 Service Unavailable (HTTP 503)\n",
        )]);
        assert!(matches!(
            service_down.forge.ci_at(&repo(), &commit("a")).await,
            Err(ReadCiError::ForgeUnreachable(_))
        ));

        let repo_not_found = FakeGh::replaying(&[RecordedReply::err(
            1,
            r#"{"message":"Not Found","status":"404"}"#,
            "gh: Not Found (HTTP 404)\n",
        )]);
        assert!(matches!(
            repo_not_found.forge.ci_at(&repo(), &commit("a")).await,
            Err(ReadCiError::Unavailable(_))
        ));

        let bad_auth = FakeGh::replaying(&[RecordedReply::err(
            1,
            r#"{"message":"Bad credentials","status":"401"}"#,
            "gh: Bad credentials (HTTP 401)\n",
        )]);
        assert!(matches!(
            bad_auth.forge.ci_at(&repo(), &commit("a")).await,
            Err(ReadCiError::Unavailable(_))
        ));
    }

    #[tokio::test]
    async fn merge_requests_the_given_method_with_expected_head_sha() {
        let merged_reply = format!(
            r#"{{"sha":"{}","merged":true,"message":"Pull Request successfully merged"}}"#,
            sha("f")
        );
        let fake = FakeGh::merging(&[RecordedReply::ok(&merged_reply)]);

        let landed = fake
            .forge
            .merge(&repo(), 42, &commit("a"), MergeMethod::Rebase)
            .await
            .unwrap();

        assert_eq!(landed, commit("f"));
        assert_eq!(
            fake.calls(),
            vec![
                vec![
                    "api",
                    "--hostname",
                    "github.com",
                    "-X",
                    "GET",
                    "repos/plumage-dev/plumage/pulls/42",
                ],
                vec![
                    "api",
                    "--hostname",
                    "github.com",
                    "-X",
                    "PUT",
                    "repos/plumage-dev/plumage/pulls/42/merge",
                    "-f",
                    "merge_method=rebase",
                    "-f",
                    &format!("sha={}", sha("a")),
                ],
            ]
        );
    }

    #[tokio::test]
    async fn a_squash_is_requested_as_a_squash() {
        let merged_reply = format!(
            r#"{{"sha":"{}","merged":true,"message":"Pull Request successfully merged"}}"#,
            sha("f")
        );
        let fake = FakeGh::merging(&[RecordedReply::ok(&merged_reply)]);

        fake.forge
            .merge(&repo(), 42, &commit("a"), MergeMethod::Squash)
            .await
            .unwrap();

        assert!(fake.calls()[1].contains(&"merge_method=squash".to_owned()));
    }

    #[tokio::test]
    async fn merge_maps_head_moved_error() {
        let head_modified = r#"{"message":"Head branch was modified. Review and try the merge again.","status":"409"}"#;
        let moved_pr = pr_detail_json(42, "open", false, Some(true), "clean", &sha("b"));
        let fake = FakeGh::merging(&[
            RecordedReply::err(
                1,
                head_modified,
                "gh: Head branch was modified. Review and try the merge again. (HTTP 409)\n",
            ),
            RecordedReply::ok(&moved_pr),
        ]);

        let error = fake
            .forge
            .merge(&repo(), 42, &commit("a"), MergeMethod::Rebase)
            .await
            .unwrap_err();

        assert!(matches!(
            error,
            MergeError::HeadMoved { now_at } if now_at == commit("b")
        ));
    }

    #[tokio::test]
    async fn merge_maps_already_merged_error_from_405_and_from_pr_state() {
        let direct_405 = FakeGh::merging(&[RecordedReply::err(
            1,
            r#"{"message":"Pull Request is already merged","status":"405"}"#,
            "gh: Pull Request is already merged (HTTP 405)\n",
        )]);
        assert!(matches!(
            direct_405
                .forge
                .merge(&repo(), 42, &commit("a"), MergeMethod::Rebase)
                .await,
            Err(MergeError::AlreadyMerged)
        ));

        let merged_pr = pr_detail_json(42, "closed", true, Some(false), "unknown", &sha("a"));
        let via_not_mergeable = FakeGh::merging(&[
            RecordedReply::err(
                1,
                r#"{"message":"Pull Request is not mergeable","status":"405"}"#,
                "gh: Pull Request is not mergeable (HTTP 405)\n",
            ),
            RecordedReply::ok(&merged_pr),
        ]);
        assert!(matches!(
            via_not_mergeable
                .forge
                .merge(&repo(), 42, &commit("a"), MergeMethod::Rebase)
                .await,
            Err(MergeError::AlreadyMerged)
        ));

        let via_409 = FakeGh::merging(&[
            RecordedReply::err(
                1,
                r#"{"message":"Head branch was modified. Review and try the merge again.","status":"409"}"#,
                "gh: Head branch was modified. Review and try the merge again. (HTTP 409)\n",
            ),
            RecordedReply::ok(&merged_pr),
        ]);
        assert!(matches!(
            via_409
                .forge
                .merge(&repo(), 42, &commit("a"), MergeMethod::Rebase)
                .await,
            Err(MergeError::AlreadyMerged)
        ));
    }

    #[tokio::test]
    async fn merge_maps_conflict_error() {
        let dirty_pr = pr_detail_json(42, "open", false, Some(false), "dirty", &sha("a"));
        let fake = FakeGh::merging(&[
            RecordedReply::err(
                1,
                r#"{"message":"Pull Request is not mergeable","status":"405"}"#,
                "gh: Pull Request is not mergeable (HTTP 405)\n",
            ),
            RecordedReply::ok(&dirty_pr),
        ]);

        assert!(matches!(
            fake.forge
                .merge(&repo(), 42, &commit("a"), MergeMethod::Rebase)
                .await,
            Err(MergeError::Conflict)
        ));

        let conflict_409 = FakeGh::merging(&[
            RecordedReply::err(
                1,
                r#"{"message":"Merge conflict","status":"409"}"#,
                "gh: Merge conflict (HTTP 409)\n",
            ),
            RecordedReply::ok(&dirty_pr),
        ]);

        assert!(matches!(
            conflict_409
                .forge
                .merge(&repo(), 42, &commit("a"), MergeMethod::Rebase)
                .await,
            Err(MergeError::Conflict)
        ));
    }

    #[tokio::test]
    async fn merge_maps_method_not_allowed_error() {
        let merge_commits_disabled = FakeGh::merging(&[RecordedReply::err(
            1,
            r#"{"message":"Merge commits are not allowed on this repository.","status":"405"}"#,
            "gh: Merge commits are not allowed on this repository. (HTTP 405)\n",
        )]);
        assert!(matches!(
            merge_commits_disabled
                .forge
                .merge(&repo(), 42, &commit("a"), MergeMethod::Rebase)
                .await,
            Err(MergeError::MethodNotAllowed)
        ));

        let blocked_pr = pr_detail_json(42, "open", false, Some(true), "blocked", &sha("a"));
        let blocked = FakeGh::merging(&[
            RecordedReply::err(
                1,
                r#"{"message":"Pull Request is not mergeable","status":"405"}"#,
                "gh: Pull Request is not mergeable (HTTP 405)\n",
            ),
            RecordedReply::ok(&blocked_pr),
        ]);
        assert!(matches!(
            blocked
                .forge
                .merge(&repo(), 42, &commit("a"), MergeMethod::Rebase)
                .await,
            Err(MergeError::MethodNotAllowed)
        ));

        let closed_unmerged_pr =
            pr_detail_json(42, "closed", false, Some(false), "unknown", &sha("a"));
        let closed = FakeGh::merging(&[
            RecordedReply::err(
                1,
                r#"{"message":"Pull Request is not mergeable","status":"405"}"#,
                "gh: Pull Request is not mergeable (HTTP 405)\n",
            ),
            RecordedReply::ok(&closed_unmerged_pr),
        ]);
        assert!(matches!(
            closed
                .forge
                .merge(&repo(), 42, &commit("a"), MergeMethod::Rebase)
                .await,
            Err(MergeError::MethodNotAllowed)
        ));

        let required_checks = FakeGh::merging(&[RecordedReply::err(
            1,
            r#"{"message":"Required status check \"ci\" is expected.","status":"405"}"#,
            "gh: Required status check \"ci\" is expected. (HTTP 405)\n",
        )]);
        assert!(matches!(
            required_checks
                .forge
                .merge(&repo(), 42, &commit("a"), MergeMethod::Rebase)
                .await,
            Err(MergeError::MethodNotAllowed)
        ));

        let merge_queue = FakeGh::merging(&[RecordedReply::err(
            1,
            r#"{"message":"Pull request must be merged via merge queue","status":"422"}"#,
            "gh: Pull request must be merged via merge queue (HTTP 422)\n",
        )]);
        assert!(matches!(
            merge_queue
                .forge
                .merge(&repo(), 42, &commit("a"), MergeMethod::Rebase)
                .await,
            Err(MergeError::MethodNotAllowed)
        ));
    }

    #[tokio::test]
    async fn merge_maps_unreachable_and_unavailable_errors() {
        let network_error = FakeGh::merging(&[RecordedReply::err(
            1,
            "",
            "Put \"https://api.github.com/repos/plumage-dev/plumage/pulls/42/merge\": dial tcp: lookup api.github.com: no such host\n",
        )]);
        assert!(matches!(
            network_error
                .forge
                .merge(&repo(), 42, &commit("a"), MergeMethod::Rebase)
                .await,
            Err(MergeError::ForgeUnreachable(_))
        ));

        let too_many_requests = FakeGh::merging(&[RecordedReply::err(
            1,
            r#"{"message":"You have exceeded a secondary rate limit.","status":"429"}"#,
            "gh: You have exceeded a secondary rate limit. (HTTP 429)\n",
        )]);
        assert!(matches!(
            too_many_requests
                .forge
                .merge(&repo(), 42, &commit("a"), MergeMethod::Rebase)
                .await,
            Err(MergeError::OutOfAllowance(_))
        ));

        let timed_out = FakeGh::sleeping();
        assert!(matches!(
            timed_out
                .forge
                .merge(&repo(), 42, &commit("a"), MergeMethod::Rebase)
                .await,
            Err(MergeError::ForgeUnreachable(_))
        ));

        let not_confirmed = FakeGh::merging(&[RecordedReply::ok(
            r#"{"sha":"","merged":false,"message":"Not merged"}"#,
        )]);
        assert!(matches!(
            not_confirmed
                .forge
                .merge(&repo(), 42, &commit("a"), MergeMethod::Rebase)
                .await,
            Err(MergeError::Unavailable(_))
        ));

        let not_found = FakeGh::merging(&[RecordedReply::err(
            1,
            r#"{"message":"Not Found","status":"404"}"#,
            "gh: Not Found (HTTP 404)\n",
        )]);
        assert!(matches!(
            not_found
                .forge
                .merge(&repo(), 42, &commit("a"), MergeMethod::Rebase)
                .await,
            Err(MergeError::Unavailable(_))
        ));

        let unauthenticated = FakeGh::merging(&[RecordedReply::err(
            4,
            "",
            "To get started with GitHub CLI, please run:  gh auth login\n",
        )]);
        assert!(matches!(
            unauthenticated
                .forge
                .merge(&repo(), 42, &commit("a"), MergeMethod::Rebase)
                .await,
            Err(MergeError::Unavailable(_))
        ));

        let missing_gh = GithubForge::with_program("/nowhere/gh");
        assert!(matches!(
            missing_gh
                .merge(&repo(), 42, &commit("a"), MergeMethod::Rebase)
                .await,
            Err(MergeError::Unavailable(_))
        ));
    }

    #[tokio::test]
    async fn a_branch_that_is_behind_is_updated_and_not_merged() {
        let behind = pr_detail_json(42, "open", false, Some(true), "behind", &sha("a"));
        let fake = FakeGh::replaying(&[RecordedReply::ok(&behind), RecordedReply::ok("{}")]);

        let error = fake
            .forge
            .merge(&repo(), 42, &commit("a"), MergeMethod::Rebase)
            .await
            .unwrap_err();

        assert!(matches!(error, MergeError::Behind));
        assert_eq!(
            fake.calls()[1],
            vec![
                "api",
                "--hostname",
                "github.com",
                "-X",
                "PUT",
                "repos/plumage-dev/plumage/pulls/42/update-branch",
                "-f",
                &format!("expected_head_sha={}", sha("a")),
            ]
        );
        assert_eq!(fake.calls().len(), 2);
    }

    #[tokio::test]
    async fn only_a_clean_pull_request_is_merged() {
        let computing = pr_detail_json(42, "open", false, None, "unknown", &sha("a"));
        let fake = FakeGh::replaying(&[RecordedReply::ok(&computing)]);
        assert!(matches!(
            fake.forge
                .merge(&repo(), 42, &commit("a"), MergeMethod::Rebase)
                .await,
            Err(MergeError::Computing)
        ));
        assert_eq!(fake.calls().len(), 1);

        let unstable = pr_detail_json(42, "open", false, Some(true), "unstable", &sha("a"));
        let fake = FakeGh::replaying(&[RecordedReply::ok(&unstable)]);
        assert!(matches!(
            fake.forge
                .merge(&repo(), 42, &commit("a"), MergeMethod::Rebase)
                .await,
            Err(MergeError::NotClean { state }) if state == "unstable"
        ));
        assert_eq!(fake.calls().len(), 1);

        let dirty = pr_detail_json(42, "open", false, Some(false), "dirty", &sha("a"));
        let fake = FakeGh::replaying(&[RecordedReply::ok(&dirty)]);
        assert!(matches!(
            fake.forge
                .merge(&repo(), 42, &commit("a"), MergeMethod::Rebase)
                .await,
            Err(MergeError::Conflict)
        ));

        let moved = pr_detail_json(42, "open", false, Some(true), "behind", &sha("b"));
        let fake = FakeGh::replaying(&[RecordedReply::ok(&moved)]);
        assert!(matches!(
            fake.forge
                .merge(&repo(), 42, &commit("a"), MergeMethod::Rebase)
                .await,
            Err(MergeError::HeadMoved { now_at }) if now_at == commit("b")
        ));
        assert_eq!(fake.calls().len(), 1);
    }

    #[derive(Default)]
    struct GhStage {
        kept: Vec<TempDir>,
    }

    impl Stage for GhStage {
        type Forge = GithubForge;

        fn remote(&self) -> &'static str {
            "https://github.com/acme/widgets.git"
        }

        fn forge(&mut self, scene: Scene) -> GithubForge {
            let ok = RecordedReply::ok;
            let pull = |state: &str, merged: &str| {
                ok(&format!(
                    r#"[{{"number":{NUMBER},"state":"{state}","merged_at":{merged},"merge_commit_sha":"{MOVED}","head":{{"ref":"{BRANCH}","sha":"{HEAD}"}}}}]"#
                ))
            };
            let detail =
                |state: &str| ok(&pr_detail_json(NUMBER, "open", false, None, state, HEAD));
            let run = |status: &str, conclusion: &str| {
                vec![
                    ok(&format!(
                        r#"{{"check_runs":[{{"id":1,"name":"ci","status":"{status}","conclusion":{conclusion}}}]}}"#
                    )),
                    ok(r#"{"state":"pending","total_count":0}"#),
                ]
            };
            let count = |found: u64| ok(&format!(r#"{{"total_count":{found}}}"#));
            let quiet = || {
                vec![
                    ok(r#"{"check_runs":[]}"#),
                    ok(r#"{"state":"pending","total_count":0}"#),
                ]
            };
            let replies = match scene {
                Scene::Pull(PullState::Open) => vec![pull("open", "null")],
                Scene::Pull(PullState::Merged) => {
                    vec![pull("closed", "\"2026-12-19T22:00:00Z\"")]
                }
                Scene::Pull(PullState::Closed) => vec![pull("closed", "null")],
                Scene::Pull(PullState::Missing) => vec![ok("[]")],
                Scene::Looked(state) => vec![ok(&looked_json(&[match state {
                    PullState::Open => "OPEN",
                    PullState::Merged => "MERGED",
                    PullState::Closed => "CLOSED",
                    PullState::Missing => "",
                }]))],
                Scene::NotPushed => vec![
                    ok("[]"),
                    ok(r#"{"default_branch":"main"}"#),
                    RecordedReply::err(
                        1,
                        r#"{"message":"Validation Failed","errors":[{"field":"head","code":"invalid"}],"status":"422"}"#,
                        "gh: Validation Failed (HTTP 422)\n",
                    ),
                ],
                Scene::Checks(CiState::Absent) => {
                    let mut replies = quiet();
                    replies.extend([count(0), count(0), count(0)]);
                    replies
                }
                Scene::Checks(CiState::Unreported) => {
                    let mut replies = quiet();
                    replies.push(count(1));
                    replies
                }
                Scene::Checks(CiState::Pending) => unrequired_at(2, run("in_progress", "null")),
                Scene::Checks(CiState::Passed) => run("completed", "\"success\""),
                Scene::Checks(CiState::Failed) => unrequired_at(2, run("completed", "\"failure\"")),
                Scene::UnknownCommit => vec![RecordedReply::err(
                    1,
                    r#"{"message":"No commit found for SHA","status":"422"}"#,
                    "gh: No commit found for SHA (HTTP 422)\n",
                )],
                Scene::Mergeable => vec![
                    detail("clean"),
                    ok(&format!(r#"{{"sha":"{MOVED}","merged":true}}"#)),
                ],
                Scene::AlreadyMerged => {
                    vec![ok(&pr_detail_json(
                        NUMBER, "closed", true, None, "unknown", HEAD,
                    ))]
                }
                Scene::HeadMoved => vec![ok(&pr_detail_json(
                    NUMBER, "open", false, None, "clean", MOVED,
                ))],
                Scene::Conflicting => vec![detail("dirty")],
                Scene::Behind => vec![detail("behind"), ok("{}")],
                Scene::Computing => vec![detail("unknown")],
                Scene::Draft => vec![detail("draft")],
                Scene::RebaseRefused => vec![
                    detail("clean"),
                    RecordedReply::err(
                        1,
                        r#"{"message":"Rebase merges are not allowed on this repository.","status":"405"}"#,
                        "gh: Rebase merges are not allowed on this repository. (HTTP 405)\n",
                    ),
                ],
                Scene::Unreachable => vec![RecordedReply::err(
                    1,
                    "",
                    "error connecting to github.com\n",
                )],
            };
            let FakeGh { folder, forge } = FakeGh::replaying(&replies);
            self.kept.push(folder);
            forge
        }
    }

    #[tokio::test]
    async fn github_keeps_the_forge_contract() {
        forge_contract(&mut GhStage::default()).await.unwrap();
    }

    #[tokio::test]
    async fn github_is_on_its_own_host_and_those_gh_is_logged_in_to() {
        assert!(GithubForge::is_home("github.com"));
        assert!(!GithubForge::is_home("gitlab.com"));
        let named = FakeGh::replaying(&[RecordedReply::ok("someone\n")]);
        assert_eq!(
            named.forge.login_to("github.example.com").await,
            HostLogin::LoggedIn
        );
        assert_eq!(
            named.calls(),
            [["config", "get", "user", "--host", "github.example.com"]]
        );
        let by_token = FakeGh::replaying(&[
            RecordedReply::err(1, "", "could not find key"),
            RecordedReply::ok(""),
        ]);
        assert_eq!(
            by_token.forge.login_to("github.example.com").await,
            HostLogin::LoggedIn
        );
        for (said, expected) in [
            (
                "You are not logged into any accounts on git.example.com",
                HostLogin::NotLoggedIn,
            ),
            (
                "error connecting to git.example.com",
                HostLogin::Unreachable("error connecting to git.example.com".to_owned()),
            ),
            ("it broke", HostLogin::Failed("it broke".to_owned())),
        ] {
            let fake = FakeGh::replaying(&[
                RecordedReply::err(1, "", "could not find key"),
                RecordedReply::err(1, "", said),
            ]);
            assert_eq!(fake.forge.login_to("git.example.com").await, expected);
        }
        let missing = GithubForge::with_program("/nowhere/gh");
        assert_eq!(
            missing.login_to("git.example.com").await,
            HostLogin::NoProgram
        );
    }
}
