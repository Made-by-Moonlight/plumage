use crate::config::{MarkdownRules, path_matches};
use crate::error::RepoError;
use crate::repo::{Repo, has_extension};
use crate::violation::Violation;

const NOT_ALLOWED_FIX: &str = "Markdown is where justifications and over-generalised rules pile up, and nothing enforces it. Encode the lesson as a check in tools/repo, a type, a test or a template. Work that is deferred belongs in a GitHub issue.";

pub fn run(repo: &Repo) -> Result<Vec<Violation>, RepoError> {
    let rules = &repo.rules.markdown;
    let mut out = Vec::new();
    for file in &repo.files {
        if !rules
            .extensions
            .iter()
            .any(|extension| has_extension(file, extension))
        {
            continue;
        }
        let contents = repo.read(file)?;
        out.extend(check_file(rules, file, &contents));
    }
    Ok(out)
}

fn check_file(rules: &MarkdownRules, file: &str, contents: &str) -> Option<Violation> {
    let Some(entry) = rules
        .allowed
        .iter()
        .find(|entry| path_matches(&entry.path, file))
    else {
        return Some(Violation::new(
            "markdown",
            file,
            format!("`{file}` is not an allowed markdown file"),
            NOT_ALLOWED_FIX,
        ));
    };
    let lines = contents.lines().count();
    match entry.max_lines {
        Some(max) if lines > max => Some(Violation::new(
            "markdown",
            file,
            format!("`{file}` has {lines} lines; the limit is {max}"),
            "Remove a rule rather than adding one: replace it with a check that enforces it, or drop it if it was a one-off correction.",
        )),
        Some(_) | None => None,
    }
}

#[cfg(test)]
mod tests {
    use super::check_file;
    use crate::config::{MarkdownFile, MarkdownRules};

    fn rules() -> MarkdownRules {
        MarkdownRules {
            extensions: vec!["md".to_owned()],
            allowed: vec![
                MarkdownFile {
                    path: "AGENTS.md".to_owned(),
                    max_lines: Some(2),
                },
                MarkdownFile {
                    path: "apps/*/AGENTS.md".to_owned(),
                    max_lines: None,
                },
            ],
        }
    }

    #[test]
    fn allows_listed_files_within_their_limit() {
        assert_eq!(check_file(&rules(), "AGENTS.md", "a\nb\n"), None);
        assert_eq!(
            check_file(&rules(), "apps/tui/AGENTS.md", "a\nb\nc\n"),
            None
        );
    }

    #[test]
    fn rejects_unlisted_files_including_hidden_agent_folders() {
        for file in [
            "NOTES.md",
            ".claude/skills/x/SKILL.md",
            ".cursor/rules/a.md",
            "apps/tui/AGENTS.md.bak.md",
        ] {
            assert!(
                check_file(&rules(), file, "").is_some(),
                "{file} should be rejected"
            );
        }
    }

    #[test]
    fn rejects_allowed_files_over_their_limit() {
        let violation = check_file(&rules(), "AGENTS.md", "a\nb\nc\n");
        assert_eq!(
            violation.map(|v| v.problem),
            Some("`AGENTS.md` has 3 lines; the limit is 2".to_owned())
        );
    }
}
