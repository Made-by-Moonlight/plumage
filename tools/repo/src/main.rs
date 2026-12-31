mod checks;
mod config;
mod error;
mod guarded;
mod repo;
mod scaffold;
mod semantic;
mod violation;

use std::error::Error;
use std::process::ExitCode;

use crate::error::RepoError;
use crate::repo::Repo;
use crate::violation::Violation;

type Check = fn(&Repo) -> Result<Vec<Violation>, RepoError>;

const CHECKS: &[(&str, Check)] = &[
    ("rules", |repo| Ok(checks::rules::run(repo))),
    ("boundaries", |repo| Ok(checks::boundaries::run(repo))),
    ("manifests", checks::manifests::run),
    ("comments", checks::comments::run),
    ("errors", checks::errors::run),
    ("harnesses", checks::harnesses::run),
    ("dart", checks::dart::run),
    ("migrations", |repo| Ok(checks::migrations::run(repo))),
    ("apps", checks::apps::run),
    ("markdown", checks::markdown::run),
    ("commits", semantic::check),
];

const USAGE: &str = "usage: repo check [rules|boundaries|manifests|comments|errors|harnesses|dart|migrations|apps|markdown|commits]\n       repo guarded-diff <base-ref>\n       repo next-version\n       repo title <pull request title>\n       repo new adapter <backend|client> <name>";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.as_slice() {
        [command] if command == "check" => check(None),
        [command, only] if command == "check" => check(Some(only)),
        [command, base] if command == "guarded-diff" => guarded_diff(base),
        [command] if command == "next-version" => next_version(),
        [command, title] if command == "title" => title_check(title),
        [command, kind, side, name] if command == "new" && kind == "adapter" => {
            new_adapter(side, name)
        }
        _ => {
            eprintln!("{USAGE}");
            ExitCode::from(2)
        }
    }
}

fn new_adapter(side: &str, name: &str) -> ExitCode {
    match Repo::load().and_then(|repo| scaffold::adapter(&repo, side, name)) {
        Ok(dir) => {
            println!("created {dir}; run `just check` to confirm it fits");
            ExitCode::SUCCESS
        }
        Err(error) => report_error(&error),
    }
}

fn check(only: Option<&str>) -> ExitCode {
    let selected: Vec<&(&str, Check)> = CHECKS
        .iter()
        .filter(|(name, _)| only.is_none_or(|wanted| wanted == *name))
        .collect();
    if selected.is_empty() {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    }

    let repo = match Repo::load() {
        Ok(repo) => repo,
        Err(error) => return report_error(&error),
    };

    let mut violations = Vec::new();
    for (_, run) in selected {
        match run(&repo) {
            Ok(found) => violations.extend(found),
            Err(error) => return report_error(&error),
        }
    }

    for violation in &violations {
        println!("{violation}");
    }
    if violations.is_empty() {
        println!("repo check: ok");
        ExitCode::SUCCESS
    } else {
        println!("repo check: {} violation(s)", violations.len());
        ExitCode::FAILURE
    }
}

fn guarded_diff(base: &str) -> ExitCode {
    let report = Repo::load().and_then(|repo| guarded::report(&repo, base));
    match report {
        Ok(Some(markdown)) => {
            print!("{markdown}");
            ExitCode::SUCCESS
        }
        Ok(None) => ExitCode::SUCCESS,
        Err(error) => report_error(&error),
    }
}

fn title_check(title: &str) -> ExitCode {
    match semantic::title_violation(title) {
        Some(violation) => {
            println!("{violation}");
            ExitCode::FAILURE
        }
        None => ExitCode::SUCCESS,
    }
}

fn next_version() -> ExitCode {
    match Repo::load().and_then(|repo| semantic::next_version(&repo)) {
        Ok(next) => {
            print!("{next}");
            ExitCode::SUCCESS
        }
        Err(error) => report_error(&error),
    }
}

fn report_error(error: &RepoError) -> ExitCode {
    eprintln!("repo could not run: {error}");
    let mut source = error.source();
    while let Some(cause) = source {
        eprintln!("  caused by: {cause}");
        source = cause.source();
    }
    ExitCode::from(2)
}

#[cfg(test)]
mod tests;
