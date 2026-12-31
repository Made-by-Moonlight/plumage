use plumage_backend_domain::{Entry, EntryDraft, EntryKind};
use plumage_kernel::{CommitId, EntryName, Line, Prose, RepoName, Tag};

use crate::item_store_contract::{Breach, must};

const ENTRIES: [(&str, &str, &str, &str); 12] = [
    (
        "auth-tokens",
        "Session tokens expire after fifteen minutes and are renewed by a refresh token kept in the OS keychain.",
        "crates/backend/app",
        "auth",
    ),
    (
        "retry-backoff",
        "Failed requests to the remote are retried with exponential backoff and jitter, capped at one minute.",
        "crates/client/adapters/api",
        "networking",
    ),
    (
        "db-migrations",
        "Schema changes ship as forward-only migrations; a migration never edits an earlier one.",
        "crates/backend/adapters/sqlite",
        "database",
    ),
    (
        "gui-rendering",
        "The Flutter desktop interface only draws state; behaviour lives in Rust and is reached through the bridge.",
        "apps/gui",
        "gui",
    ),
    (
        "release-process",
        "Releases are cut by bumping the workspace version and tagging main; CI builds binaries for Linux and macOS.",
        "tools/release",
        "release",
    ),
    (
        "error-handling",
        "Each use case returns its own error enum; adapters translate vendor failures explicitly rather than converting automatically.",
        "crates/backend/app",
        "errors",
    ),
    (
        "time-source",
        "Domain code never reads the clock; a Clock port supplies the current time so tests can fix it.",
        "crates/backend/domain",
        "testing",
    ),
    (
        "lease-expiry",
        "A plume's claim on an item lapses after ten minutes of silence and the item is offered to others.",
        "crates/backend/domain/src/item.rs",
        "claims",
    ),
    (
        "brain-pages",
        "Knowledge is stored as one Markdown page per entry with front matter, readable in any wiki.",
        "crates/backend/adapters/brain-folder",
        "brain",
    ),
    (
        "logging",
        "Log lines are structured JSON on standard error, and credentials never appear in them.",
        "apps/server",
        "logging",
    ),
    (
        "dependency-licences",
        "Only permissive licences are allowed in dependencies; cargo-deny rejects copyleft code at check time.",
        "deny.toml",
        "licences",
    ),
    (
        "local-first",
        "Reads are answered from the local copy so the app keeps working when the network is down.",
        "crates/client/app",
        "offline",
    ),
];
pub const QUESTIONS: [(&str, &str); 12] = [
    ("how long is a user signed in for", "auth-tokens"),
    (
        "how long do we wait before trying again after a dropped connection",
        "retry-backoff",
    ),
    (
        "how do we change the layout of stored tables",
        "db-migrations",
    ),
    (
        "where does the user-facing window get its logic",
        "gui-rendering",
    ),
    ("how do we publish a new build", "release-process"),
    ("how are problems reported to callers", "error-handling"),
    (
        "how do we make date-dependent checks deterministic",
        "time-source",
    ),
    ("who gets a job when someone goes quiet", "lease-expiry"),
    ("how is documentation organised for humans", "brain-pages"),
    ("what format do the server diagnostics have", "logging"),
    ("can we use a GPL library", "dependency-licences"),
    ("does it work on a plane without wifi", "local-first"),
];

fn valid<T, E: std::fmt::Debug>(result: Result<T, E>) -> Result<T, Breach> {
    must(result, "fixture values are valid")
}
pub fn corpus() -> Result<Vec<(EntryName, Entry)>, Breach> {
    ENTRIES
        .iter()
        .map(|(name, text, path, tag)| {
            let entry = valid(Entry::write(EntryDraft {
                kind: EntryKind::Lesson,
                text: valid(Prose::parse(text))?,
                repos: vec![valid(RepoName::parse("made-by-moonlight/plumage"))?],
                paths: vec![valid(Line::parse(path))?],
                tags: vec![valid(Tag::parse(tag))?],
                links: vec![],
                confirmed_by: Some(valid(CommitId::parse(&"a".repeat(40)))?),
            }))?;
            Ok((valid(EntryName::parse(name))?, entry))
        })
        .collect()
}
