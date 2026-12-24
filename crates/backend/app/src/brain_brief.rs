use std::collections::{BTreeMap, BTreeSet};

use plumage_backend_domain::{
    BriefQuery, Candidate, Entry, EntryDraft, EntryError, EntryKind, Field, Item, ItemState,
    rank_for_brief,
};
use plumage_kernel::{
    BrainEntry, CommitId, EntryName, Fault, FeatureItem, FeatureItemState, FeatureSummary,
    ItemName, Prose, ThreadDecision, ThreadKind,
};

use crate::read_project::archived_threads;
use crate::search_brain::similarities;
use crate::{
    Author, BrainStore, BrainStoreError, ChatStore, Clock, Edit, Embedder, Freshness, ItemStore,
    ItemStoreError, OpenBigPicture, Overlap, SayInThread, ThreadStore, VectorCache,
};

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

/// Everything a designer gets from the brain and the board: every recorded decision across threads
/// (big picture first), every feature thread with its board items' states, and every decision,
/// feature, repo and relevant lesson from the brain.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DesignerContext {
    pub decisions: Vec<ThreadDecision>,
    pub features: Vec<FeatureSummary>,
    pub entries: Vec<BrainEntry>,
    pub freshness: Freshness,
}

#[derive(Debug, thiserror::Error)]
pub enum DesignerBrainError {
    #[error("the brain is unavailable")]
    BrainUnavailable(#[source] Fault),
    #[error("the board is unavailable")]
    BoardUnavailable(#[source] Fault),
}

/// Gathers every decision and feature across threads, leaving out archived work, together with the brain entries a designer
/// needs so it keeps context across threads.
pub struct DesignerBrain<'a, S, B, E, V> {
    pub store: &'a S,
    pub brain: &'a B,
    pub embedder: &'a E,
    pub vectors: &'a V,
}

impl<S: ItemStore + ThreadStore + ChatStore, B: BrainStore, E: Embedder, V: VectorCache>
    DesignerBrain<'_, S, B, E, V>
{
    pub async fn run(
        &self,
        query: &BriefQuery,
        lesson_limit: usize,
    ) -> Result<DesignerContext, DesignerBrainError> {
        sync_best_effort(self.brain).await;
        let brain = self.brain.brain().await.map_err(|error| match error {
            BrainStoreError::Unreachable(fault) | BrainStoreError::Unavailable(fault) => {
                DesignerBrainError::BrainUnavailable(fault)
            }
        })?;
        let archived = archived_threads(self.store)
            .await
            .map_err(board_unavailable)?;
        let stored_threads: Vec<_> = self
            .store
            .threads()
            .await
            .map_err(board_unavailable)?
            .into_iter()
            .filter(|stored| !archived.contains(&stored.thread.id))
            .collect();
        let stored_items = self.store.list().await.map_err(board_unavailable)?;
        let (decisions, features) = gather_threads(stored_threads, &stored_items);

        let live: Vec<(&EntryName, &Entry)> = brain
            .entries
            .iter()
            .filter_map(|kept| match &kept.entry {
                Ok(entry) if !entry.retired => Some((&kept.name, entry)),
                Ok(_) | Err(_) => None,
            })
            .collect();
        let mut included = BTreeSet::new();
        let mut entries = Vec::new();
        for wanted in [EntryKind::Decision, EntryKind::Feature, EntryKind::Repo] {
            for (name, entry) in &live {
                if entry.kind == wanted && included.insert((*name).clone()) {
                    entries.push((*entry).clone().into_brain_entry((*name).clone()));
                }
            }
        }
        let lessons: Vec<(&EntryName, &Entry)> = live
            .into_iter()
            .filter(|(_, entry)| entry.kind == EntryKind::Lesson)
            .collect();
        if !lessons.is_empty() && lesson_limit > 0 {
            let candidates: Vec<Candidate> = lessons
                .iter()
                .map(|(name, entry)| Candidate { name, entry })
                .collect();
            let scores = if query.text.trim().is_empty() {
                None
            } else {
                similarities(self.embedder, self.vectors, &lessons, &query.text).await
            };
            let by_name: BTreeMap<&EntryName, &Entry> = lessons.into_iter().collect();
            for hit in rank_for_brief(&candidates, query, scores.as_deref())
                .into_iter()
                .take(lesson_limit)
            {
                if let Some(entry) = by_name.get(&hit.name)
                    && included.insert(hit.name.clone())
                {
                    entries.push((*entry).clone().into_brain_entry(hit.name));
                }
            }
        }

        Ok(DesignerContext {
            decisions,
            features,
            entries,
            freshness: brain.freshness,
        })
    }
}

/// What writing, confirming or retiring a brain entry left in the store.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WriteOutcome {
    pub entry: BrainEntry,
    pub overlap: Option<Overlap>,
    pub conflict_noted: bool,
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

/// Writes, updates, confirms or retires entries in the brain, and raises any overlapping edit in
/// the Big picture thread instead of silently dropping either wording.
pub struct WriteBrain<'a, B, T, C> {
    pub brain: &'a B,
    pub threads: &'a T,
    pub clock: &'a C,
}

impl<B: BrainStore, T: ThreadStore, C: Clock> WriteBrain<'_, B, T, C> {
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
        let conflict_noted = match &written.overlap {
            Some(overlap) => self.note_overlap(overlap, &edit.author).await,
            None => false,
        };
        Ok(WriteOutcome {
            entry: written.entry.into_brain_entry(edit.name),
            overlap: written.overlap,
            conflict_noted,
        })
    }

    async fn note_overlap(&self, overlap: &Overlap, author: &Author) -> bool {
        let opened = OpenBigPicture {
            store: self.threads,
            clock: self.clock,
        }
        .run(&author.plume)
        .await;
        let Ok(thread) = opened else {
            return false;
        };
        let fields: Vec<&str> = overlap
            .fields
            .iter()
            .map(|field| match field {
                Field::Kind => "kind",
                Field::Text => "text",
                Field::ConfirmedBy => "confirmed-at",
            })
            .collect();
        let text = format!(
            "Overlapping edit to brain entry `{}` while working on `{}` (disagreed on {}). \
             Both wordings were kept in the page so a person or designer can reconcile them.",
            overlap.name,
            author.item,
            fields.join(", ")
        );
        let Ok(text) = Prose::parse(&text) else {
            return false;
        };
        let said = SayInThread {
            store: self.threads,
            clock: self.clock,
        }
        .run(&thread.id, &author.plume, &text)
        .await;
        said.is_ok()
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

fn board_unavailable(error: ItemStoreError) -> DesignerBrainError {
    match error {
        ItemStoreError::Unavailable(fault) => DesignerBrainError::BoardUnavailable(fault),
    }
}

fn write_store_error(error: BrainStoreError) -> WriteBrainError {
    match error {
        BrainStoreError::Unreachable(fault) => WriteBrainError::Unreachable(fault),
        BrainStoreError::Unavailable(fault) => WriteBrainError::Unavailable(fault),
    }
}

fn gather_threads(
    stored_threads: Vec<crate::StoredThread>,
    stored_items: &[crate::Stored],
) -> (Vec<ThreadDecision>, Vec<FeatureSummary>) {
    let items_by_name: BTreeMap<ItemName, &Item> = stored_items
        .iter()
        .map(|stored| (stored.item.name.clone(), &stored.item))
        .collect();
    let mut threads: Vec<_> = stored_threads
        .into_iter()
        .map(|stored| stored.thread)
        .collect();
    threads.sort_by(|a, b| {
        let kind_rank = |kind| match kind {
            ThreadKind::BigPicture => 0_u8,
            ThreadKind::Feature => 1_u8,
        };
        kind_rank(a.kind)
            .cmp(&kind_rank(b.kind))
            .then(a.closed.is_some().cmp(&b.closed.is_some()))
            .then(a.id.cmp(&b.id))
    });
    let mut decisions = Vec::new();
    let mut features = Vec::new();
    for thread in threads {
        for decision in &thread.decisions {
            decisions.push(ThreadDecision {
                thread: thread.id.clone(),
                thread_title: thread.title.clone(),
                thread_kind: thread.kind,
                decision: decision.clone(),
            });
        }
        if thread.kind == ThreadKind::Feature {
            let items = thread
                .sent
                .iter()
                .map(|sent| {
                    let state = items_by_name
                        .get(&sent.draft.name)
                        .map_or(FeatureItemState::Open, |item| item_state(item));
                    FeatureItem {
                        name: sent.draft.name.clone(),
                        title: sent.draft.title.clone(),
                        state,
                    }
                })
                .collect();
            features.push(FeatureSummary {
                thread: thread.id,
                title: thread.title,
                tags: thread.tags.into_iter().collect(),
                closed: thread.closed.is_some(),
                decisions: thread.decisions,
                items,
            });
        }
    }
    (decisions, features)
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
