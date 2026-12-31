use std::fs::{self, Permissions};
use std::net::TcpListener;
use std::os::unix::fs::PermissionsExt;
use std::time::{Duration, Instant};

use plumage_client_app::{
    CheckoutError, DeleteBranchError, Freshness, PrepareError, PublishError, ReadOrder, Reading,
    ReadingOrder, RemoteAddress, SaveError, Saved, Workspaces,
};
use plumage_client_testing::workspace_contract::Hands;

use super::bench::{Bench, LIMITS, git, identity, item, plume};
use crate::{GitWorkspaces, Limits};

fn refuse_everything(bench: &Bench) {
    let hook = bench.remote().join("hooks/pre-receive");
    fs::create_dir_all(hook.parent().unwrap()).unwrap();
    fs::write(&hook, "#!/bin/sh\necho 'branch is protected' >&2\nexit 1\n").unwrap();
    fs::set_permissions(&hook, Permissions::from_mode(0o755)).unwrap();
}

#[tokio::test]
async fn a_refusal_says_why() {
    let bench = Bench::new();
    let path = bench.prepare("first").await.path;
    bench.write(&path, "feature", "x");
    let commit = bench.commit(&path).unwrap();
    let publish = async || {
        Workspaces::publish(
            &bench.workspaces,
            &plume("tawny"),
            &bench.repo(),
            &item("first"),
        )
        .await
    };
    publish().await.unwrap();
    refuse_everything(&bench);
    let deleted =
        Workspaces::delete_branch(&bench.workspaces, &bench.repo(), &item("first"), &commit).await;
    assert!(
        matches!(&deleted, Err(DeleteBranchError::Refused(why)) if why.contains("protected")),
        "{deleted:?}"
    );
    bench.write(&path, "feature", "y");
    bench.commit(&path);
    let refused = publish().await;
    assert!(
        matches!(&refused, Err(PublishError::Refused(why)) if why.contains("protected")),
        "{refused:?}"
    );
}

#[tokio::test]
async fn a_lost_remote_changes_nothing() {
    let bench = Bench::new();
    let path = bench.prepare("first").await.path;
    bench.write(&path, "draft", "x");
    let away = bench.folder.path().join("away.git");
    fs::rename(bench.remote(), &away).unwrap();
    let lost = bench.try_prepare("second").await;
    let Err(PrepareError::RemoteUnreachable(why)) = &lost else {
        panic!("{lost:?}");
    };
    assert!(!why.contains(bench.remote().to_str().unwrap()), "{why}");
    let saved = Workspaces::save(&bench.workspaces, &bench.place()).await;
    assert!(
        matches!(
            saved,
            Ok(Saved {
                leftovers: Some(_),
                ..
            })
        ),
        "{saved:?}"
    );
    assert_eq!(bench.read(&path, "draft").as_deref(), Some("x"));
    Workspaces::resume(&bench.workspaces, &bench.place(), &item("first"))
        .await
        .unwrap();
}

#[tokio::test]
async fn a_remote_that_never_answers_is_given_up_on() {
    let bench = Bench::new();
    let silent = TcpListener::bind("127.0.0.1:0").unwrap();
    let workspaces = GitWorkspaces::new(
        &bench.folder.path().join("impatient"),
        identity(),
        Limits {
            first_answer: Duration::from_millis(300),
            ..LIMITS
        },
    )
    .unwrap();
    let mut order = bench.order("first");
    order.repo.remote = RemoteAddress::new(format!("git://{}/x", silent.local_addr().unwrap()));
    let before = Instant::now();
    let result = Workspaces::prepare(&workspaces, &order).await;
    assert!(
        matches!(&result, Err(PrepareError::RemoteUnreachable(_))),
        "{result:?}"
    );
    assert!(before.elapsed() < Duration::from_secs(5));
}

#[tokio::test]
async fn an_address_cannot_run_a_program_or_be_an_option() {
    let bench = Bench::new();
    let sprung = bench.folder.path().join("sprung");
    for address in [
        format!("ext::touch {}", sprung.display()),
        format!("--upload-pack=touch {}", sprung.display()),
        format!("ssh://-oProxyCommand=touch%20{}/x", sprung.display()),
        String::new(),
    ] {
        let mut order = bench.order("first");
        order.repo.remote = RemoteAddress::new(address.clone());
        let result = Workspaces::prepare(&bench.workspaces, &order).await;
        assert!(
            matches!(&result, Err(PrepareError::RemoteUnreachable(_))),
            "{address}: {result:?}"
        );
    }
    assert!(!sprung.exists());
}

#[tokio::test]
async fn an_empty_remote_has_no_default_branch() {
    let bench = Bench::empty();
    assert!(matches!(
        bench.try_prepare("first").await,
        Err(PrepareError::NoDefaultBranch)
    ));
    bench.land("readme", "hello");
    bench.prepare("first").await;
}

#[tokio::test]
async fn a_default_branch_by_another_name_is_found() {
    let bench = Bench::new();
    git(&bench.remote(), &["branch", "-m", "main", "trunk"]);
    let prepared = bench.prepare("first").await;
    let tip = git(&bench.remote(), &["rev-parse", "trunk"]);
    assert_eq!(prepared.commit.as_str(), tip);
}

#[tokio::test]
async fn git_still_running_in_a_workspace_blocks_it() {
    let bench = Bench::new();
    let path = bench.prepare("first").await.path;
    let mut running = std::process::Command::new("git")
        .args(["cat-file", "--batch"])
        .current_dir(&path)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null())
        .spawn()
        .unwrap();
    bench.write(&path, ".git/index.lock", "");
    let pid = running.id();
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let saved = Workspaces::save(&bench.workspaces, &bench.place()).await;
        if matches!(&saved, Err(SaveError::InUse(pids)) if *pids == [pid]) {
            break;
        }
        assert!(Instant::now() < deadline, "{saved:?}");
    }
    assert!(matches!(
        bench.try_prepare("second").await,
        Err(PrepareError::NotSaved(SaveError::InUse(_)))
    ));
    assert!(
        Workspaces::resume(&bench.workspaces, &bench.place(), &item("first"))
            .await
            .is_err()
    );
    assert!(path.join(".git/index.lock").exists());
    running.kill().unwrap();
    running.wait().unwrap();
    bench.prepare("second").await;
}

fn lose_the_remote(bench: &Bench) {
    fs::rename(bench.remote(), bench.folder.path().join("away.git")).unwrap();
}

async fn reading(bench: &Bench) -> Reading {
    Workspaces::open_reading(
        &bench.workspaces,
        &ReadingOrder {
            plume: plume("barn"),
            repo: bench.repo(),
            pictures: Vec::new(),
        },
    )
    .await
    .unwrap()
}

fn read_order(bench: &Bench) -> ReadOrder {
    ReadOrder {
        plume: plume("barn"),
        beside: bench.repo().name,
        repo: bench.repo(),
    }
}

#[tokio::test]
async fn a_designer_reads_the_last_copy_when_the_remote_cannot_be_reached() {
    let bench = Bench::new();
    bench.prepare("first").await;
    bench.land("newer", "later");
    lose_the_remote(&bench);

    let read = reading(&bench).await;

    assert!(
        matches!(read.freshness, Freshness::Behind { .. }),
        "{read:?}"
    );
    assert_eq!(bench.read(&read.path, "readme").as_deref(), Some("hello"));
    assert_eq!(bench.read(&read.path, "newer"), None);
}

#[tokio::test]
async fn a_designer_with_no_copy_reads_an_empty_folder_when_the_remote_cannot_be_reached() {
    let bench = Bench::new();
    lose_the_remote(&bench);

    let read = reading(&bench).await;

    assert!(
        matches!(read.freshness, Freshness::Missing { .. }),
        "{read:?}"
    );
    assert!(read.path.is_dir());
    assert_eq!(fs::read_dir(&read.path).unwrap().count(), 0);
}

#[tokio::test]
async fn a_designer_reads_the_latest_when_the_remote_answers() {
    let bench = Bench::new();
    bench.prepare("first").await;
    bench.land("newer", "later");

    let read = reading(&bench).await;

    assert_eq!(read.freshness, Freshness::Latest);
    assert_eq!(bench.read(&read.path, "newer").as_deref(), Some("later"));
}

#[tokio::test]
async fn a_designer_reads_another_repo_from_the_last_copy_when_the_remote_cannot_be_reached() {
    let bench = Bench::new();
    bench.prepare("first").await;
    bench.land("newer", "later");
    lose_the_remote(&bench);

    let read = Workspaces::open_reading_beside(&bench.workspaces, &read_order(&bench))
        .await
        .unwrap();

    assert!(
        matches!(read.freshness, Freshness::Behind { .. }),
        "{read:?}"
    );
    assert_eq!(bench.read(&read.path, "readme").as_deref(), Some("hello"));
    assert_eq!(bench.read(&read.path, "newer"), None);
}

#[tokio::test]
async fn a_designer_reads_nothing_of_another_repo_it_has_no_copy_of_when_the_remote_is_lost() {
    let bench = Bench::new();
    lose_the_remote(&bench);

    let read = Workspaces::open_reading_beside(&bench.workspaces, &read_order(&bench))
        .await
        .unwrap();

    assert!(
        matches!(read.freshness, Freshness::Missing { .. }),
        "{read:?}"
    );
    assert_eq!(fs::read_dir(&read.path).unwrap().count(), 0);
}

#[tokio::test]
async fn a_builder_never_starts_from_an_old_copy_when_the_remote_cannot_be_reached() {
    let bench = Bench::new();
    bench.prepare("first").await;
    lose_the_remote(&bench);

    let prepared = bench.try_prepare("second").await;
    let read = Workspaces::open_read(&bench.workspaces, &read_order(&bench)).await;

    assert!(
        matches!(prepared, Err(PrepareError::RemoteUnreachable(_))),
        "{prepared:?}"
    );
    assert!(
        matches!(read, Err(CheckoutError::RemoteUnreachable(_))),
        "{read:?}"
    );
}
