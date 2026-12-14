use crate::config::Tag;
use crate::error::RepoError;
use crate::repo::Repo;
use crate::violation::Violation;

pub fn run(repo: &Repo) -> Result<Vec<Violation>, RepoError> {
    let template = repo.read(&repo.rules.clippy.pure_template)?;
    let mut out = Vec::new();
    for package in &repo.packages {
        let manifest_path = format!("{}/Cargo.toml", package.dir);
        let manifest: toml::Table =
            toml::from_str(&repo.read(&manifest_path)?).map_err(|source| RepoError::Toml {
                path: repo.root.join(&manifest_path),
                source,
            })?;
        let inherits_lints = manifest
            .get("lints")
            .and_then(|lints| lints.get("workspace"))
            .and_then(toml::Value::as_bool)
            .unwrap_or(false);
        let is_generated = repo
            .kind_of_dir(&package.dir)
            .is_some_and(|kind| kind.has(Tag::Generated));
        if !inherits_lints && !is_generated {
            out.push(Violation::new(
                "manifests",
                &manifest_path,
                format!("`{}` does not inherit the workspace lints", package.name),
                "Add `[lints]\\nworkspace = true` to the manifest. Lint levels are set only in the root Cargo.toml.",
            ));
        }

        let is_pure = repo
            .kind_of_dir(&package.dir)
            .is_some_and(|kind| kind.has(Tag::Pure));
        let clippy_path = format!("{}/clippy.toml", package.dir);
        if is_pure && (!repo.has_file(&clippy_path) || repo.read(&clippy_path)? != template) {
            out.push(Violation::new(
                "manifests",
                &clippy_path,
                format!("`{}` is a pure crate but its clippy.toml is missing or differs from the template", package.name),
                format!("Copy {} to {clippy_path}. To change what pure crates may call, edit the template instead.", repo.rules.clippy.pure_template),
            ));
        }
    }
    Ok(out)
}
