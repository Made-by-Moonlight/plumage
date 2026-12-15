use std::fmt;
use std::str::FromStr;

/// A full git commit id, in lowercase hex. Short ids are refused because they stop being unique.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CommitId(String);

/// Why a string is not a full commit id.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CommitIdError {
    #[error("a commit id is the full 40 or 64 characters, not {0}")]
    WrongLength(usize),
    #[error("a commit id can only hold hex digits, not {0:?}")]
    NotHex(char),
}

const SHA1_LEN: usize = 40;
const SHA256_LEN: usize = 64;

impl CommitId {
    pub fn parse(raw: &str) -> Result<Self, CommitIdError> {
        if let Some(bad) = raw.chars().find(|c| !c.is_ascii_hexdigit()) {
            return Err(CommitIdError::NotHex(bad));
        }
        if raw.len() != SHA1_LEN && raw.len() != SHA256_LEN {
            return Err(CommitIdError::WrongLength(raw.len()));
        }
        Ok(Self(raw.to_ascii_lowercase()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl FromStr for CommitId {
    type Err = CommitIdError;

    fn from_str(raw: &str) -> Result<Self, Self::Err> {
        Self::parse(raw)
    }
}

impl fmt::Display for CommitId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::{CommitId, CommitIdError};

    #[test]
    fn accepts_full_ids() {
        assert_eq!(
            CommitId::parse(&"AB".repeat(20)).map(|id| id.to_string()),
            Ok("ab".repeat(20))
        );
        assert!("0".repeat(64).parse::<CommitId>().is_ok());
    }

    #[test]
    fn rejects_short_ids() {
        assert_eq!(
            CommitId::parse("afc034c"),
            Err(CommitIdError::WrongLength(7))
        );
        assert_eq!(CommitId::parse(""), Err(CommitIdError::WrongLength(0)));
    }

    #[test]
    fn rejects_anything_but_hex() {
        assert_eq!(CommitId::parse("main"), Err(CommitIdError::NotHex('m')));
    }
}
