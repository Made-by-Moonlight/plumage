use std::ffi::OsStr;
use std::path::{Path, PathBuf};

const ON_PATH: [&str; 7] = [
    "chromium",
    "chromium-browser",
    "google-chrome",
    "google-chrome-stable",
    "chrome",
    "microsoft-edge",
    "brave-browser",
];

const IN_APPLICATIONS: [&str; 4] = [
    "Google Chrome.app/Contents/MacOS/Google Chrome",
    "Chromium.app/Contents/MacOS/Chromium",
    "Microsoft Edge.app/Contents/MacOS/Microsoft Edge",
    "Brave Browser.app/Contents/MacOS/Brave Browser",
];

pub(crate) const FETCHED: &str = "chrome-for-testing";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Browser {
    pub name: String,
    pub program: PathBuf,
}

impl Browser {
    pub(crate) fn at(program: PathBuf) -> Self {
        let name = program
            .file_stem()
            .and_then(OsStr::to_str)
            .unwrap_or("the browser")
            .to_owned();
        Self { name, program }
    }
}

fn runnable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt as _;
    path.metadata()
        .is_ok_and(|found| found.is_file() && found.permissions().mode() & 0o111 != 0)
}

pub(crate) fn installed(path: Option<&OsStr>, applications: &[PathBuf]) -> Option<Browser> {
    let folders: Vec<PathBuf> = path
        .map(std::env::split_paths)
        .into_iter()
        .flatten()
        .collect();
    let on_path = folders
        .iter()
        .flat_map(|folder| ON_PATH.iter().map(move |name| folder.join(name)));
    let in_applications = applications
        .iter()
        .flat_map(|folder| IN_APPLICATIONS.iter().map(move |name| folder.join(name)));
    on_path
        .chain(in_applications)
        .find(|candidate| runnable(candidate))
        .map(Browser::at)
}

pub(crate) fn fetched(cache: &Path) -> Option<Browser> {
    let folder = cache.join(FETCHED);
    let Ok(entries) = std::fs::read_dir(folder) else {
        return None;
    };
    entries
        .flatten()
        .flat_map(|entry| {
            let root = entry.path();
            [
                root.join("chrome"),
                root.join("Google Chrome for Testing.app/Contents/MacOS/Google Chrome for Testing"),
            ]
        })
        .find(|candidate| runnable(candidate))
        .map(Browser::at)
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt as _;

    use super::*;

    fn program(path: &Path) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    #[test]
    fn finds_a_browser_on_the_search_path() {
        let home = tempfile::tempdir().unwrap();
        program(&home.path().join("bin/chromium"));
        let path =
            std::env::join_paths([home.path().join("empty"), home.path().join("bin")]).unwrap();
        let found = installed(Some(&path), &[]).unwrap();
        assert_eq!(found.name, "chromium");
        assert_eq!(found.program, home.path().join("bin/chromium"));
    }

    #[test]
    fn finds_a_browser_in_an_applications_folder() {
        let home = tempfile::tempdir().unwrap();
        program(
            &home
                .path()
                .join("Applications/Google Chrome.app/Contents/MacOS/Google Chrome"),
        );
        let found = installed(None, &[home.path().join("Applications")]).unwrap();
        assert_eq!(found.name, "Google Chrome");
    }

    #[test]
    fn ignores_what_cannot_be_run() {
        let home = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(home.path().join("bin")).unwrap();
        std::fs::write(home.path().join("bin/chromium"), "not a program").unwrap();
        let path = home.path().join("bin");
        assert_eq!(installed(Some(path.as_os_str()), &[]), None);
    }

    #[test]
    fn finds_a_browser_an_earlier_run_fetched() {
        let home = tempfile::tempdir().unwrap();
        assert_eq!(fetched(home.path()), None);
        program(&home.path().join(FETCHED).join("chrome-linux64/chrome"));
        let found = fetched(home.path()).unwrap();
        assert_eq!(found.name, "chrome");
    }
}
