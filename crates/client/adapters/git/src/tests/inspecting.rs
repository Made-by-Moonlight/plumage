use std::fs;

use plumage_client_app::{RepoProblem, Workspaces};

use super::bench::{Bench, git};

#[tokio::test]
async fn a_repo_that_can_be_read_and_written_has_nothing_missing() {
    let bench = Bench::new();
    let found = Workspaces::inspect(&bench.workspaces, &bench.repo(), None).await;
    assert!(matches!(found.as_deref(), Ok([])), "{found:?}");
}

#[tokio::test]
async fn a_remote_that_cannot_be_reached_is_said_not_accepted() {
    let bench = Bench::new();
    fs::rename(bench.remote(), bench.folder.path().join("away.git")).unwrap();
    let found = Workspaces::inspect(&bench.workspaces, &bench.repo(), None)
        .await
        .unwrap();
    assert!(
        matches!(found.as_slice(), [RepoProblem::CannotRead(_)]),
        "{found:?}"
    );
    assert!(found[0].line().starts_with("the remote cannot be read"));
}

#[tokio::test]
async fn a_remote_that_nothing_answers_is_said_to_have_no_connection() {
    let bench = Bench::new();
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let address = format!("http://127.0.0.1:{port}/x.git");
    let found = Workspaces::inspect(&bench.workspaces, &super::bench::repo_at(&address), None)
        .await
        .unwrap();
    assert!(
        matches!(found.as_slice(), [RepoProblem::NoConnection(_)]),
        "{found:?}"
    );
    assert!(found[0].line().starts_with("there is no connection"));
    assert!(!found[0].line().contains("log in"));
}

#[tokio::test]
async fn a_remote_whose_name_cannot_be_resolved_is_said_to_have_no_connection() {
    let bench = Bench::new();
    let address = "http://plumage-no-such-host.invalid/x.git";
    let found = Workspaces::inspect(&bench.workspaces, &super::bench::repo_at(address), None)
        .await
        .unwrap();
    assert!(
        matches!(found.as_slice(), [RepoProblem::NoConnection(_)]),
        "{found:?}"
    );
    assert!(found[0].line().starts_with("there is no connection"));
    assert!(!found[0].line().contains("log in"));
}

#[tokio::test]
async fn a_checkout_of_the_same_remote_that_is_ahead_says_by_how_many_commits() {
    let bench = Bench::new();
    let remote = bench.remote();
    let checkout = bench.folder.path().join("mine");
    git(
        bench.folder.path(),
        &["clone", "-q", remote.to_str().unwrap(), "mine"],
    );
    for name in ["one", "two"] {
        fs::write(checkout.join(name), name).unwrap();
        git(&checkout, &["add", name]);
        git(&checkout, &["commit", "-q", "-m", name]);
    }
    let deeper = checkout.join("sub");
    fs::create_dir(&deeper).unwrap();
    let found = Workspaces::inspect(&bench.workspaces, &bench.repo(), Some(&deeper))
        .await
        .unwrap();
    assert_eq!(
        found,
        [RepoProblem::CheckoutAhead {
            folder: checkout.clone(),
            commits: 2
        }]
    );
    git(&checkout, &["push", "-q", "origin", "HEAD"]);
    let level = Workspaces::inspect(&bench.workspaces, &bench.repo(), Some(&deeper))
        .await
        .unwrap();
    assert_eq!(level, []);
}

#[tokio::test]
async fn a_checkout_of_another_remote_is_left_alone() {
    let bench = Bench::new();
    let elsewhere = bench.folder.path().join("elsewhere");
    fs::create_dir(&elsewhere).unwrap();
    git(&elsewhere, &["init", "-q", "-b", "main"]);
    git(
        &elsewhere,
        &["remote", "add", "origin", "https://example.org/a/b.git"],
    );
    fs::write(elsewhere.join("x"), "x").unwrap();
    git(&elsewhere, &["add", "x"]);
    git(&elsewhere, &["commit", "-q", "-m", "x"]);
    let found = Workspaces::inspect(&bench.workspaces, &bench.repo(), Some(&elsewhere))
        .await
        .unwrap();
    assert_eq!(found, []);
}

#[tokio::test]
async fn looking_never_moves_the_remote_or_leaves_a_probe_branch_on_it() {
    let bench = Bench::new();
    let remote = bench.remote();
    let before = git(&remote, &["for-each-ref"]);
    Workspaces::inspect(&bench.workspaces, &bench.repo(), None)
        .await
        .unwrap();
    assert_eq!(git(&remote, &["for-each-ref"]), before);
    assert!(!before.contains("plumage-access-check"));
}

#[tokio::test]
async fn a_checkout_whose_default_branch_has_a_slash_in_its_name_is_compared() {
    let bench = Bench::new();
    let remote = bench.remote();
    let checkout = bench.folder.path().join("mine");
    git(
        bench.folder.path(),
        &["clone", "-q", remote.to_str().unwrap(), "mine"],
    );
    let default = git(&remote, &["symbolic-ref", "--short", "HEAD"]);
    git(&remote, &["branch", "-m", &default, "release/main"]);
    git(
        &remote,
        &["symbolic-ref", "HEAD", "refs/heads/release/main"],
    );
    git(&checkout, &["fetch", "-q", "origin"]);
    git(
        &checkout,
        &[
            "checkout",
            "-q",
            "-B",
            "release/main",
            "origin/release/main",
        ],
    );
    fs::write(checkout.join("one"), "one").unwrap();
    git(&checkout, &["add", "one"]);
    git(&checkout, &["commit", "-q", "-m", "one"]);
    let found = Workspaces::inspect(&bench.workspaces, &bench.repo(), Some(&checkout))
        .await
        .unwrap();
    assert_eq!(
        found,
        [RepoProblem::CheckoutAhead {
            folder: checkout,
            commits: 1
        }]
    );
}

#[tokio::test]
async fn looking_at_a_remote_that_is_refused_leaves_the_repo_already_kept_under_that_name() {
    let bench = Bench::new();
    Workspaces::prepare(&bench.workspaces, &bench.order("first"))
        .await
        .unwrap();
    let mirror = bench.mirror();
    let before = git(&mirror, &["for-each-ref"]);
    let other = bench.folder.path().join("other.git");
    git(
        bench.folder.path(),
        &[
            "init",
            "-q",
            "--bare",
            "-b",
            "main",
            other.to_str().unwrap(),
        ],
    );
    let elsewhere = bench.folder.path().join("elsewhere");
    git(
        bench.folder.path(),
        &["clone", "-q", other.to_str().unwrap(), "elsewhere"],
    );
    fs::write(elsewhere.join("x"), "x").unwrap();
    git(&elsewhere, &["add", "x"]);
    git(&elsewhere, &["commit", "-q", "-m", "x"]);
    git(&elsewhere, &["push", "-q", "origin", "HEAD:main"]);
    let mut moved = bench.repo();
    moved.remote = plumage_client_app::RemoteAddress::new(other.to_str().unwrap());
    Workspaces::inspect(&bench.workspaces, &moved, None)
        .await
        .unwrap();
    assert_eq!(git(&mirror, &["for-each-ref"]), before);
}

#[tokio::test]
async fn a_remote_that_can_be_read_but_not_written_is_said_and_left_as_it_was() {
    let bench = Bench::new();
    git(&bench.remote(), &["config", "http.receivepack", "false"]);
    let server = super::server::Server::start(super::server::Rules {
        root: bench.folder.path().to_owned(),
        ..super::server::Rules::default()
    });
    let before = git(&bench.remote(), &["for-each-ref"]);
    let found = Workspaces::inspect(
        &bench.workspaces,
        &super::bench::repo_at(&server.address()),
        None,
    )
    .await
    .unwrap();
    assert!(
        matches!(found.as_slice(), [RepoProblem::CannotWrite(_)]),
        "{found:?}"
    );
    assert_eq!(git(&bench.remote(), &["for-each-ref"]), before);
}
