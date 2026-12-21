use plumage_backend_domain::{DefaultChecks, Item};

use crate::add_item::insert_failed;
use crate::{AddItem, AddItemError, Clock, ItemStore, NewItem};

/// A plume puts an item on the board that plumes may not take until a person allows it. It has to
/// meet everything `AddItem` asks of a new item.
pub struct SuggestItem<'a, S, C> {
    pub store: &'a S,
    pub clock: &'a C,
    pub default_checks: &'a DefaultChecks,
}

impl<S: ItemStore, C: Clock> SuggestItem<'_, S, C> {
    pub async fn run(&self, new: NewItem) -> Result<Item, AddItemError> {
        let add = AddItem {
            store: self.store,
            clock: self.clock,
            default_checks: self.default_checks,
        };
        let item = Item {
            needs_person: true,
            ..add.prepare(new).await?
        };
        self.store.insert(&item).await.map_err(insert_failed)?;
        Ok(item)
    }
}
