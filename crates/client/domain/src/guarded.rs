#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Guarded {
    patterns: Vec<String>,
}

impl Guarded {
    pub const RULES_FILE: &'static str = "tools/rules.toml";

    pub fn parse(rules: &str) -> Self {
        let mut inside_table = false;
        let mut inside_paths = false;
        let mut patterns = Vec::new();
        for line in rules.lines() {
            let line = line.trim();
            if inside_paths {
                patterns.extend(quoted(line));
                inside_paths = !line.contains(']');
            } else if line.starts_with('[') {
                inside_table = line == "[guarded]";
            } else if inside_table && let Some(rest) = line.strip_prefix("paths") {
                let list = rest.trim_start().trim_start_matches('=').trim_start();
                if let Some(items) = list.strip_prefix('[') {
                    patterns.extend(quoted(items));
                    inside_paths = !items.contains(']');
                }
            }
        }
        Self { patterns }
    }

    pub fn is_empty(&self) -> bool {
        self.patterns.is_empty()
    }

    pub fn among<'a>(&self, changed: impl IntoIterator<Item = &'a str>) -> Vec<&'a str> {
        changed
            .into_iter()
            .filter(|file| self.patterns.iter().any(|pattern| matches(pattern, file)))
            .collect()
    }
}

fn quoted(line: &str) -> Vec<String> {
    let line = line.split(']').next().unwrap_or(line);
    line.split('"')
        .skip(1)
        .step_by(2)
        .map(str::to_owned)
        .collect()
}

fn matches(pattern: &str, file: &str) -> bool {
    if let Some(dir) = pattern.strip_suffix('/') {
        file.strip_prefix(dir)
            .is_some_and(|rest| rest.starts_with('/'))
    } else if let Some(name) = pattern.strip_prefix("**/") {
        file == name || file.ends_with(&format!("/{name}"))
    } else {
        let mut wanted = pattern.split('/');
        let mut found = file.split('/');
        loop {
            match (wanted.next(), found.next()) {
                (None, None) => return true,
                (Some(want), Some(have)) if want == "*" || want == have => {}
                (Some(_) | None, Some(_) | None) => return false,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Guarded;

    const RULES: &str = r#"
[[kind]]
paths = ["crates/kernel"]

[guarded]
notify = ["owner"]
paths = [
  "tools/",
  "**/clippy.toml",
  "apps/*/AGENTS.md",
  "Cargo.toml",
]

[markdown]
allowed = [{ path = "README.md" }]
"#;

    #[test]
    fn only_the_guarded_tables_paths_are_read() {
        let guarded = Guarded::parse(RULES);
        assert_eq!(
            guarded.among(["crates/kernel/src/lib.rs", "Cargo.toml", "tools/rules.toml"]),
            ["Cargo.toml", "tools/rules.toml"]
        );
    }

    #[test]
    fn directories_basenames_and_one_segment_globs_match() {
        let guarded = Guarded::parse(RULES);
        let changed = [
            "tools/x",
            "clippy.toml",
            "crates/a/clippy.toml",
            "apps/tui/AGENTS.md",
            "Cargo.toml",
            "toolsx/a",
            "crates/a/Cargo.toml",
            "apps/tui/src/AGENTS.md",
            "AGENTS.md",
        ];
        assert_eq!(
            guarded.among(changed),
            [
                "tools/x",
                "clippy.toml",
                "crates/a/clippy.toml",
                "apps/tui/AGENTS.md",
                "Cargo.toml"
            ]
        );
    }

    #[test]
    fn a_single_line_list_is_read() {
        let guarded = Guarded::parse("[guarded]\npaths = [\"a/\", \"b\"]\n");
        assert_eq!(guarded.among(["a/x", "b", "c"]), ["a/x", "b"]);
    }

    #[test]
    fn text_without_a_guarded_table_guards_nothing() {
        let guarded = Guarded::parse("[markdown]\npaths = [\"a\"]\n");
        assert!(guarded.is_empty());
        assert_eq!(guarded.among(["a"]), [] as [&str; 0]);
        assert!(Guarded::default().is_empty());
    }
}
