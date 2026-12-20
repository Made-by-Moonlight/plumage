use std::collections::BTreeSet;

const MOST_SHARED_BEFORE_HEAVY: usize = 2;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Footprint(BTreeSet<String>);

impl Footprint {
    pub fn of_files<S: AsRef<str>>(files: impl IntoIterator<Item = S>) -> Self {
        Self(
            files
                .into_iter()
                .map(|file| clean(file.as_ref()))
                .filter(|file| !file.is_empty())
                .collect(),
        )
    }

    pub fn declared<S: AsRef<str>>(lines: impl IntoIterator<Item = S>) -> Self {
        Self(
            lines
                .into_iter()
                .flat_map(|line| {
                    line.as_ref()
                        .split_whitespace()
                        .map(clean)
                        .filter(|word| looks_like_a_path(word))
                        .collect::<Vec<_>>()
                })
                .collect(),
        )
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn paths(&self) -> impl Iterator<Item = &str> {
        self.0.iter().map(String::as_str)
    }

    #[must_use]
    pub fn with(mut self, other: &Self) -> Self {
        self.0.extend(other.0.iter().cloned());
        self
    }
}

fn clean(word: &str) -> String {
    let trimmed = word.trim_matches(|c: char| {
        matches!(
            c,
            '`' | '\'' | '"' | ',' | ';' | ':' | '(' | ')' | '[' | ']'
        )
    });
    let trimmed = trimmed.strip_prefix("./").unwrap_or(trimmed);
    trimmed.trim_end_matches('/').to_owned()
}

fn looks_like_a_path(word: &str) -> bool {
    !word.is_empty()
        && !word.contains("://")
        && (word.contains('/')
            || word.rsplit_once('.').is_some_and(|(stem, end)| {
                !stem.is_empty()
                    && !end.is_empty()
                    && end.chars().all(|c| c.is_ascii_alphanumeric())
            }))
}

fn covers(outer: &str, inner: &str) -> bool {
    outer == inner
        || inner
            .strip_prefix(outer)
            .is_some_and(|rest| rest.starts_with('/'))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Weight {
    Light,
    Heavy,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Overlap {
    pub files: Vec<String>,
    pub weight: Weight,
}

#[must_use]
pub fn overlap(mine: &Footprint, theirs: &Footprint) -> Option<Overlap> {
    let mut shared = BTreeSet::new();
    for ours in &mine.0 {
        for other in &theirs.0 {
            if covers(ours, other) {
                shared.insert(other.clone());
            } else if covers(other, ours) {
                shared.insert(ours.clone());
            }
        }
    }
    if shared.is_empty() {
        return None;
    }
    let smaller = mine.len().min(theirs.len());
    let heavy = shared.len() >= MOST_SHARED_BEFORE_HEAVY && shared.len() * 2 > smaller;
    Some(Overlap {
        files: shared.into_iter().collect(),
        weight: if heavy { Weight::Heavy } else { Weight::Light },
    })
}

#[cfg(test)]
mod tests {
    use super::{Footprint, Weight, overlap};

    fn files(names: &[&str]) -> Footprint {
        Footprint::of_files(names)
    }

    #[test]
    fn work_on_other_files_does_not_overlap() {
        assert_eq!(
            overlap(&files(&["a/x.rs"]), &files(&["b/y.rs", "a/z.rs"])),
            None
        );
        assert_eq!(overlap(&Footprint::default(), &files(&["a/x.rs"])), None);
    }

    #[test]
    fn one_shared_file_is_a_light_overlap_naming_it() {
        let found = overlap(&files(&["a/x.rs", "b/y.rs", "c/z.rs"]), &files(&["a/x.rs"])).unwrap();
        assert_eq!(found.files, ["a/x.rs"]);
        assert_eq!(found.weight, Weight::Light);
    }

    #[test]
    fn most_of_the_smaller_side_shared_is_heavy() {
        let mine = files(&["a/x.rs", "a/y.rs", "b/z.rs"]);
        let theirs = files(&["a/x.rs", "a/y.rs", "c/w.rs", "c/v.rs", "c/u.rs"]);
        let found = overlap(&mine, &theirs).unwrap();
        assert_eq!(found.files, ["a/x.rs", "a/y.rs"]);
        assert_eq!(found.weight, Weight::Heavy);
    }

    #[test]
    fn a_few_shared_files_among_many_stay_light() {
        let mine = files(&["a/1", "a/2", "b/1", "b/2", "c/1", "c/2"]);
        let theirs = files(&["a/1", "a/2", "d/1", "d/2", "d/3", "d/4"]);
        assert_eq!(overlap(&mine, &theirs).unwrap().weight, Weight::Light);
    }

    #[test]
    fn a_declared_folder_covers_the_files_in_it() {
        let declared =
            Footprint::declared(["`crates/app/src/roost/`", "docs/design.md (the notes)"]);
        assert_eq!(
            declared.paths().collect::<Vec<_>>(),
            ["crates/app/src/roost", "docs/design.md"]
        );
        let found = overlap(
            &declared,
            &files(&[
                "crates/app/src/roost/keeper.rs",
                "crates/app/src/roost_other.rs",
            ]),
        )
        .unwrap();
        assert_eq!(found.files, ["crates/app/src/roost/keeper.rs"]);
    }

    #[test]
    fn prose_and_links_are_not_paths() {
        let declared =
            Footprint::declared(["the keeper and the board", "see https://example.com/a"]);
        assert!(declared.is_empty());
    }

    #[test]
    fn footprints_join() {
        let joined = files(&["a/x"]).with(&files(&["b/y"]));
        assert_eq!(joined.len(), 2);
    }
}
