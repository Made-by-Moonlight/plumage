use plumage_client_app::Workspaces;
use plumage_client_testing::workspace_contract::Hands;

use super::bench::{Bench, git, status};

#[tokio::test]
async fn only_what_git_ignores_is_removed() {
    let bench = Bench::new();
    let path = bench.prepare("first").await.path;
    bench.write(&path, "build/output", "compiled");
    bench.write(&path, "readme", "changed");
    bench.write(&path, "notes", "untracked");

    Workspaces::clear_build_output(&bench.workspaces, &bench.place())
        .await
        .unwrap();

    assert!(!path.join("build").exists());
    assert_eq!(bench.read(&path, "readme").as_deref(), Some("changed"));
    assert_eq!(bench.read(&path, "notes").as_deref(), Some("untracked"));
    assert_eq!(git(&path, &["branch"]), "* plumage/first");
    assert_eq!(status(&path), "M readme\n?? notes");
}

#[tokio::test]
async fn a_place_with_no_workspace_is_fine() {
    let bench = Bench::new();
    Workspaces::clear_build_output(&bench.workspaces, &bench.place())
        .await
        .unwrap();
}

#[tokio::test]
async fn trimming_stops_once_all_workspaces_fit_and_spares_busy_ones() {
    let bench = Bench::new();
    let path = bench.prepare("first").await.path;
    bench.write(&path, "build/output", "compiled");

    let spared = Workspaces::trim(&bench.workspaces, 0, &[bench.place()])
        .await
        .unwrap();
    assert_eq!(spared.cleared, 0);
    assert!(path.join("build/output").exists());

    let roomy = Workspaces::trim(&bench.workspaces, u64::MAX, &[])
        .await
        .unwrap();
    assert_eq!(roomy.cleared, 0);
    assert!(path.join("build/output").exists());

    let trimmed = Workspaces::trim(&bench.workspaces, 0, &[]).await.unwrap();
    assert_eq!(trimmed.cleared, 1);
    assert!(!path.join("build").exists());
    assert!(trimmed.size > 0);
}
