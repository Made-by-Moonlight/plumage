/// A short line saying what an item is for. Never blank, at most 200 characters.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Title(String);

/// Why a string is not a valid title.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TitleError {
    #[error("a title cannot be blank")]
    Blank,
    #[error("a title can be at most {max} characters")]
    TooLong { max: usize },
}

const MAX_TITLE_LEN: usize = 200;

impl Title {
    pub fn parse(raw: &str) -> Result<Self, TitleError> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Err(TitleError::Blank);
        }
        if trimmed.chars().count() > MAX_TITLE_LEN {
            return Err(TitleError::TooLong { max: MAX_TITLE_LEN });
        }
        Ok(Self(trimmed.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[cfg(test)]
mod tests {
    use super::{Title, TitleError};

    #[test]
    fn trims_and_keeps_text() {
        assert_eq!(
            Title::parse("  From: rotate plume tokens daily ").map(|t| t.as_str().to_owned()),
            Ok("From: rotate plume tokens daily".to_owned())
        );
    }

    #[test]
    fn rejects_blank() {
        assert_eq!(Title::parse(" \n"), Err(TitleError::Blank));
    }

    #[test]
    fn rejects_long() {
        assert_eq!(
            Title::parse(&"x".repeat(201)),
            Err(TitleError::TooLong { max: 200 })
        );
    }
}
