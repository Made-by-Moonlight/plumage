use std::collections::{BTreeMap, BTreeSet};

use plumage_kernel::{EntryName, Line, RepoName, Tag};

use crate::brain::{Entry, paths_overlap, repo_matches};

const KEYWORD_WEIGHT: f32 = 0.4;
const SIMILARITY_WEIGHT: f32 = 0.6;
const KEYWORD_FLOOR: f32 = 0.1;
const SIMILARITY_FLOOR: f32 = 0.1;
const SATURATION: f32 = 1.2;
const STOP_WORDS: [&str; 24] = [
    "the", "and", "for", "are", "was", "but", "not", "how", "what", "why", "who", "when", "where",
    "which", "does", "did", "can", "this", "that", "with", "from", "into", "its", "our",
];

#[derive(Debug, Clone, Copy)]
pub struct Candidate<'a> {
    pub name: &'a EntryName,
    pub entry: &'a Entry,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Match {
    Exact,
    Ranked,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Hit {
    pub name: EntryName,
    pub matched: Match,
    pub score: f32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BriefQuery {
    pub repos: Vec<RepoName>,
    pub paths: Vec<Line>,
    pub tags: Vec<Tag>,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct BriefHit {
    pub name: EntryName,
    pub touches_paths: bool,
    pub matched: Match,
    pub score: f32,
}

pub fn embedding_text(entry: &Entry) -> String {
    let mut parts = vec![entry.text.as_str().to_owned()];
    parts.extend(entry.tags.iter().map(|tag| tag.as_str().replace('-', " ")));
    parts.join("\n")
}

pub fn cosine(first: &[f32], second: &[f32]) -> f32 {
    let dot: f32 = first.iter().zip(second).map(|(a, b)| a * b).sum();
    let norm = |v: &[f32]| v.iter().map(|x| x * x).sum::<f32>().sqrt();
    let scale = norm(first) * norm(second);
    if scale == 0.0 { 0.0 } else { dot / scale }
}

fn words(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphanumeric())
        .map(str::to_lowercase)
        .filter(|word| word.chars().count() > 2 && !STOP_WORDS.contains(&word.as_str()))
        .collect()
}

fn exact_matches(entry: &Entry, query: &[String]) -> usize {
    query
        .iter()
        .filter(|term| {
            entry.tags.iter().any(|tag| tag.as_str() == term.as_str())
                || entry.repos.iter().any(|repo| {
                    let repo = repo.as_str().to_lowercase();
                    repo == **term || repo.rsplit('/').next() == Some(term.as_str())
                })
                || entry.paths.iter().any(|path| covers(path.as_str(), term))
        })
        .count()
}

fn covers(path: &str, term: &str) -> bool {
    let path = path.trim_end_matches('/').to_lowercase();
    let term = term.trim_end_matches('/');
    term == path
        || term
            .strip_prefix(path.as_str())
            .is_some_and(|rest| rest.starts_with('/'))
}

fn keyword_scores(candidates: &[Candidate], query: &str) -> Vec<f32> {
    let terms: BTreeSet<String> = words(query).into_iter().collect();
    let documents: Vec<Vec<String>> = candidates
        .iter()
        .map(|candidate| {
            let entry = candidate.entry;
            let mut text = vec![entry.text.as_str().to_owned()];
            text.extend(entry.tags.iter().map(|t| t.as_str().to_owned()));
            text.extend(entry.paths.iter().map(|p| p.as_str().to_owned()));
            text.extend(entry.repos.iter().map(|r| r.as_str().to_owned()));
            words(&text.join(" "))
        })
        .collect();
    let mut containing: BTreeMap<&str, f32> = BTreeMap::new();
    for term in &terms {
        let count = documents.iter().filter(|doc| doc.contains(term)).count();
        containing.insert(term, f32::from(u16::try_from(count).unwrap_or(u16::MAX)));
    }
    let total = f32::from(u16::try_from(documents.len()).unwrap_or(u16::MAX));
    let raw: Vec<f32> = documents
        .iter()
        .map(|doc| {
            terms
                .iter()
                .map(|term| {
                    let frequency = f32::from(
                        u16::try_from(doc.iter().filter(|word| *word == term).count())
                            .unwrap_or(u16::MAX),
                    );
                    let seen = containing.get(term.as_str()).copied().unwrap_or(0.0);
                    let rarity = ((total - seen + 0.5) / (seen + 0.5)).ln_1p();
                    rarity * frequency / (frequency + SATURATION)
                })
                .sum()
        })
        .collect();
    let best = raw.iter().copied().fold(0.0, f32::max);
    if best == 0.0 {
        return raw;
    }
    raw.into_iter().map(|score| score / best).collect()
}
pub fn rank(candidates: &[Candidate], query: &str, similarities: Option<&[f32]>) -> Vec<Hit> {
    let terms: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
    let keywords = keyword_scores(candidates, query);
    let mut exact = Vec::new();
    let mut ranked = Vec::new();
    for (index, candidate) in candidates.iter().enumerate() {
        if candidate.entry.retired {
            continue;
        }
        let keyword = keywords.get(index).copied().unwrap_or(0.0);
        let similar = similarities
            .and_then(|all| all.get(index))
            .map(|cosine| cosine.clamp(0.0, 1.0));
        let blended = match similar {
            Some(similar) => KEYWORD_WEIGHT * keyword + SIMILARITY_WEIGHT * similar,
            None => keyword,
        };
        let matches = exact_matches(candidate.entry, &terms);
        let hit = |matched| Hit {
            name: candidate.name.clone(),
            matched,
            score: blended,
        };
        if matches > 0 {
            exact.push((matches, hit(Match::Exact)));
        } else if keyword > KEYWORD_FLOOR || similar.is_some_and(|s| s > SIMILARITY_FLOOR) {
            ranked.push(hit(Match::Ranked));
        }
    }
    exact.sort_by(|(a, first), (b, second)| {
        b.cmp(a)
            .then(second.score.total_cmp(&first.score))
            .then(first.name.cmp(&second.name))
    });
    ranked.sort_by(|a, b| b.score.total_cmp(&a.score).then(a.name.cmp(&b.name)));
    exact
        .into_iter()
        .map(|(_, hit)| hit)
        .chain(ranked)
        .collect()
}

pub fn rank_for_brief(
    candidates: &[Candidate],
    query: &BriefQuery,
    similarities: Option<&[f32]>,
) -> Vec<BriefHit> {
    let has_text = !query.text.trim().is_empty();
    let keywords = if has_text {
        keyword_scores(candidates, &query.text)
    } else {
        vec![0.0; candidates.len()]
    };
    let mut exact = Vec::new();
    let mut ranked = Vec::new();
    for (index, candidate) in candidates.iter().enumerate() {
        let entry = candidate.entry;
        if entry.retired {
            continue;
        }
        let repo_hits = query
            .repos
            .iter()
            .filter(|wanted| entry.repos.iter().any(|repo| repo_matches(repo, wanted)))
            .count();
        let matches_repo = query.repos.is_empty() || repo_hits > 0;
        let path_hits = if matches_repo {
            query
                .paths
                .iter()
                .filter(|wanted| {
                    entry
                        .paths
                        .iter()
                        .any(|path| paths_overlap(path.as_str(), wanted.as_str()))
                })
                .count()
        } else {
            0
        };
        let tag_hits = query
            .tags
            .iter()
            .filter(|wanted| entry.tags.contains(wanted))
            .count();
        let touches_paths = path_hits > 0;
        let keyword = keywords.get(index).copied().unwrap_or(0.0);
        let similar = similarities
            .and_then(|all| all.get(index))
            .map(|cosine| cosine.clamp(0.0, 1.0));
        let blended = match similar {
            Some(similar) => KEYWORD_WEIGHT * keyword + SIMILARITY_WEIGHT * similar,
            None => keyword,
        };
        let hit = |matched| BriefHit {
            name: candidate.name.clone(),
            touches_paths,
            matched,
            score: blended,
        };
        if path_hits > 0 || tag_hits > 0 || repo_hits > 0 {
            exact.push(((path_hits, tag_hits, repo_hits), hit(Match::Exact)));
        } else if has_text
            && (keyword > KEYWORD_FLOOR || similar.is_some_and(|s| s > SIMILARITY_FLOOR))
        {
            ranked.push(hit(Match::Ranked));
        }
    }
    exact.sort_by(|(a, first), (b, second)| {
        b.cmp(a)
            .then(second.score.total_cmp(&first.score))
            .then(first.name.cmp(&second.name))
    });
    ranked.sort_by(|a, b| b.score.total_cmp(&a.score).then(a.name.cmp(&b.name)));
    exact
        .into_iter()
        .map(|(_, hit)| hit)
        .chain(ranked)
        .collect()
}

#[cfg(test)]
mod tests {
    use plumage_kernel::{CommitId, Line, Prose, RepoName, Tag};

    use super::*;
    use crate::brain::{EntryDraft, EntryKind};

    fn entry(text: &str, repo: &str, path: &str, tag: &str) -> Entry {
        Entry::write(EntryDraft {
            kind: EntryKind::Lesson,
            text: Prose::parse(text).unwrap(),
            repos: vec![RepoName::parse(repo).unwrap()],
            paths: vec![Line::parse(path).unwrap()],
            tags: vec![Tag::parse(tag).unwrap()],
            links: vec![],
            confirmed_by: Some(CommitId::parse(&"a".repeat(40)).unwrap()),
        })
        .unwrap()
    }

    fn names(hits: &[Hit]) -> Vec<&str> {
        hits.iter().map(|hit| hit.name.as_str()).collect()
    }

    fn run(entries: &[(&str, Entry)], query: &str, similarities: Option<&[f32]>) -> Vec<Hit> {
        let names: Vec<EntryName> = entries
            .iter()
            .map(|(name, _)| EntryName::parse(name).unwrap())
            .collect();
        let candidates: Vec<Candidate> = names
            .iter()
            .zip(entries)
            .map(|(name, (_, entry))| Candidate { name, entry })
            .collect();
        rank(&candidates, query, similarities)
    }

    fn sample() -> Vec<(&'static str, Entry)> {
        vec![
            (
                "tokens",
                entry("Tokens rotate weekly.", "acme/web", "src/auth", "auth"),
            ),
            (
                "cache",
                entry(
                    "The cache is flushed on deploy.",
                    "acme/api",
                    "src/cache",
                    "perf",
                ),
            ),
        ]
    }

    #[test]
    fn a_tag_path_or_repo_match_comes_before_better_keyword_matches() {
        let entries = sample();
        for query in ["perf", "src/cache/lru.rs", "acme/api", "api"] {
            let hits = run(&entries, &format!("{query} tokens rotate"), None);
            assert_eq!(names(&hits)[0], "cache", "{query}");
            assert_eq!(hits[0].matched, Match::Exact);
            assert_eq!(hits[1].matched, Match::Ranked);
        }
    }

    #[test]
    fn keywords_rank_by_how_much_of_the_query_an_entry_holds() {
        let hits = run(&sample(), "cache flushed deploy", None);
        assert_eq!(names(&hits), ["cache"]);
    }

    #[test]
    fn similarity_finds_an_entry_with_no_shared_words() {
        let hits = run(&sample(), "how do credentials expire", Some(&[0.8, 0.05]));
        assert_eq!(names(&hits), ["tokens"]);
    }

    #[test]
    fn a_query_that_matches_nothing_finds_nothing() {
        assert_eq!(names(&run(&sample(), "zebra", None)), [] as [&str; 0]);
    }

    #[test]
    fn cosine_of_unrelated_or_empty_vectors_is_zero() {
        assert!(cosine(&[1.0, 0.0], &[0.0, 1.0]).abs() < f32::EPSILON);
        assert!(cosine(&[], &[]).abs() < f32::EPSILON);
        assert!((cosine(&[2.0, 0.0], &[1.0, 0.0]) - 1.0).abs() < 1e-6);
    }

    #[test]
    fn the_embedding_text_holds_the_text_and_the_tags() {
        let text = embedding_text(&sample()[0].1);
        assert_eq!(text, "Tokens rotate weekly.\nauth");
    }

    #[test]
    fn retired_entries_are_left_out_of_search_and_briefs() {
        let mut entries = sample();
        entries[0].1 = entries[0]
            .1
            .clone()
            .retire(CommitId::parse(&"b".repeat(40)).unwrap());
        assert_eq!(names(&run(&entries, "tokens auth", None)), [] as [&str; 0]);

        let query = BriefQuery {
            repos: vec![RepoName::parse("web").unwrap()],
            paths: vec![Line::parse("src/auth/login.rs").unwrap()],
            tags: vec![Tag::parse("auth").unwrap()],
            text: "tokens".to_owned(),
        };
        let names_list: Vec<EntryName> = entries
            .iter()
            .map(|(name, _)| EntryName::parse(name).unwrap())
            .collect();
        let candidates: Vec<Candidate> = names_list
            .iter()
            .zip(&entries)
            .map(|(name, (_, entry))| Candidate { name, entry })
            .collect();
        assert_eq!(
            rank_for_brief(&candidates, &query, None),
            [] as [BriefHit; 0]
        );
    }

    #[test]
    fn brief_ranking_puts_path_then_tag_then_repo_matches_first() {
        let entries = vec![
            (
                "repo-only",
                entry("General note.", "acme/plumage", "docs", "other"),
            ),
            (
                "tag-hit",
                entry("Auth rule.", "acme/other", "src/x", "auth"),
            ),
            (
                "path-hit",
                entry("Backend detail.", "acme/plumage", "crates/backend", "other"),
            ),
            (
                "unrelated",
                entry("Zebra facts.", "acme/zoo", "animals", "zoo"),
            ),
        ];
        let query = BriefQuery {
            repos: vec![RepoName::parse("plumage").unwrap()],
            paths: vec![Line::parse("crates/backend/app/src/lib.rs").unwrap()],
            tags: vec![Tag::parse("auth").unwrap()],
            text: "rotate tokens".to_owned(),
        };
        let names_list: Vec<EntryName> = entries
            .iter()
            .map(|(name, _)| EntryName::parse(name).unwrap())
            .collect();
        let candidates: Vec<Candidate> = names_list
            .iter()
            .zip(&entries)
            .map(|(name, (_, entry))| Candidate { name, entry })
            .collect();
        let hits = rank_for_brief(&candidates, &query, None);
        let found: Vec<(&str, bool)> = hits
            .iter()
            .map(|hit| (hit.name.as_str(), hit.touches_paths))
            .collect();
        assert_eq!(
            found,
            [("path-hit", true), ("tag-hit", false), ("repo-only", false)]
        );
    }
}
