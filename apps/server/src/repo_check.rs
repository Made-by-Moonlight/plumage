use std::str::FromStr;

use plumage_kernel::{CheckCommand, RepoName, TextError};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepoCheck {
    pub repo: RepoName,
    pub check: CheckCommand,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RepoCheckError {
    #[error("write it as REPO=COMMAND")]
    NoEquals,
    #[error("bad repo: {0}")]
    Repo(TextError),
    #[error("bad command: {0}")]
    Command(TextError),
}

impl FromStr for RepoCheck {
    type Err = RepoCheckError;

    fn from_str(raw: &str) -> Result<Self, Self::Err> {
        let (repo, check) = raw.split_once('=').ok_or(RepoCheckError::NoEquals)?;
        Ok(Self {
            repo: RepoName::parse(repo).map_err(RepoCheckError::Repo)?,
            check: CheckCommand::parse(check).map_err(RepoCheckError::Command)?,
        })
    }
}

#[cfg(test)]
mod tests {
    use plumage_kernel::TextError;

    use super::{RepoCheck, RepoCheckError};

    #[test]
    fn splits_at_the_first_equals() {
        let parsed: RepoCheck = "plumage=CI=1 just check".parse().unwrap();

        assert_eq!(parsed.repo.as_str(), "plumage");
        assert_eq!(parsed.check.as_str(), "CI=1 just check");
    }

    #[test]
    fn says_what_is_wrong() {
        assert_eq!(
            "just check".parse::<RepoCheck>(),
            Err(RepoCheckError::NoEquals)
        );
        assert_eq!(
            "my repo=x".parse::<RepoCheck>(),
            Err(RepoCheckError::Repo(TextError::Space))
        );
        assert_eq!(
            "plumage=".parse::<RepoCheck>(),
            Err(RepoCheckError::Command(TextError::Blank))
        );
    }
}
