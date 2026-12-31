use std::collections::BTreeSet;

use serde::Deserialize;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rules {
    #[serde(rename = "banned_crate", default)]
    pub banned_crates: Vec<BannedCrate>,
    #[serde(rename = "kind")]
    pub kinds: Vec<Kind>,
    pub comments: CommentRules,
    pub generated: GeneratedRules,
    pub errors: ErrorRules,
    pub harness_specific: HarnessSpecificRules,
    pub clippy: ClippyRules,
    pub migrations: MigrationRules,
    pub apps: AppRules,
    pub markdown: MarkdownRules,
    pub guarded: GuardedRules,
    #[serde(rename = "dart_package", default)]
    pub dart_packages: Vec<DartPackage>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BannedCrate {
    pub name: String,
    pub fix: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Kind {
    pub name: String,
    pub paths: Vec<String>,
    pub may_use: Vec<String>,
    #[serde(default)]
    pub dev_may_use: Vec<String>,
    pub external: Vec<String>,
    #[serde(default)]
    pub tags: BTreeSet<Tag>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Tag {
    Pure,
    ErrorEnumsTested,
    FromAttrBanned,
    Generated,
}

impl Kind {
    pub fn matches(&self, dir: &str) -> bool {
        self.paths.iter().any(|pattern| path_matches(pattern, dir))
    }

    pub fn has(&self, tag: Tag) -> bool {
        self.tags.contains(&tag)
    }

    pub fn allows_external(&self, name: &str) -> bool {
        self.external
            .iter()
            .any(|allowed| allowed == "*" || allowed == name)
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CommentRules {
    pub allowed_prefixes: Vec<String>,
    pub doc_comments_allowed_in: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GeneratedRules {
    pub paths: Vec<String>,
}

impl GeneratedRules {
    pub fn covers(&self, file: &str) -> bool {
        self.paths
            .iter()
            .any(|prefix| file.starts_with(prefix.as_str()))
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ErrorRules {
    pub box_dyn_error_allowed_in: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HarnessSpecificRules {
    pub banned_in: Vec<String>,
    pub names: Vec<String>,
    pub fix: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClippyRules {
    pub pure_template: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MigrationRules {
    pub paths: Vec<String>,
    pub fix: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AppRules {
    pub required_recipes: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GuardedRules {
    pub notify: Vec<String>,
    pub paths: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MarkdownRules {
    pub extensions: Vec<String>,
    pub allowed: Vec<MarkdownFile>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MarkdownFile {
    pub path: String,
    pub max_lines: Option<usize>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DartPackage {
    pub path: String,
    pub banned_dependencies: Vec<String>,
    pub banned_imports: Vec<String>,
    pub fix: String,
}

pub fn path_matches(pattern: &str, dir: &str) -> bool {
    let pattern: Vec<&str> = pattern.split('/').collect();
    let dir: Vec<&str> = dir.split('/').collect();
    pattern.len() == dir.len()
        && pattern
            .iter()
            .zip(&dir)
            .all(|(expected, actual)| *expected == "*" || expected == actual)
}

#[cfg(test)]
mod tests {
    use super::{GeneratedRules, path_matches};

    #[test]
    fn generated_paths_cover_files_under_them() {
        let rules = GeneratedRules {
            paths: vec![
                "packages/core_bridge/lib/src/generated/".to_owned(),
                "crates/client/bridge/src/frb_generated.rs".to_owned(),
            ],
        };
        assert!(rules.covers("packages/core_bridge/lib/src/generated/api.dart"));
        assert!(rules.covers("crates/client/bridge/src/frb_generated.rs"));
        assert!(!rules.covers("crates/client/bridge/src/api.rs"));
    }

    #[test]
    fn star_matches_exactly_one_segment() {
        assert!(path_matches(
            "crates/backend/adapters/*",
            "crates/backend/adapters/postgres"
        ));
        assert!(!path_matches(
            "crates/backend/adapters/*",
            "crates/backend/adapters"
        ));
        assert!(!path_matches(
            "crates/backend/adapters/*",
            "crates/backend/adapters/a/b"
        ));
    }

    #[test]
    fn literal_patterns_match_only_themselves() {
        assert!(path_matches("crates/kernel", "crates/kernel"));
        assert!(!path_matches("crates/kernel", "crates/kernel2"));
    }
}
