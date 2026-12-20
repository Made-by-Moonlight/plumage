use plumage_backend_domain::ModelPrice;
use plumage_kernel::{Fault, Micros};

use crate::{Clock, ItemStoreError, UsageStore};

#[derive(Debug, thiserror::Error)]
pub enum ListPricesError {
    #[error("the board is unavailable")]
    Unavailable(#[source] Fault),
}

/// Every model's price per million tokens and when it was set, ordered by model.
pub struct ListPrices<'a, S> {
    pub store: &'a S,
}

impl<S: UsageStore> ListPrices<'_, S> {
    pub async fn run(&self) -> Result<Vec<ModelPrice>, ListPricesError> {
        self.store
            .prices()
            .await
            .map_err(|ItemStoreError::Unavailable(fault)| ListPricesError::Unavailable(fault))
    }
}

#[derive(Debug, thiserror::Error)]
pub enum SetPriceError {
    #[error("a price needs the name of a model")]
    Unnamed,
    #[error("the board is unavailable")]
    Unavailable(#[source] Fault),
}

/// What a person sets a model's price to, per million tokens. A kind of token left out has no
/// price, so runs that used it stay unpriced rather than counted as free.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewPrice {
    pub model: String,
    pub input: Micros,
    pub output: Micros,
    pub cache_read: Option<Micros>,
    pub cache_write: Option<Micros>,
}

/// A person sets the price of a model, or adds a model. The price is dated now. Every item's cost
/// is priced from the table when it is read, so each of them follows the new price.
pub struct SetPrice<'a, S, C> {
    pub store: &'a S,
    pub clock: &'a C,
}

impl<S: UsageStore, C: Clock> SetPrice<'_, S, C> {
    pub async fn run(&self, price: NewPrice) -> Result<ModelPrice, SetPriceError> {
        let model = price.model.trim();
        if model.is_empty() {
            return Err(SetPriceError::Unnamed);
        }
        let price = ModelPrice {
            model: model.to_owned(),
            input: price.input,
            output: price.output,
            cache_read: price.cache_read,
            cache_write: price.cache_write,
            set_at: self.clock.now(),
        };
        self.store
            .replace_price(&price)
            .await
            .map_err(|ItemStoreError::Unavailable(fault)| SetPriceError::Unavailable(fault))?;
        Ok(price)
    }
}
