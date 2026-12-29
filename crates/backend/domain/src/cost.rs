use std::collections::BTreeMap;

use crate::Item;

use plumage_kernel::{
    ItemCost, ItemName, Micros, PlumeName, SessionCost, TokenUsage, UnixMillis, WorkId,
};

const PER_MILLION: u128 = 1_000_000;
const MILLIS_PER_DAY: i64 = 86_400_000;

pub fn day_start(now: UnixMillis) -> UnixMillis {
    UnixMillis::new(now.get().div_euclid(MILLIS_PER_DAY) * MILLIS_PER_DAY)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelPrice {
    pub model: String,
    pub input: Micros,
    pub output: Micros,
    pub cache_read: Option<Micros>,
    pub cache_write: Option<Micros>,
    pub set_at: UnixMillis,
}

impl ModelPrice {
    pub fn price(&self, usage: &TokenUsage) -> Option<Micros> {
        let parts = [
            (usage.input, Some(self.input)),
            (usage.output, Some(self.output)),
            (usage.cache_read, self.cache_read),
            (usage.cache_write, self.cache_write),
        ];
        let mut total = Micros(0);
        for (tokens, price) in parts {
            if tokens == 0 {
                continue;
            }
            let each = price?;
            let cost = u128::from(tokens) * u128::from(each.0) / PER_MILLION;
            total = total + Micros(u64::try_from(cost).unwrap_or(u64::MAX));
        }
        Some(total)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionUsage {
    pub item: ItemName,
    pub plume: PlumeName,
    pub session: String,
    pub started_at: UnixMillis,
    pub ended_at: Option<UnixMillis>,
    pub harness: String,
    pub model: Option<String>,
    pub usage: Option<TokenUsage>,
}

impl SessionUsage {
    pub fn cost(&self, prices: &[ModelPrice]) -> SessionCost {
        session_cost(self.model.as_deref(), self.usage.as_ref(), prices)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DesignUsage {
    pub work: WorkId,
    pub plume: PlumeName,
    pub session: String,
    pub started_at: UnixMillis,
    pub ended_at: Option<UnixMillis>,
    pub harness: String,
    pub model: Option<String>,
    pub usage: Option<TokenUsage>,
}

impl DesignUsage {
    pub fn cost(&self, prices: &[ModelPrice]) -> SessionCost {
        session_cost(self.model.as_deref(), self.usage.as_ref(), prices)
    }
}

fn session_cost(
    model: Option<&str>,
    usage: Option<&TokenUsage>,
    prices: &[ModelPrice],
) -> SessionCost {
    let Some(usage) = usage else {
        return SessionCost::NotReported;
    };
    let price = model.and_then(|model| prices.iter().find(|price| price.model == model));
    match price.and_then(|price| price.price(usage)) {
        Some(cost) => SessionCost::Priced(cost),
        None => SessionCost::Unpriced,
    }
}

pub fn item_cost(
    sessions: &[SessionUsage],
    designs: &[DesignUsage],
    prices: &[ModelPrice],
) -> ItemCost {
    let built = sessions.iter().fold(ItemCost::default(), |total, session| {
        total.with(session.cost(prices))
    });
    designs
        .iter()
        .fold(built, |total, design| total.with(design.cost(prices)))
}

pub fn design_cost(designs: &[DesignUsage], prices: &[ModelPrice]) -> ItemCost {
    item_cost(&[], designs, prices)
}

pub fn plume_costs(
    sessions: &[SessionUsage],
    designs: &[DesignUsage],
    prices: &[ModelPrice],
) -> BTreeMap<PlumeName, ItemCost> {
    let mut costs: BTreeMap<PlumeName, ItemCost> = BTreeMap::new();
    for session in sessions {
        let total = costs.entry(session.plume.clone()).or_default();
        *total = total.with(session.cost(prices));
    }
    for design in designs {
        let total = costs.entry(design.plume.clone()).or_default();
        *total = total.with(design.cost(prices));
    }
    costs
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DesignShare<'i> {
    Sole(&'i ItemName),
    Shared(Vec<&'i ItemName>),
    Nobody,
}

pub fn design_share<'i>(work: &WorkId, items: &[&'i Item]) -> DesignShare<'i> {
    let mut sent: Vec<&'i ItemName> = items
        .iter()
        .filter(|item| {
            let decision = item.links.decided_in.as_ref();
            decision.is_some_and(|decision| decision.work() == work)
        })
        .map(|item| &item.name)
        .collect();
    sent.sort();
    match sent.as_slice() {
        [] => DesignShare::Nobody,
        [only] => DesignShare::Sole(only),
        _ => DesignShare::Shared(sent),
    }
}

#[cfg(test)]
mod tests {
    use plumage_kernel::{ItemName, Micros, PlumeName, SessionCost, TokenUsage, UnixMillis};

    use super::{
        DesignUsage, ModelPrice, SessionUsage, day_start, design_cost, item_cost, plume_costs,
    };

    fn price() -> ModelPrice {
        ModelPrice {
            model: "m".to_owned(),
            input: Micros(2_000_000),
            output: Micros(10_000_000),
            cache_read: Some(Micros(100_000)),
            cache_write: None,
            set_at: UnixMillis::new(0),
        }
    }

    fn session(model: Option<&str>, usage: Option<TokenUsage>) -> SessionUsage {
        SessionUsage {
            item: ItemName::parse("an-item").expect("valid"),
            plume: PlumeName::parse("wren").expect("valid"),
            session: "s".to_owned(),
            started_at: UnixMillis::new(1),
            ended_at: None,
            harness: "claude".to_owned(),
            model: model.map(str::to_owned),
            usage,
        }
    }

    fn tokens(input: u64, output: u64, cache_read: u64, cache_write: u64) -> TokenUsage {
        TokenUsage {
            input,
            output,
            cache_read,
            cache_write,
        }
    }

    #[test]
    fn tokens_are_priced_per_million_by_kind() {
        let cost = price().price(&tokens(500_000, 100_000, 1_000_000, 0));
        assert_eq!(cost, Some(Micros(1_000_000 + 1_000_000 + 100_000)));
    }

    #[test]
    fn a_kind_of_token_without_a_price_is_not_priced_at_all() {
        assert_eq!(price().price(&tokens(1, 1, 0, 1)), None);
        assert!(price().price(&tokens(1, 1, 0, 0)).is_some());
    }

    #[test]
    fn a_session_without_tokens_is_not_reported_and_never_zero() {
        let silent = session(Some("m"), None);
        assert_eq!(silent.cost(&[price()]), SessionCost::NotReported);
    }

    #[test]
    fn tokens_of_a_model_without_a_price_are_unpriced() {
        let unknown = session(Some("other"), Some(tokens(1, 1, 0, 0)));
        assert_eq!(unknown.cost(&[price()]), SessionCost::Unpriced);
        let nameless = session(None, Some(tokens(1, 1, 0, 0)));
        assert_eq!(nameless.cost(&[price()]), SessionCost::Unpriced);
    }

    #[test]
    fn an_item_sums_what_is_priced_and_counts_the_rest() {
        let sessions = [
            session(Some("m"), Some(tokens(1_000_000, 0, 0, 0))),
            session(Some("m"), Some(tokens(0, 1_000_000, 0, 0))),
            session(Some("m"), None),
            session(Some("x"), Some(tokens(1, 0, 0, 0))),
        ];
        let cost = item_cost(&sessions, &[], &[price()]);
        assert_eq!(cost.priced, Micros(12_000_000));
        assert_eq!((cost.not_reported, cost.unpriced), (1, 1));
    }

    #[test]
    fn design_runs_add_to_the_cost_and_count_as_unreported_when_silent() {
        let design = |usage| DesignUsage {
            work: plumage_kernel::WorkId::parse("work-1").expect("valid"),
            plume: PlumeName::parse("finch").expect("valid"),
            session: "d".to_owned(),
            started_at: UnixMillis::new(1),
            ended_at: None,
            harness: "claude".to_owned(),
            model: Some("m".to_owned()),
            usage,
        };
        let runs = [design(Some(tokens(1_000_000, 0, 0, 0))), design(None)];
        let cost = design_cost(&runs, &[price()]);
        assert_eq!(cost.priced, Micros(2_000_000));
        assert_eq!((cost.not_reported, cost.unpriced), (1, 0));
        let sessions = [session(Some("m"), Some(tokens(0, 1_000_000, 0, 0)))];
        let both = item_cost(&sessions, &runs, &[price()]);
        assert_eq!(both.priced, Micros(12_000_000));
        assert_eq!(both.not_reported, 1);
    }

    #[test]
    fn each_plume_is_summed_apart_from_the_others() {
        let mut finch = session(Some("m"), Some(tokens(1_000_000, 0, 0, 0)));
        finch.plume = PlumeName::parse("finch").expect("valid");
        let sessions = [
            session(Some("m"), Some(tokens(0, 1_000_000, 0, 0))),
            session(Some("m"), None),
            finch,
        ];
        let costs = plume_costs(&sessions, &[], &[price()]);
        let wren = costs[&PlumeName::parse("wren").expect("valid")];
        assert_eq!(wren.priced, Micros(10_000_000));
        assert_eq!(wren.not_reported, 1);
        let finch = costs[&PlumeName::parse("finch").expect("valid")];
        assert_eq!(finch.priced, Micros(2_000_000));
        assert_eq!(finch.not_reported, 0);
    }

    #[test]
    fn the_day_starts_at_midnight_utc() {
        let noon = UnixMillis::new(86_400_000 * 3 + 43_200_000);
        assert_eq!(day_start(noon), UnixMillis::new(86_400_000 * 3));
        assert_eq!(day_start(UnixMillis::new(0)), UnixMillis::new(0));
    }
}
