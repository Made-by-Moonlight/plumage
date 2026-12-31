use std::path::{Path, PathBuf};

use plumage_kernel::Fault;

use crate::{Forge as _, RepoSource, RoostPorts, Workspaces as _};

/// What stands in the way of work in a repo, found before any work starts. Each says in one line
/// what is missing and what to do about it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RepoProblem {
    /// The remote could not be reached from this machine, for lack of a network or a host that
    /// answers. It is tried again soon.
    NoConnection(String),
    /// The remote did not let this machine read it.
    CannotRead(String),
    /// The remote lets this machine read but not write.
    CannotWrite(String),
    /// Work in the repo could not be opened, merged or closed on its host.
    HostCannotFinish(String),
    /// The repo uses large files and `git-lfs` is not on this machine.
    LargeFilesNeedGitLfs(String),
    /// The repo uses large files and some could not be fetched.
    LargeFilesMissing(String),
    /// A checkout of the same remote on this machine holds commits the remote's default branch
    /// does not.
    CheckoutAhead { folder: PathBuf, commits: usize },
}

impl RepoProblem {
    /// Whether the problem is only that the remote could not be reached yet.
    pub fn is_no_connection(&self) -> bool {
        matches!(self, Self::NoConnection(_))
    }

    /// One line for a person, ending in what to do.
    pub fn line(&self) -> String {
        match self {
            Self::NoConnection(why) => format!(
                "there is no connection to the remote's host: {}; it is tried again soon",
                one_line(why)
            ),
            Self::CannotRead(why) => format!(
                "the remote cannot be read: {}; log in to its host, or fix the address",
                one_line(why)
            ),
            Self::CannotWrite(why) => format!(
                "the remote can be read but not written to: {}; give the login push rights, or \
                 fix the address",
                one_line(why)
            ),
            Self::HostCannotFinish(why) => {
                format!("work here could not be finished: {}", one_line(why))
            }
            Self::LargeFilesNeedGitLfs(why) => format!(
                "the repo uses large files and git-lfs is missing: {}; install git-lfs",
                one_line(why)
            ),
            Self::LargeFilesMissing(why) => format!(
                "large files could not be fetched: {}; check that the login may read them",
                one_line(why)
            ),
            Self::CheckoutAhead { folder, commits } => format!(
                "the checkout at {} is {commits} {} ahead of the remote's default branch; push \
                 it first, or work would start from older code",
                folder.display(),
                if *commits == 1 { "commit" } else { "commits" }
            ),
        }
    }
}

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A repo could not be looked at, so nothing is known about it.
#[derive(Debug, thiserror::Error)]
pub enum InspectError {
    #[error("another operation is still using the repo")]
    Busy,
    #[error("the repo could not be looked at")]
    Unavailable(#[source] Fault),
}

/// The repo's host is not one work can be finished on.
#[derive(Debug, thiserror::Error)]
pub enum HostUnfit {
    #[error("{0}")]
    Cannot(String),
}

/// Everything that is missing before work in the repo can start: what the repo's remote and a
/// checkout `near` it show, and whether its host is one work can be finished on.
pub(crate) async fn missing_in<P: RoostPorts>(
    ports: &P,
    repo: &RepoSource,
    near: Option<&Path>,
) -> Result<Vec<RepoProblem>, InspectError> {
    let mut problems = ports.workspaces().inspect(repo, near).await?;
    if let Err(HostUnfit::Cannot(why)) = ports.forge().finishes_on(repo).await {
        problems.push(RepoProblem::HostCannotFinish(why));
    }
    Ok(problems)
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use plumage_kernel::Fault;

    use super::{HostUnfit, InspectError, RepoProblem};

    #[test]
    fn every_problem_is_one_line_with_what_to_do() {
        let problems = [
            RepoProblem::NoConnection("fatal:\nCould not resolve host".to_owned()),
            RepoProblem::CannotRead("fatal:\nno login".to_owned()),
            RepoProblem::CannotWrite("denied".to_owned()),
            RepoProblem::HostCannotFinish("nothing logged in".to_owned()),
            RepoProblem::LargeFilesNeedGitLfs("not found".to_owned()),
            RepoProblem::LargeFilesMissing("a.bin".to_owned()),
            RepoProblem::CheckoutAhead {
                folder: PathBuf::from("/work/plumage"),
                commits: 3,
            },
        ];
        for problem in problems {
            let line = problem.line();
            assert!(!line.contains('\n'), "{line}");
        }
        let ahead = RepoProblem::CheckoutAhead {
            folder: PathBuf::from("/work/plumage"),
            commits: 1,
        };
        assert!(ahead.line().contains("1 commit ahead"), "{}", ahead.line());
    }

    #[test]
    fn errors_say_what_they_are() {
        assert_eq!(
            InspectError::Busy.to_string(),
            "another operation is still using the repo"
        );
        let lost = InspectError::Unavailable(Fault::new(HostUnfit::Cannot("x".to_owned())));
        assert_eq!(lost.to_string(), "the repo could not be looked at");
    }
}
