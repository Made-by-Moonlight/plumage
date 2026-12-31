use std::fs;
use std::path::{Path, PathBuf};

use plumage_client_app::{CheckoutOrder, Workspaces};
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
    assert!(spared.in_progress > 0);
    assert_eq!(spared.in_progress, spared.size);
    assert!(path.join("build/output").exists());

    let roomy = Workspaces::trim(&bench.workspaces, u64::MAX, &[])
        .await
        .unwrap();
    assert_eq!(roomy.cleared, 0);
    assert_eq!(roomy.in_progress, 0);
    assert!(path.join("build/output").exists());

    let trimmed = Workspaces::trim(&bench.workspaces, 0, &[]).await.unwrap();
    assert_eq!(trimmed.cleared, 1);
    assert!(!path.join("build").exists());
    assert!(trimmed.size > 0);
}

fn folder_beside(tree: &Path) -> PathBuf {
    tree.parent().unwrap().to_owned()
}

#[tokio::test]
async fn files_vanishing_while_measuring_do_not_stop_the_clean_up() {
    let bench = Bench::new();
    let path = bench.prepare("first").await.path;
    for number in 0..300 {
        bench.write(&path, &format!("build/many/{number}"), "compiled");
    }
    let doomed = path.join("build");
    let racing = std::thread::spawn(move || {
        for number in 0..300 {
            fs::remove_file(doomed.join(format!("many/{number}"))).ok();
        }
    });
    let trimmed = Workspaces::trim(&bench.workspaces, 0, &[]).await.unwrap();
    racing.join().unwrap();
    assert!(!path.join("build").exists());
    assert_eq!(trimmed.failed.len(), 0);
    assert!(trimmed.size > 0);
}

#[tokio::test]
async fn a_busy_plume_does_not_keep_another_plumes_output() {
    let bench = Bench::new();
    let tawny = bench.prepare("first").await.path;
    let mut order = bench.order("second");
    order.plume = super::bench::plume("wren");
    let wren = Workspaces::prepare(&bench.workspaces, &order)
        .await
        .unwrap()
        .path;
    bench.write(&tawny, "build/output", "compiled");
    bench.write(&wren, "build/output", "compiled");

    let trimmed = Workspaces::trim(&bench.workspaces, 0, &[bench.place()])
        .await
        .unwrap();

    assert_eq!(trimmed.cleared, 1);
    assert!(tawny.join("build/output").exists());
    assert!(!wren.join("build").exists());
}

#[tokio::test]
async fn the_checks_folder_is_cleaned_like_the_tree() {
    let bench = Bench::new();
    let work = bench.prepare("first").await.path;
    bench.write(&work, "feature", "committed");
    bench.commit(&work);
    let submitted = Workspaces::save_submitted(&bench.workspaces, &bench.place(), None)
        .await
        .unwrap();
    let order = CheckoutOrder {
        plume: super::bench::plume("tawny"),
        repo: bench.repo(),
        commit: submitted.commit.unwrap(),
        keep_ignored: false,
    };
    let checks = Workspaces::open_checkout(&bench.workspaces, &order)
        .await
        .unwrap();
    bench.write(&checks, "build/output", "compiled");
    bench.write(&work, "build/output", "compiled");

    let trimmed = Workspaces::trim(&bench.workspaces, 0, &[]).await.unwrap();
    assert!(trimmed.cleared >= 1);
    assert!(!checks.join("build").exists());
    assert!(!work.join("build").exists());

    bench.write(&checks, "build/output", "compiled");
    Workspaces::clear_build_output(&bench.workspaces, &bench.place())
        .await
        .unwrap();
    assert!(!checks.join("build").exists());
}

#[tokio::test]
async fn work_not_on_the_remote_and_strangers_are_never_removed() {
    let bench = Bench::new();
    let path = bench.prepare("first").await.path;
    bench.write(&path, "readme", "changed");
    bench.write(&path, "notes", "untracked");
    bench.write(&path, "build/output", "compiled");
    let folder = folder_beside(&path);
    fs::create_dir_all(folder.join("someone-elses")).unwrap();
    fs::write(folder.join("someone-elses/big"), vec![1_u8; 64 * 1024]).unwrap();

    let trimmed = Workspaces::trim(&bench.workspaces, 0, &[]).await.unwrap();

    assert_eq!(bench.read(&path, "readme").as_deref(), Some("changed"));
    assert_eq!(bench.read(&path, "notes").as_deref(), Some("untracked"));
    assert!(!path.join("build").exists());
    assert!(folder.join("someone-elses/big").exists());
    let [stranger] = trimmed.strangers.as_slice() else {
        panic!("{:?}", trimmed.strangers);
    };
    assert_eq!(stranger.path, folder.join("someone-elses"));
    assert!(stranger.size >= 64 * 1024);
}

#[tokio::test]
async fn the_disk_says_what_it_holds_and_what_is_free() {
    let bench = Bench::new();

    let space = Workspaces::disk_space(&bench.workspaces).await.unwrap();

    assert!(space.total > 0);
    assert!(space.free <= space.total);
}
