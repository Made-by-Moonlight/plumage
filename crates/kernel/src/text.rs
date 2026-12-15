use std::fmt;
use std::str::FromStr;

/// Why a piece of text cannot be kept on an item.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TextError {
    #[error("it cannot be blank")]
    Blank,
    #[error("it can be at most {max} characters")]
    TooLong { max: usize },
    #[error("it cannot hold spaces")]
    Space,
    #[error("it cannot hold the control character {0:?}")]
    ControlCharacter(char),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Shape {
    Word,
    Line,
    Prose,
}

fn clean(raw: &str, shape: Shape, max: usize) -> Result<String, TextError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(TextError::Blank);
    }
    if trimmed.chars().count() > max {
        return Err(TextError::TooLong { max });
    }
    let allowed = |c: char| shape == Shape::Prose && matches!(c, '\n' | '\t');
    if let Some(bad) = trimmed.chars().find(|c| c.is_control() && !allowed(*c)) {
        return Err(TextError::ControlCharacter(bad));
    }
    if shape == Shape::Word && trimmed.contains(char::is_whitespace) {
        return Err(TextError::Space);
    }
    Ok(trimmed.to_owned())
}

macro_rules! text_type {
    ($(#[$meta:meta])* $name:ident, $shape:expr, $max:literal) => {
        $(#[$meta])*
        #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub struct $name(String);

        impl $name {
            pub fn parse(raw: &str) -> Result<Self, TextError> {
                clean(raw, $shape, $max).map(Self)
            }

            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl FromStr for $name {
            type Err = TextError;

            fn from_str(raw: &str) -> Result<Self, Self::Err> {
                Self::parse(raw)
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.0)
            }
        }
    };
}

text_type!(
    /// What is true once an item is done, in one sentence. One line, at most 300 characters.
    Outcome,
    Shape::Line,
    300
);
text_type!(
    /// A command that passes once an item is done, such as `just check`. One line.
    CheckCommand,
    Shape::Line,
    500
);
text_type!(
    /// One line of free text, such as a path or a point for the verifier to judge.
    Line,
    Shape::Line,
    500
);
text_type!(
    /// The repo an item is about, such as `made-by-moonlight/plumage`. Compared exactly as written.
    RepoName,
    Shape::Word,
    200
);
text_type!(
    /// A git branch holding saved work.
    BranchName,
    Shape::Word,
    250
);
text_type!(
    /// Free text that may run over several lines, at most 10,000 characters.
    Prose,
    Shape::Prose,
    10_000
);
text_type!(
    /// What an item's checks printed, without terminal colours, at most 100,000 characters.
    CheckOutput,
    Shape::Prose,
    100_000
);

#[cfg(test)]
mod tests {
    use super::{BranchName, CheckCommand, CheckOutput, Line, Outcome, Prose, RepoName, TextError};

    #[test]
    fn trims_and_keeps_text() {
        assert_eq!(
            Outcome::parse(" Tokens rotate daily. ").map(|o| o.to_string()),
            Ok("Tokens rotate daily.".to_owned())
        );
        assert_eq!(
            "just check".parse::<CheckCommand>().unwrap().as_str(),
            "just check"
        );
    }

    #[test]
    fn rejects_blank() {
        assert_eq!(Outcome::parse(" \n"), Err(TextError::Blank));
        assert_eq!(Prose::parse(""), Err(TextError::Blank));
    }

    #[test]
    fn rejects_long() {
        assert!(Outcome::parse(&"é".repeat(300)).is_ok());
        assert_eq!(
            Outcome::parse(&"x".repeat(301)),
            Err(TextError::TooLong { max: 300 })
        );
    }

    #[test]
    fn only_prose_runs_over_several_lines() {
        assert_eq!(
            Line::parse("one\ntwo"),
            Err(TextError::ControlCharacter('\n'))
        );
        assert!(Prose::parse("one\n\ttwo").is_ok());
        assert_eq!(
            CheckOutput::parse("\u{1b}[31mfailed"),
            Err(TextError::ControlCharacter('\u{1b}'))
        );
    }

    #[test]
    fn repos_and_branches_hold_no_spaces() {
        assert!(RepoName::parse("made-by-moonlight/plumage").is_ok());
        assert_eq!(RepoName::parse("my repo"), Err(TextError::Space));
        assert_eq!(BranchName::parse("my branch"), Err(TextError::Space));
    }
}
