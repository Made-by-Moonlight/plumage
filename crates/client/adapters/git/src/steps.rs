use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

#[derive(Debug, Clone, Default)]
pub struct Steps {
    taken: Arc<AtomicUsize>,
    last: Option<usize>,
}

impl Steps {
    #[cfg(test)]
    pub fn stopping_after(last: usize) -> Self {
        Self {
            taken: Arc::default(),
            last: Some(last),
        }
    }

    #[cfg(test)]
    pub fn stopped(&self) -> bool {
        self.last
            .is_some_and(|last| self.taken.load(Ordering::SeqCst) > last)
    }

    pub async fn next(&self) {
        let taken = self.taken.fetch_add(1, Ordering::SeqCst);
        if self.last.is_some_and(|last| taken >= last) {
            std::future::pending::<()>().await;
        }
    }
}
