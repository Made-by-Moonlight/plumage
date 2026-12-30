use std::fmt::Write as _;

use plumage_client_app::RemoteAddress;

use crate::fault::GitlabFault;

pub const GITLAB: &str = "gitlab.com";
pub const SSH_HOST: &str = "altssh.gitlab.com";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Project {
    pub host: String,
    pub path: String,
}

impl Project {
    pub fn parse(remote: &RemoteAddress) -> Result<Self, GitlabFault> {
        let (host, path) = remote
            .host_and_path()
            .filter(|(_, path)| path.contains('/'))
            .ok_or_else(|| GitlabFault::BadRemote {
                remote: remote.shown(),
            })?;
        Ok(Self {
            host: if host == SSH_HOST {
                GITLAB.to_owned()
            } else {
                host
            },
            path: path.to_owned(),
        })
    }

    pub fn api(&self) -> String {
        format!("projects/{}", encoded(&self.path))
    }
}

pub fn encoded(segment: &str) -> String {
    segment.bytes().fold(String::new(), |mut done, byte| {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            done.push(char::from(byte));
        } else if write!(done, "%{byte:02X}").is_err() {
            done.push('%');
        }
        done
    })
}

#[cfg(test)]
mod tests {
    use plumage_client_app::RemoteAddress;

    use super::Project;

    #[test]
    fn reads_nested_groups_and_self_hosted_remotes() {
        for (raw, host, api) in [
            (
                "https://gitlab.com/acme/widgets.git",
                "gitlab.com",
                "projects/acme%2Fwidgets",
            ),
            (
                "git@gitlab.example.com:acme/tools/widgets.git",
                "gitlab.example.com",
                "projects/acme%2Ftools%2Fwidgets",
            ),
            (
                "ssh://git@altssh.gitlab.com:443/acme/widgets.git",
                "gitlab.com",
                "projects/acme%2Fwidgets",
            ),
        ] {
            let project = Project::parse(&RemoteAddress::new(raw)).unwrap();
            assert_eq!(project.host, host, "{raw}");
            assert_eq!(project.api(), api, "{raw}");
        }
    }

    #[test]
    fn refuses_remotes_that_name_no_project_without_leaking_passwords() {
        for raw in [
            "/srv/git/repo.git",
            "https://user:s3cret@gitlab.com/only-one",
        ] {
            let error = Project::parse(&RemoteAddress::new(raw)).unwrap_err();
            assert!(!error.to_string().contains("s3cret"), "{error}");
        }
    }
}
