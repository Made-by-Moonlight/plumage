use crate::config::{GuardedRules, path_matches};
use crate::error::RepoError;
use crate::repo::{self, Repo};

const MAX_DIFF_CHARS: usize = 50_000;

pub fn report(repo: &Repo, base: &str) -> Result<Option<String>, RepoError> {
    let range = format!("{base}...HEAD");
    let changed = repo::run("git", &["diff", "--name-only", &range], Some(&repo.root))?;
    let guarded: Vec<&str> = changed
        .lines()
        .filter(|file| is_guarded(&repo.rules.guarded, file))
        .collect();
    if guarded.is_empty() {
        return Ok(None);
    }
    let mut args = vec!["diff", range.as_str(), "--"];
    args.extend(&guarded);
    let diff = repo::run("git", &args, Some(&repo.root))?;
    Ok(Some(render(&repo.rules.guarded, &guarded, &diff)))
}

pub fn is_guarded(rules: &GuardedRules, file: &str) -> bool {
    rules.paths.iter().any(|pattern| {
        if let Some(dir) = pattern.strip_suffix('/') {
            file.starts_with(&format!("{dir}/"))
        } else if let Some(name) = pattern.strip_prefix("**/") {
            file == name || file.ends_with(&format!("/{name}"))
        } else {
            path_matches(pattern, file)
        }
    })
}

pub fn render(rules: &GuardedRules, files: &[&str], diff: &str) -> String {
    let mentions: Vec<String> = rules
        .notify
        .iter()
        .map(|login| format!("@{login}"))
        .collect();
    let file_list: String = files.iter().flat_map(|file| ["- `", file, "`\n"]).collect();
    let (shown, truncated) = truncate(diff, MAX_DIFF_CHARS);
    let fence = "`".repeat(longest_backtick_run(shown).max(2) + 1);
    let note = if truncated {
        "\n_Diff truncated; run `just guarded-diff` locally for the rest._\n"
    } else {
        ""
    };
    format!(
        "### ⚠️ Guarded files changed\n\n\
         cc {mentions}\n\n\
         These files define the rules agents are held to. Check each change is intended, \
         not a way around a failing check.\n\n\
         {file_list}\n\
         {fence}diff\n{shown}\n{fence}\n{note}",
        mentions = mentions.join(" "),
        shown = shown.trim_end(),
    )
}

fn truncate(text: &str, max_chars: usize) -> (&str, bool) {
    match text.char_indices().nth(max_chars) {
        Some((cut, _)) => (text.get(..cut).unwrap_or(text), true),
        None => (text, false),
    }
}

fn longest_backtick_run(text: &str) -> usize {
    text.split(|c| c != '`').map(str::len).max().unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::{is_guarded, render, truncate};
    use crate::config::GuardedRules;

    fn rules() -> GuardedRules {
        GuardedRules {
            notify: vec!["owner".to_owned()],
            paths: vec![
                "tools/".to_owned(),
                "**/clippy.toml".to_owned(),
                "apps/*/AGENTS.md".to_owned(),
                "Cargo.toml".to_owned(),
            ],
        }
    }

    #[test]
    fn matches_directories_basenames_and_globs() {
        let rules = rules();
        for file in [
            "tools/rules.toml",
            "clippy.toml",
            "crates/kernel/clippy.toml",
            "apps/tui/AGENTS.md",
            "Cargo.toml",
        ] {
            assert!(is_guarded(&rules, file), "{file} should be guarded");
        }
        for file in [
            "toolsx/a",
            "crates/kernel/Cargo.toml",
            "apps/tui/src/main.rs",
            "AGENTS.md",
        ] {
            assert!(!is_guarded(&rules, file), "{file} should not be guarded");
        }
    }

    #[test]
    fn mentions_owners_and_lists_files() {
        let body = render(&rules(), &["tools/rules.toml"], "+x\n");
        assert!(body.contains("cc @owner"));
        assert!(body.contains("- `tools/rules.toml`"));
        assert!(body.contains("```diff\n+x\n```"));
    }

    #[test]
    fn fence_is_longer_than_any_backticks_in_the_diff() {
        let body = render(&rules(), &["AGENTS.md"], "+````rust\n");
        assert!(body.contains("`````diff\n+````rust\n`````"));
    }

    #[test]
    fn truncates_on_char_boundaries() {
        assert_eq!(truncate("héllo", 2), ("hé", true));
        assert_eq!(truncate("hi", 5), ("hi", false));
    }
}
