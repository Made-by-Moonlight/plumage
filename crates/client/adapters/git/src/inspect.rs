use std::path::{Path, PathBuf};

use plumage_client_app::{RemoteAddress, RepoProblem, RepoSource};
use plumage_kernel::CommitId;

use crate::command::{Call, REMOTE};
use crate::large::GIT_LFS;
use crate::mirror::{DEFAULT_BRANCH, Mirror};
use crate::programs::Programs;
use crate::trouble::Trouble;

pub const CHECKING: &str = "checking";
const PROBE: &str = "refs/plumage/probe";
const PROBE_BRANCH: &str = "refs/heads/plumage-access-check";

pub fn same_remote(one: &str, other: &str) -> bool {
    let (one, other) = (plain(one), plain(other));
    !one.is_empty() && one == other
}

fn plain(address: &str) -> String {
    let rest = match address.split_once("://") {
        Some((_scheme, rest)) => rest.to_owned(),
        None => address.replacen(':', "/", 1),
    };
    let (authority, path) = rest.split_once('/').unwrap_or((rest.as_str(), ""));
    let host = authority.rsplit('@').next().unwrap_or(authority);
    format!("{host}/{path}")
        .trim_end_matches('/')
        .trim_end_matches(".git")
        .to_lowercase()
}

fn git_dir_above(near: &Path) -> Option<PathBuf> {
    near.ancestors()
        .map(|folder| folder.join(".git"))
        .find(|dir| dir.is_dir())
}

impl Mirror<'_> {
    pub async fn can_push(&self, remote: &RemoteAddress, tip: &CommitId) -> Result<(), Trouble> {
        let call = self
            .call(&[
                "push",
                "--dry-run",
                "--porcelain",
                "--no-verify",
                "--no-follow-tags",
            ])
            .arg("--recurse-submodules=no")
            .arg(REMOTE)
            .arg(format!("{tip}:{PROBE_BRANCH}"))
            .reaching(remote);
        let answer = self.git.ask(call).await?;
        if answer.success {
            Ok(())
        } else {
            Err(Trouble::Refused(answer.errors))
        }
    }

    async fn commits_ahead_in(&self, git_dir: &Path, branch: &str) -> Result<usize, Trouble> {
        let fetch = self
            .call(&["fetch", "--quiet", "--no-tags", "--no-write-fetch-head"])
            .arg("--no-recurse-submodules")
            .arg(git_dir)
            .arg(format!("+refs/heads/{branch}:{PROBE}"));
        let fetched = self.git.ask(fetch).await?;
        if !fetched.success {
            return Ok(0);
        }
        let count = self
            .git
            .run(self.call(&["rev-list", "--count", PROBE, "--not", DEFAULT_BRANCH]))
            .await?;
        self.git
            .run(self.call(&["update-ref", "-d", PROBE]))
            .await?;
        Ok(count.text().parse().unwrap_or(0))
    }

    pub async fn checkout_ahead(
        &self,
        remote: &RemoteAddress,
        near: &Path,
    ) -> Result<Option<(PathBuf, usize)>, Trouble> {
        let Some(git_dir) = git_dir_above(near) else {
            return Ok(None);
        };
        let urls = Call::new(&self.lock, ["config", "--get-regexp", r"^remote\..*\.url$"])
            .in_repo(&git_dir);
        let listed = self.git.ask(urls).await?;
        let kept_there = String::from_utf8_lossy(&listed.output)
            .lines()
            .filter_map(|line| line.split_once(' '))
            .any(|(_, url)| same_remote(url, remote.as_str()));
        if !kept_there {
            return Ok(None);
        }
        let Some(branch) = self
            .git
            .ask(self.call(&["symbolic-ref", "--short", DEFAULT_BRANCH]))
            .await?
            .text()
            .strip_prefix("origin/")
            .map(str::to_owned)
        else {
            return Ok(None);
        };
        let commits = self.commits_ahead_in(&git_dir, &branch).await?;
        let folder = git_dir
            .parent()
            .map_or_else(|| git_dir.clone(), Path::to_path_buf);
        Ok((commits > 0).then_some((folder, commits)))
    }
}

const NO_CONNECTION: [&str; 11] = [
    "Could not resolve host",
    "Could not resolve hostname",
    "Temporary failure in name resolution",
    "Name or service not known",
    "Failed to connect to",
    "Couldn't connect to server",
    "connect to host",
    "Connection timed out",
    "Operation timed out",
    "Network is unreachable",
    "No route to host",
];

fn no_connection(why: &str) -> bool {
    NO_CONNECTION.iter().any(|sign| why.contains(sign))
}

pub async fn problems_of(
    mirror: &Mirror<'_>,
    programs: &Programs,
    repo: &RepoSource,
    near: Option<&Path>,
) -> Result<Vec<RepoProblem>, Trouble> {
    let mut problems = Vec::new();
    let tip = match mirror.refresh(&repo.remote).await {
        Ok(Some(tip)) => tip,
        Ok(None) | Err(Trouble::NoDefaultBranch) => {
            problems.push(RepoProblem::CannotRead(
                "it has no commits on a default branch yet".to_owned(),
            ));
            return Ok(problems);
        }
        Err(Trouble::Remote(why)) => {
            problems.push(if no_connection(&why) {
                RepoProblem::NoConnection(why)
            } else {
                RepoProblem::CannotRead(why)
            });
            return Ok(problems);
        }
        Err(other) => return Err(other),
    };
    match mirror.can_push(&repo.remote, &tip).await {
        Ok(()) => {}
        Err(Trouble::Refused(why)) => problems.push(RepoProblem::CannotWrite(why)),
        Err(other) => return Err(other),
    }
    match mirror.bring_large_files(&repo.remote, &[&tip]).await {
        Ok(()) => {}
        Err(Trouble::LargeFiles(why)) if programs.find(GIT_LFS).is_none() => {
            problems.push(RepoProblem::LargeFilesNeedGitLfs(why));
        }
        Err(Trouble::LargeFiles(why)) => problems.push(RepoProblem::LargeFilesMissing(why)),
        Err(other) => return Err(other),
    }
    if let Some(near) = near
        && let Some((folder, commits)) = mirror.checkout_ahead(&repo.remote, near).await?
    {
        problems.push(RepoProblem::CheckoutAhead { folder, commits });
    }
    Ok(problems)
}

#[cfg(test)]
mod tests {
    use super::{no_connection, same_remote};

    #[test]
    fn a_remote_nothing_answers_is_told_apart_from_one_that_refuses_the_login() {
        let unreachable = [
            "fatal: unable to access 'the remote/': Could not resolve host: git.example.org",
            "fatal: unable to access 'the remote/': Failed to connect to 127.0.0.1 port 9: Connection refused",
            "ssh: Could not resolve hostname git.example.org: Name or service not known",
            "ssh: connect to host git.example.org port 22: No route to host",
            "fatal: unable to access 'the remote/': Network is unreachable",
        ];
        for why in unreachable {
            assert!(no_connection(why), "{why}");
        }
        let refused = [
            "fatal: could not read Username for 'https://git.example.org': terminal prompts disabled",
            "remote: HTTP Basic: Access denied\nfatal: Authentication failed for 'the remote/'",
            "git.example.org did not accept a login from this machine; run `gh auth login --hostname git.example.org`",
            "remote: Repository not found.\nfatal: repository 'the remote/' not found",
        ];
        for why in refused {
            assert!(!no_connection(why), "{why}");
        }
    }

    #[test]
    fn one_remote_is_recognised_however_it_is_written() {
        let forms = [
            "https://gitlab.example.org/team/app.git",
            "https://me@gitlab.example.org/team/app",
            "git@gitlab.example.org:team/app.git",
            "ssh://git@GitLab.example.org/team/app/",
        ];
        for one in forms {
            for other in forms {
                assert!(same_remote(one, other), "{one} {other}");
            }
        }
        assert!(!same_remote(
            forms[0],
            "https://gitlab.example.org/team/other.git"
        ));
        assert!(!same_remote("", ""));
    }
}
