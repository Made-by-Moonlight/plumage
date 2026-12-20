use std::fs::{self, Permissions};
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::time::Duration;

use plumage_client_app::{
    CheckoutOrder, DiscardError, Leftovers, SaveError, SavedKind, SharedCopy, UnsavedWork,
    WorkOrder, Workspaces,
};
use plumage_client_testing::workspace_contract::Hands;
use tokio::time::timeout;

use super::bench::{Bench, git, item, of_kind, only, plume};
use crate::GitWorkspaces;
use crate::disk::{Lock, exists};
use crate::steps::Steps;

const SOON: Duration = Duration::from_mins(1);

async fn pack_up(workspaces: &GitWorkspaces, bench: &Bench) -> Vec<Leftovers> {
    Workspaces::pack_up(workspaces, &bench.place(), None)
        .await
        .unwrap()
}

async fn discard(workspaces: &GitWorkspaces, bench: &Bench) {
    Workspaces::discard(workspaces, &bench.place(), UnsavedWork::Keep)
        .await
        .unwrap();
}

async fn discard_copy(workspaces: &GitWorkspaces, bench: &Bench) -> SharedCopy {
    Workspaces::discard_copy(workspaces, &bench.repo().name)
        .await
        .unwrap()
}

fn roost(bench: &Bench) -> PathBuf {
    bench.folder.path().join("roost")
}

fn home_of_tawny(bench: &Bench) -> PathBuf {
    roost(bench).join("plumes/tawny")
}

fn copies(bench: &Bench) -> usize {
    fs::read_dir(roost(bench).join("mirrors"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.is_dir())
        .count()
}

fn named_after_tawny(folder: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(folder) else {
        return Vec::new();
    };
    let mut found = Vec::new();
    for path in entries.map(|entry| entry.unwrap().path()) {
        if path
            .file_name()
            .unwrap()
            .to_string_lossy()
            .contains("tawny")
        {
            found.push(path.clone());
        }
        if path.is_dir() && !path.is_symlink() {
            found.extend(named_after_tawny(&path));
        }
    }
    found
}

fn make_read_only(folder: &Path) {
    fs::set_permissions(folder, Permissions::from_mode(0o500)).unwrap();
}

async fn messy() -> Bench {
    let bench = Bench::new();
    let path = bench.prepare("first").await.path;
    bench.write(&path, "done", "committed");
    bench.commit(&path);
    bench.write(&path, "readme", "stashed");
    git(&path, &["stash"]);
    git(&path, &["checkout", "-q", "-b", "side"]);
    bench.write(&path, "aside", "on another branch");
    bench.commit(&path);
    git(&path, &["checkout", "-q", "plumage/first"]);
    bench.write(&path, "draft", "precious");
    bench.write(&path, "build/output", "x");
    make_read_only(&path.join("build"));
    bench
}

fn check_saved(bench: &Bench, left: &Leftovers) {
    assert_eq!(left.item, item("first"));
    let saved = |kind, file| bench.saved_file(of_kind(left, &kind), file);
    assert_eq!(saved(SavedKind::Work, "draft").as_deref(), Some("precious"));
    assert_eq!(saved(SavedKind::Work, "done").as_deref(), Some("committed"));
    assert_eq!(
        saved(SavedKind::Stash, "readme").as_deref(),
        Some("stashed")
    );
    let side = SavedKind::Ref("refs/heads/side".to_owned());
    assert_eq!(saved(side, "aside").as_deref(), Some("on another branch"));
    assert_eq!(left.dropped, [PathBuf::from("build")]);
}

#[tokio::test]
async fn everything_is_saved_before_all_of_it_is_deleted() {
    let bench = messy().await;
    let packed = pack_up(&bench.workspaces, &bench).await;
    check_saved(&bench, only(&packed));
    let work = of_kind(only(&packed), &SavedKind::Work).commit.clone();
    let order = CheckoutOrder {
        plume: plume("tawny"),
        repo: bench.repo(),
        commit: work,
        keep_ignored: false,
    };
    let checks = Workspaces::open_checkout(&bench.workspaces, &order)
        .await
        .unwrap();
    bench.write(&checks, "build/deep/output", "x");
    make_read_only(&checks.join("build/deep"));
    make_read_only(&checks.join("build"));

    discard(&bench.workspaces, &bench).await;
    assert!(!home_of_tawny(&bench).exists());
    let SharedCopy::HoldsSavedWork(place) = discard_copy(&bench.workspaces, &bench).await else {
        panic!("the saved work is gone");
    };
    assert_eq!(place, bench.mirror());
    check_saved(&bench, only(&packed));
}

#[tokio::test]
async fn a_copy_without_saved_work_goes_with_the_last_workspace() {
    let bench = Bench::new();
    bench.prepare("first").await;
    let order = WorkOrder {
        plume: plume("snowy"),
        ..bench.order("second")
    };
    Workspaces::prepare(&bench.workspaces, &order)
        .await
        .unwrap();
    assert_eq!(pack_up(&bench.workspaces, &bench).await, []);
    let mirrors = roost(&bench).join("mirrors");
    assert_ne!(named_after_tawny(&mirrors), Vec::<PathBuf>::new());
    discard(&bench.workspaces, &bench).await;
    let copy = discard_copy(&bench.workspaces, &bench).await;
    assert_eq!((copy, copies(&bench)), (SharedCopy::InUse, 1));
    assert_eq!(named_after_tawny(&mirrors), Vec::<PathBuf>::new());
    let offered = git(
        &bench.mirror(),
        &["for-each-ref", "refs/plumage/incoming/snowy"],
    );
    assert_ne!(offered, "");

    fs::remove_dir_all(roost(&bench).join("plumes/snowy")).unwrap();
    for _ in 0..2 {
        let copy = discard_copy(&bench.workspaces, &bench).await;
        assert_eq!((copy, copies(&bench)), (SharedCopy::Deleted, 0));
    }
    let again = bench.prepare("first").await;
    assert_eq!(bench.read(&again.path, "readme").unwrap(), "hello");
}

#[tokio::test]
async fn leftovers_nobody_reported_and_workspaces_put_aside_are_named_and_stay() {
    let bench = messy().await;
    let path = bench.folder_of_tawny();
    bench.write(&path, "cloned/inner", "x");
    git(&path.join("cloned"), &["init", "-q"]);
    let earlier = bench.prepare("second").await.leftovers;
    bench.write(&path, "late", "also precious");
    bench.write(&path, "other/inner", "y");
    git(&path.join("other"), &["init", "-q"]);

    let packed = pack_up(&bench.workspaces, &bench).await;
    assert_eq!(packed.len(), 2, "{packed:?}");
    assert_eq!(packed[..1], earlier);
    assert_eq!(packed[1].item, item("second"));
    assert_eq!(pack_up(&bench.workspaces, &bench).await, packed);
    discard(&bench.workspaces, &bench).await;

    for (left, file, text) in [
        (&packed[0], "cloned/inner", "x"),
        (&packed[1], "other/inner", "y"),
    ] {
        let kept = left.kept.as_ref().unwrap();
        assert_eq!(bench.read(kept, file).as_deref(), Some(text));
    }
    let work = of_kind(&packed[1], &SavedKind::Work);
    assert_eq!(
        bench.saved_file(work, "late").as_deref(),
        Some("also precious")
    );
    assert!(!path.exists());
    assert_eq!(
        discard_copy(&bench.workspaces, &bench).await,
        SharedCopy::HoldsSavedWork(bench.mirror()),
        "what was put aside does not count as a workspace"
    );

    let fresh = bench.prepare("second").await;
    assert!(fresh.leftovers.is_empty(), "{fresh:?}");
    assert!(packed[0].kept.as_ref().unwrap().exists());
}

#[tokio::test]
async fn links_out_of_the_workspace_are_never_followed() {
    let bench = messy().await;
    let outside = bench.folder.path().join("outside");
    fs::create_dir(&outside).unwrap();
    fs::write(outside.join("precious"), "x").unwrap();
    let path = bench.folder_of_tawny();
    let folder = path.parent().unwrap().to_owned();
    symlink(&outside, path.join("build-link")).unwrap();
    pack_up(&bench.workspaces, &bench).await;
    fs::remove_dir_all(&path).unwrap_or_else(|_read_only| {
        fs::set_permissions(path.join("build"), Permissions::from_mode(0o700)).unwrap();
        fs::remove_dir_all(&path).unwrap();
    });
    symlink(&outside, &path).unwrap();
    symlink(&outside, folder.join("checks")).unwrap();
    discard(&bench.workspaces, &bench).await;
    assert!(!folder.exists());
    assert!(outside.join("precious").exists());

    let home = home_of_tawny(&bench);
    for link in [folder.clone(), home.clone()] {
        if home.is_dir() && link == home {
            fs::remove_file(&folder).unwrap();
            fs::remove_dir(&home).unwrap();
        }
        fs::create_dir_all(link.parent().unwrap()).unwrap();
        symlink(&outside, &link).unwrap();
        let unsaved = Workspaces::pack_up(&bench.workspaces, &bench.place(), None).await;
        assert!(matches!(unsaved, Err(SaveError::Damaged(_))), "{unsaved:?}");
        let place = bench.place();
        let refused = Workspaces::discard(&bench.workspaces, &place, UnsavedWork::Delete).await;
        assert!(matches!(refused, Err(DiscardError::Damaged(_))));
        assert_eq!(fs::read_dir(&outside).unwrap().count(), 1);
    }
}

#[tokio::test]
async fn work_that_cannot_be_read_is_deleted_only_if_a_person_says_so() {
    for broken in [".git/HEAD", "../record.json"] {
        let bench = messy().await;
        let path = bench.folder_of_tawny();
        fs::write(path.join(broken), "nonsense").unwrap();
        let place = bench.place();
        let unsaved = Workspaces::pack_up(&bench.workspaces, &place, None).await;
        assert!(
            matches!(
                unsaved,
                Err(SaveError::Damaged(_) | SaveError::Unavailable(_))
            ),
            "{unsaved:?}"
        );
        let refused = Workspaces::discard(&bench.workspaces, &place, UnsavedWork::Keep).await;
        assert!(refused.is_err());
        assert_eq!(bench.read(&path, "draft").as_deref(), Some("precious"));
        Workspaces::discard(&bench.workspaces, &place, UnsavedWork::Delete)
            .await
            .unwrap();
        assert!(!home_of_tawny(&bench).exists());
    }
}

#[tokio::test]
async fn a_folder_still_in_use_is_not_deleted() {
    let bench = messy().await;
    pack_up(&bench.workspaces, &bench).await;
    let path = bench.folder_of_tawny();
    let mut git = std::process::Command::new("git")
        .args(["cat-file", "--batch"])
        .current_dir(&path)
        .stdin(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let place = bench.place();
    let refused = Workspaces::discard(&bench.workspaces, &place, UnsavedWork::Delete).await;
    assert!(
        matches!(refused, Err(DiscardError::InUse(_))),
        "{refused:?}"
    );
    assert!(path.join("readme").exists());
    drop(git.stdin.take());
    git.wait().unwrap();
    discard(&bench.workspaces, &bench).await;
}

async fn recovers_from_a_stop_at_any_step(with_other_repos: bool, saves: bool) {
    let mut finished = false;
    for last in 0..200 {
        let bench = if saves {
            messy().await
        } else {
            let bench = Bench::new();
            bench.prepare("first").await;
            bench
        };
        if with_other_repos {
            let path = bench.folder_of_tawny();
            bench.write(&path, "cloned/inner", "x");
            git(&path.join("cloned"), &["init", "-q"]);
        }
        let steps = Steps::stopping_after(last);
        let mut workspaces = bench.workspaces.clone();
        workspaces.git.steps = steps.clone();
        let mut seen = Vec::new();
        let leave = async {
            seen = pack_up(&workspaces, &bench).await;
            discard(&workspaces, &bench).await;
            discard_copy(&workspaces, &bench).await;
        };
        let stopped = async {
            while !steps.stopped() {
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
        };
        finished = timeout(SOON, async {
            tokio::select! {
                () = leave => true,
                () = stopped => false,
            }
        })
        .await
        .unwrap();

        let packed = pack_up(&bench.workspaces, &bench).await;
        let left = if seen.is_empty() { &packed } else { &seen };
        if saves && !with_other_repos {
            check_saved(&bench, only(left));
        }
        if with_other_repos {
            let kept = only(left).kept.clone().unwrap();
            assert_eq!(bench.read(&kept, "cloned/inner").as_deref(), Some("x"));
        }
        discard(&bench.workspaces, &bench).await;
        let copy = discard_copy(&bench.workspaces, &bench).await;
        assert_eq!(copy == SharedCopy::Deleted, !saves, "after {last} steps");
        assert_eq!(copies(&bench), usize::from(saves));
        let mirrors = roost(&bench).join("mirrors");
        let mut left_in_copy = named_after_tawny(&mirrors);
        left_in_copy.retain(|path| !path.to_string_lossy().contains("refs/heads/plumage-saved/"));
        assert_eq!(left_in_copy, Vec::<PathBuf>::new(), "after {last} steps");
        assert_eq!(
            home_of_tawny(&bench).exists(),
            with_other_repos,
            "after {last} steps"
        );
        if finished {
            assert!(last > 5, "only {last} steps");
            break;
        }
    }
    assert!(finished, "it never finished");
}

#[tokio::test]
async fn leaving_recovers_from_a_stop_at_any_step() {
    recovers_from_a_stop_at_any_step(false, true).await;
}

#[tokio::test]
async fn leaving_with_other_repos_recovers_from_a_stop_at_any_step() {
    recovers_from_a_stop_at_any_step(true, true).await;
}

#[tokio::test]
async fn leaving_without_any_work_recovers_from_a_stop_at_any_step() {
    recovers_from_a_stop_at_any_step(false, false).await;
}

#[tokio::test]
async fn a_lock_whose_file_was_deleted_is_not_taken_for_the_new_one() {
    let bench = Bench::empty();
    let folder = bench.folder.path().join("desk");
    let held = Lock::take(&folder, "lock", SOON).await.unwrap();
    let waiting = {
        let folder = folder.clone();
        tokio::spawn(async move { Lock::take(&folder, "lock", SOON).await.unwrap() })
    };
    tokio::time::sleep(Duration::from_millis(100)).await;
    held.give_up_folder().unwrap();
    let next = waiting.await.unwrap();
    assert!(exists(&folder.join("lock")).unwrap());
    let third = Lock::take(&folder, "lock", Duration::ZERO).await;
    assert!(third.is_err(), "two hold the lock at once");
    drop(next);
}
