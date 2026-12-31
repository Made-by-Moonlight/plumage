use crate::error::RepoError;
use crate::repo::{self, Repo};
use crate::violation::Violation;

const DEFAULT_BRANCH: &str = "origin/main";
const RELEASED: [&str; 4] = ["feat", "fix", "perf", "revert"];
const UNRELEASED: [&str; 7] = ["refactor", "docs", "test", "build", "ci", "chore", "style"];

const KINDS: &str = "Start it with `feat: ` for something people can now do, `fix: ` for something \
     that works again, or, for what no person using Plumage would notice, `refactor: `, `test: `, \
     `docs: `, `build: `, `ci: ` or `chore: `.";

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Step {
    Nothing,
    Patch,
    Minor,
    Breaking,
}

pub fn check(repo: &Repo) -> Result<Vec<Violation>, RepoError> {
    let git = |args: &[&str]| repo::run("git", args, Some(&repo.root));
    let known = git(&[
        "for-each-ref",
        "--format=%(refname:short)",
        &format!("refs/remotes/{DEFAULT_BRANCH}"),
    ])?;
    if known.trim().is_empty() {
        return Ok(Vec::new());
    }
    let subjects = git(&[
        "log",
        "--no-merges",
        "--format=%s",
        &format!("{DEFAULT_BRANCH}..HEAD"),
    ])?;
    Ok(violations(&subjects))
}

fn violations(subjects: &str) -> Vec<Violation> {
    match subjects.lines().next() {
        Some(newest) if !subjects.lines().any(|line| step_of(line).is_some()) => {
            vec![Violation::new(
                "commits",
                format!("commit `{newest}`"),
                "no commit of this branch says what kind of change it is, so it cannot be released",
                format!(
                    "{KINDS} Reword the newest commit with `git commit --amend`, or say it in a \
                     new one"
                ),
            )]
        }
        Some(_) | None => Vec::new(),
    }
}

pub fn title_violation(title: &str) -> Option<Violation> {
    step_of(title).is_none().then(|| {
        Violation::new(
            "title",
            format!("pull request `{title}`"),
            "the title does not say what kind of change it is, and it becomes the commit on main",
            KINDS,
        )
    })
}

pub fn next_version(repo: &Repo) -> Result<String, RepoError> {
    let git = |args: &[&str]| repo::run("git", args, Some(&repo.root));
    let last = git(&["describe", "--tags", "--abbrev=0", "--match=v[0-9]*"])?;
    let last = last.trim();
    let messages = git(&["log", "--format=%B", &format!("{last}..HEAD")])?;
    let step = step_since(&messages);
    let version = after(last, step).ok_or_else(|| RepoError::NotAVersion(last.to_owned()))?;
    Ok(format!(
        "version={version}\nrelease={}\n",
        step != Step::Nothing
    ))
}

fn step_since(messages: &str) -> Step {
    messages
        .lines()
        .filter_map(|line| step_of(line.strip_prefix("* ").unwrap_or(line)))
        .max()
        .unwrap_or(Step::Nothing)
}

fn step_of(subject: &str) -> Option<Step> {
    let (head, text) = subject.split_once(": ")?;
    if text.trim().is_empty() {
        return None;
    }
    let (head, breaking) = match head.strip_suffix('!') {
        Some(head) => (head, true),
        None => (head, false),
    };
    let kind = match head.split_once('(') {
        Some((kind, scope)) => {
            scope.strip_suffix(')').filter(|scope| !scope.is_empty())?;
            kind
        }
        None => head,
    };
    if !RELEASED.contains(&kind) && !UNRELEASED.contains(&kind) {
        return None;
    }
    Some(match kind {
        _ if breaking => Step::Breaking,
        "feat" => Step::Minor,
        kind if RELEASED.contains(&kind) => Step::Patch,
        _ => Step::Nothing,
    })
}

fn after(tag: &str, step: Step) -> Option<String> {
    let parts: Vec<Result<u64, _>> = tag.strip_prefix('v')?.split('.').map(str::parse).collect();
    let [Ok(major), Ok(minor), Ok(patch)] = parts.as_slice() else {
        return None;
    };
    Some(match step {
        Step::Breaking if *major > 0 => format!("{}.0.0", major + 1),
        Step::Breaking | Step::Minor => format!("{major}.{}.0", minor + 1),
        Step::Patch | Step::Nothing => format!("{major}.{minor}.{}", patch + 1),
    })
}

#[cfg(test)]
mod tests {
    use super::{Step, after, step_since, title_violation, violations};

    #[test]
    fn one_semantic_commit_is_enough_for_a_branch() {
        assert_eq!(violations(""), []);
        assert_eq!(violations("Fix the goldens\nfeat(gui): a list\n"), []);
        assert_eq!(violations("chore: tidy\n"), []);
        let found = violations("Add a list\nfeature: a list\n");
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].location, "commit `Add a list`");
    }

    #[test]
    fn a_pull_request_title_has_to_be_semantic() {
        assert!(title_violation("feat: The TUI lists projects").is_none());
        assert!(title_violation("ci(release)!: tag on merge").is_none());
        assert!(title_violation("Rework: The TUI lists projects").is_some());
        assert!(title_violation("").is_some());
    }

    #[test]
    fn the_strongest_change_sets_the_step() {
        assert_eq!(step_since("Add a list\n\nfeat:\n"), Step::Nothing);
        assert_eq!(step_since("refactor: move it\nci: split\n"), Step::Nothing);
        assert_eq!(step_since("docs: a\nperf(git): b\n"), Step::Patch);
        assert_eq!(step_since("fix: a\nfeat: b\n"), Step::Minor);
        assert_eq!(step_since("feat: a\nchore(proto)!: b\n"), Step::Breaking);
    }

    #[test]
    fn a_squashed_commit_counts_the_commits_listed_in_it() {
        let squashed = "The TUI lists projects (#326)\n\n* feat(tui): list projects\n\n* Fix it\n";
        assert_eq!(step_since(squashed), Step::Minor);
    }

    #[test]
    fn each_step_gives_the_next_version() {
        assert_eq!(after("v0.7.16", Step::Nothing).as_deref(), Some("0.7.17"));
        assert_eq!(after("v0.7.16", Step::Patch).as_deref(), Some("0.7.17"));
        assert_eq!(after("v0.7.16", Step::Minor).as_deref(), Some("0.8.0"));
        assert_eq!(after("v0.7.16", Step::Breaking).as_deref(), Some("0.8.0"));
        assert_eq!(after("v1.2.3", Step::Breaking).as_deref(), Some("2.0.0"));
        assert_eq!(after("v1.2", Step::Patch), None);
        assert_eq!(after("1.2.3", Step::Patch), None);
    }
}
