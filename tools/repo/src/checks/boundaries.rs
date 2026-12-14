use crate::config::Kind;
use crate::repo::{DepKind, Package, Repo};
use crate::violation::Violation;

pub fn run(repo: &Repo) -> Vec<Violation> {
    let mut out = Vec::new();
    for package in &repo.packages {
        let Some(kind) = repo.kind_of_dir(&package.dir) else {
            out.push(Violation::new(
                "boundaries",
                format!("{}/Cargo.toml", package.dir),
                format!("crate `{}` does not belong to any kind", package.name),
                "Put the crate in a directory covered by a [[kind]] in tools/rules.toml, or add a kind that says what it may depend on.",
            ));
            continue;
        };
        out.extend(check_package(repo, package, kind));
    }
    out
}

fn check_package(repo: &Repo, package: &Package, kind: &Kind) -> Vec<Violation> {
    let location = format!("{}/Cargo.toml", package.dir);
    let mut out = Vec::new();
    for dep in &package.deps {
        if let Some(banned) = repo
            .rules
            .banned_crates
            .iter()
            .find(|banned| banned.name == dep.name)
        {
            out.push(Violation::new(
                "banned-crate",
                &location,
                format!(
                    "`{}` depends on `{}`, which is banned",
                    package.name, dep.name
                ),
                &banned.fix,
            ));
            continue;
        }
        if dep.workspace {
            let Some(dep_kind) = repo
                .packages
                .iter()
                .find(|candidate| candidate.name == dep.name)
                .and_then(|candidate| repo.kind_of_dir(&candidate.dir))
            else {
                continue;
            };
            let allowed = kind.may_use.contains(&dep_kind.name)
                || (dep.kind == DepKind::Dev && kind.dev_may_use.contains(&dep_kind.name));
            if !allowed {
                out.push(Violation::new(
                    "boundaries",
                    &location,
                    format!(
                        "`{}` ({}) may not depend on `{}` ({})",
                        package.name, kind.name, dep.name, dep_kind.name
                    ),
                    format!(
                        "{} may use: [{}]. Dependencies point inward: define a port trait in the app crate and implement it in an adapter, or move the code to the layer that owns it.",
                        kind.name,
                        kind.may_use.join(", ")
                    ),
                ));
            }
        } else if dep.kind == DepKind::Normal && !kind.allows_external(&dep.name) {
            out.push(Violation::new(
                "boundaries",
                &location,
                format!(
                    "`{}` ({}) may not use external crate `{}`",
                    package.name, kind.name, dep.name
                ),
                format!(
                    "{} crates stay free of I/O and frameworks; allowed external crates: [{}]. Move I/O behind a port. Only if `{}` is pure, add it to `external` for this kind in tools/rules.toml.",
                    kind.name,
                    kind.external.join(", "),
                    dep.name
                ),
            ));
        }
    }
    out
}
