use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};
use std::process::ExitStatus;

use plumage_client_app::Window;
use tokio::process::Command;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Opener {
    pub window: Window,
    program: PathBuf,
    args: Vec<OsString>,
}

#[derive(Debug, thiserror::Error)]
pub enum OpenError {
    #[error("{program} could not be started: {source}")]
    NotStarted { program: String, source: io::Error },
    #[error("{program} ended with {status}")]
    Failed { program: String, status: ExitStatus },
}

pub struct Surroundings<'a> {
    pub path: Option<OsString>,
    pub applications: Vec<PathBuf>,
    pub is_a_systemd_service: bool,
    pub server: &'a str,
    pub home: Option<&'a Path>,
}

impl Surroundings<'_> {
    fn program(&self, name: &str) -> Option<PathBuf> {
        let folders = std::env::split_paths(self.path.as_ref()?).filter(|one| one.is_absolute());
        folders
            .map(|folder| folder.join(name))
            .find(|file| file.is_file())
    }

    fn app(&self) -> Option<Opener> {
        let mut bundles = self
            .applications
            .iter()
            .map(|folder| folder.join("Plumage.app"));
        let bundle = bundles.find(|bundle| bundle.is_dir())?;
        Some(Opener {
            window: Window::App,
            program: self.program("open")?,
            args: vec![bundle.into()],
        })
    }

    fn terminal(&self) -> Option<Opener> {
        let mut args: Vec<OsString> = vec![self.program("plumage")?.into()];
        args.extend(["--server".into(), self.server.into()]);
        if let Some(home) = self.home {
            args.extend(["--home".into(), home.into()]);
        }
        let opener = Opener {
            window: Window::Terminal,
            program: self.program("xdg-terminal-exec")?,
            args,
        };
        Some(self.outside_the_service(opener))
    }

    fn outside_the_service(&self, opener: Opener) -> Opener {
        let launcher = self
            .is_a_systemd_service
            .then(|| self.program("systemd-run"))
            .flatten();
        let Some(launcher) = launcher else {
            return opener;
        };
        let mut args: Vec<OsString> = ["--user", "--collect", "--quiet", "--"]
            .map(OsString::from)
            .into();
        args.push(opener.program.into());
        args.extend(opener.args);
        Opener {
            window: opener.window,
            program: launcher,
            args,
        }
    }

    pub fn opener(&self) -> Option<Opener> {
        self.app().or_else(|| self.terminal())
    }
}

impl Opener {
    pub async fn open(&self) -> Result<(), OpenError> {
        let program = || self.program.display().to_string();
        let status = Command::new(&self.program)
            .args(&self.args)
            .status()
            .await
            .map_err(|source| OpenError::NotStarted {
                program: program(),
                source,
            })?;
        if status.success() {
            Ok(())
        } else {
            Err(OpenError::Failed {
                program: program(),
                status,
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs::{create_dir_all, write};
    use std::path::Path;

    use plumage_client_app::Window;

    use super::{OpenError, Opener, Surroundings};

    fn surroundings(folder: &Path, is_a_systemd_service: bool) -> Surroundings<'_> {
        Surroundings {
            path: Some(folder.into()),
            applications: vec![folder.join("Applications")],
            is_a_systemd_service,
            server: "http://127.0.0.1:1",
            home: Some(Path::new("/roost")),
        }
    }

    fn words(opener: &Opener, folder: &Path) -> String {
        let program = opener.program.strip_prefix(folder).unwrap();
        let args = opener.args.iter().map(|arg| arg.to_str().unwrap());
        let words: Vec<&str> = [program.to_str().unwrap()]
            .into_iter()
            .chain(args)
            .collect();
        words
            .join(" ")
            .replace(&format!("{}/", folder.display()), "")
    }

    #[test]
    fn opens_the_app_or_else_a_terminal_or_else_nothing() {
        let folder = tempfile::tempdir().unwrap();
        let folder = folder.path();
        let install = |name: &str| write(folder.join(name), "").unwrap();
        install("plumage");
        assert_eq!(surroundings(folder, false).opener(), None);
        install("xdg-terminal-exec");
        let opener = surroundings(folder, true).opener().unwrap();
        assert_eq!(opener.window, Window::Terminal);
        let in_a_terminal = "xdg-terminal-exec plumage --server http://127.0.0.1:1 --home /roost";
        assert_eq!(words(&opener, folder), in_a_terminal);

        install("systemd-run");
        let opener = surroundings(folder, false).opener().unwrap();
        assert_eq!(words(&opener, folder), in_a_terminal);
        let opener = surroundings(folder, true).opener().unwrap();
        let outside = format!("systemd-run --user --collect --quiet -- {in_a_terminal}");
        assert_eq!(words(&opener, folder), outside);

        install("open");
        create_dir_all(folder.join("Applications/Plumage.app")).unwrap();
        let opener = surroundings(folder, true).opener().unwrap();
        assert_eq!(opener.window, Window::App);
        assert_eq!(words(&opener, folder), "open Applications/Plumage.app");
    }

    #[tokio::test]
    async fn says_why_nothing_opened() {
        let opener = |program: &str, args: &[&str]| Opener {
            window: Window::App,
            program: program.into(),
            args: args.iter().map(Into::into).collect(),
        };
        assert!(opener("/bin/sh", &["-c", "exit 0"]).open().await.is_ok());
        let failed = opener("/bin/sh", &["-c", "exit 3"]).open().await;
        assert!(matches!(failed, Err(OpenError::Failed { .. })));
        let missing = opener("/nowhere/open", &[]).open().await;
        assert!(matches!(missing, Err(OpenError::NotStarted { .. })));
    }
}
