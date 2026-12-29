use std::collections::BTreeMap;

use plumage_backend_domain::{Item, ItemState, Question, Stage, Task};
use plumage_kernel::{Fault, Given, ItemName, Outcome, PlumeName, Title, UnixMillis};

use crate::{Clock, ItemStore, ItemStoreError, PresenceStore};

const MOST_SETTLED: usize = 30;

/// A question with what a person has to know about its item to answer it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AskedQuestion {
    pub question: Question,
    pub title: Title,
    /// For a verification, the outcome of the work it verifies.
    pub outcome: Option<Outcome>,
    /// The plume at work on explaining it, if one is.
    pub explainer: Option<PlumeName>,
    /// The answer, with who gave it and whether an agent did, if the question was answered.
    pub given: Option<Given>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Questions {
    pub now: UnixMillis,
    /// The ones that await a person first, then the ones that await a plume, each oldest first;
    /// then the ones settled last, newest first.
    pub asked: Vec<AskedQuestion>,
}

#[derive(Debug, thiserror::Error)]
pub enum ListQuestionsError {
    #[error("the board is unavailable")]
    Unavailable(#[source] Fault),
}

/// Every open question, and the ones settled lately.
pub struct ListQuestions<'a, S, C> {
    pub store: &'a S,
    pub clock: &'a C,
}

impl<S: ItemStore + PresenceStore, C: Clock> ListQuestions<'_, S, C> {
    pub async fn run(&self) -> Result<Questions, ListQuestionsError> {
        let now = self.clock.now();
        let questions = self.store.questions(MOST_SETTLED).await;
        let questions = questions.map_err(unavailable)?;
        let items = self.store.list().await.map_err(unavailable)?;
        let agents = agents(self.store).await.map_err(unavailable)?;
        let items: BTreeMap<&ItemName, &Item> = items
            .iter()
            .map(|stored| (&stored.item.name, &stored.item))
            .collect();
        let mut asked: Vec<AskedQuestion> = questions
            .into_iter()
            .filter_map(|question| asked_about(question, &items, &agents, now))
            .collect();
        asked.sort_by_key(|asked| match asked.question.stage() {
            Stage::AwaitsPerson => 0,
            Stage::AwaitsPlume { .. } => 1,
            Stage::Settled(_) => 2,
        });
        Ok(Questions { now, asked })
    }
}

pub(crate) fn asked_about(
    question: Question,
    items: &BTreeMap<&ItemName, &Item>,
    agents: &[PlumeName],
    now: UnixMillis,
) -> Option<AskedQuestion> {
    let asked_about = items.get(&question.item)?;
    let outcome = match &asked_about.task {
        Task::Work => asked_about.brief.outcome.clone(),
        Task::Verify(work) => items.get(work).and_then(|work| work.brief.outcome.clone()),
    };
    let explainer = match (question.stage(), asked_about.state_at(now)) {
        (Stage::AwaitsPlume { .. }, ItemState::Claimed(claim)) => Some(claim.plume),
        _ => None,
    };
    Some(AskedQuestion {
        given: question.given(agents),
        explainer,
        question,
        title: asked_about.title.clone(),
        outcome,
    })
}

/// The plumes and designers a name may belong to.
pub(crate) async fn agents<S: PresenceStore>(store: &S) -> Result<Vec<PlumeName>, ItemStoreError> {
    let present = store.plumes().await?;
    Ok(present.into_iter().map(|presence| presence.plume).collect())
}

fn unavailable(error: ItemStoreError) -> ListQuestionsError {
    match error {
        ItemStoreError::Unavailable(fault) => ListQuestionsError::Unavailable(fault),
    }
}
