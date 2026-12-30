#[cfg(test)]
mod tokens {
    use std::fs::{Permissions, read_to_string, set_permissions, write};
    use std::os::unix::fs::PermissionsExt;
    use std::path::PathBuf;
    use std::process::Command;

    use plumage_client_gitlab::GitlabForge;

    const CHILD_FOLDER: &str = "PLUMAGE_TEST_TOKENS_FOLDER";
    const CHILD_HOST: &str = "PLUMAGE_TEST_TOKENS_HOST";
    const STAND_IN: &str = "#!/bin/sh\nfor name in NAMES; do\n  eval \"value=\\${$name-unset}\"\n  echo \"$name=$value\" >> 'LOG'\ndone\nexit 1\n";
    const TOKENS: [&str; 4] = [
        "GH_TOKEN",
        "GITHUB_TOKEN",
        "GITLAB_TOKEN",
        "GH_ENTERPRISE_TOKEN",
    ];

    #[tokio::test]
    async fn child_asks_about_a_host() {
        let Ok(folder) = std::env::var(CHILD_FOLDER) else {
            return;
        };
        let folder = PathBuf::from(folder);
        let host = std::env::var(CHILD_HOST).unwrap();
        let script = folder.join("glab");
        let body = STAND_IN
            .replace("NAMES", &TOKENS.join(" "))
            .replace("LOG", &folder.join("seen").display().to_string());
        write(&script, body).unwrap();
        set_permissions(&script, Permissions::from_mode(0o755)).unwrap();
        GitlabForge::with_program(&script).login_to(&host).await;
    }

    fn seen_when_asked_about(host: &str) -> String {
        let folder = tempfile::tempdir().unwrap();
        let output = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "tokens::child_asks_about_a_host"])
            .env(CHILD_FOLDER, folder.path())
            .env(CHILD_HOST, host)
            .env("GH_TOKEN", "github-secret")
            .env("GITHUB_TOKEN", "github-secret")
            .env("GITLAB_TOKEN", "gitlab-secret")
            .env("GH_ENTERPRISE_TOKEN", "enterprise-secret")
            .output()
            .unwrap();
        assert!(output.status.success());
        read_to_string(folder.path().join("seen")).unwrap()
    }

    #[tokio::test]
    async fn an_unknown_host_is_given_no_token() {
        let seen = seen_when_asked_about("git.example.com");
        assert!(!seen.contains("secret"), "{seen}");
        assert!(seen.contains("GH_TOKEN=unset"), "{seen}");
    }

    #[tokio::test]
    async fn github_com_is_given_only_the_github_token() {
        let seen = seen_when_asked_about("github.com");
        assert!(seen.contains("GH_TOKEN=github-secret"), "{seen}");
        assert!(seen.contains("GITHUB_TOKEN=github-secret"), "{seen}");
        assert!(seen.contains("GITLAB_TOKEN=unset"), "{seen}");
        assert!(seen.contains("GH_ENTERPRISE_TOKEN=unset"), "{seen}");
    }
}
