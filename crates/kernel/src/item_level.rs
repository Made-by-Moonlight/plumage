use std::fmt;

/// How hard an item is: light, standard or deep.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ItemLevel {
    Light,
    #[default]
    Standard,
    Deep,
}

impl ItemLevel {
    pub fn as_str(self) -> &'static str {
        match self {
            ItemLevel::Light => "light",
            ItemLevel::Standard => "standard",
            ItemLevel::Deep => "deep",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "light" => Some(ItemLevel::Light),
            "standard" => Some(ItemLevel::Standard),
            "deep" => Some(ItemLevel::Deep),
            _ => None,
        }
    }
}

impl fmt::Display for ItemLevel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::ItemLevel;

    #[test]
    fn defaults_to_standard_and_round_trips_each_level() {
        assert_eq!(ItemLevel::default(), ItemLevel::Standard);
        for (raw, level) in [
            ("light", ItemLevel::Light),
            ("standard", ItemLevel::Standard),
            ("deep", ItemLevel::Deep),
        ] {
            assert_eq!(ItemLevel::parse(raw), Some(level));
            assert_eq!(level.as_str(), raw);
            assert_eq!(level.to_string(), raw);
        }
        assert_eq!(ItemLevel::parse(""), None);
        assert_eq!(ItemLevel::parse("hard"), None);
    }
}
