use plumage_client_app::RemoteAddress;

use crate::fault::GithubFault;

pub const GITHUB: &str = "github.com";
pub const SSH_HOST: &str = "ssh.github.com";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Repository {
    pub host: String,
    pub owner: String,
    pub name: String,
}

impl Repository {
    pub fn parse(remote: &RemoteAddress) -> Result<Self, GithubFault> {
        let bad = || GithubFault::BadRemote {
            remote: remote.shown(),
        };
        let (host, path) = remote.host_and_path().ok_or_else(bad)?;
        let (owner, name) = path
            .split_once('/')
            .filter(|(_, name)| !name.is_empty() && !name.contains('/'))
            .ok_or_else(bad)?;
        Ok(Self {
            host: if host == SSH_HOST {
                GITHUB.to_owned()
            } else {
                host
            },
            owner: owner.to_owned(),
            name: name.to_owned(),
        })
    }

    pub fn api_prefix(&self) -> String {
        format!("repos/{}/{}", self.owner, self.name)
    }

    pub fn slug(&self) -> String {
        format!("{}/{}", self.owner, self.name)
    }
}

#[cfg(test)]
mod tests {
    use plumage_client_app::RemoteAddress;

    use super::Repository;

    #[test]
    fn parses_https_ssh_git_and_enterprise_remotes() {
        for (raw, host, owner, name) in [
            (
                "https://github.com/plumage-dev/plumage.git",
                "github.com",
                "plumage-dev",
                "plumage",
            ),
            (
                "https://github.com/plumage-dev/plumage/",
                "github.com",
                "plumage-dev",
                "plumage",
            ),
            (
                "https://x-access-token:s3cret@github.com/plumage-dev/plumage.git",
                "github.com",
                "plumage-dev",
                "plumage",
            ),
            (
                "git@github.com:plumage-dev/plumage.git",
                "github.com",
                "plumage-dev",
                "plumage",
            ),
            (
                "git@github.com:plumage-dev/plumage",
                "github.com",
                "plumage-dev",
                "plumage",
            ),
            (
                "ssh://git@github.com:22/plumage-dev/plumage.git",
                "github.com",
                "plumage-dev",
                "plumage",
            ),
            (
                "ssh://git@ssh.github.com:443/plumage-dev/plumage.git",
                "github.com",
                "plumage-dev",
                "plumage",
            ),
            (
                "git://github.example.com/team/repo.git",
                "github.example.com",
                "team",
                "repo",
            ),
            (
                "https://GitHub.Example.COM/Team/Repo.git",
                "github.example.com",
                "Team",
                "Repo",
            ),
        ] {
            let parsed = Repository::parse(&RemoteAddress::new(raw)).unwrap();
            assert_eq!(parsed.host, host, "{raw}");
            assert_eq!(parsed.owner, owner, "{raw}");
            assert_eq!(parsed.name, name, "{raw}");
        }
    }

    #[test]
    fn rejects_local_paths_and_malformed_remotes_without_leaking_passwords() {
        for raw in [
            "",
            "fake",
            "/tmp/local/repo.git",
            "file:///tmp/owner/repo.git",
            "https://github.com/only-owner",
            "https://github.com/a/b/c",
            "https://github.com/owner/.git",
            "git@github.com:owner/..",
            "https://user:s3cret@github.com/only-one",
        ] {
            let error = Repository::parse(&RemoteAddress::new(raw)).unwrap_err();
            assert!(!error.to_string().contains("s3cret"), "{error}");
        }
    }
}
