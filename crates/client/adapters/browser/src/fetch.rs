use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use tokio::process::Command;

use crate::find::{Browser, FETCHED, fetched};

const VERSIONS: &str = "https://googlechromelabs.github.io/chrome-for-testing/last-known-good-versions-with-downloads.json";
const WAIT: Duration = Duration::from_mins(10);

#[derive(Debug, thiserror::Error)]
pub enum FetchError {
    #[error("there is no browser to fetch for {os} on {arch}")]
    Unsupported {
        os: &'static str,
        arch: &'static str,
    },
    #[error("{what} could not be downloaded: {why}")]
    Download { what: String, why: String },
    #[error("the list of browsers is not in the shape this expects: {0}")]
    List(String),
    #[error("the download could not be unpacked: {0}")]
    Unpack(String),
}

pub(crate) fn platform(os: &'static str, arch: &'static str) -> Result<&'static str, FetchError> {
    match (os, arch) {
        ("linux", "x86_64") => Ok("linux64"),
        ("macos", "aarch64") => Ok("mac-arm64"),
        ("macos", "x86_64") => Ok("mac-x64"),
        _ => Err(FetchError::Unsupported { os, arch }),
    }
}

pub(crate) fn download_url(list: &str, platform: &str) -> Result<String, FetchError> {
    let parsed: serde_json::Value =
        serde_json::from_str(list).map_err(|error| FetchError::List(error.to_string()))?;
    parsed
        .pointer("/channels/Stable/downloads/chrome")
        .and_then(serde_json::Value::as_array)
        .into_iter()
        .flatten()
        .find(|download| {
            download.get("platform").and_then(serde_json::Value::as_str) == Some(platform)
        })
        .and_then(|download| download.get("url"))
        .and_then(serde_json::Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| FetchError::List(format!("no stable download for {platform}")))
}

async fn download(url: &str, to: &Path, path: Option<&OsStr>) -> Result<(), FetchError> {
    let what = url.to_owned();
    let failed = |why: String| FetchError::Download {
        what: what.clone(),
        why,
    };
    let mut curl = Command::new("curl");
    if let Some(path) = path {
        curl.env("PATH", path);
    }
    let run = curl
        .args([
            "--fail",
            "--silent",
            "--show-error",
            "--location",
            "--output",
        ])
        .arg(to)
        .arg(url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .output();
    let output = tokio::time::timeout(WAIT, run)
        .await
        .map_err(|_elapsed| failed("it took too long".to_owned()))?
        .map_err(|error| failed(format!("curl could not run: {error}")))?;
    if output.status.success() {
        Ok(())
    } else {
        Err(failed(
            String::from_utf8_lossy(&output.stderr).trim().to_owned(),
        ))
    }
}

fn unpack(archive: &Path, into: &Path) -> Result<(), FetchError> {
    let unpacking = |error: &dyn std::fmt::Display| FetchError::Unpack(error.to_string());
    let file = std::fs::File::open(archive).map_err(|error| unpacking(&error))?;
    let mut zip = zip::ZipArchive::new(file).map_err(|error| unpacking(&error))?;
    for at in 0..zip.len() {
        let mut entry = zip.by_index(at).map_err(|error| unpacking(&error))?;
        let Some(inside) = entry.enclosed_name() else {
            continue;
        };
        let target = into.join(inside);
        if entry.is_dir() {
            std::fs::create_dir_all(&target).map_err(|error| unpacking(&error))?;
            continue;
        }
        if let Some(folder) = target.parent() {
            std::fs::create_dir_all(folder).map_err(|error| unpacking(&error))?;
        }
        if entry.is_symlink() {
            let mut link = String::new();
            std::io::Read::read_to_string(&mut entry, &mut link)
                .map_err(|error| unpacking(&error))?;
            std::os::unix::fs::symlink(link, &target).map_err(|error| unpacking(&error))?;
            continue;
        }
        let mode = entry.unix_mode();
        let mut out = std::fs::File::create(&target).map_err(|error| unpacking(&error))?;
        std::io::copy(&mut entry, &mut out).map_err(|error| unpacking(&error))?;
        if let Some(mode) = mode {
            use std::os::unix::fs::PermissionsExt as _;
            std::fs::set_permissions(&target, std::fs::Permissions::from_mode(mode))
                .map_err(|error| unpacking(&error))?;
        }
    }
    Ok(())
}

pub(crate) async fn fetch(cache: &Path, path: Option<&OsStr>) -> Result<Browser, FetchError> {
    if let Some(have) = fetched(cache) {
        return Ok(have);
    }
    let platform = platform(std::env::consts::OS, std::env::consts::ARCH)?;
    let folder: PathBuf = cache.join(FETCHED);
    tokio::fs::create_dir_all(&folder)
        .await
        .map_err(|error| FetchError::Unpack(error.to_string()))?;
    let work =
        tempfile::tempdir_in(&folder).map_err(|error| FetchError::Unpack(error.to_string()))?;
    let list = work.path().join("versions.json");
    download(VERSIONS, &list, path).await?;
    let text = tokio::fs::read_to_string(&list)
        .await
        .map_err(|error| FetchError::List(error.to_string()))?;
    let url = download_url(&text, platform)?;
    let archive = work.path().join("browser.zip");
    download(&url, &archive, path).await?;
    let unpacked = work.path().join("unpacked");
    let into = unpacked.clone();
    tokio::task::spawn_blocking(move || unpack(&archive, &into))
        .await
        .map_err(|error| FetchError::Unpack(error.to_string()))??;
    let mut roots = tokio::fs::read_dir(&unpacked)
        .await
        .map_err(|error| FetchError::Unpack(error.to_string()))?;
    while let Some(root) = roots
        .next_entry()
        .await
        .map_err(|error| FetchError::Unpack(error.to_string()))?
    {
        let name = root.file_name();
        tokio::fs::rename(root.path(), folder.join(name))
            .await
            .map_err(|error| FetchError::Unpack(error.to_string()))?;
    }
    fetched(cache).ok_or_else(|| FetchError::Unpack("it holds no browser".to_owned()))
}

#[cfg(test)]
mod tests {
    use std::io::Write as _;

    use super::*;

    const LIST: &str = r#"{"channels":{"Stable":{"downloads":{"chrome":[
        {"platform":"linux64","url":"https://x/linux.zip"},
        {"platform":"mac-arm64","url":"https://x/mac.zip"}]}}}}"#;

    #[test]
    fn picks_the_stable_download_for_the_platform() {
        assert_eq!(
            download_url(LIST, "mac-arm64").unwrap(),
            "https://x/mac.zip"
        );
        assert_eq!(
            download_url(LIST, "linux64").unwrap(),
            "https://x/linux.zip"
        );
    }

    #[test]
    fn says_when_the_list_has_no_download_for_the_platform() {
        assert!(matches!(
            download_url(LIST, "win64"),
            Err(FetchError::List(_))
        ));
        assert!(matches!(
            download_url("not json", "linux64"),
            Err(FetchError::List(_))
        ));
    }

    #[test]
    fn knows_the_platforms_it_can_fetch_for() {
        assert_eq!(platform("linux", "x86_64").unwrap(), "linux64");
        assert_eq!(platform("macos", "aarch64").unwrap(), "mac-arm64");
        assert_eq!(platform("macos", "x86_64").unwrap(), "mac-x64");
        assert!(matches!(
            platform("linux", "aarch64"),
            Err(FetchError::Unsupported { .. })
        ));
    }

    #[test]
    fn unpacks_a_download_with_its_programs_runnable() {
        use std::os::unix::fs::PermissionsExt as _;
        let home = tempfile::tempdir().unwrap();
        let archive = home.path().join("a.zip");
        let mut zip = zip::ZipWriter::new(std::fs::File::create(&archive).unwrap());
        let options = zip::write::SimpleFileOptions::default().unix_permissions(0o755);
        zip.start_file("chrome-linux64/chrome", options).unwrap();
        zip.write_all(b"#!/bin/sh\n").unwrap();
        zip.finish().unwrap();
        let into = home.path().join("out");
        unpack(&archive, &into).unwrap();
        let mode = into
            .join("chrome-linux64/chrome")
            .metadata()
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o111, 0o111);
    }

    #[test]
    fn unpacks_links_as_links() {
        let home = tempfile::tempdir().unwrap();
        let archive = home.path().join("a.zip");
        let mut zip = zip::ZipWriter::new(std::fs::File::create(&archive).unwrap());
        let options = zip::write::SimpleFileOptions::default().unix_permissions(0o755);
        zip.start_file("app/Versions/A/lib", options).unwrap();
        zip.write_all(b"x").unwrap();
        zip.add_symlink("app/Versions/Current", "A", options)
            .unwrap();
        zip.finish().unwrap();
        let into = home.path().join("out");
        unpack(&archive, &into).unwrap();
        let link = into.join("app/Versions/Current");
        assert!(link.symlink_metadata().unwrap().is_symlink());
        assert_eq!(std::fs::read_link(&link).unwrap(), Path::new("A"));
        assert_eq!(std::fs::read(link.join("lib")).unwrap(), b"x");
    }
}
