use std::fs::{self, Permissions};
use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use plumage_client_app::{
    CheckoutError, CheckoutOrder, Needed, Opening, PrepareError, Prepared, PublishError, ReadOrder,
    ReadingOrder, ReplayOrder, RepoProblem, RepoSource, SharedCopy, StartFrom, Toolchain,
    UnsavedWork, WorkOrder, Workspaces,
};
use plumage_client_testing::workspace_contract::Hands;
use plumage_kernel::CommitId;
use tempfile::TempDir;

use super::bench::{
    Bench, LIMITS, git, identity, item, only, order_at, plume, raw_git, repo_at, status, subject,
};
use super::logins::{Helpers, KIT_WITH_SESAME, PASSWORD, workspaces_with};
use super::recovery::{stopped_at, stopping_after};
use super::server::{Rules, Server, object_at};
use crate::{GitWorkspaces, Limits};

const BIG: &str = "art/big.bin";
const RULE: &str = "*.bin filter=lfs diff=lfs merge=lfs -text\n";
const FIRST: &str = "the first picture, which is large";
const SECOND: &str = "another picture, which is larger still";

fn program(name: &str) -> PathBuf {
    let path = std::env::var_os("PATH").unwrap();
    std::env::split_paths(&path)
        .map(|folder| folder.join(name))
        .find(|file| file.is_file())
        .unwrap_or_else(|| panic!("{name} is needed for these tests; run `mise install`"))
}

struct Elsewhere {
    folder: TempDir,
}

impl Elsewhere {
    fn new(bench: &Bench, branch: &str) -> Self {
        let folder = TempDir::new().unwrap();
        let remote = bench.remote();
        let clone = folder.path();
        git(clone, &["init", "-q", "-b", branch, "."]);
        for (key, value) in [
            ("remote.origin.url", remote.display().to_string()),
            ("lfs.url", format!("file://{}", remote.display())),
            (
                "filter.lfs.process",
                format!("'{}' filter-process", program("git-lfs").display()),
            ),
            ("filter.lfs.required", "true".to_owned()),
            ("lfs.allowincompletepush", "true".to_owned()),
        ] {
            git(clone, &["config", key, &value]);
        }
        if bench.on_remote(&bench.repo().name, branch).is_some() {
            git(clone, &["pull", "-q", "origin", branch]);
        }
        Self { folder }
    }

    fn land(&self, bench: &Bench, files: &[(&str, &str)], with_objects: bool) -> CommitId {
        let clone = self.folder.path();
        for (file, text) in files {
            bench.write(clone, file, text);
        }
        let commit = bench.commit(clone).unwrap();
        if with_objects {
            let pushed = Command::new(program("git-lfs"))
                .args(["push", "--all", "origin"])
                .current_dir(clone)
                .env("GIT_CONFIG_GLOBAL", "/dev/null")
                .output()
                .unwrap();
            assert!(pushed.status.success(), "{pushed:?}");
        }
        git(clone, &["push", "-q", "--no-verify", "origin", "HEAD"]);
        commit
    }
}

fn land(bench: &Bench, files: &[(&str, &str)]) -> CommitId {
    Elsewhere::new(bench, "main").land(bench, files, true)
}

fn with_large_file() -> Bench {
    let bench = Bench::new();
    land(&bench, &[(".gitattributes", RULE), (BIG, FIRST)]);
    bench
}

fn text(tree: &Path) -> String {
    fs::read_to_string(tree.join(BIG)).unwrap()
}

fn is_pointer(repo: &Path, commit: &str) -> bool {
    git(repo, &["cat-file", "blob", &format!("{commit}:{BIG}")]).starts_with("version https://")
}

fn objects_in(repo: &Path) -> Vec<PathBuf> {
    fn gather(folder: &Path, found: &mut Vec<PathBuf>) {
        for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
            if entry.path().is_dir() {
                gather(&entry.path(), found);
            } else {
                found.push(entry.path());
            }
        }
    }
    let mut found = Vec::new();
    gather(&repo.join("lfs/objects"), &mut found);
    found
}

fn checkout(repo: RepoSource, commit: &CommitId) -> CheckoutOrder {
    CheckoutOrder {
        plume: plume("tawny"),
        repo,
        commit: commit.clone(),
        keep_ignored: true,
    }
}

async fn publish(bench: &Bench) -> Result<CommitId, PublishError> {
    let order = (plume("tawny"), bench.repo(), item("first"));
    Workspaces::publish(&bench.workspaces, &order.0, &order.1, &order.2)
        .await
        .map(|published| published.commit)
}

#[tokio::test]
async fn every_place_holds_the_real_file_and_the_machine_keeps_it_once() {
    let bench = with_large_file();
    let prepared = bench.prepare("first").await;
    let (workspaces, repo) = (&bench.workspaces, bench.repo());
    let mut places = vec![prepared.path.clone()];
    places.push(bench.review("snowy", &prepared.commit).await.path);
    let order = checkout(repo.clone(), &prepared.commit);
    places.push(Workspaces::open_checkout(workspaces, &order).await.unwrap());
    let opening = Opening {
        plume: plume("barn"),
        repo: repo.clone(),
        holding: None,
    };
    places.push(Workspaces::open(workspaces, &opening).await.unwrap());
    let beside = ReadOrder {
        plume: plume("barn"),
        beside: repo.name.clone(),
        repo: repo.clone(),
    };
    places.push(Workspaces::open_read(workspaces, &beside).await.unwrap());
    let reading = ReadingOrder {
        plume: plume("little"),
        repo: repo.clone(),
        pictures: Vec::new(),
    };
    let read = Workspaces::open_reading(workspaces, &reading).await;
    places.push(read.unwrap().path);

    let kept = objects_in(&bench.mirror());
    assert_eq!(kept.len(), 1);
    let kept = fs::metadata(&kept[0]).unwrap().ino();
    for place in &places {
        assert_eq!(text(place), FIRST, "{}", place.display());
        assert_eq!(status(place), "", "{}", place.display());
        let own = objects_in(&place.join(".git"));
        assert_eq!(own.len(), 1);
        assert_eq!(fs::metadata(&own[0]).unwrap().ino(), kept);
    }

    fs::write(prepared.path.join(BIG), "changed in place").unwrap();
    git(&prepared.path, &["checkout", "--", BIG]);
    assert_eq!(text(&prepared.path), FIRST);
}

#[tokio::test]
async fn a_changed_large_file_is_committed_as_a_pointer_and_pushed_before_the_branch() {
    let bench = with_large_file();
    let path = bench.prepare("first").await.path;
    bench.write(&path, BIG, "a step on the way");
    bench.commit(&path);
    bench.write(&path, BIG, SECOND);
    let commit = bench.commit(&path).unwrap();
    assert!(is_pointer(&path, "HEAD"));
    assert_eq!(publish(&bench).await.unwrap(), commit);
    assert_eq!(objects_in(&bench.remote()).len(), 3);

    let other = GitWorkspaces::new(&bench.folder.path().join("other"), identity(), LIMITS).unwrap();
    let order = checkout(bench.repo(), &commit);
    let tree = Workspaces::open_checkout(&other, &order).await.unwrap();
    assert_eq!(text(&tree), SECOND);
}

#[tokio::test]
async fn work_that_was_never_committed_is_saved_and_submitted_with_its_large_files() {
    let bench = with_large_file();
    let path = bench.prepare("first").await.path;
    bench.write(&path, BIG, SECOND);
    let submitted = Workspaces::save_submitted(&bench.workspaces, &bench.place(), Some(&subject()))
        .await
        .unwrap();
    let commit = submitted.commit.unwrap();
    assert!(is_pointer(&bench.mirror(), commit.as_str()));
    let review = bench.review("snowy", &commit).await;
    assert_eq!(text(&review.path), SECOND);

    bench.write(&path, "art/new.bin", "a new one");
    let next = bench.prepare("second").await;
    assert_eq!(text(&next.path), FIRST);
    let branch = next.leftovers[0].saved[0].branch.clone();
    let order = WorkOrder {
        start: StartFrom::Saved(branch),
        ..bench.order("first")
    };
    let back = Workspaces::prepare(&bench.workspaces, &order)
        .await
        .unwrap();
    assert_eq!(text(&back.path), SECOND);
    assert_eq!(
        bench.read(&back.path, "art/new.bin").as_deref(),
        Some("a new one")
    );
}

#[tokio::test]
async fn work_does_not_start_while_a_large_file_is_not_on_the_remote() {
    let bench = Bench::new();
    let elsewhere = Elsewhere::new(&bench, "main");
    let commit = elsewhere.land(&bench, &[(".gitattributes", RULE), (BIG, FIRST)], false);
    let refused = bench.try_prepare("first").await;
    assert!(
        matches!(&refused, Err(PrepareError::LargeFiles(why)) if why.contains(BIG) && why.contains("git lfs push")),
        "{refused:?}"
    );
    let checked =
        Workspaces::open_checkout(&bench.workspaces, &checkout(bench.repo(), &commit)).await;
    assert!(
        matches!(&checked, Err(CheckoutError::LargeFiles(_))),
        "{checked:?}"
    );
    let trees: Vec<PathBuf> = ["tree", "checks"]
        .iter()
        .map(|tree| bench.folder_of_tawny().with_file_name(tree))
        .filter(|tree| tree.exists())
        .collect();
    assert!(trees.is_empty(), "{trees:?}");
}

#[tokio::test]
async fn the_repos_own_settings_cannot_leave_pointers_or_name_another_host() {
    let bench = Bench::new();
    let hostile = "[lfs]\n\tfetchexclude = *\n\tskipdownloaderrors = true\n";
    land(
        &bench,
        &[
            (".gitattributes", RULE),
            (BIG, FIRST),
            (".lfsconfig", hostile),
        ],
    );
    let path = bench.prepare("first").await.path;
    assert_eq!(text(&path), FIRST);
    fs::remove_file(path.join(BIG)).unwrap();
    git(&path, &["checkout", "--", BIG]);
    assert_eq!(text(&path), FIRST);

    let elsewhere = "[lfs]\n\turl = https://kit:secret@elsewhere.example.org/x\n";
    land(&bench, &[(BIG, SECOND), (".lfsconfig", elsewhere)]);
    let refused = bench.try_prepare("second").await;
    let Err(PrepareError::LargeFiles(why)) = &refused else {
        panic!("{refused:?}");
    };
    assert!(why.contains("elsewhere.example.org"), "{why}");
    assert!(!why.contains("secret"), "{why}");
}

fn logging_git_lfs(bench: &Bench) -> (PathBuf, PathBuf) {
    let tools = bench.folder.path().join("lfs-tools");
    fs::create_dir(&tools).unwrap();
    let log = tools.join("log");
    let script = format!(
        "#!/bin/sh\necho \"$*\" >> '{}'\nexec '{}' \"$@\"\n",
        log.display(),
        program("git-lfs").display()
    );
    fs::write(tools.join("git-lfs"), script).unwrap();
    fs::set_permissions(tools.join("git-lfs"), Permissions::from_mode(0o755)).unwrap();
    let toolchain = Toolchain::new([tools]).unwrap();
    Workspaces::use_toolchain(&bench.workspaces, &toolchain);
    (log, bench.folder.path().join("lfs-tools/git-lfs"))
}

#[tokio::test]
async fn opening_and_saving_again_does_not_read_every_large_file_again() {
    let bench = with_large_file();
    let (log, _) = logging_git_lfs(&bench);
    let commit = bench.prepare("first").await.commit;
    let order = checkout(bench.repo(), &commit);
    let tree = Workspaces::open_checkout(&bench.workspaces, &order)
        .await
        .unwrap();
    std::thread::sleep(Duration::from_millis(1100));
    Workspaces::open_checkout(&bench.workspaces, &order)
        .await
        .unwrap();
    bench.prepare("second").await;
    assert!(fs::read_to_string(&log).unwrap().contains("filter-process"));
    fs::remove_file(&log).unwrap();

    Workspaces::open_checkout(&bench.workspaces, &order)
        .await
        .unwrap();
    Workspaces::save(&bench.workspaces, &bench.place())
        .await
        .unwrap();
    bench.prepare("third").await;
    assert_eq!(fs::read_to_string(&log).unwrap_or_default(), "");

    bench.write(&tree, BIG, &FIRST.replace("first", "FIRST"));
    Workspaces::open_checkout(&bench.workspaces, &order)
        .await
        .unwrap();
    assert_eq!(text(&tree), FIRST);
}

#[tokio::test]
async fn a_repo_without_large_files_never_starts_git_lfs_or_hears_of_it() {
    let bench = Bench::new();
    let (log, _) = logging_git_lfs(&bench);
    let path = bench.prepare("first").await.path;
    bench.write(&path, "feature", "x");
    bench.commit(&path);
    publish(&bench).await.unwrap();
    bench.write(&path, "feature", "y");
    Workspaces::save(&bench.workspaces, &bench.place())
        .await
        .unwrap();
    bench.prepare("second").await;
    assert!(!log.exists());
    let config = fs::read_to_string(path.join(".git/config")).unwrap();
    assert!(!config.contains("lfs"), "{config}");
    assert!(!path.with_extension("index").exists());
    assert!(!path.join(".git/lfs").exists() && !bench.mirror().join("lfs").exists());
}

#[tokio::test]
async fn programs_planted_as_git_lfs_settings_never_run() {
    let bench = with_large_file();
    let path = bench.prepare("first").await.path;
    let sprung = bench.folder.path().join("sprung");
    let trap = format!("touch '{}'; cat", sprung.display());
    bench.write(&path, BIG, SECOND);
    for key in ["process", "clean", "smudge"] {
        git(&path, &["config", &format!("filter.lfs.{key}"), &trap]);
    }
    for (key, value) in [
        ("lfs.extension.evil.clean", trap.as_str()),
        ("lfs.extension.evil.smudge", trap.as_str()),
        ("lfs.extension.evil.priority", "0"),
        ("lfs.customtransfer.evil.path", trap.as_str()),
        ("lfs.standalonetransferagent", "evil"),
    ] {
        git(&path, &["config", key, value]);
    }
    let submitted =
        Workspaces::save_submitted(&bench.workspaces, &bench.place(), Some(&subject())).await;
    bench
        .review("snowy", &submitted.unwrap().commit.unwrap())
        .await;
    bench.prepare("second").await;
    assert!(!sprung.exists());
    let config = fs::read_to_string(path.join(".git/config")).unwrap();
    assert!(!config.contains("sprung"), "{config}");
    bench.write(&path, BIG, SECOND);
    raw_git(&path, &["add", "-A"]);
    assert!(!sprung.exists());
}

#[tokio::test]
async fn a_forged_large_file_is_not_taken_in_and_a_broken_copy_is_fetched_again() {
    let bench = with_large_file();
    let path = bench.prepare("first").await.path;
    let name = "ab".repeat(32);
    bench.write(&path, &format!(".git/lfs/objects/ab/ab/{name}"), "forged");
    symlink(
        bench.folder.path(),
        path.join(".git/lfs/objects").join("cd"),
    )
    .unwrap();
    bench.write(&path, "draft", "x");
    bench.prepare("second").await;
    let kept = objects_in(&bench.mirror());
    assert_eq!(kept.len(), 1, "{kept:?}");

    fs::remove_file(&kept[0]).unwrap();
    fs::write(&kept[0], FIRST.to_uppercase()).unwrap();
    let commit = git(&bench.remote(), &["rev-parse", "main"]);
    let order = checkout(bench.repo(), &CommitId::parse(&commit).unwrap());
    let broken = Workspaces::open_checkout(&bench.workspaces, &order).await;
    assert!(
        matches!(&broken, Err(CheckoutError::LargeFiles(_))),
        "{broken:?}"
    );
    let tree = Workspaces::open_checkout(&bench.workspaces, &order)
        .await
        .unwrap();
    assert_eq!(text(&tree), FIRST);
}

#[tokio::test]
async fn a_plume_can_bring_in_a_newer_large_file_by_itself() {
    let bench = with_large_file();
    let path = bench.prepare("first").await.path;
    let newer = land(&bench, &[(BIG, SECOND)]);
    Workspaces::mergeability(&bench.workspaces, &bench.repo(), &newer)
        .await
        .unwrap();
    git(&path, &["fetch", "-q"]);
    git(&path, &["merge", "-q", "origin/main"]);
    assert_eq!(text(&path), SECOND);
}

#[tokio::test]
async fn finished_work_that_is_needed_and_replayed_work_keep_their_large_files() {
    let bench = with_large_file();
    let path = bench.prepare("first").await.path;
    bench.write(&path, BIG, SECOND);
    let needed = bench.commit(&path).unwrap();
    publish(&bench).await.unwrap();
    let order = WorkOrder {
        needs: vec![Needed {
            item: item("first"),
            commit: needed.clone(),
        }],
        ..bench.order("second")
    };
    let Prepared { path, .. } = Workspaces::prepare(&bench.workspaces, &order)
        .await
        .unwrap();
    assert_eq!(text(&path), SECOND);
    bench.write(&path, "art/own.bin", "its own");
    let tip = bench.commit(&path).unwrap();
    Workspaces::publish(&bench.workspaces, &order.plume, &order.repo, &order.item)
        .await
        .unwrap();
    land(&bench, &[("news", "x")]);
    let replay = ReplayOrder {
        plume: plume("tawny"),
        repo: bench.repo(),
        needed,
        tip,
    };
    let replayed = Workspaces::replay_onto_default(&bench.workspaces, &replay)
        .await
        .unwrap();
    let review = bench.review("snowy", &replayed.commit).await.path;
    assert_eq!(text(&review), FIRST);
    assert_eq!(
        bench.read(&review, "art/own.bin").as_deref(),
        Some("its own")
    );
}

#[tokio::test]
async fn cleaning_and_deleting_work_with_large_files() {
    let bench = with_large_file();
    let path = bench.prepare("first").await.path;
    bench.write(&path, "build/output", "x");
    let place = bench.place();
    Workspaces::clear_build_output(&bench.workspaces, &place)
        .await
        .unwrap();
    assert!(!path.join("build").exists());
    Workspaces::trim(&bench.workspaces, 0, &[]).await.unwrap();
    assert_eq!(text(&path), FIRST);
    let order = checkout(bench.repo(), &bench.prepare("second").await.commit);
    Workspaces::open_checkout(&bench.workspaces, &order)
        .await
        .unwrap();
    Workspaces::close_checkout(&bench.workspaces, &place)
        .await
        .unwrap();
    assert!(!path.with_file_name("checks.index").exists());
    Workspaces::pack_up(&bench.workspaces, &place, None)
        .await
        .unwrap();
    Workspaces::discard(&bench.workspaces, &place, UnsavedWork::Keep)
        .await
        .unwrap();
    assert!(!path.parent().unwrap().exists());
    let copy = Workspaces::discard_copy(&bench.workspaces, &place.repo).await;
    assert_eq!(copy.unwrap(), SharedCopy::Deleted);
}

fn serving(bench: &Bench, rules: Rules) -> Server {
    git(&bench.remote(), &["config", "http.receivepack", "true"]);
    Server::start(Rules {
        root: bench.folder.path().to_owned(),
        accepts: Some(KIT_WITH_SESAME),
        ..rules
    })
}

#[tokio::test]
async fn a_private_server_is_asked_once_for_a_file_that_many_plumes_use() {
    let bench = with_large_file();
    let server = serving(
        &bench,
        Rules {
            slow_with_large_files: Duration::from_millis(2500),
            ..Rules::default()
        },
    );
    let helpers = Helpers::new(&bench);
    helpers.logged_in("glab", &server.host, PASSWORD);
    let mut workspaces = workspaces_with(bench.folder.path(), &helpers.folder);
    workspaces.git.limits = Limits {
        network: Duration::from_secs(2),
        ..LIMITS
    };
    let repo = repo_at(&server.address());
    for name in ["tawny", "snowy", "barn"] {
        let order = WorkOrder {
            plume: plume(name),
            ..order_at(repo.clone(), name)
        };
        let prepared = Workspaces::prepare(&workspaces, &order).await.unwrap();
        assert_eq!(text(&prepared.path), FIRST);
        if name == "tawny" {
            bench.write(&prepared.path, BIG, SECOND);
            bench.commit(&prepared.path);
            Workspaces::publish(&workspaces, &order.plume, &repo, &order.item)
                .await
                .unwrap();
        }
    }
    assert_eq!(server.asked_for("GET /large/"), 1);
    assert_eq!(server.asked_for("PUT /large/"), 1);
}

#[tokio::test]
async fn a_branch_is_not_pushed_when_its_large_files_are_refused() {
    let bench = with_large_file();
    let server = serving(
        &bench,
        Rules {
            takes_no_large_files: true,
            ..Rules::default()
        },
    );
    let helpers = Helpers::new(&bench);
    helpers.logged_in("glab", &server.host, PASSWORD);
    let workspaces = workspaces_with(bench.folder.path(), &helpers.folder);
    let repo = repo_at(&server.address());
    let order = order_at(repo.clone(), "first");
    let path = Workspaces::prepare(&workspaces, &order).await.unwrap().path;
    bench.write(&path, BIG, SECOND);
    bench.commit(&path);
    let refused = Workspaces::publish(&workspaces, &order.plume, &repo, &order.item).await;
    assert!(
        matches!(&refused, Err(PublishError::RemoteUnreachable(why)) if why.contains("large files could not be pushed")),
        "{refused:?}"
    );
    assert_eq!(bench.on_remote(&repo.name, "plumage/first"), None);
}

#[tokio::test]
async fn settings_that_name_the_repos_own_server_are_followed() {
    let bench = Bench::new();
    let server = serving(&bench, Rules::default());
    let settings = format!("[lfs]\n\turl = http://{}/moved/info/lfs\n", server.host);
    land(
        &bench,
        &[
            (".gitattributes", RULE),
            (BIG, FIRST),
            (".lfsconfig", &settings),
        ],
    );
    let helpers = Helpers::new(&bench);
    helpers.logged_in("gh", &server.host, PASSWORD);
    let workspaces = workspaces_with(bench.folder.path(), &helpers.folder);
    let order = order_at(repo_at(&server.address()), "first");
    let path = Workspaces::prepare(&workspaces, &order).await.unwrap().path;
    assert_eq!(text(&path), FIRST);
    assert!(server.asked_for("POST /moved/info/lfs/objects/batch") > 0);
    assert_eq!(server.asked_for("POST /remote.git/info/lfs"), 0);
    let kept = objects_in(&bench.remote());
    let id = kept[0].file_name().unwrap().to_str().unwrap();
    assert_eq!(object_at(bench.folder.path(), id), kept[0]);
}

const CHILD_FOLDER: &str = "PLUMAGE_TEST_NO_LFS_FOLDER";

#[tokio::test]
async fn child_without_git_lfs() {
    let Ok(folder) = std::env::var(CHILD_FOLDER) else {
        return;
    };
    let folder = PathBuf::from(folder);
    let remote = folder.join("remote.git");
    let workspaces = GitWorkspaces::new(&folder.join("roost"), identity(), LIMITS).unwrap();
    let order = order_at(repo_at(remote.to_str().unwrap()), "first");
    let refused = Workspaces::prepare(&workspaces, &order).await;
    assert!(
        matches!(&refused, Err(PrepareError::LargeFiles(why)) if why.contains("brew install git-lfs")),
        "{refused:?}"
    );
}

#[tokio::test]
async fn without_git_lfs_work_does_not_start_and_the_reason_says_what_to_install() {
    let bench = with_large_file();
    let tools = bench.folder.path().join("few-tools");
    fs::create_dir(&tools).unwrap();
    for name in ["git", "sh"] {
        symlink(program(name), tools.join(name)).unwrap();
    }
    let output = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "tests::large::child_without_git_lfs"])
        .env(CHILD_FOLDER, bench.folder.path())
        .env("PATH", &tools)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

const INSPECT_FOLDER: &str = "PLUMAGE_TEST_INSPECT_NO_LFS_FOLDER";

#[tokio::test]
async fn child_inspecting_without_git_lfs() {
    let Ok(folder) = std::env::var(INSPECT_FOLDER) else {
        return;
    };
    let folder = PathBuf::from(folder);
    let repo = repo_at(folder.join("remote.git").to_str().unwrap());
    let workspaces = GitWorkspaces::new(&folder.join("roost"), identity(), LIMITS).unwrap();
    let found = Workspaces::inspect(&workspaces, &repo, None).await.unwrap();
    assert!(
        matches!(found.as_slice(), [RepoProblem::LargeFilesNeedGitLfs(why)] if why.contains("brew install git-lfs")),
        "{found:?}"
    );
    assert!(found[0].line().ends_with("install git-lfs"));
}

#[tokio::test]
async fn adding_a_repo_with_large_files_says_git_lfs_is_missing() {
    let bench = with_large_file();
    let tools = bench.folder.path().join("few-tools");
    fs::create_dir(&tools).unwrap();
    for name in ["git", "sh"] {
        symlink(program(name), tools.join(name)).unwrap();
    }
    let output = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "tests::large::child_inspecting_without_git_lfs"])
        .env(INSPECT_FOLDER, bench.folder.path())
        .env("PATH", &tools)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

const SHIM_FOLDER: &str = "PLUMAGE_TEST_SHIM_FOLDER";

#[tokio::test]
async fn child_with_git_lfs_only_in_the_toolchain() {
    let Ok(folder) = std::env::var(SHIM_FOLDER) else {
        return;
    };
    let folder = PathBuf::from(folder);
    let repo = repo_at(folder.join("remote.git").to_str().unwrap());
    let workspaces = GitWorkspaces::new(&folder.join("roost"), identity(), LIMITS).unwrap();
    let toolchain = Toolchain::new([folder.join("shims")]).unwrap();
    Workspaces::use_toolchain(&workspaces, &toolchain);

    let order = order_at(repo.clone(), "first");
    let prepared = Workspaces::prepare(&workspaces, &order).await.unwrap();
    let path = prepared.path;
    assert_eq!(text(&path), FIRST);
    fs::remove_file(path.join(BIG)).unwrap();
    git(&path, &["checkout", "--", BIG]);
    assert_eq!(text(&path), FIRST);

    fs::write(path.join(BIG), SECOND).unwrap();
    git(&path, &["add", BIG]);
    git(&path, &["commit", "-q", "-m", "Change the picture"]);
    assert!(!path.join(".git/hooks/pre-push").exists());
    let place = (plume("tawny"), repo.clone(), item("first"));
    let commit = Workspaces::publish(&workspaces, &place.0, &place.1, &place.2)
        .await
        .unwrap()
        .commit;
    assert!(is_pointer(&folder.join("remote.git"), commit.as_str()));
    let tree = Workspaces::open_checkout(&workspaces, &checkout(repo, &commit))
        .await
        .unwrap();
    assert_eq!(text(&tree), SECOND);
}

#[tokio::test]
async fn git_lfs_may_be_a_shim_in_the_toolchain_that_refuses_to_run_inside_the_repo() {
    let bench = with_large_file();
    land(&bench, &[("mise.toml", "[tools]\n")]);
    fs::write(bench.folder.path().join("mise.toml"), "[tools]\n").unwrap();
    let tools = bench.folder.path().join("few-tools");
    let shims = bench.folder.path().join("shims");
    fs::create_dir(&tools).unwrap();
    fs::create_dir(&shims).unwrap();
    for name in ["git", "sh"] {
        symlink(program(name), tools.join(name)).unwrap();
    }
    let ran = shims.join("ran");
    let script = format!(
        "#!/bin/sh\nat=$PWD\nwhile [ -n \"$at\" ]; do\n\
         [ -e \"$at/mise.toml\" ] && echo \"$at/mise.toml is not trusted\" >&2 && exit 1\n\
         at=${{at%/*}}\ndone\necho \"$*\" >> '{}'\nexec '{}' \"$@\"\n",
        ran.display(),
        program("git-lfs").display()
    );
    fs::write(shims.join("git-lfs"), script).unwrap();
    fs::set_permissions(shims.join("git-lfs"), Permissions::from_mode(0o755)).unwrap();
    let output = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "tests::large::child_with_git_lfs_only_in_the_toolchain",
        ])
        .env(SHIM_FOLDER, bench.folder.path())
        .env("PATH", &tools)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let ran = fs::read_to_string(&ran).unwrap();
    for part in ["fetch ", "filter-process", "push "] {
        assert!(ran.contains(part), "{part}: {ran}");
    }
}

#[tokio::test]
async fn a_file_taken_out_of_git_beside_a_large_one_stays_out() {
    let bench = with_large_file();
    let path = bench.prepare("first").await.path;
    git(&path, &["rm", "-q", "--cached", "readme"]);
    bench.write(&path, ".gitignore", "build/\nreadme\n");
    let submitted =
        Workspaces::save_submitted(&bench.workspaces, &bench.place(), Some(&subject())).await;
    let commit = submitted.unwrap().commit.unwrap();
    let files = git(
        &bench.mirror(),
        &["ls-tree", "-r", "--name-only", commit.as_str()],
    );
    assert!(files.contains(BIG) && !files.contains("readme"), "{files}");
}

#[tokio::test]
async fn work_with_large_files_recovers_from_a_stop_at_any_step() {
    for last in 0..200 {
        let bench = with_large_file();
        let path = bench.prepare("first").await.path;
        bench.write(&path, BIG, SECOND);
        let (workspaces, steps) = stopping_after(&bench, last);
        let order = bench.order("second");
        let finished = stopped_at(&steps, Workspaces::prepare(&workspaces, &order)).await;
        let prepared = bench.prepare("second").await;
        assert_eq!(text(&prepared.path), FIRST, "after {last} steps");
        assert_eq!(status(&prepared.path), "", "after {last} steps");
        let saved = only(&prepared.leftovers).saved[0].commit.clone();
        let review = bench.review("snowy", &saved).await.path;
        assert_eq!(text(&review), SECOND, "after {last} steps");
        if finished.is_some() {
            assert!(last > 20, "only {last} steps");
            return;
        }
    }
    panic!("it never finished");
}

#[tokio::test]
async fn an_old_pointer_still_becomes_its_file_and_an_extended_one_stops_the_work() {
    let bench = with_large_file();
    bench.prepare("first").await;
    let elsewhere = Elsewhere::new(&bench, "main");
    let clone = elsewhere.folder.path();
    let pointer = raw_git(clone, &["cat-file", "blob", &format!("HEAD:{BIG}")]).stdout;
    let pointer = String::from_utf8(pointer).unwrap();
    let replace = |text: &str| {
        let file = clone.join("pointer");
        fs::write(&file, text).unwrap();
        let blob = git(clone, &["hash-object", "-w", "--no-filters", "pointer"]);
        fs::remove_file(&file).unwrap();
        let entry = format!("100644,{blob},{BIG}");
        git(clone, &["update-index", "--cacheinfo", &entry]);
        git(clone, &["commit", "-q", "-m", "another pointer"]);
        git(clone, &["push", "-q", "--no-verify", "origin", "HEAD"]);
    };
    replace(&pointer.replace("git-lfs.github.com", "hawser.github.com"));
    let old = bench.prepare("second").await.path;
    assert_eq!(text(&old), FIRST);

    let first = pointer.lines().next().unwrap();
    let extended = format!("{first}\next-0-foo sha256:{}", "ab".repeat(32));
    replace(&pointer.replace(first, &extended));
    let refused = bench.try_prepare("third").await;
    assert!(
        matches!(&refused, Err(PrepareError::LargeFiles(why)) if why.contains("extension")),
        "{refused:?}"
    );
}

#[tokio::test]
async fn adding_a_repo_whose_large_files_cannot_be_fetched_says_so_and_leaves_the_remote_alone() {
    let bench = with_large_file();
    let remote = bench.remote();
    let objects = objects_in(&remote);
    assert_eq!(objects.len(), 1);
    for object in objects {
        fs::remove_file(object).unwrap();
    }
    let before = git(&remote, &["for-each-ref"]);
    let found = Workspaces::inspect(&bench.workspaces, &bench.repo(), None)
        .await
        .unwrap();
    assert!(
        matches!(found.as_slice(), [RepoProblem::LargeFilesMissing(_)]),
        "{found:?}"
    );
    assert!(
        found[0]
            .line()
            .starts_with("large files could not be fetched")
    );
    assert_eq!(git(&remote, &["for-each-ref"]), before);
}
