use std::future::{Future, ready};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Mutex, PoisonError};

use plumage_backend_app::{Cached, Embedder, EmbedderError, VectorCache, VectorCacheError};
use plumage_kernel::Fault;

use crate::InjectedFault;
#[derive(Debug)]
pub struct ConceptEmbedder {
    concepts: Vec<Vec<String>>,
    unavailable: AtomicBool,
    embedded: AtomicUsize,
}

impl ConceptEmbedder {
    pub fn new(concepts: &[&[&str]]) -> Self {
        Self {
            concepts: concepts
                .iter()
                .map(|group| group.iter().map(|word| (*word).to_owned()).collect())
                .collect(),
            unavailable: AtomicBool::new(false),
            embedded: AtomicUsize::new(0),
        }
    }

    pub fn set_unavailable(&self, unavailable: bool) {
        self.unavailable.store(unavailable, Ordering::SeqCst);
    }

    pub fn embedded(&self) -> usize {
        self.embedded.load(Ordering::SeqCst)
    }

    fn vector(&self, text: &str) -> Vec<f32> {
        let words: Vec<String> = text
            .split(|c: char| !c.is_alphanumeric())
            .map(str::to_lowercase)
            .collect();
        self.concepts
            .iter()
            .map(|group| {
                let held = words.iter().filter(|word| group.contains(word)).count();
                f32::from(u8::try_from(held).unwrap_or(u8::MAX))
            })
            .collect()
    }
}

impl Embedder for ConceptEmbedder {
    fn embed(
        &self,
        texts: &[String],
    ) -> impl Future<Output = Result<Vec<Vec<f32>>, EmbedderError>> + Send {
        ready(if self.unavailable.load(Ordering::SeqCst) {
            Err(EmbedderError::Unavailable(Fault::new(InjectedFault)))
        } else {
            self.embedded.fetch_add(texts.len(), Ordering::SeqCst);
            Ok(texts.iter().map(|text| self.vector(text)).collect())
        })
    }
}

#[derive(Debug, Default)]
pub struct InMemoryVectorCache {
    held: Mutex<Vec<Cached>>,
    unavailable: AtomicBool,
}

impl InMemoryVectorCache {
    pub fn set_unavailable(&self, unavailable: bool) {
        self.unavailable.store(unavailable, Ordering::SeqCst);
    }

    pub fn held(&self) -> Vec<Cached> {
        self.held
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn check(&self) -> Result<(), VectorCacheError> {
        if self.unavailable.load(Ordering::SeqCst) {
            return Err(VectorCacheError::Unavailable(Fault::new(InjectedFault)));
        }
        Ok(())
    }
}

impl VectorCache for InMemoryVectorCache {
    fn load(&self) -> impl Future<Output = Result<Vec<Cached>, VectorCacheError>> + Send {
        ready(self.check().map(|()| self.held()))
    }

    fn save(
        &self,
        vectors: &[Cached],
    ) -> impl Future<Output = Result<(), VectorCacheError>> + Send {
        ready(self.check().map(|()| {
            *self.held.lock().unwrap_or_else(PoisonError::into_inner) = vectors.to_vec();
        }))
    }
}
