use std::collections::BTreeMap;
use std::future::{Future, ready};
use std::sync::{Arc, Mutex, PoisonError};

use plumage_backend_app::{
    Author, Brain, BrainStore, BrainStoreError, BriefBrain, Cached, ChatStore, Clock,
    DesignerBrain, Edit, Embedder, EmbedderError, Freshness, ItemStore, Kept, Overlap, Ranking,
    SearchBrain, ThreadStore, VectorCache, VectorCacheError, WriteBrain, Written,
};
use plumage_backend_brain_embedder::Model2VecEmbedder;
use plumage_backend_domain::{
    BriefQuery, ENTRY_LIMIT, Entry, EntryDraft, EntryKind, Field, Match, settle,
};
use plumage_kernel::{
    BrainEntry, CommitId, EntryName, Fault, FeatureItem, FeatureItemState, FeatureSummary,
    ItemName, Line, PlumeName, Prose, RepoName, Tag, ThreadDecision, ThreadKind,
};
use plumage_protocol::brain::v1 as pb;
use plumage_protocol::brain::v1::brain_service_server::BrainService;
use plumage_protocol::design::v1 as design_pb;
use tonic::{Request, Response, Status};

use crate::status;
use crate::wire::{self, FieldViolation, Reader, texts};

const DEFAULT_LIMIT: usize = 12;
const MAX_LIMIT: usize = 200;

#[derive(Debug, Default)]
pub struct MemoryBrain {
    entries: Mutex<BTreeMap<EntryName, Entry>>,
}

impl BrainStore for MemoryBrain {
    fn brain(&self) -> impl Future<Output = Result<Brain, BrainStoreError>> + Send {
        let held = self.entries.lock().unwrap_or_else(PoisonError::into_inner);
        let entries = held
            .iter()
            .map(|(name, entry)| Kept {
                name: name.clone(),
                entry: Ok(entry.clone()),
            })
            .collect();
        ready(Ok(Brain {
            entries,
            freshness: Freshness::Local,
        }))
    }

    fn sync(&self) -> impl Future<Output = Result<Freshness, BrainStoreError>> + Send {
        ready(Ok(Freshness::Local))
    }

    fn write(&self, edit: &Edit) -> impl Future<Output = Result<Written, BrainStoreError>> + Send {
        let mut held = self.entries.lock().unwrap_or_else(PoisonError::into_inner);
        let settled = settle(edit.base.as_ref(), &edit.entry, held.get(&edit.name));
        held.insert(edit.name.clone(), settled.entry.clone());
        let overlap = (!settled.overlaps.is_empty()).then(|| Overlap {
            name: edit.name.clone(),
            fields: settled.overlaps,
        });
        ready(Ok(Written {
            entry: settled.entry,
            overlap,
        }))
    }
}

#[derive(Debug, thiserror::Error)]
#[error("no embedding model is configured")]
struct NoModel;

#[derive(Clone)]
pub enum OptionalEmbedder {
    Loaded(Model2VecEmbedder),
    Unavailable,
}

impl Embedder for OptionalEmbedder {
    async fn embed(&self, texts: &[String]) -> Result<Vec<Vec<f32>>, EmbedderError> {
        match self {
            Self::Loaded(embedder) => embedder.embed(texts).await,
            Self::Unavailable => Err(EmbedderError::Unavailable(Fault::new(NoModel))),
        }
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct NoVectorCache;

impl VectorCache for NoVectorCache {
    fn load(&self) -> impl Future<Output = Result<Vec<Cached>, VectorCacheError>> + Send {
        ready(Ok(Vec::new()))
    }

    fn save(&self, _: &[Cached]) -> impl Future<Output = Result<(), VectorCacheError>> + Send {
        ready(Ok(()))
    }
}

pub struct BrainHandler<S, C, B, E, V> {
    store: Arc<S>,
    clock: Arc<C>,
    brain: Arc<B>,
    embedder: Arc<E>,
    vectors: Arc<V>,
}

impl<S, C, B, E, V> BrainHandler<S, C, B, E, V> {
    pub fn new(
        store: Arc<S>,
        clock: Arc<C>,
        brain: Arc<B>,
        embedder: Arc<E>,
        vectors: Arc<V>,
    ) -> Self {
        Self {
            store,
            clock,
            brain,
            embedder,
            vectors,
        }
    }
}

fn clamp_limit(raw: u32) -> usize {
    if raw == 0 {
        DEFAULT_LIMIT
    } else {
        usize::try_from(raw)
            .unwrap_or(MAX_LIMIT)
            .clamp(1, MAX_LIMIT)
    }
}

fn entry_kind(kind: EntryKind) -> pb::EntryKind {
    match kind {
        EntryKind::Decision => pb::EntryKind::Decision,
        EntryKind::Feature => pb::EntryKind::Feature,
        EntryKind::Lesson => pb::EntryKind::Lesson,
        EntryKind::Repo => pb::EntryKind::Repo,
    }
}

fn parse_entry_kind(field: &'static str, raw: i32, reader: &mut Reader) -> Option<EntryKind> {
    match pb::EntryKind::try_from(raw) {
        Ok(pb::EntryKind::Decision) => Some(EntryKind::Decision),
        Ok(pb::EntryKind::Feature) => Some(EntryKind::Feature),
        Ok(pb::EntryKind::Lesson) => Some(EntryKind::Lesson),
        Ok(pb::EntryKind::Repo) => Some(EntryKind::Repo),
        Ok(pb::EntryKind::Unspecified) | Err(_) => {
            reader.violations.push(FieldViolation {
                field,
                problem: "must be decision, feature, lesson or repo".to_owned(),
            });
            None
        }
    }
}

fn brain_entry(entry: &BrainEntry) -> pb::BrainEntry {
    pb::BrainEntry {
        name: entry.name.to_string(),
        kind: entry_kind(entry.kind).into(),
        text: entry.text.to_string(),
        repos: texts(&entry.repos),
        paths: texts(&entry.paths),
        tags: texts(&entry.tags),
        links: texts(&entry.links),
        confirmed_by: entry
            .confirmed_by
            .as_ref()
            .map(ToString::to_string)
            .unwrap_or_default(),
        stale: entry.stale,
        over_limit: entry.over_limit,
        retired: entry.retired,
    }
}

fn freshness(freshness: Freshness) -> pb::BrainFreshness {
    match freshness {
        Freshness::Local => pb::BrainFreshness {
            kind: pb::BrainFreshnessKind::Local.into(),
            synced_at_ms: 0,
        },
        Freshness::Synced(at) => pb::BrainFreshness {
            kind: pb::BrainFreshnessKind::Synced.into(),
            synced_at_ms: at.get(),
        },
        Freshness::NeverSynced => pb::BrainFreshness {
            kind: pb::BrainFreshnessKind::NeverSynced.into(),
            synced_at_ms: 0,
        },
    }
}

fn overlap(overlap: &Overlap) -> pb::BrainOverlap {
    pb::BrainOverlap {
        name: overlap.name.to_string(),
        fields: overlap
            .fields
            .iter()
            .map(|field| {
                match field {
                    Field::Kind => pb::BrainField::Kind,
                    Field::Text => pb::BrainField::Text,
                    Field::ConfirmedBy => pb::BrainField::ConfirmedBy,
                }
                .into()
            })
            .collect(),
    }
}

fn thread_decision(decision: &ThreadDecision) -> pb::ThreadDecision {
    pb::ThreadDecision {
        thread: decision.thread.to_string(),
        thread_title: decision.thread_title.as_str().to_owned(),
        thread_kind: match decision.thread_kind {
            ThreadKind::Feature => design_pb::ThreadKind::Unspecified,
            ThreadKind::BigPicture => design_pb::ThreadKind::BigPicture,
        }
        .into(),
        decision: Some(wire::decision(&decision.decision)),
    }
}

pub fn feature_item(item: &FeatureItem) -> pb::FeatureItem {
    pb::FeatureItem {
        name: item.name.to_string(),
        title: item.title.as_str().to_owned(),
        state: match item.state {
            FeatureItemState::Open => pb::FeatureItemState::Open,
            FeatureItemState::Waiting => pb::FeatureItemState::Waiting,
            FeatureItemState::InProgress => pb::FeatureItemState::InProgress,
            FeatureItemState::Done => pb::FeatureItemState::Done,
            FeatureItemState::Withdrawn => pb::FeatureItemState::Withdrawn,
        }
        .into(),
    }
}

fn feature_summary(summary: &FeatureSummary) -> pb::FeatureSummary {
    pb::FeatureSummary {
        thread: summary.thread.to_string(),
        title: summary.title.as_str().to_owned(),
        tags: texts(&summary.tags),
        closed: summary.closed,
        decisions: summary.decisions.iter().map(wire::decision).collect(),
        items: summary.items.iter().map(feature_item).collect(),
    }
}

fn parse_brief_query(
    repos: &[String],
    paths: &[String],
    tags: &[String],
    text: String,
    reader: &mut Reader,
) -> BriefQuery {
    BriefQuery {
        repos: reader.many("repos", repos, RepoName::parse),
        paths: reader.many("paths", paths, Line::parse),
        tags: reader.many("tags", tags, Tag::parse),
        text,
    }
}

fn parse_author(author: Option<&pb::BrainAuthor>, reader: &mut Reader) -> Option<Author> {
    let missing = pb::BrainAuthor::default();
    let raw = author.unwrap_or(&missing);
    let plume = reader.one("author.plume", PlumeName::parse(&raw.plume));
    let item = reader.one("author.item", ItemName::parse(&raw.item));
    let model = reader.one("author.model", Line::parse(&raw.model));
    Some(Author {
        plume: plume?,
        item: item?,
        model: model?,
    })
}

fn parse_draft(draft: Option<&pb::EntryDraft>, reader: &mut Reader) -> Option<EntryDraft> {
    let missing = pb::EntryDraft::default();
    let raw = draft.unwrap_or(&missing);
    let kind = parse_entry_kind("draft.kind", raw.kind, reader);
    let text = reader.one("draft.text", Prose::parse(&raw.text));
    let repos = reader.many("draft.repos", &raw.repos, RepoName::parse);
    let paths = reader.many("draft.paths", &raw.paths, Line::parse);
    let tags = reader.many("draft.tags", &raw.tags, Tag::parse);
    let links = reader.many("draft.links", &raw.links, Line::parse);
    let confirmed_by = reader.optional("draft.confirmed_by", &raw.confirmed_by, CommitId::parse);
    Some(EntryDraft {
        kind: kind?,
        text: text?,
        repos,
        paths,
        tags,
        links,
        confirmed_by,
    })
}

fn parse_base(base: Option<&pb::BrainEntry>, reader: &mut Reader) -> Option<Entry> {
    let raw = base?;
    let kind = parse_entry_kind("base.kind", raw.kind, reader);
    let text = reader.one("base.text", Prose::parse(&raw.text));
    let repos = reader.many("base.repos", &raw.repos, RepoName::parse);
    let paths = reader.many("base.paths", &raw.paths, Line::parse);
    let tags = reader.many("base.tags", &raw.tags, Tag::parse);
    let links = reader.many("base.links", &raw.links, Line::parse);
    let confirmed_by = reader.optional("base.confirmed_by", &raw.confirmed_by, CommitId::parse);
    Some(Entry {
        kind: kind?,
        text: text?,
        repos,
        paths,
        tags,
        links,
        confirmed_by,
        stale: raw.stale,
        over_limit: raw.over_limit,
        retired: raw.retired,
    })
}

fn listing(brain: Brain, now_ms: i64) -> pb::ListBrainResponse {
    let mut entries = Vec::new();
    let mut broken = Vec::new();
    for kept in brain.entries {
        match kept.entry {
            Ok(held) if held.retired => {}
            Ok(held) => entries.push(brain_entry(&held.into_brain_entry(kept.name))),
            Err(problem) => broken.push(pb::BrokenPage {
                name: kept.name.to_string(),
                problem: problem.to_string(),
            }),
        }
    }
    pb::ListBrainResponse {
        entries,
        broken,
        freshness: Some(freshness(brain.freshness)),
        now_ms,
        entry_limit: u32::try_from(ENTRY_LIMIT).unwrap_or(u32::MAX),
    }
}

#[tonic::async_trait]
impl<S, C, B, E, V> BrainService for BrainHandler<S, C, B, E, V>
where
    S: ItemStore + ThreadStore + ChatStore + 'static,
    C: Clock + 'static,
    B: BrainStore + 'static,
    E: Embedder + 'static,
    V: VectorCache + 'static,
{
    async fn list_brain(
        &self,
        _request: Request<pb::ListBrainRequest>,
    ) -> Result<Response<pb::ListBrainResponse>, Status> {
        let brain = self
            .brain
            .brain()
            .await
            .map_err(|error| status::list_brain(&error))?;
        Ok(Response::new(listing(brain, self.clock.now().get())))
    }

    async fn search_brain(
        &self,
        request: Request<pb::SearchBrainRequest>,
    ) -> Result<Response<pb::SearchBrainResponse>, Status> {
        let raw = request.into_inner();
        let mut reader = Reader::default();
        let query = reader.one("query", Prose::parse(&raw.query));
        if !reader.violations.is_empty() {
            return Err(status::invalid(&reader.violations));
        }
        let Some(query) = query else {
            return Err(status::invalid(&reader.violations));
        };
        let found = SearchBrain {
            brain: &*self.brain,
            embedder: &*self.embedder,
            vectors: &*self.vectors,
        }
        .run_entries(query.as_str(), clamp_limit(raw.limit))
        .await
        .map_err(|error| status::search_brain(&error))?;
        Ok(Response::new(pb::SearchBrainResponse {
            hits: found
                .hits
                .into_iter()
                .map(|hit| pb::SearchHit {
                    entry: Some(brain_entry(&hit.entry)),
                    exact: hit.matched == Match::Exact,
                })
                .collect(),
            freshness: Some(freshness(found.freshness)),
            by_meaning: found.ranking == Ranking::Blended,
        }))
    }

    async fn brief_brain(
        &self,
        request: Request<pb::BriefBrainRequest>,
    ) -> Result<Response<pb::BriefBrainResponse>, Status> {
        let raw = request.into_inner();
        let mut reader = Reader::default();
        let query = parse_brief_query(&raw.repos, &raw.paths, &raw.tags, raw.text, &mut reader);
        if !reader.violations.is_empty() {
            return Err(status::invalid(&reader.violations));
        }
        let matched = BriefBrain {
            brain: &*self.brain,
            embedder: &*self.embedder,
            vectors: &*self.vectors,
        }
        .run(&query, clamp_limit(raw.limit))
        .await
        .map_err(|error| status::brief_brain(&error))?;
        Ok(Response::new(pb::BriefBrainResponse {
            entries: matched
                .entries
                .into_iter()
                .map(|one| pb::MatchedEntry {
                    entry: Some(brain_entry(&one.entry)),
                    touches_paths: one.touches_paths,
                })
                .collect(),
            freshness: Some(freshness(matched.freshness)),
        }))
    }

    async fn designer_context(
        &self,
        request: Request<pb::DesignerContextRequest>,
    ) -> Result<Response<pb::DesignerContextResponse>, Status> {
        let raw = request.into_inner();
        let mut reader = Reader::default();
        let query = parse_brief_query(&raw.repos, &raw.paths, &raw.tags, raw.text, &mut reader);
        if !reader.violations.is_empty() {
            return Err(status::invalid(&reader.violations));
        }
        let context = DesignerBrain {
            store: &*self.store,
            brain: &*self.brain,
            embedder: &*self.embedder,
            vectors: &*self.vectors,
        }
        .run(&query, clamp_limit(raw.lesson_limit))
        .await
        .map_err(|error| status::designer_brain(&error))?;
        Ok(Response::new(pb::DesignerContextResponse {
            decisions: context.decisions.iter().map(thread_decision).collect(),
            features: context.features.iter().map(feature_summary).collect(),
            entries: context.entries.iter().map(brain_entry).collect(),
            freshness: Some(freshness(context.freshness)),
        }))
    }

    async fn write_entry(
        &self,
        request: Request<pb::WriteEntryRequest>,
    ) -> Result<Response<pb::WriteEntryResponse>, Status> {
        let raw = request.into_inner();
        let mut reader = Reader::default();
        let name = reader.one("name", EntryName::parse(&raw.name));
        let draft = parse_draft(raw.draft.as_ref(), &mut reader);
        let base = parse_base(raw.base.as_ref(), &mut reader);
        let author = parse_author(raw.author.as_ref(), &mut reader);
        if !reader.violations.is_empty() {
            return Err(status::invalid(&reader.violations));
        }
        let (Some(name), Some(draft), Some(author)) = (name, draft, author) else {
            return Err(status::invalid(&reader.violations));
        };
        let outcome = WriteBrain {
            brain: &*self.brain,
            threads: &*self.store,
            clock: &*self.clock,
        }
        .write(&name, draft, base, author)
        .await
        .map_err(|error| status::write_brain(&error))?;
        Ok(Response::new(pb::WriteEntryResponse {
            entry: Some(brain_entry(&outcome.entry)),
            overlap: outcome.overlap.as_ref().map(overlap),
            conflict_noted: outcome.conflict_noted,
        }))
    }

    async fn confirm_entry(
        &self,
        request: Request<pb::ConfirmEntryRequest>,
    ) -> Result<Response<pb::ConfirmEntryResponse>, Status> {
        let raw = request.into_inner();
        let mut reader = Reader::default();
        let name = reader.one("name", EntryName::parse(&raw.name));
        let commit = reader.one("confirmed_by", CommitId::parse(&raw.confirmed_by));
        let author = parse_author(raw.author.as_ref(), &mut reader);
        if !reader.violations.is_empty() {
            return Err(status::invalid(&reader.violations));
        }
        let (Some(name), Some(commit), Some(author)) = (name, commit, author) else {
            return Err(status::invalid(&reader.violations));
        };
        let outcome = WriteBrain {
            brain: &*self.brain,
            threads: &*self.store,
            clock: &*self.clock,
        }
        .confirm(&name, commit, author)
        .await
        .map_err(|error| status::write_brain(&error))?;
        Ok(Response::new(pb::ConfirmEntryResponse {
            entry: Some(brain_entry(&outcome.entry)),
            overlap: outcome.overlap.as_ref().map(overlap),
            conflict_noted: outcome.conflict_noted,
        }))
    }

    async fn retire_entry(
        &self,
        request: Request<pb::RetireEntryRequest>,
    ) -> Result<Response<pb::RetireEntryResponse>, Status> {
        let raw = request.into_inner();
        let mut reader = Reader::default();
        let name = reader.one("name", EntryName::parse(&raw.name));
        let commit = reader.one("confirmed_by", CommitId::parse(&raw.confirmed_by));
        let author = parse_author(raw.author.as_ref(), &mut reader);
        if !reader.violations.is_empty() {
            return Err(status::invalid(&reader.violations));
        }
        let (Some(name), Some(commit), Some(author)) = (name, commit, author) else {
            return Err(status::invalid(&reader.violations));
        };
        let outcome = WriteBrain {
            brain: &*self.brain,
            threads: &*self.store,
            clock: &*self.clock,
        }
        .retire(&name, commit, author)
        .await
        .map_err(|error| status::write_brain(&error))?;
        Ok(Response::new(pb::RetireEntryResponse {
            entry: Some(brain_entry(&outcome.entry)),
            overlap: outcome.overlap.as_ref().map(overlap),
            conflict_noted: outcome.conflict_noted,
        }))
    }
}
