use plumage_backend_domain::Question;
use plumage_kernel::QuestionId;

use crate::{ItemStore, ItemStoreError, Stored};

pub enum OnQuestion {
    Unknown,
    /// The item changed between the two reads.
    Moved,
    Found {
        question: Box<Question>,
        stored: Box<Stored>,
    },
}

/// Reads a question with the item it is about. An open question comes from the item itself, so it
/// is as old as the item's revision and no turn made since is ever overwritten.
pub async fn on_question<S: ItemStore>(
    store: &S,
    id: &QuestionId,
) -> Result<OnQuestion, ItemStoreError> {
    let Some(question) = store.question(id).await? else {
        return Ok(OnQuestion::Unknown);
    };
    let Some(stored) = store.get(&question.item).await? else {
        return Ok(OnQuestion::Unknown);
    };
    let open = stored.item.open_question().filter(|open| &open.id == id);
    let current = match open {
        Some(open) => Some(open.clone()),
        None => question.settled_at().is_some().then_some(question),
    };
    Ok(match current {
        Some(question) => OnQuestion::Found {
            question: Box::new(question),
            stored: Box::new(stored),
        },
        None => OnQuestion::Moved,
    })
}
