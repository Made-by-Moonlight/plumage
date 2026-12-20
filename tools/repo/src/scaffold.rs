use std::fs;
use std::path::Path;

use crate::error::RepoError;
use crate::repo::{Repo, run};

const SIDES: [&str; 2] = ["backend", "client"];

pub fn adapter(repo: &Repo, side: &str, name: &str) -> Result<String, RepoError> {
    if !SIDES.contains(&side) {
        return Err(RepoError::BadSide {
            side: side.to_owned(),
        });
    }
    if !is_kebab(name) {
        return Err(RepoError::BadName {
            name: name.to_owned(),
        });
    }
    let dir = format!("crates/{side}/adapters/{name}");
    if repo.root.join(&dir).exists() {
        return Err(RepoError::AlreadyExists { path: dir });
    }
    let manifest = repo.read("Cargo.toml")?;
    let crate_name = format!("plumage-{side}-{name}");
    if manifest
        .lines()
        .any(|line| line.starts_with(&format!("{crate_name} =")))
    {
        return Err(RepoError::AlreadyExists { path: crate_name });
    }

    let values = Values {
        side,
        name,
        pascal: pascal(name),
    };
    for (template, target) in [
        ("tools/templates/adapter/Cargo.toml.tmpl", "Cargo.toml"),
        ("tools/templates/adapter/src/lib.rs.tmpl", "src/lib.rs"),
    ] {
        write(
            &repo.root.join(&dir).join(target),
            &values.fill(&repo.read(template)?),
        )?;
    }

    let manifest = register_member(&manifest, side, &dir);
    let manifest = register_dependency(&manifest, side, name, &dir);
    let manifest_path = repo.root.join("Cargo.toml");
    fs::write(&manifest_path, manifest).map_err(|source| RepoError::Write {
        path: manifest_path,
        source,
    })?;
    run(
        "cargo",
        &["metadata", "--format-version", "1", "--offline"],
        Some(&repo.root),
    )?;
    run("cargo", &["fmt", "-p", &crate_name], Some(&repo.root))?;
    Ok(dir)
}

struct Values<'a> {
    side: &'a str,
    name: &'a str,
    pascal: String,
}

impl Values<'_> {
    fn fill(&self, template: &str) -> String {
        template
            .replace("{{side}}", self.side)
            .replace("{{name}}", self.name)
            .replace("{{Name}}", &self.pascal)
    }
}

fn write(path: &Path, content: &str) -> Result<(), RepoError> {
    let parent = path.parent().unwrap_or(path);
    fs::create_dir_all(parent).map_err(|source| RepoError::Write {
        path: parent.to_owned(),
        source,
    })?;
    fs::write(path, content).map_err(|source| RepoError::Write {
        path: path.to_owned(),
        source,
    })
}

fn is_kebab(name: &str) -> bool {
    !name.is_empty()
        && name.split('-').all(|part| {
            part.chars().next().is_some_and(|c| c.is_ascii_lowercase())
                && part
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
        })
}

fn pascal(name: &str) -> String {
    name.split('-')
        .flat_map(|part| {
            let mut chars = part.chars();
            chars
                .next()
                .map(|first| first.to_ascii_uppercase())
                .into_iter()
                .chain(chars)
        })
        .collect()
}

fn insert_after_last(manifest: &str, prefix: &str, line: &str) -> String {
    let mut lines: Vec<&str> = manifest.lines().collect();
    let position = lines
        .iter()
        .rposition(|existing| existing.trim_start().starts_with(prefix))
        .map_or(lines.len(), |index| index + 1);
    lines.insert(position, line);
    let mut out = lines.join("\n");
    out.push('\n');
    out
}

fn register_member(manifest: &str, side: &str, dir: &str) -> String {
    insert_after_last(
        manifest,
        &format!("\"crates/{side}/adapters/"),
        &format!("  \"{dir}\","),
    )
}

fn register_dependency(manifest: &str, side: &str, name: &str, dir: &str) -> String {
    insert_after_last(
        manifest,
        &format!("plumage-{side}-"),
        &format!("plumage-{side}-{name} = {{ path = \"{dir}\" }}"),
    )
}

#[cfg(test)]
mod tests {
    use super::{Values, is_kebab, pascal, register_dependency, register_member};

    #[test]
    fn accepts_only_lowercase_kebab_names() {
        assert!(is_kebab("redis-queue"));
        assert!(is_kebab("s3"));
        assert!(!is_kebab(""));
        assert!(!is_kebab("Redis"));
        assert!(!is_kebab("redis_queue"));
        assert!(!is_kebab("-redis"));
        assert!(!is_kebab("3d"));
    }

    #[test]
    fn turns_kebab_into_pascal() {
        assert_eq!(pascal("redis-queue"), "RedisQueue");
        assert_eq!(pascal("s3"), "S3");
    }

    #[test]
    fn fills_every_placeholder() {
        let values = Values {
            side: "client",
            name: "redis",
            pascal: pascal("redis"),
        };
        assert_eq!(
            values.fill("plumage-{{side}}-{{name}} {{Name}}Error"),
            "plumage-client-redis RedisError"
        );
    }

    #[test]
    fn registers_member_after_its_siblings() {
        let manifest =
            "members = [\n  \"crates/client/adapters/git\",\n  \"crates/client/bridge\",\n]\n";
        assert_eq!(
            register_member(manifest, "client", "crates/client/adapters/redis"),
            "members = [\n  \"crates/client/adapters/git\",\n  \"crates/client/adapters/redis\",\n  \"crates/client/bridge\",\n]\n"
        );
    }

    #[test]
    fn registers_dependency_after_its_siblings() {
        let manifest = "plumage-client-git = { path = \"crates/client/adapters/git\" }\nplumage-roost = { path = \"apps/roost\" }\n";
        assert_eq!(
            register_dependency(manifest, "client", "redis", "crates/client/adapters/redis"),
            "plumage-client-git = { path = \"crates/client/adapters/git\" }\nplumage-client-redis = { path = \"crates/client/adapters/redis\" }\nplumage-roost = { path = \"apps/roost\" }\n"
        );
    }
}
