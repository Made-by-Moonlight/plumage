#[cfg(test)]
mod forge {
    use std::fs::{Permissions, read_to_string, set_permissions, write};
    use std::os::unix::fs::PermissionsExt;
    use std::time::Duration;

    use plumage_client_app::{
        CiState, FailedCheck, Forge, HostLogin, MergeError, MergeMethod, OpenPullRequestError,
        PullState, ReadCiError, RemoteAddress, RepoLookup, RepoSource, full_reason,
    };
    use plumage_client_gitlab::GitlabForge;
    use plumage_client_testing::forge_contract::{
        BRANCH, HEAD, MOVED, NUMBER, Scene, Stage, forge_contract,
    };
    use plumage_kernel::{BranchName, CommitId, RepoName};
    use tempfile::TempDir;

    const LANDED: &str = "cccccccccccccccccccccccccccccccccccccccc";
    const MERGED_RESULT: &str = "dddddddddddddddddddddddddddddddddddddddd";
    const PROJECT: &str = "projects/acme%2Ftools%2Fwidgets";

    struct Route {
        call: String,
        stdout: String,
        failed_with: Option<u16>,
    }

    fn on(call: &str, stdout: impl Into<String>) -> Route {
        let (method, path) = call.split_once(' ').unwrap();
        let endpoint = format!("{PROJECT}/{path}");
        Route {
            call: format!("{method} {}", endpoint.trim_end_matches('/')),
            stdout: stdout.into(),
            failed_with: None,
        }
    }

    fn fails(call: &str, status: u16, message: &str) -> Route {
        Route {
            failed_with: Some(status),
            ..on(call, format!(r#"{{"message":"{message}"}}"#))
        }
    }

    struct FakeGlab {
        folder: TempDir,
        forge: GitlabForge,
    }

    impl FakeGlab {
        fn running(script: &str) -> Self {
            let folder = tempfile::tempdir().unwrap();
            let program = folder.path().join("glab");
            let script = format!(
                "#!/bin/sh\nset -eu\ndir='{}'\n{script}",
                folder.path().display()
            );
            write(&program, script).unwrap();
            set_permissions(&program, Permissions::from_mode(0o755)).unwrap();
            let forge = GitlabForge::with_program(&program)
                .looking_at_rebases_every(Duration::from_millis(1));
            Self { folder, forge }
        }

        fn answering(routes: Vec<Route>) -> Self {
            let fake = Self::running(
                "{ printf '%s' \"$1\"; shift; for arg in \"$@\"; do printf '\\t%s' \"$arg\"; done; \
                 printf '\\n'; } >> \"$dir/calls\"\n\
                 key=$(printf '%s' \"$4 $5\" | tr '/ %' '___')\n\
                 seen=$(cat \"$dir/$key.seen\" 2>/dev/null || echo 0)\n\
                 [ -f \"$dir/$key.$seen.out\" ] || seen=$((seen - 1))\n\
                 echo $((seen + 1)) > \"$dir/$key.seen\"\n\
                 if [ ! -f \"$dir/$key.$seen.out\" ]; then\n\
                 echo \"unexpected call $4 $5\" >&2; exit 99; fi\n\
                 cat \"$dir/$key.$seen.out\"\n\
                 if [ -f \"$dir/$key.$seen.err\" ]; then\n\
                 cat \"$dir/$key.$seen.err\" >&2; exit 1; fi\n",
            );
            let root = fake.folder.path();
            let mut counts = std::collections::HashMap::new();
            for route in routes {
                let key = route.call.replace(['/', ' ', '%'], "_");
                let at = counts.entry(key.clone()).or_insert(0);
                write(root.join(format!("{key}.{at}.out")), &route.stdout).unwrap();
                if let Some(status) = route.failed_with {
                    write(
                        root.join(format!("{key}.{at}.err")),
                        format!("glab: {status} (HTTP {status})\n"),
                    )
                    .unwrap();
                }
                *at += 1;
            }
            fake
        }

        fn calls(&self) -> Vec<Vec<String>> {
            read_to_string(self.folder.path().join("calls"))
                .unwrap()
                .lines()
                .map(|line| line.split('\t').map(ToOwned::to_owned).collect())
                .collect()
        }

        fn fields_of(&self, method: &str, path: &str) -> Vec<Vec<String>> {
            let endpoint = format!("{PROJECT}/{path}");
            self.calls()
                .into_iter()
                .filter(|call| call[4] == method && call[5] == endpoint)
                .map(|call| {
                    call[6..]
                        .iter()
                        .filter(|arg| *arg != "-f")
                        .cloned()
                        .collect()
                })
                .collect()
        }
    }

    fn repo() -> RepoSource {
        RepoSource {
            name: RepoName::parse("widgets").unwrap(),
            remote: RemoteAddress::new("git@gitlab.example.com:acme/tools/widgets.git"),
            checks: Vec::new(),
        }
    }

    fn branch() -> BranchName {
        BranchName::parse(BRANCH).unwrap()
    }

    fn commit(raw: &str) -> CommitId {
        CommitId::parse(raw).unwrap()
    }

    fn request(state: &str, extra: &str) -> String {
        let more = if extra.is_empty() {
            String::new()
        } else {
            format!(",{extra}")
        };
        let sha = if extra.contains(r#""sha""#) {
            String::new()
        } else {
            format!(r#","sha":"{HEAD}""#)
        };
        format!(
            r#"{{"iid":{NUMBER},"state":"{state}","source_branch":"{BRANCH}","target_branch":"main","source_project_id":5,"target_project_id":5,"web_url":"https://gitlab.example.com/acme/tools/widgets/-/merge_requests/{NUMBER}"{sha}{more}}}"#
        )
    }

    fn standing(status: &str) -> String {
        request(
            "opened",
            &format!(r#""detailed_merge_status":"{status}","merge_error":null"#),
        )
    }

    fn project(settings: &str) -> String {
        let more = if settings.is_empty() {
            String::new()
        } else {
            format!(",{settings}")
        };
        format!(r#"{{"default_branch":"main"{more}}}"#)
    }

    fn list(items: &[String]) -> String {
        format!("[{}]", items.join(","))
    }

    fn at(sha: &str) -> String {
        format!(r#"{{"commit":{{"id":"{sha}"}}}}"#)
    }

    fn pipeline(id: u64, git_ref: &str, sha: &str, status: &str) -> String {
        format!(
            r#"{{"id":{id},"project_id":5,"ref":"{git_ref}","sha":"{sha}","status":"{status}","web_url":"https://gitlab.example.com/p/{id}"}}"#
        )
    }

    const LISTED: &str = "GET merge_requests";
    const ONE: &str = "GET merge_requests/1";
    const MERGE: &str = "PUT merge_requests/1/merge";
    const REBASE: &str = "PUT merge_requests/1/rebase";
    const OWN_BRANCH: &str = "GET repository/branches/plumage%2Ftoken-rotation";

    fn of_commit(path: &str) -> String {
        format!("GET repository/commits/{HEAD}{path}")
    }

    fn with_pipelines(pipelines: &[String]) -> Vec<Route> {
        vec![
            on("GET pipelines", list(pipelines)),
            on(&of_commit("/merge_requests"), "[]"),
        ]
    }

    fn without_pipelines(settings: &str) -> Vec<Route> {
        let mut routes = with_pipelines(&[]);
        routes.push(on("GET ", project(settings)));
        routes
    }

    fn merging(status: &str, settings: &str, landed: &str) -> Vec<Route> {
        vec![
            on(ONE, standing(status)),
            on("GET ", project(settings)),
            on(MERGE, request("merged", landed)),
        ]
    }

    async fn merge(fake: &FakeGlab, method: MergeMethod) -> Result<CommitId, MergeError> {
        fake.forge
            .merge(&repo(), NUMBER, &commit(HEAD), method)
            .await
    }

    #[derive(Default)]
    struct GlabStage {
        kept: Vec<TempDir>,
    }

    impl Stage for GlabStage {
        type Forge = GitlabForge;

        fn remote(&self) -> &'static str {
            "git@gitlab.example.com:acme/tools/widgets.git"
        }

        fn forge(&mut self, scene: Scene) -> GitlabForge {
            let made = format!(r#""merge_commit_sha":"{LANDED}""#);
            let routes = match scene {
                Scene::Pull(PullState::Open) | Scene::Looked(PullState::Open) => vec![
                    on(LISTED, list(&[request("opened", r#""title":"feat: x""#)])),
                    on(OWN_BRANCH, at(HEAD)),
                ],
                Scene::Pull(PullState::Merged) | Scene::Looked(PullState::Merged) => {
                    vec![on(LISTED, list(&[request("merged", &made)]))]
                }
                Scene::Pull(PullState::Closed) | Scene::Looked(PullState::Closed) => {
                    vec![on(LISTED, list(&[request("closed", "")]))]
                }
                Scene::Pull(PullState::Missing) | Scene::Looked(PullState::Missing) => {
                    vec![on(LISTED, "[]")]
                }
                Scene::NotPushed => vec![
                    on(LISTED, "[]"),
                    on("GET ", project("")),
                    fails(OWN_BRANCH, 404, "404 Branch Not Found"),
                ],
                Scene::Checks(CiState::Absent) => {
                    let mut routes = without_pipelines("");
                    routes.push(fails(
                        "GET repository/files/.gitlab-ci.yml",
                        404,
                        "404 File Not Found",
                    ));
                    routes.push(fails("GET pipelines/latest", 403, "403 Forbidden"));
                    routes
                }
                Scene::Checks(CiState::Unreported) => {
                    let mut routes = without_pipelines("");
                    routes.push(on("GET repository/files/.gitlab-ci.yml", "{}"));
                    routes
                }
                Scene::Checks(CiState::Pending) => {
                    with_pipelines(&[pipeline(1, BRANCH, HEAD, "running")])
                }
                Scene::Checks(CiState::Passed) => {
                    with_pipelines(&[pipeline(1, BRANCH, HEAD, "success")])
                }
                Scene::Checks(CiState::Failed) => {
                    let mut routes = with_pipelines(&[pipeline(1, BRANCH, HEAD, "failed")]);
                    routes.push(on("GET pipelines/1/jobs", r#"[{"id":1,"name":"unit"}]"#));
                    routes
                }
                Scene::UnknownCommit => vec![
                    on("GET pipelines", "[]"),
                    fails(&of_commit("/merge_requests"), 404, "404 Commit Not Found"),
                ],
                Scene::Mergeable => merging("mergeable", "", &made),
                Scene::AlreadyMerged => vec![on(ONE, request("merged", &made))],
                Scene::HeadMoved => vec![on(
                    ONE,
                    request(
                        "opened",
                        &format!(r#""sha":"{MOVED}","detailed_merge_status":"mergeable""#),
                    ),
                )],
                Scene::Conflicting => vec![on(ONE, standing("conflict"))],
                Scene::Behind => vec![
                    on(ONE, standing("need_rebase")),
                    on(REBASE, r#"{"rebase_in_progress":true}"#),
                    on(ONE, request("opened", &format!(r#""sha":"{MOVED}""#))),
                ],
                Scene::Computing => vec![on(ONE, standing("checking"))],
                Scene::Draft => vec![on(ONE, standing("draft_status"))],
                Scene::RebaseRefused => merging("mergeable", r#""squash_option":"always""#, &made),
                Scene::Unreachable => {
                    let fake = FakeGlab::running(
                        "printf 'ERROR\\n\\n Get \"https://x\": dial tcp: lookup x: no such\\n \
                         host.\\n' >&2; exit 1\n",
                    );
                    self.kept.push(fake.folder);
                    return fake.forge;
                }
            };
            let fake = FakeGlab::answering(routes);
            self.kept.push(fake.folder);
            fake.forge
        }
    }

    #[tokio::test]
    async fn gitlab_keeps_the_forge_contract() {
        forge_contract(&mut GlabStage::default()).await.unwrap();
    }

    #[tokio::test]
    async fn a_merge_request_is_opened_against_the_default_branch_through_glab_on_its_host() {
        let fake = FakeGlab::answering(vec![
            on(LISTED, "[]"),
            on("GET ", project("").replace("main", "trunk")),
            on(OWN_BRANCH, at(HEAD)),
            on("POST merge_requests", request("opened", r#""sha":null"#)),
        ]);

        let opened = fake
            .forge
            .find_or_open(&repo(), &branch(), "feat: Rotate tokens")
            .await
            .unwrap();

        assert_eq!(opened.name, "merge request !1");
        assert_eq!(opened.head, commit(HEAD));
        assert_eq!(
            opened.url,
            "https://gitlab.example.com/acme/tools/widgets/-/merge_requests/1"
        );
        assert!(!opened.merged);
        let calls = fake.calls();
        assert_eq!(
            calls[0],
            [
                "api",
                "--hostname",
                "gitlab.example.com",
                "-X",
                "GET",
                "projects/acme%2Ftools%2Fwidgets/merge_requests",
                "-f",
                "source_branch=plumage/token-rotation",
                "-f",
                "state=all",
                "-f",
                "per_page=100"
            ]
        );
        assert_eq!(
            fake.fields_of("POST", "merge_requests"),
            [[
                "source_branch=plumage/token-rotation",
                "target_branch=trunk",
                "title=feat: Rotate tokens"
            ]]
        );
    }

    #[tokio::test]
    async fn a_merge_request_opened_meanwhile_is_found_instead_of_failing() {
        let fake = FakeGlab::answering(vec![
            on(LISTED, "[]"),
            on("GET ", project("")),
            on(OWN_BRANCH, at(HEAD)),
            fails(
                "POST merge_requests",
                409,
                "Another open merge request exists",
            ),
            on(LISTED, list(&[request("opened", "")])),
        ]);
        let found = fake
            .forge
            .find_or_open(&repo(), &branch(), "x")
            .await
            .unwrap();
        assert_eq!(found.number, NUMBER);
    }

    #[tokio::test]
    async fn the_head_of_an_open_merge_request_is_where_its_branch_is_now() {
        let fake = FakeGlab::answering(vec![
            on(LISTED, list(&[request("opened", "")])),
            on(OWN_BRANCH, at(MOVED)),
        ]);
        let found = fake
            .forge
            .find_or_open(&repo(), &branch(), "x")
            .await
            .unwrap();
        assert_eq!(found.head, commit(MOVED));
    }

    #[tokio::test]
    async fn a_plain_title_becomes_semantic_and_a_draft_stays_a_draft() {
        for (is, draft, wanted, becomes) in [
            ("Rotate", false, "feat: Rotate", Some("title=feat: Rotate")),
            (
                "Draft: Rotate",
                true,
                "feat: Rotate",
                Some("title=Draft: feat: Rotate"),
            ),
            ("Draft: fix: Rotate", true, "feat: Rotate", None),
            ("fix: Rotate", false, "feat: Rotate", None),
            ("Rotate", false, "Rotate tokens", None),
        ] {
            let open = request("opened", &format!(r#""title":"{is}","draft":{draft}"#));
            let fake = FakeGlab::answering(vec![
                on(LISTED, list(&[open])),
                on(OWN_BRANCH, at(HEAD)),
                on("PUT merge_requests/1", "{}"),
            ]);
            fake.forge
                .find_or_open(&repo(), &branch(), wanted)
                .await
                .unwrap();
            let titled = fake.fields_of("PUT", "merge_requests/1");
            let expected: Vec<Vec<String>> = becomes
                .into_iter()
                .map(|title| vec![title.to_owned()])
                .collect();
            assert_eq!(titled, expected, "{is}");
        }
    }

    #[tokio::test]
    async fn a_merge_request_from_a_fork_is_not_the_branchs_own() {
        let fork =
            request("opened", "").replace(r#""source_project_id":5"#, r#""source_project_id":9"#);
        let fake = FakeGlab::answering(vec![on(LISTED, list(&[fork]))]);
        let lookup = RepoLookup {
            repo: repo(),
            branches: vec![branch()],
            open_ones: false,
        };
        let looks = fake.forge.look_at_pulls(&[lookup]).await.unwrap();
        assert_eq!(
            looks.looks[&(repo().name, branch())].state,
            PullState::Missing
        );
    }

    #[tokio::test]
    async fn closing_says_why_and_leaves_what_is_merged_and_the_branch() {
        let fake = FakeGlab::answering(vec![
            on(
                LISTED,
                list(&[
                    request("opened", ""),
                    request("merged", "").replace(r#""iid":1"#, r#""iid":2"#),
                ]),
            ),
            on("POST merge_requests/1/notes", "{}"),
            on("PUT merge_requests/1", "{}"),
        ]);
        fake.forge
            .close(&repo(), &branch(), "Replaced by x.")
            .await
            .unwrap();
        assert_eq!(
            fake.fields_of("POST", "merge_requests/1/notes"),
            [["body=Replaced by x."]]
        );
        assert_eq!(
            fake.fields_of("PUT", "merge_requests/1"),
            [["state_event=close"]]
        );
        assert_eq!(fake.calls().len(), 3);
    }

    #[tokio::test]
    async fn the_landed_commit_is_found_for_every_way_to_merge() {
        let squashed = format!(r#""merge_commit_sha":null,"squash_commit_sha":"{LANDED}""#);
        let both = format!(r#""merge_commit_sha":"{LANDED}","squash_commit_sha":"{MOVED}""#);
        let base = |sha: &str| on("GET repository/merge_base", format!(r#"{{"id":"{sha}"}}"#));
        for (name, merged, more, expected) in [
            ("a merge commit", both.as_str(), vec![], LANDED),
            ("a squash", squashed.as_str(), vec![], LANDED),
            ("a fast-forward", "", vec![base(HEAD)], HEAD),
            (
                "commits rebased as they landed",
                "",
                vec![base(MOVED), on("GET repository/branches/main", at(LANDED))],
                LANDED,
            ),
        ] {
            let mut routes = merging("mergeable", "", merged);
            routes.push(on(LISTED, list(&[request("merged", merged)])));
            routes.extend(more);
            let fake = FakeGlab::answering(routes);

            let landed = merge(&fake, MergeMethod::Rebase).await.unwrap();
            let found = fake
                .forge
                .find_or_open(&repo(), &branch(), "")
                .await
                .unwrap();

            assert_eq!(landed, commit(expected), "{name}");
            assert_eq!(found.merge_commit, Some(commit(expected)), "{name}");
        }
    }

    #[tokio::test]
    async fn merging_follows_the_projects_merge_method_and_squash_rule() {
        let landed = format!(r#""merge_commit_sha":"{LANDED}""#);
        for merge_method in ["merge", "rebase_merge", "ff"] {
            for (rule, rebase, squash) in [
                ("default_off", true, true),
                ("default_on", true, true),
                ("always", false, true),
                ("never", true, false),
            ] {
                for (method, allowed, field) in [
                    (MergeMethod::Rebase, rebase, "squash=false"),
                    (MergeMethod::Squash, squash, "squash=true"),
                ] {
                    let settings =
                        format!(r#""merge_method":"{merge_method}","squash_option":"{rule}""#);
                    let fake = FakeGlab::answering(merging("mergeable", &settings, &landed));
                    let end = merge(&fake, method).await;
                    let asked = fake.fields_of("PUT", "merge_requests/1/merge");
                    if allowed {
                        assert_eq!(end.unwrap(), commit(LANDED));
                        assert_eq!(asked, [[format!("sha={HEAD}"), field.to_owned()]]);
                    } else {
                        assert!(matches!(end, Err(MergeError::MethodNotAllowed)), "{end:?}");
                        assert!(asked.is_empty(), "{asked:?}");
                    }
                }
            }
        }
    }

    #[tokio::test]
    async fn what_holds_a_merge_is_said_so_a_person_can_act() {
        for (status, words) in [
            ("not_approved", "needs an approval"),
            ("requested_changes", "asked for changes"),
            ("discussions_not_resolved", "must be resolved"),
            ("draft_status", "mark it as ready"),
            ("ci_must_pass", "successful pipeline"),
            ("commits_status", "branch is gone"),
            ("not_open", "not open"),
            ("merge_request_blocked", "another merge request"),
            ("merge_time", "later time"),
            ("security_policy_violations", "security policy"),
            ("security_policy_pipeline_check", "security policy"),
            ("status_checks_must_pass", "status check"),
            ("locked_paths", "locked"),
            ("locked_lfs_files", "locked"),
            ("jira_association_missing", "Jira"),
            ("title_regex", "title"),
            ("something_new", "something_new"),
        ] {
            let fake = FakeGlab::answering(vec![on(ONE, standing(status))]);
            let end = merge(&fake, MergeMethod::Rebase).await;
            assert!(
                matches!(&end, Err(MergeError::NotClean { state }) if state.contains(words)),
                "{status}: {end:?}"
            );
            assert_eq!(fake.calls().len(), 1, "{status}");
        }
    }

    #[tokio::test]
    async fn what_gitlab_is_still_working_out_is_asked_again() {
        for status in [
            "unchecked",
            "checking",
            "preparing",
            "approvals_syncing",
            "ci_still_running",
        ] {
            let fake = FakeGlab::answering(vec![on(ONE, standing(status))]);
            let end = merge(&fake, MergeMethod::Rebase).await;
            assert!(matches!(end, Err(MergeError::Computing)), "{status}");
        }
        for busy in [
            request("locked", r#""detailed_merge_status":"mergeable""#),
            request(
                "opened",
                r#""sha":null,"detailed_merge_status":"mergeable""#,
            ),
            request(
                "opened",
                r#""rebase_in_progress":true,"detailed_merge_status":"mergeable""#,
            ),
        ] {
            let fake = FakeGlab::answering(vec![on(ONE, busy.clone())]);
            let end = merge(&fake, MergeMethod::Rebase).await;
            assert!(matches!(end, Err(MergeError::Computing)), "{busy}");
        }
    }

    #[tokio::test]
    async fn a_closed_merge_request_is_not_merged() {
        let fake = FakeGlab::answering(vec![on(ONE, request("closed", ""))]);
        let end = merge(&fake, MergeMethod::Rebase).await;
        assert!(
            matches!(&end, Err(MergeError::NotClean { state }) if state.contains("closed")),
            "{end:?}"
        );
    }

    #[tokio::test]
    async fn a_branch_that_is_behind_is_rebased_and_waited_for_but_not_merged() {
        let fake = FakeGlab::answering(vec![
            on(ONE, standing("need_rebase")),
            on(REBASE, r#"{"rebase_in_progress":true}"#),
            on(ONE, request("opened", r#""rebase_in_progress":true"#)),
            on(ONE, request("opened", &format!(r#""sha":"{MOVED}""#))),
        ]);
        let end = merge(&fake, MergeMethod::Rebase).await;
        assert!(matches!(end, Err(MergeError::Behind)), "{end:?}");
        assert_eq!(fake.fields_of("PUT", "merge_requests/1/rebase").len(), 1);
        assert_eq!(fake.calls().len(), 4);
    }

    #[tokio::test]
    async fn a_rebase_that_fails_says_why() {
        let failing = |error: &str| {
            FakeGlab::answering(vec![
                on(ONE, standing("need_rebase")),
                on(REBASE, r#"{"rebase_in_progress":true}"#),
                on(
                    ONE,
                    request("opened", &format!(r#""merge_error":"{error}""#)),
                ),
            ])
        };
        let conflicts = failing("Rebase failed. Please rebase locally");
        let end = merge(&conflicts, MergeMethod::Rebase).await;
        assert!(matches!(end, Err(MergeError::Conflict)), "{end:?}");

        let hook = failing("The hook said no");
        let end = merge(&hook, MergeMethod::Rebase).await;
        assert!(
            matches!(&end, Err(MergeError::NotClean { state }) if state.contains("The hook said no")),
            "{end:?}"
        );

        let refused = FakeGlab::answering(vec![
            on(ONE, standing("need_rebase")),
            fails(REBASE, 403, "Cannot push to source branch"),
        ]);
        let end = merge(&refused, MergeMethod::Rebase).await;
        assert!(
            matches!(&end, Err(MergeError::NotClean { state }) if state.contains("Cannot push")),
            "{end:?}"
        );
    }

    #[tokio::test]
    async fn a_merge_that_gitlab_refuses_is_explained() {
        let refused = |status: u16, then: String| {
            FakeGlab::answering(vec![
                on(ONE, standing("mergeable")),
                on("GET ", project("")),
                fails(MERGE, status, "Branch cannot be merged"),
                on(ONE, then),
            ])
        };
        let moved = request("opened", &format!(r#""sha":"{MOVED}""#));

        let end = merge(&refused(409, moved), MergeMethod::Rebase).await;
        assert!(
            matches!(&end, Err(MergeError::HeadMoved { now_at }) if now_at.as_str() == MOVED),
            "{end:?}"
        );
        let end = merge(&refused(409, standing("mergeable")), MergeMethod::Rebase).await;
        assert!(matches!(end, Err(MergeError::Computing)), "{end:?}");
        let end = merge(&refused(405, standing("mergeable")), MergeMethod::Rebase).await;
        assert!(matches!(end, Err(MergeError::MethodNotAllowed)), "{end:?}");
        let end = merge(&refused(405, standing("not_approved")), MergeMethod::Rebase).await;
        assert!(matches!(end, Err(MergeError::NotClean { .. })), "{end:?}");
        let end = merge(&refused(422, standing("mergeable")), MergeMethod::Rebase).await;
        assert!(
            matches!(&end, Err(MergeError::NotClean { state })
                if state.contains("Branch cannot be merged")),
            "{end:?}"
        );
        let end = merge(&refused(401, standing("mergeable")), MergeMethod::Rebase).await;
        assert!(
            matches!(&end, Err(MergeError::NotClean { state })
                if state.contains("may not merge into main")),
            "{end:?}"
        );

        let unmerged = FakeGlab::answering(vec![
            on(ONE, standing("mergeable")),
            on("GET ", project("")),
            on(MERGE, request("opened", r#""merge_error":"out of disk""#)),
        ]);
        let end = merge(&unmerged, MergeMethod::Rebase).await.unwrap_err();
        assert!(full_reason(&end).contains("out of disk"), "{end:?}");
    }

    async fn ci(routes: Vec<Route>) -> Result<CiState, ReadCiError> {
        FakeGlab::answering(routes)
            .forge
            .ci_at(&repo(), &commit(HEAD))
            .await
    }

    #[tokio::test]
    async fn every_pipeline_state_counts_as_what_it_means() {
        for (status, expected) in [
            ("created", CiState::Pending),
            ("waiting_for_resource", CiState::Pending),
            ("preparing", CiState::Pending),
            ("waiting_for_callback", CiState::Pending),
            ("pending", CiState::Pending),
            ("running", CiState::Pending),
            ("canceling", CiState::Pending),
            ("scheduled", CiState::Pending),
            ("something_new", CiState::Pending),
            ("success", CiState::Passed),
            ("skipped", CiState::Passed),
            ("failed", CiState::Failed),
            ("canceled", CiState::Failed),
        ] {
            let mut routes = with_pipelines(&[pipeline(1, BRANCH, HEAD, status)]);
            routes.push(on("GET pipelines/1/jobs", r#"[{"id":1,"name":"unit"}]"#));
            let found = ci(routes).await;
            assert_eq!(found.unwrap(), expected, "{status}");
        }
    }

    #[tokio::test]
    async fn the_newest_pipeline_of_each_ref_counts() {
        let found = ci(with_pipelines(&[
            pipeline(1, BRANCH, HEAD, "failed"),
            pipeline(2, BRANCH, HEAD, "success"),
        ]))
        .await;
        assert_eq!(found.unwrap(), CiState::Passed);
        let mut routes = with_pipelines(&[
            pipeline(2, BRANCH, HEAD, "success"),
            pipeline(1, "refs/merge-requests/1/head", HEAD, "failed"),
        ]);
        routes.push(on("GET pipelines/1/jobs", r#"[{"id":1,"name":"unit"}]"#));
        let found = ci(routes).await;
        assert_eq!(found.unwrap(), CiState::Failed);
    }

    #[tokio::test]
    async fn a_failed_pipeline_whose_failed_jobs_may_fail_passes() {
        let allowed = |jobs: &str, bridges: &str| {
            let mut routes = with_pipelines(&[pipeline(1, BRANCH, HEAD, "failed")]);
            routes.extend([
                on("GET pipelines/1/jobs", jobs),
                on("GET pipelines/1/bridges", bridges),
            ]);
            routes
        };
        let flaky = r#"[{"id":1,"name":"flaky","allow_failure":true}]"#;
        assert_eq!(ci(allowed(flaky, "[]")).await.unwrap(), CiState::Passed);
        let also_required =
            r#"[{"id":1,"name":"flaky","allow_failure":true},{"id":2,"name":"unit"}]"#;
        assert_eq!(
            ci(allowed(also_required, "[]")).await.unwrap(),
            CiState::Failed
        );
        let other_project = r#"[{"id":3,"name":"other project"}]"#;
        assert_eq!(
            ci(allowed(flaky, other_project)).await.unwrap(),
            CiState::Failed
        );
        assert_eq!(ci(allowed("[]", "[]")).await.unwrap(), CiState::Failed);
    }

    #[tokio::test]
    async fn manual_jobs_hold_a_commit_only_while_other_jobs_wait_behind_them() {
        let blocked = |waiting: &str| {
            let mut routes = with_pipelines(&[pipeline(3, BRANCH, HEAD, "manual")]);
            routes.push(on("GET pipelines/3/jobs", waiting));
            routes
        };
        assert_eq!(ci(blocked("[]")).await.unwrap(), CiState::Passed);
        let held = ci(blocked(r#"[{"id":9,"name":"test"}]"#))
            .await
            .unwrap_err();
        assert!(matches!(held, ReadCiError::Unavailable(_)));
        let reason = full_reason(&held);
        assert!(reason.contains("once a person starts"), "{reason}");
        assert!(
            reason.contains("https://gitlab.example.com/p/3"),
            "{reason}"
        );
    }

    #[tokio::test]
    async fn a_pipeline_on_the_merged_result_counts_only_for_the_commit_it_merges() {
        let staged = |git_ref: &str, second_parent: &str| {
            vec![
                on("GET pipelines", "[]"),
                on(
                    &of_commit("/merge_requests"),
                    list(&[request("opened", "")]),
                ),
                on(
                    "GET merge_requests/1/pipelines",
                    list(&[pipeline(4, git_ref, MERGED_RESULT, "failed")]),
                ),
                on(
                    &format!("GET repository/commits/{MERGED_RESULT}"),
                    format!(
                        r#"{{"id":"{MERGED_RESULT}","parent_ids":["{LANDED}","{second_parent}"]}}"#
                    ),
                ),
                on("GET ", project("")),
                on("GET repository/files/.gitlab-ci.yml", "{}"),
                on("GET pipelines/4/jobs", r#"[{"id":1,"name":"unit"}]"#),
            ]
        };
        for git_ref in ["refs/merge-requests/1/merge", "refs/merge-requests/1/train"] {
            let own = ci(staged(git_ref, HEAD)).await.unwrap();
            assert_eq!(own, CiState::Failed, "{git_ref}");
            let stale = ci(staged(git_ref, MOVED)).await.unwrap();
            assert_eq!(stale, CiState::Unreported, "{git_ref}");
        }
    }

    #[tokio::test]
    async fn a_project_without_pipelines_is_not_waited_for() {
        let mut disabled = without_pipelines(r#""builds_access_level":"disabled""#);
        disabled[0] = fails("GET pipelines", 403, "403 Forbidden");
        assert_eq!(ci(disabled).await.unwrap(), CiState::Absent);

        let elsewhere = without_pipelines(r#""ci_config_path":"ci.yml@acme/shared""#);
        assert_eq!(ci(elsewhere).await.unwrap(), CiState::Unreported);

        let mut moved = without_pipelines(r#""ci_config_path":"ci/main.yml""#);
        moved.push(on("GET repository/files/ci%2Fmain.yml", "{}"));
        assert_eq!(ci(moved).await.unwrap(), CiState::Unreported);

        let mut by_other_means = without_pipelines("");
        by_other_means.push(fails(
            "GET repository/files/.gitlab-ci.yml",
            404,
            "404 File Not Found",
        ));
        by_other_means.push(on("GET pipelines/latest", "{}"));
        assert_eq!(ci(by_other_means).await.unwrap(), CiState::Unreported);
    }

    #[tokio::test]
    async fn failures_name_their_jobs_with_the_end_of_the_log_child_pipelines_included() {
        let mut routes = with_pipelines(&[pipeline(7, BRANCH, HEAD, "failed")]);
        routes.extend([
            on(
                "GET pipelines/7/jobs",
                r#"[{"id":70,"name":"unit"},{"id":71,"name":"flaky","allow_failure":true}]"#,
            ),
            on("GET jobs/70/trace", "first\nerror: \u{1b}[31mno\u{1b}[0m\n"),
            on(
                "GET pipelines/7/bridges",
                format!(
                    r#"[{{"id":72,"name":"child","downstream_pipeline":{}}},{{"id":73,"name":"other project"}}]"#,
                    pipeline(8, BRANCH, HEAD, "failed")
                ),
            ),
            on("GET pipelines/8/jobs", r#"[{"id":80,"name":"lint"}]"#),
            fails("GET jobs/80/trace", 404, "404 Not Found"),
            on("GET pipelines/8/bridges", "[]"),
        ]);
        let fake = FakeGlab::answering(routes);

        let failures = fake
            .forge
            .failures_at(&repo(), &commit(HEAD))
            .await
            .unwrap();

        let shown: Vec<(&str, Vec<&str>)> = failures
            .iter()
            .map(|failure| {
                (
                    failure.job.as_str(),
                    failure
                        .first_error
                        .iter()
                        .chain(&failure.log_tail)
                        .map(String::as_str)
                        .collect(),
                )
            })
            .collect();
        assert_eq!(
            shown,
            [
                ("unit", vec!["first", "error: no"]),
                ("other project", vec![]),
                ("lint", vec![]),
            ]
        );
    }

    #[tokio::test]
    async fn an_error_followed_by_more_clean_up_than_fits_is_still_given() {
        let cleanup = ["clean up"; 100].join("\n");
        let trace = format!("compiling\nerror: tests failed\n{cleanup} last\n");
        let mut routes = with_pipelines(&[pipeline(7, BRANCH, HEAD, "failed")]);
        routes.extend([
            on("GET pipelines/7/jobs", r#"[{"id":70,"name":"unit"}]"#),
            on("GET jobs/70/trace", trace),
            on("GET pipelines/7/bridges", "[]"),
        ]);
        let fake = FakeGlab::answering(routes);

        let failures = fake
            .forge
            .failures_at(&repo(), &commit(HEAD))
            .await
            .unwrap();

        assert_eq!(
            failures[0].first_error,
            ["compiling", "error: tests failed"]
        );
        assert_eq!(
            failures[0].log_tail.last().map(String::as_str),
            Some("clean up last")
        );
    }

    #[tokio::test]
    async fn a_failure_without_jobs_is_the_configuration_or_an_outside_check() {
        async fn first(fake: FakeGlab) -> FailedCheck {
            let failures = fake.forge.failures_at(&repo(), &commit(HEAD)).await;
            failures.unwrap().remove(0)
        }

        let staged = |errors: &str, statuses: &str| {
            let mut routes = with_pipelines(&[pipeline(7, BRANCH, HEAD, "failed")]);
            routes.extend([
                on("GET pipelines/7/jobs", "[]"),
                on("GET pipelines/7/bridges", "[]"),
                on(
                    "GET pipelines/7",
                    format!(r#"{{"id":7,"status":"failed","yaml_errors":{errors}}}"#),
                ),
                on(&of_commit("/statuses"), statuses),
            ]);
            FakeGlab::answering(routes)
        };
        let wrong = first(staged(r#""jobs:test config is empty""#, "[]")).await;
        assert_eq!(wrong.job, "the pipeline's configuration");
        assert_eq!(wrong.log_tail, ["jobs:test config is empty"]);
        let outside = first(staged(
            "null",
            r#"[{"name":"scan","status":"failed","description":"2 holes"}]"#,
        ))
        .await;
        assert_eq!(outside.job, "scan");
        assert_eq!(outside.log_tail, ["2 holes"]);
        let unnamed = first(staged("null", "[]")).await;
        assert!(unnamed.job.contains("https://gitlab.example.com/p/7"));
    }

    #[tokio::test]
    async fn only_failed_pipelines_are_run_again() {
        for retry in [
            on("POST pipelines/7/retry", "{}"),
            fails("POST pipelines/7/retry", 409, "409 Conflict"),
            fails("POST pipelines/7/retry", 403, "403 Forbidden"),
        ] {
            let mut routes = with_pipelines(&[
                pipeline(7, BRANCH, HEAD, "failed"),
                pipeline(8, "refs/merge-requests/1/head", HEAD, "success"),
            ]);
            routes.push(retry);
            let fake = FakeGlab::answering(routes);
            fake.forge
                .rerun_failed(&repo(), &commit(HEAD))
                .await
                .unwrap();
            assert_eq!(fake.fields_of("POST", "pipelines/7/retry").len(), 1);
            assert_eq!(fake.calls().len(), 3);
        }
    }

    #[tokio::test]
    async fn faults_tell_a_silent_forge_from_a_missing_login_or_program() {
        async fn opened(forge: &GitlabForge) -> OpenPullRequestError {
            forge
                .find_or_open(&repo(), &branch(), "x")
                .await
                .unwrap_err()
        }
        for status in [429, 500, 502, 503] {
            let fake = FakeGlab::answering(vec![fails(LISTED, status, "no")]);
            let error = opened(&fake.forge).await;
            assert!(matches!(error, OpenPullRequestError::ForgeUnreachable(_)));
        }
        let slow = FakeGlab::running("sleep 5\n");
        let error = opened(&slow.forge.with_timeout(Duration::from_millis(80))).await;
        assert!(matches!(error, OpenPullRequestError::ForgeUnreachable(_)));

        for (forge, words) in [
            (
                FakeGlab::answering(vec![fails(LISTED, 401, "401 Unauthorized")]),
                "glab auth login --hostname gitlab.example.com",
            ),
            (
                FakeGlab::running("echo 'run glab auth login first' >&2; exit 1\n"),
                "glab auth login --hostname gitlab.example.com",
            ),
            (
                FakeGlab::answering(vec![fails(LISTED, 404, "404 Project Not Found")]),
                "404 Project Not Found",
            ),
            (
                FakeGlab::answering(vec![on(LISTED, "not json")]),
                "invalid JSON",
            ),
            (FakeGlab::running("exit 3\n"), "gave no reason"),
        ] {
            let error = opened(&forge.forge).await;
            assert!(matches!(error, OpenPullRequestError::Unavailable(_)));
            let reason = full_reason(&error);
            assert!(reason.contains(words), "{reason}");
        }
        let missing = opened(&GitlabForge::with_program("/nowhere/glab")).await;
        let reason = full_reason(&missing);
        assert!(
            reason.contains("/nowhere/glab is not installed"),
            "{reason}"
        );
        assert!(
            reason.contains("`plumage toolchain --path DIR`"),
            "{reason}"
        );
    }

    #[tokio::test]
    async fn a_host_is_a_gitlab_when_glab_is_logged_in_to_it() {
        assert!(GitlabForge::is_home("gitlab.com"));
        assert!(!GitlabForge::is_home("github.com"));
        let fake = FakeGlab::running(
            "case \"$*\" in\n\
             'config get user --host gitlab.example.com') echo someone;;\n\
             'auth status --hostname gitlab.example.org') ;;\n\
             config*) echo;;\n\
             *git.example.com) printf 'ERROR\\n\\n X git.example.com has not been\\n \
             authenticated with glab; run\\n' >&2; exit 1;;\n\
             *far.example.com) echo 'dial tcp: i/o timeout' >&2; exit 1;;\n\
             *) echo 'it broke' >&2; exit 1;;\nesac\n",
        );
        for (host, expected) in [
            ("gitlab.example.com", HostLogin::LoggedIn),
            ("gitlab.example.org", HostLogin::LoggedIn),
            ("git.example.com", HostLogin::NotLoggedIn),
            (
                "far.example.com",
                HostLogin::Unreachable("dial tcp: i/o timeout".to_owned()),
            ),
            ("odd.example.com", HostLogin::Failed("it broke".to_owned())),
        ] {
            assert_eq!(fake.forge.login_to(host).await, expected, "{host}");
        }
        let missing = GitlabForge::with_program("/nowhere/glab");
        assert_eq!(
            missing.login_to("gitlab.example.com").await,
            HostLogin::NoProgram
        );
    }
}
