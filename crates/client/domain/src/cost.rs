use plumage_kernel::{ItemCost, Micros, SessionCost};

use crate::{ItemDetail, RunCost, SharedDesign};

const CENT: u64 = 10_000;

pub fn dollars(money: Micros) -> String {
    if money.0 >= CENT || money.0 == 0 {
        let cents = money.0.saturating_add(CENT / 2) / CENT;
        format!("${}.{:02}", cents / 100, cents % 100)
    } else {
        let hundredths = (money.0 + 50) / 100;
        format!("${}.{:04}", hundredths / 10_000, hundredths % 10_000)
    }
}

pub fn tokens_label(tokens: u64) -> String {
    match tokens {
        0..1_000 => tokens.to_string(),
        1_000..1_000_000 => format!("{}k", (tokens + 500) / 1_000),
        _ => {
            let tenths = (tokens + 50_000) / 100_000;
            format!("{}.{}M", tenths / 10, tenths % 10)
        }
    }
}

impl RunCost {
    pub fn tokens_text(&self) -> String {
        self.tokens.as_ref().map_or_else(
            || "not reported".to_owned(),
            |used| tokens_label(used.total()),
        )
    }

    pub fn label(&self) -> String {
        format!(
            "{}, {}, {}",
            self.plume,
            self.harness,
            self.model.as_deref().unwrap_or("model unknown")
        )
    }

    pub fn summary(&self) -> String {
        format!("tokens {}, cost {}", self.tokens_text(), self.cost_text())
    }

    pub fn cost_text(&self) -> String {
        match self.cost {
            SessionCost::Priced(money) => dollars(money),
            SessionCost::Unpriced => match &self.model {
                Some(model) => format!("no price for {model}"),
                None => "no price: model unknown".to_owned(),
            },
            SessionCost::NotReported => "not reported".to_owned(),
        }
    }
}

impl SharedDesign {
    pub fn label(&self) -> String {
        format!("design, shared with {} items", self.items)
    }

    pub fn summary(&self) -> String {
        format!("{}, in thread {}", total_text(&self.cost), self.thread)
    }
}

impl ItemDetail {
    pub fn run_label(&self, run: &RunCost) -> String {
        match (&run.thread, &run.item) {
            (Some(_), _) => format!("design, {}", run.label()),
            (None, Some(item)) if item != &self.card.name => {
                format!("{item}: {}", run.label())
            }
            (None, Some(_) | None) => run.label(),
        }
    }

    pub fn has_cost(&self) -> bool {
        !self.sessions.is_empty() || !self.shared_design.is_empty()
    }
}

pub fn total_text(cost: &ItemCost) -> String {
    let nothing_else = cost.unpriced == 0 && cost.not_reported == 0;
    let mut parts = Vec::new();
    if cost.priced.0 > 0 || nothing_else {
        parts.push(dollars(cost.priced));
    }
    if cost.not_reported > 0 {
        parts.push(format!("{} not reported", cost.not_reported));
    }
    if cost.unpriced > 0 {
        parts.push(format!("{} without a price", cost.unpriced));
    }
    parts.join(" + ")
}

#[cfg(test)]
mod tests {
    use plumage_kernel::{ItemCost, Micros, PlumeName, SessionCost, TokenUsage, UnixMillis};

    use super::{dollars, tokens_label, total_text};
    use crate::RunCost;

    fn run(model: Option<&str>, tokens: Option<u64>, cost: SessionCost) -> RunCost {
        RunCost {
            item: None,
            thread: None,
            plume: PlumeName::parse("wren").unwrap(),
            harness: "claude".to_owned(),
            model: model.map(str::to_owned),
            started_at: UnixMillis::new(0),
            tokens: tokens.map(|input| TokenUsage {
                input,
                ..TokenUsage::default()
            }),
            cost,
        }
    }

    #[test]
    fn money_reads_to_the_cent_and_a_small_cost_does_not_read_as_nothing() {
        assert_eq!(dollars(Micros(1_110_000)), "$1.11");
        assert_eq!(dollars(Micros(0)), "$0.00");
        assert_eq!(dollars(Micros(4_200)), "$0.0042");
        assert_eq!(dollars(Micros(12_000_000)), "$12.00");
    }

    #[test]
    fn token_counts_are_short() {
        assert_eq!(tokens_label(950), "950");
        assert_eq!(tokens_label(41_000), "41k");
        assert_eq!(tokens_label(1_500_000), "1.5M");
    }

    #[test]
    fn a_run_without_tokens_says_so_instead_of_showing_zero() {
        let silent = run(Some("m"), None, SessionCost::NotReported);
        assert_eq!(silent.tokens_text(), "not reported");
        assert_eq!(silent.cost_text(), "not reported");
    }

    #[test]
    fn a_run_without_a_price_names_the_model_that_has_none() {
        let unpriced = run(Some("gpt"), Some(5), SessionCost::Unpriced);
        assert_eq!(unpriced.cost_text(), "no price for gpt");
        let nameless = run(None, Some(5), SessionCost::Unpriced);
        assert_eq!(nameless.cost_text(), "no price: model unknown");
    }

    #[test]
    fn a_run_is_labelled_by_who_ran_it_and_summarised_by_what_it_used() {
        let silent = run(None, None, SessionCost::NotReported);
        assert_eq!(silent.label(), "wren, claude, model unknown");
        assert_eq!(silent.summary(), "tokens not reported, cost not reported");
    }

    #[test]
    fn a_priced_run_shows_its_money() {
        let priced = run(Some("m"), Some(2_000), SessionCost::Priced(Micros(90_000)));
        assert_eq!(priced.cost_text(), "$0.09");
        assert_eq!(priced.tokens_text(), "2k");
    }

    #[test]
    fn a_total_counts_what_is_not_reported_beside_what_is_priced() {
        let cost = ItemCost {
            priced: Micros(1_110_000),
            unpriced: 0,
            not_reported: 1,
        };
        assert_eq!(total_text(&cost), "$1.11 + 1 not reported");
    }

    #[test]
    fn a_total_of_nothing_priced_is_never_a_dollar_figure() {
        let cost = ItemCost {
            priced: Micros(0),
            unpriced: 1,
            not_reported: 2,
        };
        assert_eq!(total_text(&cost), "2 not reported + 1 without a price");
    }
}
