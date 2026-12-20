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

    /// A title for something nobody named yet: the first words of what was said, with `…` when
    /// there was more.
    pub fn from_words(said: &str) -> Self {
        let all: Vec<&str> = said.split_whitespace().collect();
        let mut title = String::new();
        let mut taken = 0;
        for word in all.iter().take(MOST_WORDS) {
            let room = MOST_NAMED_CHARS.saturating_sub(title.chars().count());
            if word.chars().count() >= room {
                if title.is_empty() {
                    title.extend(word.chars().take(MOST_NAMED_CHARS));
                }
                break;
            }
            if !title.is_empty() {
                title.push(' ');
            }
            title.push_str(word);
            taken += 1;
        }
        if title.is_empty() {
            return Self("Untitled thread".to_owned());
        }
        if taken < all.len() {
            title.push('…');
        }
        Self(title)
    }
}

const MOST_WORDS: usize = 8;
const MOST_NAMED_CHARS: usize = 80;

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
    fn names_from_the_first_words() {
        assert_eq!(
            Title::from_words("How should plumes\nlearn which model to use for each item?")
                .as_str(),
            "How should plumes learn which model to use…"
        );
        assert_eq!(Title::from_words(" Sandboxing ").as_str(), "Sandboxing");
        assert_eq!(Title::from_words(" ").as_str(), "Untitled thread");
        assert_eq!(
            Title::from_words(&"x".repeat(300)).as_str(),
            format!("{}…", "x".repeat(80))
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
