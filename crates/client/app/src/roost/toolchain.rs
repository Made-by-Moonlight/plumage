use std::ffi::{OsStr, OsString};
use std::os::unix::ffi::OsStrExt as _;
use std::path::{Path, PathBuf};

const OWN_VARIABLES: &str = "PLUMAGE_";
const PATH: &str = "PATH";

/// What this machine's roost adds to the environment of every session and every check it runs, so
/// that they find the tools a person's shell finds. Tools are installed per machine, so this
/// belongs to the roost, not to a repo.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Toolchain {
    folders: Vec<PathBuf>,
    variables: Vec<ToolchainVariable>,
}

/// An environment variable set for every session and check, such as one that tells a tool
/// manager which folders' settings it may trust.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolchainVariable {
    pub name: String,
    pub value: String,
}

/// A toolchain cannot be used as it is.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ToolchainError {
    #[error("{} is not an absolute path; name the folder from /", .0.display())]
    NotAbsolute(PathBuf),
    #[error("{} has a `:` in it, which `PATH` cannot hold; link the folder from another path", .0.display())]
    HasColon(PathBuf),
    #[error(
        "{0:?} is not a variable the roost can set; write NAME=VALUE, with a name that is not \
         PATH, does not start with PLUMAGE_, and has only letters, digits and `_`"
    )]
    BadVariable(String),
}

impl ToolchainVariable {
    /// Reads `NAME=VALUE`.
    pub fn parse(text: &str) -> Result<Self, ToolchainError> {
        let bad = || ToolchainError::BadVariable(text.to_owned());
        let (name, value) = text.split_once('=').ok_or_else(bad)?;
        let fits = !name.is_empty()
            && !name.starts_with(|first: char| first.is_ascii_digit())
            && name
                .chars()
                .all(|one| one.is_ascii_alphanumeric() || one == '_')
            && name != PATH
            && !name.starts_with(OWN_VARIABLES)
            && !value.contains('\0');
        if !fits {
            return Err(bad());
        }
        Ok(Self {
            name: name.to_owned(),
            value: value.to_owned(),
        })
    }
}

impl Toolchain {
    /// The folders in the order they are searched. A folder named twice is kept once.
    pub fn new(folders: impl IntoIterator<Item = PathBuf>) -> Result<Self, ToolchainError> {
        let mut kept: Vec<PathBuf> = Vec::new();
        for folder in folders {
            if !folder.is_absolute() {
                return Err(ToolchainError::NotAbsolute(folder));
            }
            if folder.as_os_str().as_bytes().contains(&b':') {
                return Err(ToolchainError::HasColon(folder));
            }
            if !kept.contains(&folder) {
                kept.push(folder);
            }
        }
        Ok(Self {
            folders: kept,
            variables: Vec::new(),
        })
    }

    /// Sets these variables too. The last one of the same name holds.
    #[must_use]
    pub fn with_variables(
        mut self,
        variables: impl IntoIterator<Item = ToolchainVariable>,
    ) -> Self {
        for variable in variables {
            self.variables.retain(|known| known.name != variable.name);
            self.variables.push(variable);
        }
        self
    }

    pub fn folders(&self) -> &[PathBuf] {
        &self.folders
    }

    pub fn variables(&self) -> &[ToolchainVariable] {
        &self.variables
    }

    pub fn is_empty(&self) -> bool {
        self.folders.is_empty() && self.variables.is_empty()
    }

    /// The `PATH` a session or check gets, given the one the roost runs with.
    pub fn path_before(&self, inherited: &OsStr) -> OsString {
        let mut parts: Vec<&OsStr> = self.folders.iter().map(|one| one.as_os_str()).collect();
        if !inherited.is_empty() {
            parts.push(inherited);
        }
        let mut path = OsString::new();
        for (number, part) in parts.into_iter().enumerate() {
            if number > 0 {
                path.push(":");
            }
            path.push(part);
        }
        path
    }

    /// For a person, in one line.
    pub fn words(&self) -> String {
        if self.is_empty() {
            return "sessions and checks use the roost's own PATH".to_owned();
        }
        let mut said = Vec::new();
        if !self.folders.is_empty() {
            let folders: Vec<String> = self.folders.iter().map(|one| shown(one)).collect();
            said.push(format!("look in {} first", folders.join(", ")));
        }
        if !self.variables.is_empty() {
            let variables: Vec<String> = self
                .variables
                .iter()
                .map(|one| format!("{}={}", one.name, one.value))
                .collect();
            said.push(format!("get {}", variables.join(", ")));
        }
        format!("sessions and checks {}", said.join(" and "))
    }
}

fn shown(folder: &Path) -> String {
    folder.display().to_string()
}

/// Where a tool manager keeps the small programs that run the version a project pins. Plain
/// data, so that knowing another one means adding a line, not a branch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShimFolder {
    pub tool: &'static str,
    /// The variable that names the tool's data folder, when a person moved it.
    pub data_variable: &'static str,
    /// The data folder under `XDG_DATA_HOME`, for a tool that follows it.
    pub under_xdg_data: Option<&'static str>,
    /// The data folder under `HOME` otherwise.
    pub under_home: &'static str,
    /// The shims within the data folder.
    pub shims: &'static str,
    /// The variable that names folders whose settings files the tool may trust without asking.
    /// Each check runs in a new folder, which nobody could have trusted.
    pub trust_variable: Option<&'static str>,
}

/// The tool managers whose shims folder is offered when no toolchain is set.
pub const SHIM_FOLDERS: &[ShimFolder] = &[
    ShimFolder {
        tool: "mise",
        data_variable: "MISE_DATA_DIR",
        under_xdg_data: Some("mise"),
        under_home: ".local/share/mise",
        shims: "shims",
        trust_variable: Some("MISE_TRUSTED_CONFIG_PATHS"),
    },
    ShimFolder {
        tool: "asdf",
        data_variable: "ASDF_DATA_DIR",
        under_xdg_data: None,
        under_home: ".asdf",
        shims: "shims",
        trust_variable: None,
    },
];

/// A toolchain to offer a person, who decides whether to use it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OfferedFolder {
    pub tool: &'static str,
    pub folder: PathBuf,
    /// What the tool must be told so that it reads the settings in plumes' folders.
    pub trust: Option<ToolchainVariable>,
}

impl OfferedFolder {
    /// What a person runs to use it, and what it means.
    pub fn advice(&self) -> String {
        let folder = shown(&self.folder);
        let Some(trust) = &self.trust else {
            return format!(
                "{}'s shims are in {folder}; to let plumes and checks use the tools there, run \
                 `plumage toolchain --path {folder}`",
                self.tool
            );
        };
        format!(
            "{tool}'s shims are in {folder}; to let plumes and checks use the tools there, run \
             `plumage toolchain --path {folder} --env {name}={value}`. That lets {tool} trust \
             the settings files in the plumes' folders, which plumes write; their checks already \
             run what plumes write",
            tool = self.tool,
            name = trust.name,
            value = trust.value
        )
    }
}

/// Where each known tool manager keeps its shims on this machine, if it was installed, worked
/// out from the environment. Whether the folder exists is for the caller to look at.
/// `workspaces` holds every folder the roost's plumes and checks work in.
pub fn shim_folders(
    variable: impl Fn(&str) -> Option<PathBuf>,
    workspaces: &Path,
) -> Vec<OfferedFolder> {
    let absolute = |name: &str| variable(name).filter(|path| path.is_absolute());
    SHIM_FOLDERS
        .iter()
        .filter_map(|known| {
            let data = absolute(known.data_variable)
                .or_else(|| {
                    let under = known.under_xdg_data?;
                    Some(absolute("XDG_DATA_HOME")?.join(under))
                })
                .or_else(|| Some(absolute("HOME")?.join(known.under_home)))?;
            Some(OfferedFolder {
                tool: known.tool,
                folder: data.join(known.shims),
                trust: known.trust_variable.map(|name| ToolchainVariable {
                    name: name.to_owned(),
                    value: shown(workspaces),
                }),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;
    use std::path::{Path, PathBuf};

    use super::{OfferedFolder, Toolchain, ToolchainError, ToolchainVariable, shim_folders};

    fn toolchain(folders: &[&str]) -> Result<Toolchain, ToolchainError> {
        Toolchain::new(folders.iter().map(PathBuf::from))
    }

    fn variable(text: &str) -> ToolchainVariable {
        ToolchainVariable::parse(text).unwrap()
    }

    #[test]
    fn only_absolute_folders_without_a_colon_are_taken() {
        assert_eq!(
            toolchain(&["bin"]),
            Err(ToolchainError::NotAbsolute("bin".into()))
        );
        assert_eq!(
            toolchain(&["/a:b"]),
            Err(ToolchainError::HasColon("/a:b".into()))
        );
        let kept = toolchain(&["/b", "/a", "/b"]).unwrap();
        assert_eq!(kept.folders(), [PathBuf::from("/b"), PathBuf::from("/a")]);
    }

    #[test]
    fn only_variables_the_roost_does_not_set_itself_are_taken() {
        for bad in [
            "NAME",
            "=x",
            "PATH=/x",
            "PLUMAGE_TOKEN=x",
            "A-B=x",
            "1A=x",
            "A=\0",
        ] {
            assert_eq!(
                ToolchainVariable::parse(bad),
                Err(ToolchainError::BadVariable(bad.to_owned()))
            );
        }
        let trust = variable("MISE_TRUSTED_CONFIG_PATHS=/w=1");
        assert_eq!(
            (trust.name.as_str(), trust.value.as_str()),
            ("MISE_TRUSTED_CONFIG_PATHS", "/w=1")
        );
        let set = Toolchain::default().with_variables([
            variable("A=1"),
            variable("B=2"),
            variable("A=3"),
        ]);
        assert_eq!(set.variables(), [variable("B=2"), variable("A=3")]);
        assert!(!set.is_empty());
        assert_eq!(set.words(), "sessions and checks get B=2, A=3");
    }

    #[test]
    fn the_folders_go_in_front_of_the_roosts_path() {
        let two = toolchain(&["/shims", "/tools"]).unwrap();
        assert_eq!(
            two.path_before(OsStr::new("/usr/bin")),
            "/shims:/tools:/usr/bin"
        );
        assert_eq!(two.path_before(OsStr::new("")), "/shims:/tools");
        assert_eq!(Toolchain::default().path_before(OsStr::new("/bin")), "/bin");
        assert_eq!(
            two.words(),
            "sessions and checks look in /shims, /tools first"
        );
        let both = two.with_variables([variable("A=1")]);
        assert_eq!(
            both.words(),
            "sessions and checks look in /shims, /tools first and get A=1"
        );
        assert!(Toolchain::default().words().contains("own PATH"));
    }

    #[test]
    fn shims_folders_follow_the_variables_a_tool_manager_reads() {
        let workspaces = Path::new("/home/kit/.local/share/plumage/workspaces");
        let home = |name: &str| (name == "HOME").then(|| PathBuf::from("/home/kit"));
        assert_eq!(
            shim_folders(home, workspaces),
            [
                OfferedFolder {
                    tool: "mise",
                    folder: "/home/kit/.local/share/mise/shims".into(),
                    trust: Some(variable(
                        "MISE_TRUSTED_CONFIG_PATHS=/home/kit/.local/share/plumage/workspaces"
                    )),
                },
                OfferedFolder {
                    tool: "asdf",
                    folder: "/home/kit/.asdf/shims".into(),
                    trust: None,
                },
            ]
        );
        let moved = |name: &str| match name {
            "XDG_DATA_HOME" => Some(PathBuf::from("/data")),
            "ASDF_DATA_DIR" => Some(PathBuf::from("/asdf")),
            "MISE_DATA_DIR" => Some(PathBuf::from("relative")),
            _ => None,
        };
        let folders: Vec<PathBuf> = shim_folders(moved, workspaces)
            .into_iter()
            .map(|one| one.folder)
            .collect();
        assert_eq!(
            folders,
            [PathBuf::from("/data/mise/shims"), "/asdf/shims".into()]
        );
        assert_eq!(shim_folders(|_| None, workspaces), []);
        let [mise, asdf] = shim_folders(home, workspaces).try_into().unwrap();
        assert!(mise.advice().contains(
            "`plumage toolchain --path /home/kit/.local/share/mise/shims --env \
             MISE_TRUSTED_CONFIG_PATHS=/home/kit/.local/share/plumage/workspaces`"
        ));
        assert!(
            asdf.advice()
                .ends_with("`plumage toolchain --path /home/kit/.asdf/shims`")
        );
    }
}
