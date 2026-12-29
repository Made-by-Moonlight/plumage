use plumage_kernel::{BrainEntry, CommitId, EntryName, Line, Prose, RepoName, Tag};

pub use plumage_kernel::{EntryDraft, EntryKind};

pub const ENTRY_LIMIT: usize = 600;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum EntryError {
    #[error(
        "the entry is {length} characters and the limit is {max}; split it into smaller entries \
         that link to each other"
    )]
    TooLong { length: usize, max: usize },
    #[error("an entry needs at least one repo")]
    NoRepo,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub kind: EntryKind,
    pub text: Prose,
    pub repos: Vec<RepoName>,
    pub paths: Vec<Line>,
    pub tags: Vec<Tag>,
    pub links: Vec<Line>,
    pub confirmed_by: Option<CommitId>,
    pub stale: bool,
    pub over_limit: bool,
    pub retired: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Merge {
    pub repo: RepoName,
    pub changed_paths: Vec<Line>,
}

fn length(text: &Prose) -> usize {
    text.as_str().chars().count()
}

pub(crate) fn over_the_limit(text: &Prose) -> bool {
    length(text) > ENTRY_LIMIT
}

impl Entry {
    pub fn write(draft: EntryDraft) -> Result<Self, EntryError> {
        let length = length(&draft.text);
        if length > ENTRY_LIMIT {
            return Err(EntryError::TooLong {
                length,
                max: ENTRY_LIMIT,
            });
        }
        if draft.repos.is_empty() {
            return Err(EntryError::NoRepo);
        }
        Ok(Self::from_draft(draft))
    }

    pub fn write_kept(draft: EntryDraft) -> Result<Self, EntryError> {
        let length = length(&draft.text);
        if length > ENTRY_LIMIT {
            return Err(EntryError::TooLong {
                length,
                max: ENTRY_LIMIT,
            });
        }
        Ok(Self::from_draft(draft))
    }

    pub fn read_hand_edited(draft: EntryDraft) -> Self {
        Self::from_draft(draft)
    }

    fn from_draft(draft: EntryDraft) -> Self {
        let over_limit = length(&draft.text) > ENTRY_LIMIT;
        Self {
            kind: draft.kind,
            text: draft.text,
            repos: draft.repos,
            paths: draft.paths,
            tags: draft.tags,
            links: draft.links,
            confirmed_by: draft.confirmed_by,
            stale: false,
            over_limit,
            retired: false,
        }
    }

    #[must_use]
    pub fn confirm(mut self, commit: CommitId) -> Self {
        self.confirmed_by = Some(commit);
        self.stale = false;
        self.retired = false;
        self
    }

    #[must_use]
    pub fn retire(mut self, commit: CommitId) -> Self {
        self.confirmed_by = Some(commit);
        self.stale = false;
        self.retired = true;
        self
    }

    #[must_use]
    pub fn into_brain_entry(self, name: EntryName) -> BrainEntry {
        BrainEntry {
            name,
            kind: self.kind,
            text: self.text,
            repos: self.repos,
            paths: self.paths,
            tags: self.tags,
            links: self.links,
            confirmed_by: self.confirmed_by,
            stale: self.stale,
            over_limit: self.over_limit,
            retired: self.retired,
        }
    }

    #[must_use]
    pub fn from_brain_entry(entry: &BrainEntry) -> Self {
        Self {
            kind: entry.kind,
            text: entry.text.clone(),
            repos: entry.repos.clone(),
            paths: entry.paths.clone(),
            tags: entry.tags.clone(),
            links: entry.links.clone(),
            confirmed_by: entry.confirmed_by.clone(),
            stale: entry.stale,
            over_limit: entry.over_limit,
            retired: entry.retired,
        }
    }

    pub fn touched_by(&self, merge: &Merge) -> bool {
        self.repos
            .iter()
            .any(|repo| repo_matches(repo, &merge.repo))
            && self.paths.iter().any(|path| {
                merge
                    .changed_paths
                    .iter()
                    .any(|changed| covers(path.as_str(), changed.as_str()))
            })
    }

    #[must_use]
    pub fn after_merge(mut self, merge: &Merge) -> Self {
        if !self.retired && self.touched_by(merge) {
            self.stale = true;
        }
        self
    }
}

pub fn repo_matches(first: &RepoName, second: &RepoName) -> bool {
    let a = first.as_str().to_lowercase();
    let b = second.as_str().to_lowercase();
    if a == b {
        return true;
    }
    match (a.contains('/'), b.contains('/')) {
        (true, false) => a.rsplit('/').next() == Some(b.as_str()),
        (false, true) => b.rsplit('/').next() == Some(a.as_str()),
        (true, true) | (false, false) => false,
    }
}

pub fn paths_overlap(first: &str, second: &str) -> bool {
    covers(first, second) || covers(second, first)
}

fn covers(entry_path: &str, changed: &str) -> bool {
    let entry_path = entry_path.trim_end_matches('/');
    let changed = changed.trim_end_matches('/');
    changed == entry_path
        || changed
            .strip_prefix(entry_path)
            .is_some_and(|rest| rest.starts_with('/'))
}

pub fn mark_stale(entries: Vec<Entry>, merge: &Merge) -> Vec<Entry> {
    entries
        .into_iter()
        .map(|entry| entry.after_merge(merge))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn draft(text: &str) -> EntryDraft {
        EntryDraft {
            kind: EntryKind::Lesson,
            text: Prose::parse(text).unwrap(),
            repos: vec![RepoName::parse("made-by-moonlight/plumage").unwrap()],
            paths: vec![Line::parse("crates/backend").unwrap()],
            tags: vec![Tag::parse("auth").unwrap()],
            links: vec![Line::parse("decision-1").unwrap()],
            confirmed_by: Some(CommitId::parse(&"a".repeat(40)).unwrap()),
        }
    }

    fn merge(repo: &str, paths: &[&str]) -> Merge {
        Merge {
            repo: RepoName::parse(repo).unwrap(),
            changed_paths: paths.iter().map(|p| Line::parse(p).unwrap()).collect(),
        }
    }

    #[test]
    fn an_entry_at_the_limit_is_kept() {
        let entry = Entry::write(draft(&"é".repeat(ENTRY_LIMIT))).unwrap();
        assert!(!entry.over_limit);
        assert!(!entry.stale);
    }

    #[test]
    fn a_longer_entry_is_refused_with_a_reason_to_split_it() {
        let refused = Entry::write(draft(&"x".repeat(ENTRY_LIMIT + 1))).unwrap_err();
        assert_eq!(
            refused,
            EntryError::TooLong {
                length: 601,
                max: 600
            }
        );
        assert!(refused.to_string().contains("split"));
    }

    #[test]
    fn an_entry_needs_a_repo_but_one_kept_from_a_removal_or_read_back_need_not() {
        let mut bare = draft("short");
        bare.repos.clear();
        assert_eq!(Entry::write(bare.clone()), Err(EntryError::NoRepo));
        assert_eq!(Entry::write_kept(bare.clone()).unwrap().repos, Vec::new());
        assert_eq!(Entry::read_hand_edited(bare).repos, Vec::new());
    }

    #[test]
    fn a_hand_edited_entry_over_the_limit_is_read_and_flagged() {
        let entry = Entry::read_hand_edited(draft(&"x".repeat(900)));
        assert!(entry.over_limit);
        let short = Entry::read_hand_edited(draft("short"));
        assert!(!short.over_limit);
    }

    #[test]
    fn a_merge_changing_a_path_marks_the_entry_stale() {
        let entry = Entry::write(draft("short")).unwrap();
        let merge = merge("made-by-moonlight/plumage", &["crates/backend/app/x.rs"]);
        assert!(entry.touched_by(&merge));
        assert!(entry.after_merge(&merge).stale);
    }

    #[test]
    fn a_merge_elsewhere_leaves_the_entry_fresh() {
        let entry = Entry::write(draft("short")).unwrap();
        for unrelated in [
            merge("made-by-moonlight/plumage", &["crates/backend2/x.rs"]),
            merge("made-by-moonlight/plumage", &["docs/x.md"]),
            merge("someone/else", &["crates/backend/x.rs"]),
        ] {
            assert!(!entry.clone().after_merge(&unrelated).stale);
        }
    }

    #[test]
    fn a_file_path_and_a_trailing_slash_both_match() {
        let mut file = draft("short");
        file.paths = vec![Line::parse("docs/a.md").unwrap()];
        let file = Entry::write(file).unwrap();
        assert!(file.touched_by(&merge("made-by-moonlight/plumage", &["docs/a.md"])));
        let mut dir = draft("short");
        dir.paths = vec![Line::parse("crates/backend/").unwrap()];
        let dir = Entry::write(dir).unwrap();
        assert!(dir.touched_by(&merge(
            "made-by-moonlight/plumage",
            &["crates/backend/a.rs"]
        )));
    }

    #[test]
    fn marking_goes_through_every_entry_and_stays_stale() {
        let touched = Entry::write(draft("one")).unwrap();
        let mut other = draft("two");
        other.paths = vec![Line::parse("docs").unwrap()];
        let other = Entry::write(other).unwrap();
        let merged = merge("made-by-moonlight/plumage", &["crates/backend/x.rs"]);
        let marked = mark_stale(vec![touched, other], &merged);
        assert_eq!(
            marked.iter().map(|e| e.stale).collect::<Vec<_>>(),
            [true, false]
        );
        let again = mark_stale(marked, &merge("made-by-moonlight/plumage", &["docs/x"]));
        assert!(again.iter().all(|e| e.stale));
    }

    #[test]
    fn confirming_and_retiring_clear_staleness_and_update_commit() {
        let new_commit = CommitId::parse(&"b".repeat(40)).unwrap();
        let merged = merge("plumage", &["crates/backend/x.rs"]);
        let stale = Entry::write(draft("short")).unwrap().after_merge(&merged);
        assert!(stale.stale);

        let confirmed = stale.clone().confirm(new_commit.clone());
        assert!(!confirmed.stale && !confirmed.retired);
        assert_eq!(confirmed.confirmed_by, Some(new_commit.clone()));

        let retired = stale.retire(new_commit.clone());
        assert!(!retired.stale && retired.retired);
        assert_eq!(retired.confirmed_by, Some(new_commit));
        assert!(!retired.after_merge(&merged).stale);
    }

    #[test]
    fn repo_and_path_matching_handle_short_names_and_both_directions() {
        let full = RepoName::parse("made-by-moonlight/plumage").unwrap();
        let short = RepoName::parse("plumage").unwrap();
        let other_org = RepoName::parse("someone/plumage").unwrap();
        assert!(repo_matches(&full, &short));
        assert!(repo_matches(&short, &full));
        assert!(!repo_matches(&full, &other_org));
        assert!(paths_overlap("crates/backend", "crates/backend/app/x.rs"));
        assert!(paths_overlap("crates/backend/app/x.rs", "crates/backend"));
        assert!(!paths_overlap("crates/backend", "crates/backend2/x.rs"));
    }
}
