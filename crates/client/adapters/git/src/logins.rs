use plumage_client_app::RemoteAddress;

use crate::programs::Programs;

const NO_LOGIN: [&str; 6] = [
    "could not read Username",
    "could not read Password",
    "unable to get password from user",
    "Authentication failed",
    "terminal prompts disabled",
    "Git credentials for ",
];

const HELPERS: [&str; 2] = ["gh", "glab"];

pub const TOKENS_OF_ANY_HOST: [&str; 7] = [
    "GH_ENTERPRISE_TOKEN",
    "GITHUB_ENTERPRISE_TOKEN",
    "GITLAB_TOKEN",
    "GITLAB_ACCESS_TOKEN",
    "OAUTH_TOKEN",
    "CI_JOB_TOKEN",
    "GLAB_ENABLE_CI_AUTOLOGIN",
];

pub const GITHUB_TOKENS: [&str; 2] = ["GH_TOKEN", "GITHUB_TOKEN"];

const GITHUB: &str = "github.com";

#[derive(Debug, Clone)]
pub struct Logins {
    pub programs: Programs,
    pub scheme: &'static str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Host {
    scheme: &'static str,
    name: String,
}

pub fn wants_a_login(errors: &str) -> bool {
    NO_LOGIN.iter().any(|sign| errors.contains(sign))
}

impl Default for Logins {
    fn default() -> Self {
        Self {
            programs: Programs::default(),
            scheme: "https",
        }
    }
}

impl Logins {
    pub fn host_of(&self, remote: &RemoteAddress) -> Option<Host> {
        let (scheme, rest) = remote.as_str().split_once("://")?;
        let (authority, _path) = rest.split_once('/')?;
        let name = authority
            .rsplit_once('@')
            .map_or(authority, |(_user, host)| host);
        let is_exact = !name.is_empty()
            && name
                .chars()
                .all(|one| one.is_ascii_alphanumeric() || ".-:[]".contains(one));
        (scheme.eq_ignore_ascii_case(self.scheme) && is_exact).then(|| Host {
            scheme: self.scheme,
            name: name.to_ascii_lowercase(),
        })
    }

    pub fn settings_for(&self, host: &Host) -> Vec<(String, String)> {
        let key = format!("credential.{}://{}.helper", host.scheme, host.name);
        let offered: Vec<(String, String)> = HELPERS
            .iter()
            .filter_map(|name| self.programs.find(name))
            .map(|program| {
                let run = program.outside_any_repo("2>/dev/null auth git-credential");
                (key.clone(), format!("!{run}"))
            })
            .collect();
        if offered.is_empty() {
            return offered;
        }
        let only_these = ("credential.helper".to_owned(), String::new());
        std::iter::once(only_these).chain(offered).collect()
    }

    pub fn advice(&self, host: &Host, remote: &RemoteAddress) -> String {
        let name = &host.name;
        let ways: Vec<String> = host
            .kept_by()
            .iter()
            .map(|program| {
                let run = format!("`{program} auth login --hostname {name}`");
                if self.programs.find(program).is_some() {
                    run
                } else {
                    format!(
                        "{run} (install {program} first, or name its folder with `plumage \
                         toolchain --path DIR`)"
                    )
                }
            })
            .collect();
        let ssh = host
            .ssh_address(remote)
            .map_or_else(String::new, |address| {
                format!("; its SSH address {address} may work too, set it with `plumage repo add`")
            });
        format!(
            "{name} did not accept a login from this machine; run {}{ssh}",
            ways.join(" or ")
        )
    }
}

impl Host {
    pub fn is_github(&self) -> bool {
        self.name == GITHUB
    }

    fn kept_by(&self) -> &'static [&'static str] {
        let named = |part: &str| self.name.split(['.', '-', ':']).any(|one| one == part);
        if named("github") || named("ghe") {
            &["gh"]
        } else if named("gitlab") {
            &["glab"]
        } else {
            &["glab", "gh"]
        }
    }

    fn ssh_address(&self, remote: &RemoteAddress) -> Option<String> {
        let (_scheme, rest) = remote.as_str().split_once("://")?;
        let (_authority, path) = rest.split_once('/')?;
        let path = path.trim_end_matches('/').trim_end_matches(".git");
        let name = &self.name;
        (!name.contains(':') && !path.is_empty()).then(|| format!("git@{name}:{path}.git"))
    }
}

#[cfg(test)]
mod tests {
    use plumage_client_app::RemoteAddress;

    use super::Logins;

    fn host(address: &str) -> Option<String> {
        let found = Logins::default().host_of(&RemoteAddress::new(address));
        found.map(|host| host.name)
    }

    #[test]
    fn only_an_https_remote_names_a_host_that_gets_a_login_and_never_a_pattern() {
        assert_eq!(
            host("https://kit@Git.Example.org:8443/a/b.git").as_deref(),
            Some("git.example.org:8443")
        );
        for address in [
            "http://git.example.org/a/b.git",
            "ssh://git@git.example.org/a/b.git",
            "git@git.example.org:a/b.git",
            "/srv/git/b.git",
            "https://*.example.org/a/b.git",
            "https:///a/b.git",
        ] {
            assert_eq!(host(address), None, "{address}");
        }
    }

    #[test]
    fn a_refused_login_says_which_host_and_what_to_run() {
        let logins = Logins::default();
        let advice = |address: &str| {
            let remote = RemoteAddress::new(address);
            logins.advice(&logins.host_of(&remote).unwrap(), &remote)
        };
        let lab = advice("https://gitlab.example.org/a/b.git");
        assert!(
            lab.starts_with("gitlab.example.org did not accept"),
            "{lab}"
        );
        assert!(
            lab.contains("`glab auth login --hostname gitlab.example.org`"),
            "{lab}"
        );
        assert!(lab.contains("git@gitlab.example.org:a/b.git"), "{lab}");
        assert!(!lab.contains("`gh auth"), "{lab}");
        let hub = advice("https://github.com/a/b");
        assert!(
            hub.contains("`gh auth login --hostname github.com`"),
            "{hub}"
        );
        assert!(!hub.contains("glab"), "{hub}");
        let either = advice("https://git.example.org:8443/a/b.git");
        for program in ["gh", "glab"] {
            let run = format!("`{program} auth login --hostname git.example.org:8443`");
            assert!(either.contains(&run), "{either}");
        }
        assert!(!either.contains("SSH"), "{either}");
    }
}
