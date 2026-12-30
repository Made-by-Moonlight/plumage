const TOKENS_OF_ANY_HOST: [&str; 7] = [
    "GH_ENTERPRISE_TOKEN",
    "GITHUB_ENTERPRISE_TOKEN",
    "GITLAB_TOKEN",
    "GITLAB_ACCESS_TOKEN",
    "OAUTH_TOKEN",
    "CI_JOB_TOKEN",
    "GLAB_ENABLE_CI_AUTOLOGIN",
];

const GITHUB_TOKENS: [&str; 2] = ["GH_TOKEN", "GITHUB_TOKEN"];

const GITHUB: &str = "github.com";

/// Names of environment variables holding a token that must not reach `host`.
///
/// Only `GH_TOKEN` and `GITHUB_TOKEN` are known to belong to a host, github.com. Every
/// other token variable is withheld from every host, because nothing says which host it
/// is for. Logins `gh`, `glab` and git keep for themselves are not affected.
pub fn tokens_withheld_from(host: &str) -> impl Iterator<Item = &'static str> {
    let github_tokens: &[&str] = if host.eq_ignore_ascii_case(GITHUB) {
        &[]
    } else {
        &GITHUB_TOKENS
    };
    TOKENS_OF_ANY_HOST
        .into_iter()
        .chain(github_tokens.iter().copied())
}

#[cfg(test)]
mod tests {
    use super::tokens_withheld_from;

    #[test]
    fn github_com_keeps_only_the_github_tokens() {
        let withheld: Vec<_> = tokens_withheld_from("github.com").collect();
        assert!(!withheld.contains(&"GH_TOKEN"));
        assert!(!withheld.contains(&"GITHUB_TOKEN"));
        assert!(withheld.contains(&"GITLAB_TOKEN"));
        assert!(withheld.contains(&"GH_ENTERPRISE_TOKEN"));
    }

    #[test]
    fn any_other_host_gets_no_token() {
        for host in ["gitlab.com", "git.example.com", "github.com.evil.test"] {
            let withheld: Vec<_> = tokens_withheld_from(host).collect();
            assert!(withheld.contains(&"GH_TOKEN"), "{host}");
            assert!(withheld.contains(&"GITHUB_TOKEN"), "{host}");
            assert!(withheld.contains(&"GITLAB_TOKEN"), "{host}");
        }
    }
}
