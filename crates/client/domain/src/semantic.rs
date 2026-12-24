const KINDS: [&str; 11] = [
    "feat", "fix", "perf", "refactor", "docs", "test", "build", "ci", "chore", "style", "revert",
];
const REWORK: &str = "Rework: ";

struct Kind {
    name: &'static str,
    breaking: bool,
}

impl Kind {
    fn of(subject: &str) -> Option<Self> {
        let (head, text) = subject.split_once(": ")?;
        if text.trim().is_empty() {
            return None;
        }
        let (head, breaking) = match head.strip_suffix('!') {
            Some(head) => (head, true),
            None => (head, false),
        };
        let written = match head.split_once('(') {
            Some((written, scope)) => {
                scope.strip_suffix(')').filter(|scope| !scope.is_empty())?;
                written
            }
            None => head,
        };
        let name = KINDS.into_iter().find(|name| *name == written)?;
        Some(Self { name, breaking })
    }

    fn weight(&self) -> usize {
        if self.breaking {
            return 0;
        }
        KINDS
            .iter()
            .take_while(|name| **name != self.name)
            .count()
            .saturating_add(1)
    }
}

pub fn is_semantic(subject: &str) -> bool {
    Kind::of(subject).is_some()
}

pub fn pull_title(title: &str, subjects: &[String]) -> String {
    let strongest = subjects
        .iter()
        .filter_map(|subject| Kind::of(subject))
        .min_by_key(Kind::weight);
    match strongest {
        Some(kind) if !is_semantic(title) => format!(
            "{}{}: {}",
            kind.name,
            if kind.breaking { "!" } else { "" },
            title.strip_prefix(REWORK).unwrap_or(title)
        ),
        Some(_) | None => title.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::pull_title;

    fn titled(title: &str, subjects: &[&str]) -> String {
        let subjects: Vec<String> = subjects.iter().map(|&s| s.to_owned()).collect();
        pull_title(title, &subjects)
    }

    #[test]
    fn the_strongest_commit_names_the_kind() {
        let subjects = [
            "test: cover it",
            "fix(gui): a gap",
            "feat(tui): list projects",
        ];
        assert_eq!(
            titled("The TUI lists projects", &subjects),
            "feat: The TUI lists projects"
        );
        assert_eq!(titled("Quiet", &["docs: a", "fix: b"]), "fix: Quiet");
        assert_eq!(titled("Quiet", &["feat: a", "fix!: b"]), "fix!: Quiet");
    }

    #[test]
    fn a_rework_is_titled_as_the_work_itself() {
        assert_eq!(
            titled("Rework: The TUI lists projects", &["feat: list projects"]),
            "feat: The TUI lists projects"
        );
    }

    #[test]
    fn a_repo_without_semantic_commits_keeps_the_title() {
        let plain = [
            "Add a list",
            "note: this",
            "feat:",
            "feat(): x",
            "feature: x",
        ];
        assert_eq!(titled("Rework: A list", &plain), "Rework: A list");
        assert_eq!(titled("A list", &[]), "A list");
    }

    #[test]
    fn a_title_that_is_semantic_already_stays() {
        assert_eq!(titled("fix: a gap", &["feat: b"]), "fix: a gap");
    }
}
