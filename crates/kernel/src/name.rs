use std::fmt;
use std::str::FromStr;

/// Why a string is not a valid name.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum NameError {
    #[error("a name cannot be empty")]
    Empty,
    #[error("a name can be at most {max} characters")]
    TooLong { max: usize },
    #[error("a name must start with a lowercase letter")]
    MustStartWithLetter,
    #[error("a name can only hold lowercase letters, digits and `-`, not {0:?}")]
    InvalidChar(char),
}

const MAX_NAME_LEN: usize = 64;

fn validate(raw: &str) -> Result<(), NameError> {
    let mut chars = raw.chars();
    let Some(first) = chars.next() else {
        return Err(NameError::Empty);
    };
    if raw.chars().count() > MAX_NAME_LEN {
        return Err(NameError::TooLong { max: MAX_NAME_LEN });
    }
    if !first.is_ascii_lowercase() {
        return Err(NameError::MustStartWithLetter);
    }
    match chars.find(|c| !(c.is_ascii_lowercase() || c.is_ascii_digit() || *c == '-')) {
        Some(bad) => Err(NameError::InvalidChar(bad)),
        None => Ok(()),
    }
}

macro_rules! name_type {
    ($(#[$meta:meta])* $name:ident) => {
        $(#[$meta])*
        #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub struct $name(String);

        impl $name {
            pub fn parse(raw: &str) -> Result<Self, NameError> {
                validate(raw).map(|()| Self(raw.to_owned()))
            }

            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl FromStr for $name {
            type Err = NameError;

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

name_type!(
    /// The unique name of an item on the board, such as `token-rotation`.
    ItemName
);
name_type!(
    /// The name a plume goes by in its swarm, such as `ethan-tawny`.
    PlumeName
);
name_type!(
    /// An area of work, such as `auth`. Plumes and items carry tags.
    Tag
);

impl ItemName {
    /// What the verification of a piece of work is called: `verify-x`, then `verify-x-2`. A name
    /// that would be too long loses the end of the work's own.
    pub fn for_verification(work: &Self, number: u32) -> Self {
        let suffix = match number {
            0 | 1 => String::new(),
            more => format!("-{more}"),
        };
        Self::around("verify-", work, &suffix)
    }

    /// What an item that puts a piece of work right is called: `x-rework-1`, then `x-rework-2`.
    pub fn for_rework(work: &Self, number: u32) -> Self {
        Self::around("", work, &format!("-rework-{number}"))
    }

    fn around(prefix: &str, name: &Self, suffix: &str) -> Self {
        let room = MAX_NAME_LEN.saturating_sub(prefix.len() + suffix.len());
        let name: String = name.0.chars().take(room).collect();
        Self(format!("{prefix}{name}{suffix}"))
    }
}

#[cfg(test)]
mod tests {
    use super::{ItemName, NameError, PlumeName, Tag};

    #[test]
    fn names_made_from_another_are_valid() {
        let work = ItemName::parse("token-rotation").unwrap();
        let names = [
            ItemName::for_verification(&work, 1),
            ItemName::for_verification(&work, 2),
            ItemName::for_rework(&work, 1),
        ];
        assert_eq!(
            names.map(|name| name.to_string()),
            [
                "verify-token-rotation",
                "verify-token-rotation-2",
                "token-rotation-rework-1"
            ]
        );
        let longest = ItemName::parse(&"a".repeat(64)).unwrap();
        for name in [
            ItemName::for_verification(&longest, u32::MAX),
            ItemName::for_rework(&longest, u32::MAX),
        ] {
            assert_eq!(name.as_str().len(), 64);
            assert_eq!(ItemName::parse(name.as_str()), Ok(name));
        }
    }

    #[test]
    fn accepts_lowercase_slugs() {
        assert_eq!(
            ItemName::parse("verify-token-rotation-2").map(|n| n.to_string()),
            Ok("verify-token-rotation-2".to_owned())
        );
        assert!(PlumeName::parse("ethan-tawny").is_ok());
        assert!(Tag::parse("auth").is_ok());
    }

    #[test]
    fn rejects_empty() {
        assert_eq!(ItemName::parse(""), Err(NameError::Empty));
    }

    #[test]
    fn rejects_long_names() {
        assert_eq!(
            Tag::parse(&"a".repeat(65)),
            Err(NameError::TooLong { max: 64 })
        );
        assert!(Tag::parse(&"a".repeat(64)).is_ok());
    }

    #[test]
    fn must_start_with_a_letter() {
        assert_eq!(
            PlumeName::parse("9lives"),
            Err(NameError::MustStartWithLetter)
        );
        assert_eq!(PlumeName::parse("-x"), Err(NameError::MustStartWithLetter));
    }

    #[test]
    fn rejects_other_characters() {
        assert_eq!(
            ItemName::parse("Token"),
            Err(NameError::MustStartWithLetter)
        );
        assert_eq!(
            ItemName::parse("token rotation"),
            Err(NameError::InvalidChar(' '))
        );
        assert_eq!(ItemName::parse("tokén"), Err(NameError::InvalidChar('é')));
    }
}
