use crate::config::DartPackage;
use crate::error::RepoError;
use crate::repo::{Repo, has_extension};
use crate::violation::Violation;

pub fn run(repo: &Repo) -> Result<Vec<Violation>, RepoError> {
    let mut out = Vec::new();
    for package in &repo.rules.dart_packages {
        let pubspec_path = format!("{}/pubspec.yaml", package.path);
        if !repo.has_file(&pubspec_path) {
            out.push(Violation::new(
                "dart",
                &pubspec_path,
                format!(
                    "configured Dart package `{}` has no pubspec.yaml",
                    package.path
                ),
                "Create the package or remove its [[dart_package]] entry from tools/rules.toml.",
            ));
            continue;
        }
        out.extend(check_dependencies(repo, package, &pubspec_path)?);
        out.extend(check_imports(repo, package)?);
    }
    Ok(out)
}

fn check_dependencies(
    repo: &Repo,
    package: &DartPackage,
    pubspec_path: &str,
) -> Result<Vec<Violation>, RepoError> {
    let pubspec: serde_norway::Value =
        serde_norway::from_str(&repo.read(pubspec_path)?).map_err(|source| RepoError::Yaml {
            path: repo.root.join(pubspec_path),
            source,
        })?;
    let Some(dependencies) = pubspec
        .get("dependencies")
        .and_then(serde_norway::Value::as_mapping)
    else {
        return Ok(Vec::new());
    };
    Ok(dependencies
        .keys()
        .filter_map(serde_norway::Value::as_str)
        .filter(|name| {
            package
                .banned_dependencies
                .iter()
                .any(|banned| banned == name)
        })
        .map(|name| {
            Violation::new(
                "dart",
                pubspec_path,
                format!(
                    "`{}` depends on `{name}`, which is banned there",
                    package.path
                ),
                &package.fix,
            )
        })
        .collect())
}

fn check_imports(repo: &Repo, package: &DartPackage) -> Result<Vec<Violation>, RepoError> {
    let lib = format!("{}/lib/", package.path);
    let mut out = Vec::new();
    for file in repo
        .files
        .iter()
        .filter(|file| file.starts_with(&lib) && has_extension(file, "dart"))
    {
        for (index, line) in repo.read(file)?.lines().enumerate() {
            if let Some(uri) = imported_uri(line)
                && package.banned_imports.iter().any(|banned| banned == uri)
            {
                out.push(Violation::new(
                    "dart",
                    format!("{file}:{}", index + 1),
                    format!("`{uri}` may not be imported in `{}`", package.path),
                    &package.fix,
                ));
            }
        }
    }
    Ok(out)
}

fn imported_uri(line: &str) -> Option<&str> {
    let rest = line
        .trim_start()
        .strip_prefix("import ")
        .or_else(|| line.trim_start().strip_prefix("export "))?
        .trim_start();
    let quote = rest.chars().next().filter(|c| *c == '\'' || *c == '"')?;
    let rest = rest.get(1..)?;
    rest.split(quote).next()
}

#[cfg(test)]
mod tests {
    use super::imported_uri;

    #[test]
    fn reads_the_uri_of_imports_and_exports() {
        assert_eq!(imported_uri("import 'dart:io';"), Some("dart:io"));
        assert_eq!(
            imported_uri("  export \"package:a/b.dart\" show C;"),
            Some("package:a/b.dart")
        );
        assert_eq!(imported_uri("final importance = 1;"), None);
    }
}
