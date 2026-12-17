use std::collections::BTreeMap;

use plumage_backend_domain::{Item, Question, Task};
use plumage_kernel::{Fault, ItemName, Outcome, Title, UnixMillis};

use crate::{Clock, ItemStore, ItemStoreError};

const MOST_ANSWERED: usize = 30;

/// A question with what a person has to know about its item to answer it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AskedQuestion {
    pub question: Question,
    pub title: Title,
    /// For a verification, the outcome of the work it verifies.
    pub outcome: Option<Outcome>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Questions {
    pub now: UnixMillis,
    /// The open ones first, oldest first; then the ones answered last, newest first.
    pub asked: Vec<AskedQuestion>,
}

#[derive(Debug, thiserror::Error)]
pub enum ListQuestionsError {
    #[error("the board is unavailable")]
    Unavailable(#[source] Fault),
}

/// Every question that waits for an answer, and the ones answered lately.
pub struct ListQuestions<'a, S, C> {
    pub store: &'a S,
    pub clock: &'a C,
}

impl<S: ItemStore, C: Clock> ListQuestions<'_, S, C> {
    pub async fn run(&self) -> Result<Questions, ListQuestionsError> {
        let now = self.clock.now();
        let questions = self.store.questions(MOST_ANSWERED).await;
        let questions = questions.map_err(unavailable)?;
        let items = self.store.list().await.map_err(unavailable)?;
        let items: BTreeMap<&ItemName, &Item> = items
            .iter()
            .map(|stored| (&stored.item.name, &stored.item))
            .collect();
        let about = |question: Question| -> Option<AskedQuestion> {
            let asked_about = items.get(&question.item)?;
            let outcome = match &asked_about.task {
                Task::Work => asked_about.brief.outcome.clone(),
                Task::Verify(work) => items.get(work).and_then(|work| work.brief.outcome.clone()),
            };
            Some(AskedQuestion {
                question,
                title: asked_about.title.clone(),
                outcome,
            })
        };
        Ok(Questions {
            now,
            asked: questions.into_iter().filter_map(about).collect(),
        })
    }
}

fn unavailable(error: ItemStoreError) -> ListQuestionsError {
    match error {
        ItemStoreError::Unavailable(fault) => ListQuestionsError::Unavailable(fault),
    }
}
