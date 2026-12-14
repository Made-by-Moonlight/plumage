use std::collections::BTreeSet;

use crate::error::RepoError;
use crate::repo::Repo;
use crate::violation::Violation;

pub fn run(repo: &Repo) -> Result<Vec<Violation>, RepoError> {
    let apps: BTreeSet<&str> = repo
        .files
        .iter()
        .filter_map(|file| {
            let mut parts = file.splitn(3, '/');
            match (parts.next(), parts.next(), parts.next()) {
                (Some("apps"), Some(app), Some(_)) => Some(app),
                _ => None,
            }
        })
        .collect();

    let root_justfile = repo.read("justfile")?;
    let mut out = Vec::new();
    for app in apps {
        let justfile = format!("apps/{app}/justfile");
        if !repo.has_file(&justfile) {
            out.push(Violation::new(
                "apps",
                format!("apps/{app}"),
                format!("app `{app}` has no justfile"),
                format!(
                    "Add {justfile} with the recipes: {}.",
                    repo.rules.apps.required_recipes.join(", ")
                ),
            ));
            continue;
        }
        let recipes = recipe_names(&repo.read(&justfile)?);
        for required in &repo.rules.apps.required_recipes {
            if !recipes.contains(required.as_str()) {
                out.push(Violation::new(
                    "apps",
                    &justfile,
                    format!("app `{app}` has no `{required}` recipe"),
                    format!(
                        "Every app provides {}, so agents can work on any app the same way.",
                        repo.rules.apps.required_recipes.join(", ")
                    ),
                ));
            }
        }
        if !root_justfile
            .lines()
            .any(|line| line.starts_with(&format!("mod {app} ")))
        {
            out.push(Violation::new(
                "apps",
                "justfile",
                format!("app `{app}` is not registered in the root justfile"),
                format!("Add `mod {app} '{justfile}'` to the root justfile."),
            ));
        }
    }
    Ok(out)
}

fn recipe_names(justfile: &str) -> BTreeSet<String> {
    justfile
        .lines()
        .filter(|line| !line.starts_with([' ', '\t', '#', '[']) && !line.contains(":="))
        .filter_map(|line| line.split_once(':'))
        .filter_map(|(head, _)| head.split_whitespace().next())
        .map(|name| name.trim_start_matches('@').to_owned())
        .filter(|name| !matches!(name.as_str(), "set" | "mod" | "import" | "alias" | "export"))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::recipe_names;

    #[test]
    fn finds_recipes_and_ignores_settings_and_bodies() {
        let justfile = "set shell := [\"bash\"]\n\ncheck:\n    cargo check\n\nrun *args: build\n    echo hi: there\n@verify:\n";
        let names = recipe_names(justfile);
        assert_eq!(
            names.into_iter().collect::<Vec<_>>(),
            vec!["check", "run", "verify"]
        );
    }
}
