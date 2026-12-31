use crate::config::HarnessSpecificRules;
use crate::error::RepoError;
use crate::repo::Repo;
use crate::violation::Violation;

pub fn run(repo: &Repo) -> Result<Vec<Violation>, RepoError> {
    let rules = &repo.rules.harness_specific;
    let mut out = Vec::new();
    for file in repo.files.iter().filter(|file| covers(rules, file)) {
        out.extend(violations(rules, file, &repo.read_lossy(file)?));
    }
    Ok(out)
}

fn covers(rules: &HarnessSpecificRules, file: &str) -> bool {
    rules
        .banned_in
        .iter()
        .any(|prefix| file.starts_with(prefix.as_str()))
}

fn violations(rules: &HarnessSpecificRules, file: &str, source: &str) -> Vec<Violation> {
    let mentions = |text: &str| {
        rules
            .names
            .iter()
            .filter(|name| text.contains(name.as_str()))
            .cloned()
            .collect::<Vec<_>>()
    };
    let in_path = mentions(file)
        .into_iter()
        .map(|name| (file.to_owned(), name));
    let in_lines = source.lines().enumerate().flat_map(|(index, line)| {
        mentions(line)
            .into_iter()
            .map(move |name| (format!("{file}:{}", index + 1), name))
    });
    in_path
        .chain(in_lines)
        .map(|(location, name)| {
            Violation::new(
                "harnesses",
                location,
                format!("`{name}` is one harness's own hook or config"),
                &rules.fix,
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{covers, violations};
    use crate::config::{HarnessSpecificRules, Rules};

    fn rules() -> HarnessSpecificRules {
        let rules: Rules = toml::from_str(include_str!("../../../rules.toml")).unwrap();
        rules.harness_specific
    }

    #[test]
    fn rejects_hook_and_config_names_with_their_line() {
        let source = "fn install() {\n    hook(\"PreToolUse\");\n    write(\"~/.claude/settings.json\");\n}\n";
        let found = violations(&rules(), "crates/client/app/src/x.rs", source);
        let locations: Vec<&str> = found.iter().map(|found| found.location.as_str()).collect();
        assert_eq!(
            locations,
            [
                "crates/client/app/src/x.rs:2",
                "crates/client/app/src/x.rs:3"
            ]
        );
        assert!(found[0].problem.contains("PreToolUse"));
        assert!(found[1].problem.contains(".claude/settings"));
    }

    #[test]
    fn rejects_a_config_file_by_its_path() {
        assert_eq!(
            violations(&rules(), "apps/roost/.claude/settings.json", "{}").len(),
            1
        );
    }

    #[test]
    fn allows_naming_a_harness_and_its_launch_command() {
        let source = "name = \"claude\"\ncommand = \"claude-agent-acp\"\n";
        let file = "crates/client/adapters/acp/harnesses.toml";
        assert_eq!(violations(&rules(), file, source), Vec::new());
    }

    #[test]
    fn allows_where_a_login_is_kept_but_not_the_settings_beside_it() {
        let file = "crates/client/adapters/acp/harnesses.toml";
        let login = "login_files = [\".claude/.credentials.json\"]\nfile = \".gemini/antigravity-cli/antigravity-oauth-token\"\n";
        assert_eq!(violations(&rules(), file, login), Vec::new());
        let settings = "write(\"~/.gemini/antigravity-cli/settings.json\");\nwrite(\"~/.gemini/config/hooks.json\");\n";
        let found = violations(&rules(), "crates/client/app/src/x.rs", settings);
        assert_eq!(found.len(), 2);
    }

    #[test]
    fn covers_crates_and_apps_only() {
        assert!(covers(&rules(), "crates/kernel/src/lib.rs"));
        assert!(covers(&rules(), "apps/gui/lib/main.dart"));
        assert!(!covers(&rules(), "tools/rules.toml"));
        assert!(!covers(&rules(), "docs/repo-design.md"));
    }
}
