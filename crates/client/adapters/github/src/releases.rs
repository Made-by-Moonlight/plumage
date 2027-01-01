use plumage_client_app::{NewestRelease, NewestReleaseError, Releases, full_reason};
use plumage_kernel::UnixMillis;
use serde::Deserialize;

use crate::gh::{GhCli, GhFailure};
use crate::remote::GITHUB;

const LATEST: &str = "repos/plumage-dev/plumage/releases/latest";

#[derive(Debug, Clone)]
pub struct GithubReleases {
    gh: GhCli,
}

impl Default for GithubReleases {
    fn default() -> Self {
        Self { gh: GhCli::new() }
    }
}

#[derive(Debug, Deserialize)]
struct Latest {
    tag_name: String,
    published_at: String,
}

fn describe(failure: &GhFailure) -> String {
    match failure {
        GhFailure::Unreachable(why) | GhFailure::RateLimited(why) => why.clone(),
        GhFailure::Api { message, .. } => message.clone(),
        GhFailure::Fault(fault) => full_reason(fault),
    }
}

fn refused(error: impl std::fmt::Display) -> NewestReleaseError {
    NewestReleaseError::Unavailable(format!("its answer is not a release: {error}"))
}

fn read(body: &[u8]) -> Result<NewestRelease, NewestReleaseError> {
    let latest: Latest = serde_json::from_slice(body).map_err(refused)?;
    let at: jiff::Timestamp = latest.published_at.parse().map_err(refused)?;
    let version = latest
        .tag_name
        .strip_prefix('v')
        .unwrap_or(&latest.tag_name);
    Ok(NewestRelease {
        version: version.to_owned(),
        at: UnixMillis::new(at.as_millisecond()),
    })
}

impl Releases for GithubReleases {
    async fn newest(&self) -> Result<Option<NewestRelease>, NewestReleaseError> {
        match self
            .gh
            .api(GITHUB, LATEST, std::iter::empty::<&str>())
            .await
        {
            Ok(body) => read(&body).map(Some),
            Err(GhFailure::Api { status: 404, .. }) => Ok(None),
            Err(failure) => Err(NewestReleaseError::Unavailable(describe(&failure))),
        }
    }
}

#[cfg(test)]
mod tests {
    use plumage_client_app::{NewestRelease, NewestReleaseError};
    use plumage_kernel::UnixMillis;

    use super::read;

    #[test]
    fn reads_the_newest_release_and_when_it_was_published() {
        let said = br#"{"tag_name":"v0.9.0","published_at":"2026-12-29T20:45:23Z","name":"0.9.0"}"#;
        assert_eq!(
            read(said).unwrap(),
            NewestRelease {
                version: "0.9.0".to_owned(),
                at: UnixMillis::new(1_798_577_123_000),
            }
        );
        let refused = read(b"<html>").unwrap_err();
        assert!(matches!(refused, NewestReleaseError::Unavailable(_)));
    }
}
