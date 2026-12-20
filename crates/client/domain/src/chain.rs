use plumage_kernel::ItemLevel;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
    pub harness: &'static str,
    pub model: Option<&'static str>,
}

const fn link(harness: &'static str, model: Option<&'static str>) -> Link {
    Link { harness, model }
}

pub fn chain_for(level: ItemLevel) -> Vec<Link> {
    let (first, then) = match level {
        ItemLevel::Light => (link("claude", Some("haiku")), ["antigravity", "codex"]),
        ItemLevel::Standard => (link("claude", Some("sonnet")), ["antigravity", "codex"]),
        ItemLevel::Deep => (link("claude", Some("opus")), ["codex", "antigravity"]),
    };
    let mut chain = vec![first];
    chain.extend(then.map(|harness| link(harness, None)));
    chain
}

pub fn first_usable(chain: &[Link], usable: impl Fn(&str) -> bool) -> Option<&Link> {
    chain.iter().find(|one| usable(one.harness))
}

#[cfg(test)]
mod tests {
    use plumage_kernel::ItemLevel;

    use super::{chain_for, first_usable};

    fn names(level: ItemLevel) -> Vec<String> {
        chain_for(level)
            .into_iter()
            .map(|one| format!("{} {}", one.harness, one.model.unwrap_or("-")))
            .collect()
    }

    #[test]
    fn standard_items_try_claude_sonnet_then_agy_then_codex() {
        assert_eq!(
            names(ItemLevel::Standard),
            ["claude sonnet", "antigravity -", "codex -"]
        );
    }

    #[test]
    fn light_and_deep_items_start_on_a_lighter_and_a_heavier_model() {
        assert_eq!(names(ItemLevel::Light)[0], "claude haiku");
        assert_eq!(
            names(ItemLevel::Deep),
            ["claude opus", "codex -", "antigravity -"]
        );
    }

    #[test]
    fn skips_harnesses_that_are_not_usable() {
        let chain = chain_for(ItemLevel::Standard);
        let only_codex = first_usable(&chain, |name| name == "codex").unwrap();
        assert_eq!(only_codex.harness, "codex");
        let agy = first_usable(&chain, |name| name != "claude").unwrap();
        assert_eq!(agy.harness, "antigravity");
        assert_eq!(
            first_usable(&chain, |_| true).unwrap().model,
            Some("sonnet")
        );
        assert_eq!(first_usable(&chain, |_| false), None);
    }
}
