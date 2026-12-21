use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::error::RepoError;
use crate::repo::Repo;
use crate::scaffold;

struct Copy(PathBuf);

impl Drop for Copy {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).expect("cleanup");
    }
}

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .args(args)
        .current_dir(dir)
        .output()
        .expect("git runs");
    assert!(out.status.success());
    String::from_utf8(out.stdout).expect("utf8")
}

fn copy_of_repo(label: &str) -> Copy {
    let root = PathBuf::from(
        git(
            Path::new(env!("CARGO_MANIFEST_DIR")),
            &["rev-parse", "--show-toplevel"],
        )
        .trim(),
    );
    let into =
        std::env::temp_dir().join(format!("plumage-scaffold-{}-{label}", std::process::id()));
    for file in git(
        &root,
        &["ls-files", "--cached", "--others", "--exclude-standard"],
    )
    .lines()
    {
        let from = root.join(file);
        if from.is_file() {
            let to = into.join(file);
            fs::create_dir_all(to.parent().expect("parent")).expect("mkdir");
            fs::copy(&from, &to).expect("copy");
        }
    }
    let into = into.canonicalize().expect("canonical path");
    git(&into, &["init", "--quiet"]);
    Copy(into)
}

#[test]
fn a_long_name_scaffolds_into_formatted_code_that_passes_the_rules() {
    let copy = copy_of_repo("long");
    let repo = Repo::at(copy.0.clone()).expect("repo loads");
    let dir = scaffold::adapter(&repo, "backend", "google-cloud-storage").expect("scaffolds");
    let lib = copy.0.join(dir).join("src/lib.rs");
    let formatted = Command::new("rustfmt")
        .args(["--edition", "2024", "--check"])
        .arg(&lib)
        .output()
        .expect("rustfmt runs");
    assert!(formatted.status.success());

    let repo = Repo::at(copy.0.clone()).expect("repo reloads");
    for (name, check) in crate::CHECKS {
        let violations = check(&repo).expect("check runs");
        assert!(violations.is_empty(), "{name}: {violations:?}");
    }
}

#[test]
fn a_name_whose_package_exists_is_refused() {
    let copy = copy_of_repo("exists");
    let repo = Repo::at(copy.0.clone()).expect("repo loads");
    scaffold::adapter(&repo, "client", "dummy-store").expect("scaffolds");
    fs::remove_dir_all(copy.0.join("crates/client/adapters/dummy-store")).expect("rm");
    let manifest_path = copy.0.join("Cargo.toml");
    let manifest = fs::read_to_string(&manifest_path).expect("read");
    let without_member = manifest.replace("  \"crates/client/adapters/dummy-store\",\n", "");
    fs::write(&manifest_path, without_member).expect("write");
    let repo = Repo::at(copy.0.clone()).expect("repo reloads");
    assert!(matches!(
        scaffold::adapter(&repo, "client", "dummy-store"),
        Err(RepoError::AlreadyExists { .. })
    ));
}
