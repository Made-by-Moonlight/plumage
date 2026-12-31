use std::ffi::OsString;
use std::io;
use std::path::PathBuf;
use std::process::ExitStatus;

use plumage_client_app::Window;
use plumage_kernel::QuestionId;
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

#[derive(Debug, Default)]
pub struct Surroundings {
    pub path: Option<OsString>,
    pub applications: Vec<PathBuf>,
    pub is_a_systemd_service: bool,
    pub server: String,
    pub home: Option<PathBuf>,
}

impl Surroundings {
    fn program(&self, name: &str) -> Option<PathBuf> {
        let folders = std::env::split_paths(self.path.as_ref()?).filter(|one| one.is_absolute());
        folders
            .map(|folder| folder.join(name))
            .find(|file| file.is_file())
    }

    fn linux_app(&self) -> Option<Opener> {
        let opener = Opener {
            window: Window::App,
            program: self.program("plumage-desktop")?,
            args: vec![self.server_option()],
        };
        Some(self.outside_the_service(opener))
    }

    fn server_option(&self) -> OsString {
        format!("--server={}", self.server).into()
    }

    fn mac_app(&self) -> Option<Opener> {
        let mut bundles = self
            .applications
            .iter()
            .map(|folder| folder.join("Plumage.app"));
        let bundle = bundles.find(|bundle| bundle.is_dir())?;
        Some(Opener {
            window: Window::App,
            program: self.program("open")?,
            args: vec![bundle.into(), "--args".into(), self.server_option()],
        })
    }

    fn terminal(&self) -> Option<Opener> {
        let mut args: Vec<OsString> = vec![self.program("plumage")?.into()];
        args.extend(["--server".into(), self.server.clone().into()]);
        if let Some(home) = &self.home {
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

    pub fn browser(&self, address: &str) -> Option<Opener> {
        let program = self.program("xdg-open").or_else(|| self.program("open"))?;
        let opener = Opener {
            window: Window::App,
            program,
            args: vec![address.into()],
        };
        Some(self.outside_the_service(opener))
    }

    pub fn opener(&self) -> Option<Opener> {
        self.mac_app()
            .or_else(|| self.linux_app())
            .or_else(|| self.terminal())
    }
}

const ON_QUESTIONS: &str = "--design-questions";
const ON_QUESTION: &str = "--design-question=";

impl Opener {
    pub fn on_questions(self) -> Self {
        match self.window {
            Window::App => {
                let mut args = self.args;
                args.push(ON_QUESTIONS.into());
                Self { args, ..self }
            }
            Window::Terminal => self,
        }
    }

    pub fn on_question(self, id: &QuestionId) -> Self {
        match self.window {
            Window::App => {
                let mut args = self.args;
                args.push(format!("{ON_QUESTION}{id}").into());
                Self { args, ..self }
            }
            Window::Terminal => self,
        }
    }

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
    use plumage_kernel::QuestionId;

    use super::{OpenError, Opener, Surroundings};

    fn surroundings(folder: &Path, is_a_systemd_service: bool) -> Surroundings {
        Surroundings {
            path: Some(folder.into()),
            applications: vec![folder.join("Applications")],
            is_a_systemd_service,
            server: "http://127.0.0.1:1".to_owned(),
            home: Some("/roost".into()),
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
        assert_eq!(words(&opener.clone().on_questions(), folder), in_a_terminal);
        let opener = surroundings(folder, true).opener().unwrap();
        let outside = format!("systemd-run --user --collect --quiet -- {in_a_terminal}");
        assert_eq!(words(&opener, folder), outside);

        install("plumage-desktop");
        let opener = surroundings(folder, true).opener().unwrap();
        assert_eq!(opener.window, Window::App);
        let app = "plumage-desktop --server=http://127.0.0.1:1";
        let outside = format!("systemd-run --user --collect --quiet -- {app}");
        assert_eq!(words(&opener, folder), outside);

        let on_questions = format!("{outside} --design-questions");
        assert_eq!(words(&opener.clone().on_questions(), folder), on_questions);
        let asked: QuestionId = "token-rotation-q1".parse().unwrap();
        let on_one = format!("{outside} --design-question=token-rotation-q1");
        assert_eq!(words(&opener.on_question(&asked), folder), on_one);

        install("open");
        create_dir_all(folder.join("Applications/Plumage.app")).unwrap();
        let opener = surroundings(folder, true).opener().unwrap();
        assert_eq!(opener.window, Window::App);
        assert_eq!(
            words(&opener, folder),
            "open Applications/Plumage.app --args --server=http://127.0.0.1:1"
        );
        assert_eq!(
            words(&opener.on_questions(), folder),
            "open Applications/Plumage.app --args --server=http://127.0.0.1:1 --design-questions"
        );
    }

    #[test]
    fn opens_a_pull_request_with_the_desktops_own_opener() {
        let folder = tempfile::tempdir().unwrap();
        let folder = folder.path();
        let address = "https://forge.test/pull/7";
        assert_eq!(surroundings(folder, false).browser(address), None);
        write(folder.join("open"), "").unwrap();
        let opener = surroundings(folder, false).browser(address).unwrap();
        assert_eq!(words(&opener, folder), format!("open {address}"));
        write(folder.join("xdg-open"), "").unwrap();
        let opener = surroundings(folder, false).browser(address).unwrap();
        assert_eq!(words(&opener, folder), format!("xdg-open {address}"));
        write(folder.join("systemd-run"), "").unwrap();
        let opener = surroundings(folder, true).browser(address).unwrap();
        let outside = format!("systemd-run --user --collect --quiet -- xdg-open {address}");
        assert_eq!(words(&opener, folder), outside);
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
