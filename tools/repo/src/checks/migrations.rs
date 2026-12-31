use std::collections::BTreeMap;

use crate::repo::{Repo, has_extension};
use crate::violation::Violation;

pub fn run(repo: &Repo) -> Vec<Violation> {
    let rules = &repo.rules.migrations;
    let mut out = Vec::new();
    for folder in &rules.paths {
        for (number, files) in numbered_files(repo, folder) {
            if files.len() > 1 {
                let names = files
                    .iter()
                    .map(|file| format!("`{file}`"))
                    .collect::<Vec<_>>()
                    .join(", ");
                out.push(Violation::new(
                    "migrations",
                    folder,
                    format!("{names} all have migration number {number}"),
                    &rules.fix,
                ));
            }
        }
    }
    out
}

fn numbered_files<'a>(repo: &'a Repo, folder: &str) -> BTreeMap<u64, Vec<&'a str>> {
    let prefix = format!("{folder}/");
    let mut by_number: BTreeMap<u64, Vec<&str>> = BTreeMap::new();
    for file in &repo.files {
        let Some(name) = file.strip_prefix(&prefix) else {
            continue;
        };
        if name.contains('/') || !has_extension(file, "sql") {
            continue;
        }
        if let Some(number) = migration_number(name) {
            by_number.entry(number).or_default().push(file);
        }
    }
    by_number
}

fn migration_number(name: &str) -> Option<u64> {
    let (digits, _) = name.split_once('_')?;
    if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    digits.bytes().try_fold(0_u64, |number, byte| {
        number.checked_mul(10)?.checked_add(u64::from(byte - b'0'))
    })
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::run;
    use crate::config::Rules;
    use crate::repo::Repo;

    const SQLITE: &str = "crates/backend/adapters/sqlite/migrations";
    const POSTGRES: &str = "crates/backend/adapters/postgres/migrations";

    fn repo(files: &[&str]) -> Repo {
        let rules: Rules = toml::from_str(include_str!("../../../rules.toml")).unwrap();
        Repo {
            root: PathBuf::new(),
            rules,
            files: files.iter().map(|file| (*file).to_owned()).collect(),
            packages: Vec::new(),
        }
    }

    #[test]
    fn configured_folders_cover_sqlite_and_postgres() {
        let rules: Rules = toml::from_str(include_str!("../../../rules.toml")).unwrap();
        assert_eq!(rules.migrations.paths, [SQLITE, POSTGRES]);
    }

    #[test]
    fn names_both_files_that_share_a_number_in_sqlite() {
        let found = run(&repo(&[
            "crates/backend/adapters/sqlite/migrations/0053_aerie.sql",
            "crates/backend/adapters/sqlite/migrations/0053_listing.sql",
        ]));
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].location, SQLITE);
        assert!(found[0].problem.contains("0053_aerie.sql"));
        assert!(found[0].problem.contains("0053_listing.sql"));
        assert!(found[0].fix.contains("next free number"));
    }

    #[test]
    fn names_both_files_that_share_a_number_in_postgres() {
        let found = run(&repo(&[
            "crates/backend/adapters/postgres/migrations/0050_a.sql",
            "crates/backend/adapters/postgres/migrations/0050_b.sql",
        ]));
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].location, POSTGRES);
        assert!(found[0].problem.contains("0050_a.sql"));
        assert!(found[0].problem.contains("0050_b.sql"));
    }

    #[test]
    fn allows_distinct_numbers_and_the_same_number_in_different_databases() {
        let found = run(&repo(&[
            "crates/backend/adapters/sqlite/migrations/0053_aerie.sql",
            "crates/backend/adapters/postgres/migrations/0053_aerie.sql",
            "crates/backend/adapters/postgres/migrations/0054_wakes.sql",
        ]));
        assert_eq!(found, Vec::new());
    }

    #[test]
    fn ignores_nested_and_non_migration_files() {
        let found = run(&repo(&[
            "crates/backend/adapters/sqlite/migrations/notes/0053_a.sql",
            "crates/backend/adapters/sqlite/migrations/0053_b.txt",
            "crates/backend/adapters/sqlite/migrations/0053_c.sql",
        ]));
        assert_eq!(found, Vec::new());
    }
}
