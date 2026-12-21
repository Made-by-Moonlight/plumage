use std::collections::BTreeMap;
use std::future::Future;

use plumage_backend_domain::{Candidate, Entry, Hit, Match, cosine, embedding_text, rank};
use plumage_kernel::{BrainEntry, EntryName, Fault};

use crate::{BrainStore, BrainStoreError, Freshness};

#[derive(Debug, thiserror::Error)]
pub enum EmbedderError {
    #[error("the embedding model is unavailable")]
    Unavailable(#[source] Fault),
}

/// Turns text into vectors whose cosine says how close in meaning two texts are.
pub trait Embedder: Send + Sync {
    /// One vector per text, in order.
    fn embed(
        &self,
        texts: &[String],
    ) -> impl Future<Output = Result<Vec<Vec<f32>>, EmbedderError>> + Send;
}

/// The vector of one entry, with the text it was made from, so a changed entry is embedded again.
#[derive(Debug, Clone, PartialEq)]
pub struct Cached {
    pub name: EntryName,
    pub text: String,
    pub vector: Vec<f32>,
}

#[derive(Debug, thiserror::Error)]
pub enum VectorCacheError {
    #[error("the vector cache is unavailable")]
    Unavailable(#[source] Fault),
}

/// Vectors kept on this machine, never shared with the brain's remote.
pub trait VectorCache: Send + Sync {
    fn load(&self) -> impl Future<Output = Result<Vec<Cached>, VectorCacheError>> + Send;

    /// Replaces everything held.
    fn save(&self, vectors: &[Cached])
    -> impl Future<Output = Result<(), VectorCacheError>> + Send;
}

/// How a search ranked the entries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ranking {
    /// Keywords and similarity of meaning.
    Blended,
    /// The embedding model could not be used, so only keywords and exact matches ranked.
    KeywordsOnly,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Found {
    pub hits: Vec<Hit>,
    pub ranking: Ranking,
    pub freshness: Freshness,
}

/// One search match together with the full entry it came from.
#[derive(Debug, Clone, PartialEq)]
pub struct FoundEntry {
    pub entry: BrainEntry,
    pub matched: Match,
    pub score: f32,
}

/// Search hits with their full entries, ready for callers that display them.
#[derive(Debug, Clone, PartialEq)]
pub struct FoundEntries {
    pub hits: Vec<FoundEntry>,
    pub ranking: Ranking,
    pub freshness: Freshness,
}

#[derive(Debug, thiserror::Error)]
pub enum SearchBrainError {
    #[error("the brain is unavailable")]
    Unavailable(#[source] Fault),
}

/// Searches the local copy of the brain. Entries naming the query's repo, tag or path come
/// first; the rest are ranked by keywords blended with similarity of meaning.
pub struct SearchBrain<'a, B, E, V> {
    pub brain: &'a B,
    pub embedder: &'a E,
    pub vectors: &'a V,
}

impl<B: BrainStore, E: Embedder, V: VectorCache> SearchBrain<'_, B, E, V> {
    pub async fn run(&self, query: &str, limit: usize) -> Result<Found, SearchBrainError> {
        let found = self.run_entries(query, limit).await?;
        let hits = found
            .hits
            .into_iter()
            .map(|hit| Hit {
                name: hit.entry.name,
                matched: hit.matched,
                score: hit.score,
            })
            .collect();
        Ok(Found {
            hits,
            ranking: found.ranking,
            freshness: found.freshness,
        })
    }

    /// Searches the local copy of the brain and returns each hit with its full entry.
    pub async fn run_entries(
        &self,
        query: &str,
        limit: usize,
    ) -> Result<FoundEntries, SearchBrainError> {
        let brain = self.brain.brain().await.map_err(unavailable)?;
        let entries: Vec<(&EntryName, &Entry)> = brain
            .entries
            .iter()
            .filter_map(|kept| match &kept.entry {
                Ok(entry) if !entry.retired => Some((&kept.name, entry)),
                Ok(_) | Err(_) => None,
            })
            .collect();
        let candidates: Vec<Candidate> = entries
            .iter()
            .map(|(name, entry)| Candidate { name, entry })
            .collect();
        let similarities = similarities(self.embedder, self.vectors, &entries, query).await;
        let ranking = if similarities.is_some() {
            Ranking::Blended
        } else {
            Ranking::KeywordsOnly
        };
        let mut hits = rank(&candidates, query, similarities.as_deref());
        hits.truncate(limit);
        let by_name: BTreeMap<&EntryName, &Entry> = entries.into_iter().collect();
        let hits = hits
            .into_iter()
            .filter_map(|hit| {
                let entry = by_name.get(&hit.name)?;
                Some(FoundEntry {
                    entry: (*entry).clone().into_brain_entry(hit.name),
                    matched: hit.matched,
                    score: hit.score,
                })
            })
            .collect();
        Ok(FoundEntries {
            hits,
            ranking,
            freshness: brain.freshness,
        })
    }
}

pub(crate) async fn similarities<E: Embedder, V: VectorCache>(
    embedder: &E,
    vectors: &V,
    entries: &[(&EntryName, &Entry)],
    query: &str,
) -> Option<Vec<f32>> {
    let held: Vec<Cached> = vectors.load().await.unwrap_or_default();
    let held: BTreeMap<&EntryName, &Cached> =
        held.iter().map(|cached| (&cached.name, cached)).collect();
    let texts: Vec<String> = entries
        .iter()
        .map(|(_, entry)| embedding_text(entry))
        .collect();
    let missing: Vec<usize> = (0..entries.len())
        .filter(|&i| {
            let fresh = entries
                .get(i)
                .zip(texts.get(i))
                .and_then(|((name, _), text)| held.get(*name).map(|c| &c.text == text));
            fresh != Some(true)
        })
        .collect();
    let mut to_embed: Vec<String> = missing
        .iter()
        .filter_map(|&i| texts.get(i).cloned())
        .collect();
    to_embed.push(query.to_owned());
    let mut made = match embedder.embed(&to_embed).await {
        Ok(made) if made.len() == to_embed.len() => made,
        Ok(_) | Err(EmbedderError::Unavailable(_)) => return None,
    };
    let query_vector = made.pop()?;
    let mut made = made.into_iter();
    let mut all = Vec::with_capacity(entries.len());
    for (i, (name, _)) in entries.iter().enumerate() {
        let text = texts.get(i)?.clone();
        let vector = if missing.contains(&i) {
            made.next()?
        } else {
            held.get(*name)?.vector.clone()
        };
        all.push(Cached {
            name: (*name).clone(),
            text,
            vector,
        });
    }
    if !missing.is_empty() {
        match vectors.save(&all).await {
            Ok(()) | Err(VectorCacheError::Unavailable(_)) => {}
        }
    }
    Some(
        all.iter()
            .map(|cached| cosine(&cached.vector, &query_vector))
            .collect(),
    )
}

fn unavailable(error: BrainStoreError) -> SearchBrainError {
    match error {
        BrainStoreError::Unreachable(fault) | BrainStoreError::Unavailable(fault) => {
            SearchBrainError::Unavailable(fault)
        }
    }
}
