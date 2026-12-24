use plumage_kernel::Prose;

pub use plumage_kernel::BrainField as Field;

use crate::brain::{Entry, over_the_limit};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reconciled {
    pub entry: Entry,
    pub overlaps: Vec<Field>,
}

const OTHER_WORDING: &str = "\n\n---\n\n";

fn scalar<T: Clone + PartialEq>(base: Option<&T>, ours: &T, theirs: &T) -> (T, bool) {
    if ours == theirs || base == Some(theirs) {
        (ours.clone(), false)
    } else if base == Some(ours) {
        (theirs.clone(), false)
    } else {
        (ours.clone(), true)
    }
}

fn set<T: Clone + PartialEq>(base: &[T], ours: &[T], theirs: &[T]) -> Vec<T> {
    let removed = |item: &T, side: &[T]| base.contains(item) && !side.contains(item);
    let mut merged: Vec<T> = Vec::new();
    for item in ours.iter().chain(theirs) {
        if !merged.contains(item) && !removed(item, ours) && !removed(item, theirs) {
            merged.push(item.clone());
        }
    }
    merged
}

fn both_wordings(ours: &Prose, theirs: &Prose) -> Prose {
    let joined = format!("{}{OTHER_WORDING}{}", ours.as_str(), theirs.as_str());
    Prose::parse(&joined).unwrap_or_else(|_| ours.clone())
}

pub fn reconcile(base: Option<&Entry>, ours: &Entry, theirs: &Entry) -> Reconciled {
    let mut overlaps = Vec::new();
    let (kind, clash) = scalar(base.map(|b| &b.kind), &ours.kind, &theirs.kind);
    if clash {
        overlaps.push(Field::Kind);
    }
    let (confirmed_by, clash) = scalar(
        base.map(|b| &b.confirmed_by),
        &ours.confirmed_by,
        &theirs.confirmed_by,
    );
    if clash {
        overlaps.push(Field::ConfirmedBy);
    }
    let (stale, _) = scalar(base.map(|b| &b.stale), &ours.stale, &theirs.stale);
    let (retired, _) = scalar(base.map(|b| &b.retired), &ours.retired, &theirs.retired);
    let (text, clash) = scalar(base.map(|b| &b.text), &ours.text, &theirs.text);
    let text = if clash {
        overlaps.push(Field::Text);
        both_wordings(&ours.text, &theirs.text)
    } else {
        text
    };
    let none = Entry {
        repos: Vec::new(),
        paths: Vec::new(),
        tags: Vec::new(),
        links: Vec::new(),
        ..ours.clone()
    };
    let base = base.unwrap_or(&none);
    let mut repos = set(&base.repos, &ours.repos, &theirs.repos);
    if repos.is_empty() {
        repos.clone_from(&ours.repos);
    }
    Reconciled {
        entry: Entry {
            kind,
            over_limit: over_the_limit(&text),
            text,
            repos,
            paths: set(&base.paths, &ours.paths, &theirs.paths),
            tags: set(&base.tags, &ours.tags, &theirs.tags),
            links: set(&base.links, &ours.links, &theirs.links),
            confirmed_by,
            stale,
            retired,
        },
        overlaps,
    }
}

pub fn settle(base: Option<&Entry>, ours: &Entry, current: Option<&Entry>) -> Reconciled {
    match current {
        Some(current) if Some(current) != base => reconcile(base, ours, current),
        Some(_) | None => Reconciled {
            entry: ours.clone(),
            overlaps: Vec::new(),
        },
    }
}

#[cfg(test)]
mod tests {
    use plumage_kernel::{CommitId, Line, RepoName, Tag};

    use super::*;
    use crate::brain::{EntryDraft, EntryKind};

    const NONE: [Field; 0] = [];

    fn entry(text: &str) -> Entry {
        Entry::write(EntryDraft {
            kind: EntryKind::Decision,
            text: Prose::parse(text).unwrap(),
            repos: vec![RepoName::parse("made-by-moonlight/plumage").unwrap()],
            paths: vec![Line::parse("crates/backend").unwrap()],
            tags: vec![Tag::parse("auth").unwrap()],
            links: vec![Line::parse("one").unwrap()],
            confirmed_by: Some(CommitId::parse(&"a".repeat(40)).unwrap()),
        })
        .unwrap()
    }

    fn tag(raw: &str) -> Tag {
        Tag::parse(raw).unwrap()
    }

    #[test]
    fn an_entry_nobody_else_changed_is_replaced_and_a_changed_one_is_reconciled() {
        let base = entry("base");
        let mut ours = base.clone();
        ours.text = Prose::parse("reworded").unwrap();
        assert_eq!(settle(Some(&base), &ours, Some(&base)).entry, ours);
        assert_eq!(settle(None, &ours, None).entry, ours);
        let mut theirs = base.clone();
        theirs.tags.push(tag("ui"));
        let settled = settle(Some(&base), &ours, Some(&theirs));
        assert_eq!(settled, reconcile(Some(&base), &ours, &theirs));
    }

    #[test]
    fn edits_to_different_fields_are_both_kept() {
        let base = entry("base");
        let mut ours = base.clone();
        ours.text = Prose::parse("reworded").unwrap();
        let mut theirs = base.clone();
        theirs.tags.push(tag("ui"));
        theirs.stale = true;
        let merged = reconcile(Some(&base), &ours, &theirs);
        assert_eq!(merged.overlaps, NONE);
        assert_eq!(merged.entry.text.as_str(), "reworded");
        assert_eq!(merged.entry.tags, [tag("auth"), tag("ui")]);
        assert!(merged.entry.stale);
    }

    #[test]
    fn lists_take_additions_and_removals_from_both_sides() {
        let base = entry("base");
        let mut ours = base.clone();
        ours.tags = vec![tag("ui")];
        let mut theirs = base.clone();
        theirs.tags = vec![tag("auth"), tag("db")];
        let merged = reconcile(Some(&base), &ours, &theirs);
        assert_eq!(merged.entry.tags, [tag("ui"), tag("db")]);
        assert_eq!(merged.overlaps, NONE);
    }

    #[test]
    fn two_new_wordings_are_both_kept_and_reported() {
        let base = entry("base");
        let mut ours = base.clone();
        ours.text = Prose::parse("we say this").unwrap();
        let mut theirs = base.clone();
        theirs.text = Prose::parse("they say that").unwrap();
        let merged = reconcile(Some(&base), &ours, &theirs);
        assert_eq!(merged.overlaps, [Field::Text]);
        let text = merged.entry.text.as_str();
        assert!(text.starts_with("we say this") && text.ends_with("they say that"));
    }

    #[test]
    fn two_creations_of_one_entry_overlap_unless_they_agree() {
        let ours = entry("we say this");
        let theirs = entry("they say that");
        let merged = reconcile(None, &ours, &theirs);
        assert_eq!(merged.overlaps, [Field::Text]);
        assert_eq!(reconcile(None, &ours, &ours).overlaps, NONE);
    }

    #[test]
    fn kind_and_commit_overlaps_keep_ours_and_are_reported() {
        let base = entry("base");
        let mut ours = base.clone();
        ours.kind = EntryKind::Lesson;
        ours.confirmed_by = Some(CommitId::parse(&"b".repeat(40)).unwrap());
        let mut theirs = base.clone();
        theirs.kind = EntryKind::Feature;
        theirs.confirmed_by = Some(CommitId::parse(&"c".repeat(40)).unwrap());
        let merged = reconcile(Some(&base), &ours, &theirs);
        assert_eq!(merged.overlaps, [Field::Kind, Field::ConfirmedBy]);
        assert_eq!(merged.entry.kind, EntryKind::Lesson);
    }

    #[test]
    fn removing_every_repo_between_them_keeps_ours() {
        let mut base = entry("base");
        base.repos
            .push(RepoName::parse("made-by-moonlight/infra").unwrap());
        let mut ours = base.clone();
        ours.repos.remove(0);
        let mut theirs = base.clone();
        theirs.repos.remove(1);
        let merged = reconcile(Some(&base), &ours, &theirs);
        assert_eq!(merged.entry.repos, ours.repos);
    }

    #[test]
    fn merged_wordings_over_the_limit_are_flagged() {
        let base = entry("base");
        let mut ours = base.clone();
        ours.text = Prose::parse(&"a".repeat(400)).unwrap();
        let mut theirs = base.clone();
        theirs.text = Prose::parse(&"b".repeat(400)).unwrap();
        assert!(reconcile(Some(&base), &ours, &theirs).entry.over_limit);
    }
}
