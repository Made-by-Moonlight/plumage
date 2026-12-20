use std::fmt;

use crate::{EffortLevel, HarnessName, ModelName, TextError};

/// The harness, model and effort that did a piece of work. The model and the effort are unknown
/// when the plume leaves them to the harness.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Craft {
    pub harness: HarnessName,
    pub model: Option<ModelName>,
    pub effort: Option<EffortLevel>,
}

impl Craft {
    pub fn parse(
        harness: &str,
        model: Option<&str>,
        effort: Option<&str>,
    ) -> Result<Self, TextError> {
        Ok(Self {
            harness: HarnessName::parse(harness)?,
            model: model.map(ModelName::parse).transpose()?,
            effort: effort.map(EffortLevel::parse).transpose()?,
        })
    }

    /// The git trailers a commit made with this craft carries, as `(token, value)` pairs.
    pub fn trailers(&self) -> Vec<(&'static str, String)> {
        let mut trailers = vec![("Plumage-Harness", self.harness.to_string())];
        if let Some(model) = &self.model {
            trailers.push(("Plumage-Model", model.to_string()));
        }
        if let Some(effort) = &self.effort {
            trailers.push(("Plumage-Effort", effort.to_string()));
        }
        trailers
    }
}

impl fmt::Display for Craft {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.harness)?;
        if let Some(model) = &self.model {
            write!(f, " {model}")?;
        }
        if let Some(effort) = &self.effort {
            write!(f, " ({effort})")?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::Craft;
    use crate::TextError;

    #[test]
    fn shows_what_is_known() {
        let craft = Craft::parse("claude", Some("opus"), Some("high")).unwrap();
        assert_eq!(craft.to_string(), "claude opus (high)");
        let bare = Craft::parse("codex", None, None).unwrap();
        assert_eq!(bare.to_string(), "codex");
    }

    #[test]
    fn trailers_name_only_what_is_known() {
        let craft = Craft::parse("claude", Some("opus"), None).unwrap();
        assert_eq!(
            craft.trailers(),
            vec![
                ("Plumage-Harness", "claude".to_owned()),
                ("Plumage-Model", "opus".to_owned()),
            ]
        );
    }

    #[test]
    fn a_name_with_a_space_is_refused() {
        assert_eq!(
            Craft::parse("claude", Some("two words"), None),
            Err(TextError::Space)
        );
    }
}
