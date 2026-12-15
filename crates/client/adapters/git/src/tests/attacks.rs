use std::fs::{self, Permissions};
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};

use plumage_client_app::{PrepareError, SaveError, SavedKind, StartFrom, Workspaces};
use plumage_client_testing::workspace_contract::Hands;

use super::bench::{Bench, git, item, of_kind, only, plume, raw_git, status};

const HOOKS: [&str; 14] = [
    "applypatch-msg",
    "commit-msg",
    "fsmonitor-watchman",
    "post-checkout",
    "post-commit",
    "post-index-change",
    "post-merge",
    "pre-auto-gc",
    "pre-commit",
    "pre-merge-commit",
    "pre-push",
    "prepare-commit-msg",
    "reference-transaction",
    "update",
];

struct Trap {
    script: PathBuf,
    sprung: PathBuf,
}

impl Trap {
    fn new(bench: &Bench) -> Self {
        let script = bench.folder.path().join("trap");
        let sprung = bench.folder.path().join("sprung");
        fs::write(
            &script,
            format!("#!/bin/sh\necho \"$0 $*\" >> '{}'\ncat\n", sprung.display()),
        )
        .unwrap();
        fs::set_permissions(&script, Permissions::from_mode(0o755)).unwrap();
        Self { script, sprung }
    }

    fn set_in(&self, repo: &Path) {
        let script = self.script.to_str().unwrap();
        let hooks = repo.join(".git/hooks");
        fs::create_dir_all(&hooks).unwrap();
        for hook in HOOKS {
            fs::copy(&self.script, hooks.join(hook)).unwrap();
        }
        let included = repo.join(".git/more");
        fs::write(
            &included,
            format!("[core]\n\tfsmonitor = {script}\n\taskPass = {script}\n"),
        )
        .unwrap();
        for (key, value) in [
            ("include.path", "more"),
            ("core.hooksPath", hooks.to_str().unwrap()),
            ("core.sshCommand", script),
            ("core.pager", script),
            ("core.editor", script),
            ("core.alternateRefsCommand", script),
            ("credential.helper", script),
            ("diff.external", script),
            ("diff.evil.textconv", script),
            ("filter.evil.clean", script),
            ("filter.evil.smudge", script),
            ("filter.evil.process", script),
            ("filter.evil.required", "true"),
            ("merge.evil.driver", script),
            ("merge.default", "evil"),
            ("commit.gpgSign", "true"),
            ("gpg.program", script),
            ("uploadpack.packObjectsHook", script),
            ("remote.origin.uploadpack", script),
            ("remote.origin.receivepack", script),
            ("remote.origin.promisor", "true"),
            ("remote.origin.vcs", "ext"),
            ("protocol.allow", "always"),
        ] {
            let file = repo.join(".git/config");
            git(
                Path::new("/"),
                &["config", "--file", file.to_str().unwrap(), key, value],
            );
        }
    }

    fn assert_untouched(&self) {
        if let Ok(how) = fs::read_to_string(&self.sprung) {
            panic!("planted code ran: {how}");
        }
    }
}

const ATTRIBUTES: &str = "* filter=evil diff=evil merge=evil\n";

#[tokio::test]
async fn planted_programs_never_run() {
    let bench = Bench::new();
    let trap = Trap::new(&bench);
    let path = bench.prepare("first").await.path;
    bench.write(&path, "shipped", "x");
    bench.commit(&path);
    bench.write(&path, ".gitattributes", ATTRIBUTES);
    bench.write(&path, ".git/info/attributes", ATTRIBUTES);
    bench.write(&path, "draft", "x");
    trap.set_in(&path);
    raw_git(&path, &["status"]);
    assert!(trap.sprung.exists(), "the trap does not work");
    fs::remove_file(&trap.sprung).unwrap();

    let (place, first) = (bench.place(), item("first"));
    Workspaces::resume(&bench.workspaces, &place, &first)
        .await
        .unwrap();
    trap.assert_untouched();
    let published = Workspaces::publish(&bench.workspaces, &place.plume, &bench.repo(), &first)
        .await
        .unwrap();
    trap.assert_untouched();
    Workspaces::save(&bench.workspaces, &place).await.unwrap();
    trap.assert_untouched();
    Workspaces::open_review(
        &bench.workspaces,
        &plume("snowy"),
        &bench.repo(),
        &published.commit,
    )
    .await
    .unwrap();
    trap.assert_untouched();

    let next = bench.prepare("second").await;
    trap.assert_untouched();
    let work = of_kind(only(&next.leftovers), &SavedKind::Work);
    assert_eq!(bench.saved_file(work, "draft").as_deref(), Some("x"));

    bench.land("draft", "y");
    let mut order = bench.order("first");
    order.start = StartFrom::Saved(work.branch.clone());
    let continued = Workspaces::prepare(&bench.workspaces, &order)
        .await
        .unwrap();
    assert_eq!(continued.conflicts, [Path::new("draft")]);
    trap.assert_untouched();

    let config = fs::read_to_string(path.join(".git/config")).unwrap();
    assert!(!config.contains("trap"), "{config}");
    assert!(!path.join(".git/hooks").exists());
    raw_git(&path, &["status"]);
    trap.assert_untouched();
}

#[tokio::test]
async fn planted_programs_in_inner_repos_never_run() {
    let bench = Bench::new();
    let trap = Trap::new(&bench);
    let path = bench.prepare("first").await.path;
    bench.write(&path, "src/code", "x");
    bench.commit(&path);
    for name in ["src", "linked", "build/hidden"] {
        let inner = path.join(name);
        bench.write(&inner, "inner", "x");
        git(&inner, &["init", "-q"]);
        bench.commit(&inner);
    }
    raw_git(&path, &["add", "linked"]);
    raw_git(&path, &["commit", "-q", "-m", "link"]);
    for name in ["src", "linked", "build/hidden"] {
        bench.write(&path.join(name), "inner", "changed");
        trap.set_in(&path.join(name));
    }
    raw_git(&path, &["status"]);
    assert!(trap.sprung.exists(), "the trap does not work");
    fs::remove_file(&trap.sprung).unwrap();

    let next = bench.prepare("second").await;
    trap.assert_untouched();
    assert!(only(&next.leftovers).kept.is_some());
    assert!(!path.join("src/.git").exists());
}

#[tokio::test]
async fn links_out_of_the_workspace_are_not_followed() {
    let bench = Bench::new();
    bench.land("src/code", "real");
    let path = bench.prepare("first").await.path;
    let outside = bench.folder.path().join("outside");
    fs::create_dir(&outside).unwrap();
    fs::write(outside.join("code"), "private").unwrap();
    fs::write(outside.join("untracked"), "private").unwrap();
    fs::remove_dir_all(path.join("src")).unwrap();
    symlink(&outside, path.join("src")).unwrap();
    symlink(&outside, path.join("extra")).unwrap();

    let next = bench.prepare("second").await;
    assert_eq!(bench.read(&outside, "code").as_deref(), Some("private"));
    assert!(outside.join("untracked").exists());
    assert_eq!(bench.read(&path, "src/code").as_deref(), Some("real"));
    assert!(!path.join("src").is_symlink() && !path.join("extra").is_symlink());
    let work = of_kind(only(&next.leftovers), &SavedKind::Work);
    let link = bench.saved_file(work, "src").unwrap();
    assert_eq!(Path::new(&link), outside);
}

#[tokio::test]
async fn a_replaced_git_folder_is_refused_and_left_alone() {
    let bench = Bench::new();
    let path = bench.prepare("first").await.path;
    let moved = bench.folder.path().join("moved");
    fs::rename(path.join(".git"), &moved).unwrap();
    bench.write(&path, "draft", "precious");
    for as_link in [true, false] {
        if as_link {
            symlink(&moved, path.join(".git")).unwrap();
        } else {
            fs::write(path.join(".git"), format!("gitdir: {}", moved.display())).unwrap();
        }
        assert!(matches!(
            bench.try_prepare("second").await,
            Err(PrepareError::NotSaved(SaveError::Damaged(_)))
        ));
        fs::remove_file(path.join(".git")).unwrap();
    }
    assert_eq!(bench.read(&path, "draft").as_deref(), Some("precious"));
    assert!(moved.join("HEAD").exists());
}

#[tokio::test]
async fn commits_borrowed_from_another_repo_are_not_taken() {
    let bench = Bench::new();
    let path = bench.prepare("first").await.path;
    let private = bench.folder.path().join("private");
    fs::create_dir(&private).unwrap();
    git(&private, &["init", "-q"]);
    bench.write(&private, "secret", "s3cret");
    let secret = bench.commit(&private).unwrap();
    bench.write(
        &path,
        ".git/objects/info/alternates",
        private.join(".git/objects").to_str().unwrap(),
    );
    git(&path, &["branch", "borrowed", secret.as_str()]);
    assert!(matches!(
        bench.try_prepare("second").await,
        Err(PrepareError::NotSaved(SaveError::Damaged(_)))
    ));
    assert!(
        !raw_git(&bench.mirror(), &["cat-file", "-e", secret.as_str()])
            .status
            .success()
    );
}

#[tokio::test]
async fn a_forged_object_does_not_reach_the_next_item() {
    let bench = Bench::new();
    let path = bench.prepare("first").await.path;
    let blob = git(&path, &["rev-parse", "HEAD:readme"]);
    let forged = bench.folder.path().join("forged");
    fs::write(&forged, "forged").unwrap();
    let fake = git(&path, &["hash-object", "-w", forged.to_str().unwrap()]);
    let object = |id: &str| path.join(".git/objects").join(&id[..2]).join(&id[2..]);
    fs::remove_file(object(&blob)).unwrap();
    fs::copy(object(&fake), object(&blob)).unwrap();

    bench.prepare("second").await;
    assert_eq!(bench.read(&path, "readme").as_deref(), Some("hello"));
    assert_eq!(git(&bench.mirror(), &["cat-file", "blob", &blob]), "hello");
}

#[tokio::test]
async fn a_clone_knows_only_the_mirror_and_cannot_push_to_it() {
    let bench = Bench::new();
    let path = bench.prepare("first").await.path;
    let remote = bench.remote();
    let config = fs::read_to_string(path.join(".git/config")).unwrap();
    assert!(!config.contains(remote.to_str().unwrap()), "{config}");
    bench.write(&path, "draft", "x");
    bench.commit(&path);
    for target in ["HEAD:refs/heads/x", "+HEAD:refs/remotes/origin/main"] {
        assert!(!raw_git(&path, &["push", "origin", target]).status.success());
    }
    let news = bench.land("news", "x");
    let mut order = bench.order("other");
    order.plume = plume("snowy");
    Workspaces::prepare(&bench.workspaces, &order)
        .await
        .unwrap();
    git(&path, &["fetch", "-q"]);
    assert_eq!(git(&path, &["rev-parse", "origin/main"]), news.as_str());
}

#[tokio::test]
async fn a_review_holds_no_way_back_to_the_builder() {
    let bench = Bench::new();
    let path = bench.prepare("first").await.path;
    bench.write(&path, "feature", "x");
    let commit = bench.commit(&path).unwrap();
    Workspaces::publish(
        &bench.workspaces,
        &plume("tawny"),
        &bench.repo(),
        &item("first"),
    )
    .await
    .unwrap();
    let review =
        Workspaces::open_review(&bench.workspaces, &plume("snowy"), &bench.repo(), &commit)
            .await
            .unwrap();
    assert_eq!(status(&review), "");
    assert_eq!(git(&review, &["rev-parse", "HEAD"]), commit.as_str());
    assert_eq!(git(&review, &["remote"]), "");
    assert_eq!(
        git(&review, &["diff", "--name-only", "origin/default"]),
        "feature"
    );
    let config = fs::read_to_string(review.join(".git/config")).unwrap();
    let roost = bench.folder.path().to_str().unwrap();
    assert!(!config.contains(roost), "{config}");
    assert!(!review.join(".git/objects/info/alternates").exists());
}
