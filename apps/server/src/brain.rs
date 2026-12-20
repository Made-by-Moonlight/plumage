use std::collections::HashMap;
use std::sync::Arc;

use plumage_backend_app::{
    Brain, BrainStore, Clock, Embedder, EmbedderError, Freshness, Ranking, SearchBrain,
    SearchBrainError, VectorCache,
};
use plumage_backend_brain_embedder::Model2VecEmbedder;
use plumage_backend_domain::{ENTRY_LIMIT, Entry, EntryKind, Match};
use plumage_kernel::Fault;
use plumage_protocol::brain::v1 as pb;
use plumage_protocol::brain::v1::brain_service_server::BrainService;
use plumage_protocol::errors::v1::ErrorReason;
use tonic::{Code, Request, Response, Status};
use tonic_types::{ErrorDetails, StatusExt};

use crate::wire::texts;

const MOST_HITS: u32 = 200;

pub enum Meaning {
    Model(Model2VecEmbedder),
    NoModel,
}

#[derive(Debug, thiserror::Error)]
#[error("no embedding model is configured")]
struct NoModelConfigured;

impl Embedder for Meaning {
    async fn embed(&self, texts: &[String]) -> Result<Vec<Vec<f32>>, EmbedderError> {
        match self {
            Self::Model(model) => model.embed(texts).await,
            Self::NoModel => Err(EmbedderError::Unavailable(Fault::new(NoModelConfigured))),
        }
    }
}

pub struct NoBrain;

#[tonic::async_trait]
impl BrainService for NoBrain {
    async fn list_brain(
        &self,
        _request: Request<pb::ListBrainRequest>,
    ) -> Result<Response<pb::ListBrainResponse>, Status> {
        Err(Status::unimplemented("this server keeps no brain"))
    }

    async fn search_brain(
        &self,
        _request: Request<pb::SearchBrainRequest>,
    ) -> Result<Response<pb::SearchBrainResponse>, Status> {
        Err(Status::unimplemented("this server keeps no brain"))
    }
}

pub struct BrainHandler<B, E, V, C> {
    brain: Arc<B>,
    embedder: E,
    vectors: V,
    clock: Arc<C>,
}

impl<B, E, V, C> BrainHandler<B, E, V, C> {
    pub fn new(brain: Arc<B>, embedder: E, vectors: V, clock: Arc<C>) -> Self {
        Self {
            brain,
            embedder,
            vectors,
            clock,
        }
    }
}

fn kind(kind: EntryKind) -> pb::EntryKind {
    match kind {
        EntryKind::Decision => pb::EntryKind::Decision,
        EntryKind::Feature => pb::EntryKind::Feature,
        EntryKind::Lesson => pb::EntryKind::Lesson,
        EntryKind::Repo => pb::EntryKind::Repo,
    }
}

fn entry(name: &str, entry: &Entry) -> pb::Entry {
    pb::Entry {
        name: name.to_owned(),
        kind: kind(entry.kind).into(),
        text: entry.text.to_string(),
        repos: texts(&entry.repos),
        paths: texts(&entry.paths),
        tags: texts(&entry.tags),
        links: texts(&entry.links),
        confirmed_at: entry.confirmed_by.to_string(),
        stale: entry.stale,
        over_limit: entry.over_limit,
    }
}

fn listing(brain: &Brain, now_ms: i64) -> pb::ListBrainResponse {
    let mut entries = Vec::new();
    let mut broken = Vec::new();
    for kept in &brain.entries {
        match &kept.entry {
            Ok(held) => entries.push(entry(kept.name.as_str(), held)),
            Err(problem) => broken.push(pb::BrokenPage {
                name: kept.name.to_string(),
                problem: problem.to_string(),
            }),
        }
    }
    let (freshness, synced_at_ms) = match brain.freshness {
        Freshness::Local => (pb::Freshness::Local, 0),
        Freshness::Synced(at) => (pb::Freshness::Synced, at.get()),
        Freshness::NeverSynced => (pb::Freshness::NeverSynced, 0),
    };
    pb::ListBrainResponse {
        entries,
        broken,
        freshness: freshness.into(),
        synced_at_ms,
        now_ms,
        entry_limit: u32::try_from(ENTRY_LIMIT).unwrap_or(u32::MAX),
    }
}

fn unavailable(fault: &Fault) -> Status {
    eprintln!("plumage-server: brain unavailable: {fault:?}");
    Status::with_error_details(
        Code::Unavailable,
        "the brain is unavailable",
        ErrorDetails::with_error_info(
            ErrorReason::BrainUnavailable.as_str_name(),
            "plumage",
            HashMap::new(),
        ),
    )
}

#[tonic::async_trait]
impl<B, E, V, C> BrainService for BrainHandler<B, E, V, C>
where
    B: BrainStore + 'static,
    E: Embedder + 'static,
    V: VectorCache + 'static,
    C: Clock + 'static,
{
    async fn list_brain(
        &self,
        _request: Request<pb::ListBrainRequest>,
    ) -> Result<Response<pb::ListBrainResponse>, Status> {
        let brain = self
            .brain
            .brain()
            .await
            .map_err(|error| unavailable(&Fault::new(error)))?;
        Ok(Response::new(listing(&brain, self.clock.now().get())))
    }

    async fn search_brain(
        &self,
        request: Request<pb::SearchBrainRequest>,
    ) -> Result<Response<pb::SearchBrainResponse>, Status> {
        let request = request.into_inner();
        let limit = request.limit.clamp(1, MOST_HITS) as usize;
        let found = SearchBrain {
            brain: &*self.brain,
            embedder: &self.embedder,
            vectors: &self.vectors,
        }
        .run(&request.query, limit)
        .await
        .map_err(|SearchBrainError::Unavailable(fault)| unavailable(&fault))?;
        Ok(Response::new(pb::SearchBrainResponse {
            hits: found
                .hits
                .iter()
                .map(|hit| pb::Hit {
                    name: hit.name.to_string(),
                    exact: hit.matched == Match::Exact,
                    score: hit.score,
                })
                .collect(),
            by_meaning: found.ranking == Ranking::Blended,
        }))
    }
}

#[cfg(test)]
mod tests {
    use plumage_backend_app::{Brain, Freshness, Kept};
    use plumage_backend_domain::PageError;
    use plumage_backend_testing::brain_store_contract::{entry, name};
    use plumage_kernel::UnixMillis;
    use plumage_protocol::brain::v1 as pb;

    use super::listing;

    fn brain(freshness: Freshness) -> Brain {
        Brain {
            entries: vec![
                Kept {
                    name: name("tokens").unwrap(),
                    entry: Ok(entry("Tokens rotate weekly.").unwrap()),
                },
                Kept {
                    name: name("hand-edited").unwrap(),
                    entry: Err(PageError::MissingFrontMatter),
                },
            ],
            freshness,
        }
    }

    #[test]
    fn a_page_that_will_not_read_is_listed_with_what_is_wrong() {
        let listed = listing(&brain(Freshness::Local), 9);
        assert_eq!(listed.entries.len(), 1);
        let held = listed.entries.first().unwrap();
        assert_eq!(held.name, "tokens");
        assert_eq!(held.kind, i32::from(pb::EntryKind::Decision));
        assert_eq!(held.links, ["token-store"]);
        assert_eq!(held.confirmed_at, "a".repeat(40));
        assert_eq!(listed.broken.len(), 1);
        let page = listed.broken.first().unwrap();
        assert_eq!(page.name, "hand-edited");
        assert_eq!(page.problem, PageError::MissingFrontMatter.to_string());
        assert_eq!(listed.entry_limit, 600);
    }

    #[test]
    fn says_how_old_the_copy_is() {
        let local = listing(&brain(Freshness::Local), 50);
        assert_eq!(local.freshness, i32::from(pb::Freshness::Local));
        let never = listing(&brain(Freshness::NeverSynced), 50);
        assert_eq!(never.freshness, i32::from(pb::Freshness::NeverSynced));
        let synced = listing(&brain(Freshness::Synced(UnixMillis::new(20))), 50);
        assert_eq!(synced.freshness, i32::from(pb::Freshness::Synced));
        assert_eq!((synced.synced_at_ms, synced.now_ms), (20, 50));
    }
}
