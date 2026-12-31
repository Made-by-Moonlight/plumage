use std::time::Duration;

use plumage_kernel::{CommitId, EntryName, Line, NameError, RepoName, Tag};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EntryKind {
    Decision,
    Feature,
    Lesson,
    Repo,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrainEntry {
    pub name: EntryName,
    pub kind: EntryKind,
    pub text: String,
    pub repos: Vec<RepoName>,
    pub paths: Vec<Line>,
    pub tags: Vec<Tag>,
    pub links: Vec<EntryName>,
    pub confirmed_at: Option<CommitId>,
    pub stale: bool,
    pub over_limit: bool,
}

impl EntryKind {
    pub fn of(kind: plumage_kernel::EntryKind) -> Self {
        match kind {
            plumage_kernel::EntryKind::Decision => Self::Decision,
            plumage_kernel::EntryKind::Feature => Self::Feature,
            plumage_kernel::EntryKind::Lesson => Self::Lesson,
            plumage_kernel::EntryKind::Repo => Self::Repo,
        }
    }
}

impl BrainEntry {
    pub fn of(entry: &plumage_kernel::BrainEntry) -> Result<Self, NameError> {
        Ok(Self {
            name: entry.name.clone(),
            kind: EntryKind::of(entry.kind),
            text: entry.text.to_string(),
            repos: entry.repos.clone(),
            paths: entry.paths.clone(),
            tags: entry.tags.clone(),
            links: entry
                .links
                .iter()
                .map(|link| EntryName::parse(link.as_str()))
                .collect::<Result<_, _>>()?,
            confirmed_at: entry.confirmed_by.clone(),
            stale: entry.stale,
            over_limit: entry.over_limit,
        })
    }

    pub fn title(&self) -> String {
        let words = self.name.as_str().replace('-', " ");
        let mut letters = words.chars();
        letters.next().map_or_else(String::new, |first| {
            first.to_uppercase().chain(letters).collect()
        })
    }

    pub fn size(&self) -> usize {
        self.text.chars().count()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrokenPage {
    pub name: EntryName,
    pub problem: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Freshness {
    Local,
    Synced { ago: Duration },
    NeverSynced,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Filter {
    All,
    Kind(EntryKind),
    Stale,
    Flagged,
}

impl Filter {
    pub const EVERY: [Filter; 7] = [
        Filter::All,
        Filter::Kind(EntryKind::Decision),
        Filter::Kind(EntryKind::Feature),
        Filter::Kind(EntryKind::Lesson),
        Filter::Kind(EntryKind::Repo),
        Filter::Stale,
        Filter::Flagged,
    ];
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum How {
    NamesTheSearch,
    Related,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Match {
    pub name: EntryName,
    pub how: How,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub matches: Vec<Match>,
    pub by_meaning: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub name: EntryName,
    pub how: Option<How>,
    pub broken: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrainView {
    pub entries: Vec<BrainEntry>,
    pub broken: Vec<BrokenPage>,
    pub freshness: Freshness,
    pub limit: usize,
}

impl BrainView {
    pub fn entry(&self, name: &EntryName) -> Option<&BrainEntry> {
        self.entries.iter().find(|entry| &entry.name == name)
    }

    pub fn broken_page(&self, name: &EntryName) -> Option<&BrokenPage> {
        self.broken.iter().find(|page| &page.name == name)
    }

    pub fn count(&self, filter: Filter) -> usize {
        match filter {
            Filter::All => self.entries.len() + self.broken.len(),
            Filter::Kind(kind) => self.entries.iter().filter(|e| e.kind == kind).count(),
            Filter::Stale => self.entries.iter().filter(|e| e.stale).count(),
            Filter::Flagged => {
                self.entries.iter().filter(|e| e.over_limit).count() + self.broken.len()
            }
        }
    }

    pub fn repos(&self) -> usize {
        self.entries
            .iter()
            .filter(|entry| entry.kind == EntryKind::Repo)
            .count()
    }

    pub fn list(&self, filter: Filter, found: Option<&Found>) -> Vec<Row> {
        let entry_row = |entry: &BrainEntry, how: Option<How>| {
            let passes = match filter {
                Filter::All => true,
                Filter::Kind(kind) => entry.kind == kind,
                Filter::Stale => entry.stale,
                Filter::Flagged => entry.over_limit,
            };
            passes.then(|| Row {
                name: entry.name.clone(),
                how,
                broken: false,
            })
        };
        if let Some(found) = found {
            return found
                .matches
                .iter()
                .filter_map(|hit| {
                    self.entry(&hit.name)
                        .and_then(|entry| entry_row(entry, Some(hit.how)))
                })
                .collect();
        }
        let shown_broken = matches!(filter, Filter::All | Filter::Flagged);
        self.entries
            .iter()
            .filter_map(|entry| entry_row(entry, None))
            .chain(self.broken.iter().filter(|_| shown_broken).map(|page| Row {
                name: page.name.clone(),
                how: None,
                broken: true,
            }))
            .collect()
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::time::Duration;

    use plumage_kernel::{CommitId, EntryName, RepoName, Tag};

    use super::{
        BrainEntry, BrainView, BrokenPage, EntryKind, Filter, Found, Freshness, How, Match,
    };

    pub fn entry(name: &str, kind: EntryKind, links: &[&str]) -> BrainEntry {
        BrainEntry {
            name: EntryName::parse(name).unwrap(),
            kind,
            text: format!("About {name}."),
            repos: vec![RepoName::parse("plumage").unwrap()],
            paths: vec![],
            tags: vec![Tag::parse("brain").unwrap()],
            links: links.iter().map(|l| EntryName::parse(l).unwrap()).collect(),
            confirmed_at: Some(CommitId::parse(&"a".repeat(40)).unwrap()),
            stale: false,
            over_limit: false,
        }
    }

    pub fn view(entries: Vec<BrainEntry>) -> BrainView {
        BrainView {
            entries,
            broken: vec![],
            freshness: Freshness::Synced {
                ago: Duration::from_secs(120),
            },
            limit: 600,
        }
    }

    fn names(rows: &[super::Row]) -> Vec<&str> {
        rows.iter().map(|row| row.name.as_str()).collect()
    }

    fn sample() -> BrainView {
        let mut stale = entry("linear-main", EntryKind::Decision, &[]);
        stale.stale = true;
        let mut long = entry("pg-tls", EntryKind::Lesson, &[]);
        long.over_limit = true;
        let mut brain = view(vec![
            entry("atlas", EntryKind::Feature, &[]),
            stale,
            long,
            entry("plumage", EntryKind::Repo, &[]),
        ]);
        brain.broken = vec![BrokenPage {
            name: EntryName::parse("hand-edited").unwrap(),
            problem: "the front matter is never closed".to_owned(),
        }];
        brain
    }

    #[test]
    fn a_title_is_the_name_in_words() {
        let held = entry("ci-has-no-git-identity", EntryKind::Lesson, &[]);
        assert_eq!(held.title(), "Ci has no git identity");
        assert_eq!(held.size(), "About ci-has-no-git-identity.".len());
    }

    #[test]
    fn filters_count_what_they_list() {
        let brain = sample();
        for filter in Filter::EVERY {
            assert_eq!(
                brain.count(filter),
                brain.list(filter, None).len(),
                "{filter:?}"
            );
        }
        assert_eq!(brain.count(Filter::All), 5);
        assert_eq!(brain.count(Filter::Stale), 1);
        assert_eq!(brain.count(Filter::Flagged), 2);
        assert_eq!(brain.repos(), 1);
    }

    #[test]
    fn flagged_lists_entries_over_the_limit_and_pages_that_will_not_read() {
        let rows = sample().list(Filter::Flagged, None);
        assert_eq!(names(&rows), ["pg-tls", "hand-edited"]);
        assert_eq!(
            rows.iter().map(|row| row.broken).collect::<Vec<_>>(),
            [false, true]
        );
    }

    #[test]
    fn a_kind_lists_only_its_own() {
        let rows = sample().list(Filter::Kind(EntryKind::Lesson), None);
        assert_eq!(names(&rows), ["pg-tls"]);
    }

    #[test]
    fn a_search_lists_what_it_found_in_its_order_under_the_filter() {
        let found = |name: &str, how| Match {
            name: EntryName::parse(name).unwrap(),
            how,
        };
        let found = Found {
            matches: vec![
                found("plumage", How::NamesTheSearch),
                found("linear-main", How::Related),
                found("atlas", How::Related),
            ],
            by_meaning: true,
        };
        let brain = sample();
        let rows = brain.list(Filter::All, Some(&found));
        assert_eq!(names(&rows), ["plumage", "linear-main", "atlas"]);
        assert_eq!(
            rows.first().and_then(|row| row.how),
            Some(How::NamesTheSearch)
        );
        let stale = brain.list(Filter::Stale, Some(&found));
        assert_eq!(names(&stale), ["linear-main"]);
    }

    #[test]
    fn looks_entries_and_broken_pages_up_by_name() {
        let brain = sample();
        let atlas = EntryName::parse("atlas").unwrap();
        let broken = EntryName::parse("hand-edited").unwrap();
        assert!(brain.entry(&atlas).is_some());
        assert!(brain.entry(&broken).is_none());
        assert!(brain.broken_page(&broken).is_some());
    }
}
