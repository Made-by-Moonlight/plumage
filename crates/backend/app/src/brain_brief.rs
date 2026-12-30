use std::collections::BTreeMap;

use plumage_backend_domain::{
    BriefQuery, Candidate, Entry, EntryDraft, EntryError, Item, ItemState, rank_for_brief,
};
use plumage_kernel::{BrainEntry, CommitId, EntryName, Fault, FeatureItemState};

use crate::search_brain::similarities;
use crate::{Author, BrainStore, BrainStoreError, Edit, Embedder, Freshness, Overlap, VectorCache};

/// One entry matched for a work item's brief, noting whether it overlaps the item's paths.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MatchedEntry {
    pub entry: BrainEntry,
    pub touches_paths: bool,
}

/// The brain entries matching an item's paths, repos and tags, with how fresh the local copy is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MatchedBrain {
    pub entries: Vec<MatchedEntry>,
    pub freshness: Freshness,
}

#[derive(Debug, thiserror::Error)]
pub enum BriefBrainError {
    #[error("the brain is unavailable")]
    Unavailable(#[source] Fault),
}

/// Reads the brain for an item's brief. Syncs cheaply first, never failing when the remote is
/// unreachable: it serves the local copy and reports its freshness. Stale entries touching the
/// item's paths are always kept even when `limit` is smaller.
pub struct BriefBrain<'a, B, E, V> {
    pub brain: &'a B,
    pub embedder: &'a E,
    pub vectors: &'a V,
}

impl<B: BrainStore, E: Embedder, V: VectorCache> BriefBrain<'_, B, E, V> {
    pub async fn run(
        &self,
        query: &BriefQuery,
        limit: usize,
    ) -> Result<MatchedBrain, BriefBrainError> {
        sync_best_effort(self.brain).await;
        let brain = self.brain.brain().await.map_err(brief_unavailable)?;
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
        let scores = if query.text.trim().is_empty() {
            None
        } else {
            similarities(self.embedder, self.vectors, &entries, &query.text).await
        };
        let hits = rank_for_brief(&candidates, query, scores.as_deref());
        let by_name: BTreeMap<&EntryName, &Entry> = entries.into_iter().collect();
        let mut matched = Vec::new();
        for hit in hits {
            let Some(entry) = by_name.get(&hit.name) else {
                continue;
            };
            let must_keep = hit.touches_paths && entry.stale;
            if matched.len() < limit || must_keep {
                matched.push(MatchedEntry {
                    entry: (*entry).clone().into_brain_entry(hit.name),
                    touches_paths: hit.touches_paths,
                });
            }
        }
        Ok(MatchedBrain {
            entries: matched,
            freshness: brain.freshness,
        })
    }
}

/// What writing, confirming or retiring a brain entry left in the store.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WriteOutcome {
    pub entry: BrainEntry,
    pub overlap: Option<Overlap>,
}

#[derive(Debug, thiserror::Error)]
pub enum WriteBrainError {
    #[error(
        "the entry is {length} characters and the limit is {max}; split it into smaller entries \
         that link to each other"
    )]
    TooLong { length: usize, max: usize },
    #[error("an entry needs at least one repo")]
    NoRepo,
    #[error("there is no brain entry named {0}")]
    NotFound(EntryName),
    #[error("the brain entry {0} is broken on disk and cannot be updated automatically")]
    BrokenPage(EntryName),
    #[error("the brain's remote cannot be reached")]
    Unreachable(#[source] Fault),
    #[error("the brain is unavailable")]
    Unavailable(#[source] Fault),
}

/// Writes, updates, confirms or retires entries in the brain. An overlapping edit keeps both
/// wordings in the page and is named in what the write returns, so neither is silently dropped.
pub struct WriteBrain<'a, B> {
    pub brain: &'a B,
}

impl<B: BrainStore> WriteBrain<'_, B> {
    pub async fn write(
        &self,
        name: &EntryName,
        draft: EntryDraft,
        base: Option<Entry>,
        author: Author,
    ) -> Result<WriteOutcome, WriteBrainError> {
        let entry = Entry::write(draft).map_err(|error| match error {
            EntryError::TooLong { length, max } => WriteBrainError::TooLong { length, max },
            EntryError::NoRepo => WriteBrainError::NoRepo,
        })?;
        self.apply(Edit {
            name: name.clone(),
            base,
            entry,
            author,
        })
        .await
    }

    /// Writes what a removal keeps, which may belong to no repo.
    pub async fn write_kept(
        &self,
        name: &EntryName,
        draft: EntryDraft,
        author: Author,
    ) -> Result<WriteOutcome, WriteBrainError> {
        let entry = Entry::write_kept(draft).map_err(|error| match error {
            EntryError::TooLong { length, max } => WriteBrainError::TooLong { length, max },
            EntryError::NoRepo => WriteBrainError::NoRepo,
        })?;
        self.apply(Edit {
            name: name.clone(),
            base: None,
            entry,
            author,
        })
        .await
    }

    pub async fn confirm(
        &self,
        name: &EntryName,
        commit: CommitId,
        author: Author,
    ) -> Result<WriteOutcome, WriteBrainError> {
        let current = self.existing(name).await?;
        let updated = current.clone().confirm(commit);
        self.apply(Edit {
            name: name.clone(),
            base: Some(current),
            entry: updated,
            author,
        })
        .await
    }

    pub async fn retire(
        &self,
        name: &EntryName,
        commit: CommitId,
        author: Author,
    ) -> Result<WriteOutcome, WriteBrainError> {
        let current = self.existing(name).await?;
        let updated = current.clone().retire(commit);
        self.apply(Edit {
            name: name.clone(),
            base: Some(current),
            entry: updated,
            author,
        })
        .await
    }

    async fn existing(&self, name: &EntryName) -> Result<Entry, WriteBrainError> {
        sync_best_effort(self.brain).await;
        let brain = self.brain.brain().await.map_err(write_store_error)?;
        let Some(kept) = brain.entries.into_iter().find(|kept| kept.name == *name) else {
            return Err(WriteBrainError::NotFound(name.clone()));
        };
        match kept.entry {
            Ok(entry) => Ok(entry),
            Err(_) => Err(WriteBrainError::BrokenPage(name.clone())),
        }
    }

    async fn apply(&self, edit: Edit) -> Result<WriteOutcome, WriteBrainError> {
        let written = self.brain.write(&edit).await.map_err(write_store_error)?;
        Ok(WriteOutcome {
            entry: written.entry.into_brain_entry(edit.name),
            overlap: written.overlap,
        })
    }
}

async fn sync_best_effort<B: BrainStore>(brain: &B) {
    match brain.sync().await {
        Ok(_) | Err(BrainStoreError::Unreachable(_) | BrainStoreError::Unavailable(_)) => {}
    }
}

fn brief_unavailable(error: BrainStoreError) -> BriefBrainError {
    match error {
        BrainStoreError::Unreachable(fault) | BrainStoreError::Unavailable(fault) => {
            BriefBrainError::Unavailable(fault)
        }
    }
}

fn write_store_error(error: BrainStoreError) -> WriteBrainError {
    match error {
        BrainStoreError::Unreachable(fault) => WriteBrainError::Unreachable(fault),
        BrainStoreError::Unavailable(fault) => WriteBrainError::Unavailable(fault),
    }
}

pub(crate) fn item_state(item: &Item) -> FeatureItemState {
    if item.withdrawn.is_some() {
        return FeatureItemState::Withdrawn;
    }
    match item.state {
        ItemState::Open => FeatureItemState::Open,
        ItemState::Waiting(_) => FeatureItemState::Waiting,
        ItemState::Claimed(_) => FeatureItemState::InProgress,
        ItemState::Done(_) => FeatureItemState::Done,
    }
}
