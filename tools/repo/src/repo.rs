use std::path::{Path, PathBuf};
use std::process::Command;

use serde::Deserialize;

use crate::config::{Kind, Rules};
use crate::error::RepoError;

const RULES_PATH: &str = "tools/rules.toml";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DepKind {
    Normal,
    Dev,
    Build,
}

#[derive(Debug)]
pub struct Dep {
    pub name: String,
    pub kind: DepKind,
    pub workspace: bool,
}

#[derive(Debug)]
pub struct Package {
    pub name: String,
    pub dir: String,
    pub deps: Vec<Dep>,
}

pub struct Repo {
    pub root: PathBuf,
    pub rules: Rules,
    pub files: Vec<String>,
    pub packages: Vec<Package>,
}

pub fn has_extension(file: &str, extension: &str) -> bool {
    Path::new(file)
        .extension()
        .is_some_and(|actual| actual.eq_ignore_ascii_case(extension))
}

impl Repo {
    pub fn load() -> Result<Self, RepoError> {
        Self::at(PathBuf::from(
            run("git", &["rev-parse", "--show-toplevel"], None)?.trim(),
        ))
    }

    pub fn at(root: PathBuf) -> Result<Self, RepoError> {
        let rules_path = root.join(RULES_PATH);
        let rules = toml::from_str(&read(&rules_path)?).map_err(|source| RepoError::Toml {
            path: rules_path,
            source,
        })?;
        let files = run(
            "git",
            &["ls-files", "--cached", "--others", "--exclude-standard"],
            Some(&root),
        )?
        .lines()
        .filter(|file| root.join(file).is_file())
        .map(str::to_owned)
        .collect();
        let packages = load_packages(&root)?;
        Ok(Self {
            root,
            rules,
            files,
            packages,
        })
    }

    pub fn read(&self, relative: &str) -> Result<String, RepoError> {
        read(&self.root.join(relative))
    }

    pub fn read_lossy(&self, relative: &str) -> Result<String, RepoError> {
        let path = self.root.join(relative);
        match std::fs::read(&path) {
            Ok(bytes) => Ok(String::from_utf8_lossy(&bytes).into_owned()),
            Err(source) => Err(RepoError::Read { path, source }),
        }
    }

    pub fn kind_of_dir(&self, dir: &str) -> Option<&Kind> {
        self.rules.kinds.iter().find(|kind| kind.matches(dir))
    }

    pub fn package_of_file(&self, file: &str) -> Option<&Package> {
        self.packages
            .iter()
            .filter(|package| file.starts_with(&format!("{}/", package.dir)))
            .max_by_key(|package| package.dir.len())
    }

    pub fn has_file(&self, relative: &str) -> bool {
        self.files.iter().any(|file| file == relative)
    }
}

#[derive(Deserialize)]
struct Metadata {
    packages: Vec<MetaPackage>,
}

#[derive(Deserialize)]
struct MetaPackage {
    name: String,
    manifest_path: PathBuf,
    dependencies: Vec<MetaDep>,
}

#[derive(Deserialize)]
struct MetaDep {
    name: String,
    kind: Option<String>,
    path: Option<PathBuf>,
}

fn load_packages(root: &Path) -> Result<Vec<Package>, RepoError> {
    let json = run(
        "cargo",
        &[
            "metadata",
            "--no-deps",
            "--format-version",
            "1",
            "--offline",
        ],
        Some(root),
    )?;
    let metadata: Metadata =
        serde_json::from_str(&json).map_err(|source| RepoError::Metadata { source })?;
    Ok(metadata
        .packages
        .into_iter()
        .map(|package| Package {
            dir: relative_dir(root, &package.manifest_path),
            name: package.name,
            deps: package
                .dependencies
                .into_iter()
                .map(|dep| Dep {
                    kind: match dep.kind.as_deref() {
                        Some("dev") => DepKind::Dev,
                        Some("build") => DepKind::Build,
                        Some(_) | None => DepKind::Normal,
                    },
                    workspace: dep.path.is_some(),
                    name: dep.name,
                })
                .collect(),
        })
        .collect())
}

fn relative_dir(root: &Path, manifest: &Path) -> String {
    let dir = manifest.parent().unwrap_or(manifest);
    dir.strip_prefix(root)
        .unwrap_or(dir)
        .to_string_lossy()
        .replace('\\', "/")
}

fn read(path: &Path) -> Result<String, RepoError> {
    std::fs::read_to_string(path).map_err(|source| RepoError::Read {
        path: path.to_owned(),
        source,
    })
}

pub fn run(program: &str, args: &[&str], dir: Option<&Path>) -> Result<String, RepoError> {
    let command = format!("{program} {}", args.join(" "));
    let mut process = Command::new(program);
    process.args(args);
    if let Some(dir) = dir {
        process.current_dir(dir);
    }
    let output = process.output().map_err(|source| RepoError::Spawn {
        command: command.clone(),
        source,
    })?;
    if !output.status.success() {
        return Err(RepoError::CommandFailed {
            command,
            stderr: String::from_utf8_lossy(&output.stderr).trim().to_owned(),
        });
    }
    String::from_utf8(output.stdout).map_err(|source| RepoError::NotUtf8 { command, source })
}
