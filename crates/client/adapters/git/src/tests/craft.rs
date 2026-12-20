use std::path::Path;
use std::process::Command;

use plumage_client_app::{Opening, Workspaces};
use plumage_client_testing::workspace_contract::Hands;
use plumage_kernel::Craft;

use super::bench::{Bench, LIMITS, git, plume};
use crate::{GitWorkspaces, Identity};

fn workspaces(bench: &Bench) -> GitWorkspaces {
    GitWorkspaces::new(
        &bench.folder.path().join("roost"),
        Identity {
            name: "Finch".to_owned(),
            email: "finch@example.com".to_owned(),
        },
        LIMITS,
    )
    .unwrap()
}

fn commit(workspace: &Path, message: &str, extra: &[&str]) {
    let output = Command::new("git")
        .args(["commit", "-q", "-m", message])
        .args(extra)
        .current_dir(workspace)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_EDITOR", "true")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "git commit: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn trailers(workspace: &Path) -> String {
    git(
        workspace,
        &["log", "-1", "--format=%(trailers:only,unfold)"],
    )
}

#[tokio::test]
async fn commits_made_in_a_workspace_carry_the_craft_as_trailers() {
    let bench = Bench::new();
    let workspaces = workspaces(&bench);
    let craft = Craft::parse("claude", Some("opus"), Some("high")).unwrap();
    Workspaces::use_craft(&workspaces, &plume("tawny"), &craft);

    let prepared = Workspaces::prepare(&workspaces, &bench.order("first"))
        .await
        .unwrap();
    bench.write(&prepared.path, "feature", "done");
    git(&prepared.path, &["add", "feature"]);
    commit(&prepared.path, "agent commit", &[]);
    assert_eq!(
        trailers(&prepared.path),
        "Plumage-Harness: claude\nPlumage-Model: opus\nPlumage-Effort: high"
    );

    commit(&prepared.path, "agent commit, reworded", &["--amend"]);
    assert_eq!(
        trailers(&prepared.path),
        "Plumage-Harness: claude\nPlumage-Model: opus\nPlumage-Effort: high"
    );
}

#[tokio::test]
async fn a_craft_set_after_the_workspace_exists_reaches_it_when_it_is_reopened() {
    let bench = Bench::new();
    let workspaces = workspaces(&bench);
    let opening = Opening {
        plume: plume("tawny"),
        repo: bench.repo(),
        holding: None,
    };
    let opened = Workspaces::open(&workspaces, &opening).await.unwrap();
    assert!(!opened.join(".git/plumage-hooks").exists());

    let craft = Craft::parse("codex", None, None).unwrap();
    Workspaces::use_craft(&workspaces, &plume("tawny"), &craft);
    let prepared = Workspaces::prepare(&workspaces, &bench.order("first"))
        .await
        .unwrap();
    bench.write(&prepared.path, "feature", "done");
    git(&prepared.path, &["add", "feature"]);
    commit(&prepared.path, "agent commit", &[]);
    assert_eq!(trailers(&prepared.path), "Plumage-Harness: codex");
}

#[tokio::test]
async fn commits_carry_no_trailers_for_a_plume_with_no_craft() {
    let bench = Bench::new();
    let workspaces = workspaces(&bench);
    let prepared = Workspaces::prepare(&workspaces, &bench.order("first"))
        .await
        .unwrap();
    bench.write(&prepared.path, "feature", "done");
    git(&prepared.path, &["add", "feature"]);
    commit(&prepared.path, "agent commit", &[]);
    assert_eq!(trailers(&prepared.path), "");
}
