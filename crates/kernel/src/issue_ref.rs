use std::fmt;
use std::str::FromStr;

/// Which tracker an issue lives in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Tracker {
    GitHub,
    GitLab,
    Linear,
}

/// Why a string is not an issue the board can link.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum IssueRefError {
    #[error("an issue link must be a URL starting with https://")]
    NotAnUrl,
    #[error("issues on {0:?} cannot be linked; use github.com, gitlab.com or linear.app")]
    UnknownHost(String),
    #[error("a {tracker} issue link must look like {shape}")]
    WrongShape {
        tracker: &'static str,
        shape: &'static str,
    },
    #[error("{0:?} is not an issue number")]
    BadNumber(String),
    #[error("{0:?} is not a valid name in an issue link")]
    BadSegment(String),
}

/// A GitHub, GitLab or Linear issue, named by where it lives and not by the URL it was written
/// as. Two spellings of one issue are equal, and it is shown as its canonical URL.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum IssueRef {
    GitHub {
        owner: String,
        repo: String,
        number: u64,
    },
    GitLab {
        project: String,
        number: u64,
    },
    Linear {
        workspace: String,
        team: String,
        number: u64,
    },
}

const GITHUB_SHAPE: &str = "https://github.com/OWNER/REPO/issues/NUMBER";
const GITLAB_SHAPE: &str = "https://gitlab.com/GROUP/PROJECT/-/issues/NUMBER";
const LINEAR_SHAPE: &str = "https://linear.app/WORKSPACE/issue/TEAM-NUMBER";

fn segment(raw: &str) -> Result<String, IssueRefError> {
    let fine = !raw.is_empty()
        && raw
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        && raw != "."
        && raw != "..";
    if fine {
        Ok(raw.to_owned())
    } else {
        Err(IssueRefError::BadSegment(raw.to_owned()))
    }
}

fn number(raw: &str) -> Result<u64, IssueRefError> {
    match raw.parse::<u64>() {
        Ok(found) if found > 0 && raw.chars().all(|c| c.is_ascii_digit()) => Ok(found),
        Ok(_) | Err(_) => Err(IssueRefError::BadNumber(raw.to_owned())),
    }
}

impl IssueRef {
    pub fn parse(raw: &str) -> Result<Self, IssueRefError> {
        let rest = raw
            .trim()
            .strip_prefix("https://")
            .ok_or(IssueRefError::NotAnUrl)?;
        let path = rest
            .split(['?', '#'])
            .next()
            .unwrap_or_default()
            .trim_end_matches('/');
        let mut parts = path.split('/');
        let host = parts.next().unwrap_or_default();
        let rest: Vec<&str> = parts.collect();
        match host.to_ascii_lowercase().as_str() {
            "github.com" => Self::github(&rest),
            "gitlab.com" => Self::gitlab(&rest),
            "linear.app" => Self::linear(&rest),
            other => Err(IssueRefError::UnknownHost(other.to_owned())),
        }
    }

    fn github(parts: &[&str]) -> Result<Self, IssueRefError> {
        match parts {
            [owner, repo, "issues", n] => Ok(Self::GitHub {
                owner: segment(owner)?,
                repo: segment(repo)?,
                number: number(n)?,
            }),
            _ => Err(IssueRefError::WrongShape {
                tracker: "GitHub",
                shape: GITHUB_SHAPE,
            }),
        }
    }

    fn gitlab(parts: &[&str]) -> Result<Self, IssueRefError> {
        let wrong = IssueRefError::WrongShape {
            tracker: "GitLab",
            shape: GITLAB_SHAPE,
        };
        match parts {
            [project @ .., "-", "issues", n] if project.len() >= 2 => {
                let names: Result<Vec<String>, IssueRefError> =
                    project.iter().map(|part| segment(part)).collect();
                Ok(Self::GitLab {
                    project: names?.join("/"),
                    number: number(n)?,
                })
            }
            _ => Err(wrong),
        }
    }

    fn linear(parts: &[&str]) -> Result<Self, IssueRefError> {
        let wrong = IssueRefError::WrongShape {
            tracker: "Linear",
            shape: LINEAR_SHAPE,
        };
        let (workspace, key) = match parts {
            [workspace, "issue", key] | [workspace, "issue", key, _] => (*workspace, *key),
            _ => return Err(wrong),
        };
        let Some((team, n)) = key.rsplit_once('-') else {
            return Err(wrong);
        };
        if team.is_empty() || !team.chars().all(|c| c.is_ascii_alphanumeric()) {
            return Err(IssueRefError::BadSegment(team.to_owned()));
        }
        Ok(Self::Linear {
            workspace: segment(workspace)?,
            team: team.to_ascii_uppercase(),
            number: number(n)?,
        })
    }

    pub fn tracker(&self) -> Tracker {
        match self {
            Self::GitHub { .. } => Tracker::GitHub,
            Self::GitLab { .. } => Tracker::GitLab,
            Self::Linear { .. } => Tracker::Linear,
        }
    }
}

impl FromStr for IssueRef {
    type Err = IssueRefError;

    fn from_str(raw: &str) -> Result<Self, Self::Err> {
        Self::parse(raw)
    }
}

impl fmt::Display for IssueRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::GitHub {
                owner,
                repo,
                number,
            } => write!(f, "https://github.com/{owner}/{repo}/issues/{number}"),
            Self::GitLab { project, number } => {
                write!(f, "https://gitlab.com/{project}/-/issues/{number}")
            }
            Self::Linear {
                workspace,
                team,
                number,
            } => write!(f, "https://linear.app/{workspace}/issue/{team}-{number}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{IssueRef, IssueRefError, Tracker};

    fn shown(raw: &str) -> String {
        IssueRef::parse(raw).unwrap().to_string()
    }

    #[test]
    fn parses_a_github_issue() {
        let found = IssueRef::parse("https://github.com/acme/widgets/issues/42").unwrap();
        assert_eq!(
            found,
            IssueRef::GitHub {
                owner: "acme".to_owned(),
                repo: "widgets".to_owned(),
                number: 42
            }
        );
        assert_eq!(found.tracker(), Tracker::GitHub);
    }

    #[test]
    fn parses_a_gitlab_issue_in_a_subgroup() {
        let found = IssueRef::parse("https://gitlab.com/acme/tools/widgets/-/issues/7").unwrap();
        assert_eq!(
            found,
            IssueRef::GitLab {
                project: "acme/tools/widgets".to_owned(),
                number: 7
            }
        );
        assert_eq!(found.tracker(), Tracker::GitLab);
    }

    #[test]
    fn parses_a_linear_issue_with_or_without_its_slug() {
        let want = IssueRef::Linear {
            workspace: "acme".to_owned(),
            team: "ENG".to_owned(),
            number: 123,
        };
        assert_eq!(
            IssueRef::parse("https://linear.app/acme/issue/ENG-123/fix-the-thing").unwrap(),
            want
        );
        assert_eq!(
            IssueRef::parse("https://linear.app/acme/issue/eng-123").unwrap(),
            want
        );
        assert_eq!(want.tracker(), Tracker::Linear);
    }

    #[test]
    fn spellings_of_one_issue_are_equal_and_show_the_canonical_url() {
        let canonical = "https://github.com/acme/widgets/issues/42";
        assert_eq!(
            shown("  https://GitHub.com/acme/widgets/issues/42/?x=1#c "),
            canonical
        );
        assert_eq!(shown(canonical), canonical);
        assert_eq!(
            shown("https://linear.app/acme/issue/ENG-1/slug"),
            "https://linear.app/acme/issue/ENG-1"
        );
        assert_eq!(
            shown("https://gitlab.com/a/b/-/issues/3"),
            "https://gitlab.com/a/b/-/issues/3"
        );
    }

    #[test]
    fn refuses_what_is_not_an_https_url() {
        assert_eq!(
            IssueRef::parse("github.com/acme/widgets/issues/1"),
            Err(IssueRefError::NotAnUrl)
        );
        assert_eq!(
            IssueRef::parse("http://github.com/acme/widgets/issues/1"),
            Err(IssueRefError::NotAnUrl)
        );
    }

    #[test]
    fn refuses_other_hosts() {
        assert_eq!(
            IssueRef::parse("https://example.com/acme/widgets/issues/1"),
            Err(IssueRefError::UnknownHost("example.com".to_owned()))
        );
    }

    #[test]
    fn refuses_links_that_are_not_issues() {
        for raw in [
            "https://github.com/acme/widgets/pull/1",
            "https://github.com/acme/widgets",
            "https://github.com/acme/widgets/issues/1/extra",
            "https://linear.app/acme/issue",
            "https://linear.app/acme/issue/nonumber",
        ] {
            assert!(
                matches!(IssueRef::parse(raw), Err(IssueRefError::WrongShape { .. })),
                "{raw}"
            );
        }
        assert!(matches!(
            IssueRef::parse("https://gitlab.com/solo/-/issues/1"),
            Err(IssueRefError::WrongShape { .. })
        ));
    }

    #[test]
    fn refuses_bad_numbers() {
        for raw in [
            "https://github.com/acme/widgets/issues/0",
            "https://github.com/acme/widgets/issues/abc",
            "https://github.com/acme/widgets/issues/+4",
            "https://linear.app/acme/issue/ENG-x",
        ] {
            assert!(
                matches!(IssueRef::parse(raw), Err(IssueRefError::BadNumber(_))),
                "{raw}"
            );
        }
    }

    #[test]
    fn refuses_odd_names() {
        assert_eq!(
            IssueRef::parse("https://github.com/../widgets/issues/1"),
            Err(IssueRefError::BadSegment("..".to_owned()))
        );
        assert_eq!(
            IssueRef::parse("https://github.com/a%20b/widgets/issues/1"),
            Err(IssueRefError::BadSegment("a%20b".to_owned()))
        );
        assert_eq!(
            IssueRef::parse("https://linear.app/acme/issue/E_G-1"),
            Err(IssueRefError::BadSegment("E_G".to_owned()))
        );
    }
}
