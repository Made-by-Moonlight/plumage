use plumage_client_app::RemoteAddress;

use crate::fault::GithubFault;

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
        let raw = remote.as_str().trim();
        let (host, path) = split_host_and_path(raw).ok_or_else(bad)?;
        let (owner, name) = split_owner_and_repo(path).ok_or_else(bad)?;
        let host = normalize_host(host).ok_or_else(bad)?;
        Ok(Self {
            host,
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

fn split_host_and_path(raw: &str) -> Option<(&str, &str)> {
    if let Some((scheme, rest)) = raw.split_once("://") {
        let supported = scheme.eq_ignore_ascii_case("https")
            || scheme.eq_ignore_ascii_case("http")
            || scheme.eq_ignore_ascii_case("ssh")
            || scheme.eq_ignore_ascii_case("git");
        if !supported {
            return None;
        }
        let (authority, path) = rest.split_once('/')?;
        let host_port = authority
            .rsplit_once('@')
            .map_or(authority, |(_user, host_port)| host_port);
        let host = strip_port(host_port)?;
        return Some((host, path));
    }
    if raw.starts_with('/') || raw.starts_with('.') {
        return None;
    }
    let (host_part, path) = raw.split_once(':')?;
    if host_part.contains('/') {
        return None;
    }
    let host = host_part
        .rsplit_once('@')
        .map_or(host_part, |(_user, host)| host);
    Some((host, path))
}

fn strip_port(host_port: &str) -> Option<&str> {
    let Some((host, port)) = host_port.split_once(':') else {
        return Some(host_port);
    };
    if port.is_empty() || !port.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    Some(host)
}

fn split_owner_and_repo(path: &str) -> Option<(&str, &str)> {
    let path = path.strip_prefix('/').unwrap_or(path);
    let path = path.strip_suffix('/').unwrap_or(path);
    let (owner, repo_part) = path.split_once('/')?;
    if repo_part.contains('/') {
        return None;
    }
    let name = repo_part.strip_suffix(".git").unwrap_or(repo_part);
    if !is_valid_segment(owner) || !is_valid_segment(name) {
        return None;
    }
    Some((owner, name))
}

fn is_valid_segment(segment: &str) -> bool {
    !segment.is_empty()
        && segment != "."
        && segment != ".."
        && !segment
            .chars()
            .any(|c| c.is_whitespace() || matches!(c, '/' | '\\' | '?' | '#' | '@' | ':'))
}

fn normalize_host(host: &str) -> Option<String> {
    if host.is_empty()
        || host
            .chars()
            .any(|c| c.is_whitespace() || matches!(c, '/' | '\\' | '?' | '#' | '@' | ':'))
    {
        return None;
    }
    let lower = host.to_ascii_lowercase();
    if lower == "ssh.github.com" {
        Some("github.com".to_owned())
    } else {
        Some(lower)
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
