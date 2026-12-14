use crate::repo::Repo;
use crate::violation::Violation;

const LOCATION: &str = "tools/rules.toml";

pub fn run(repo: &Repo) -> Vec<Violation> {
    let known: Vec<&str> = repo
        .rules
        .kinds
        .iter()
        .map(|kind| kind.name.as_str())
        .collect();
    let mut out = Vec::new();
    for kind in &repo.rules.kinds {
        for referenced in kind.may_use.iter().chain(&kind.dev_may_use) {
            if !known.contains(&referenced.as_str()) {
                out.push(Violation::new(
                    "rules",
                    LOCATION,
                    format!("kind `{}` refers to unknown kind `{referenced}`", kind.name),
                    format!("Use one of: {}.", known.join(", ")),
                ));
            }
        }
    }
    out
}
