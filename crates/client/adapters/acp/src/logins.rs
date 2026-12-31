use std::fs::{self, DirBuilder, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

use plumage_client_app::OwnCopy;

#[derive(Debug)]
struct Kept {
    person: PathBuf,
    copy: PathBuf,
    last: Option<Vec<u8>>,
}

#[derive(Debug, Default)]
pub struct Logins(Vec<Kept>);

fn private_folder(folder: &Path) -> io::Result<()> {
    DirBuilder::new().recursive(true).mode(0o700).create(folder)
}

fn replaced(path: &Path, content: &[u8]) -> io::Result<()> {
    let target = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    let (Some(folder), Some(name)) = (target.parent(), target.file_name()) else {
        return Err(io::Error::from(io::ErrorKind::InvalidInput));
    };
    private_folder(folder)?;
    let mut fresh = name.to_os_string();
    fresh.push(format!(".plumage-{}", std::process::id()));
    let fresh = folder.join(fresh);
    let mut file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&fresh)?;
    file.write_all(content)?;
    file.sync_all()?;
    fs::rename(&fresh, &target)
}

fn read(path: &Path) -> Option<Vec<u8>> {
    fs::read(path).into_iter().next()
}

fn changed(now: Option<Vec<u8>>, last: Option<&[u8]>) -> Option<Vec<u8>> {
    now.filter(|content| last != Some(content.as_slice()))
}

impl Logins {
    pub fn prepare(copies: &[OwnCopy], kept: &[(PathBuf, PathBuf)]) -> io::Result<Self> {
        for copy in copies {
            if copy.person.is_dir() {
                private_folder(&copy.copy)?;
            }
        }
        let mut logins = Vec::new();
        for (person, copy) in kept {
            let last = read(person);
            if let Some(content) = &last {
                replaced(copy, content)?;
            }
            logins.push(Kept {
                person: person.clone(),
                copy: copy.clone(),
                last,
            });
        }
        Ok(Self(logins))
    }

    pub fn keep(&mut self) {
        for login in &mut self.0 {
            if let Some(content) = changed(read(&login.copy), login.last.as_deref()) {
                if replaced(&login.person, &content).is_ok() {
                    login.last = Some(content);
                }
                continue;
            }
            if let Some(content) = changed(read(&login.person), login.last.as_deref())
                && replaced(&login.copy, &content).is_ok()
            {
                login.last = Some(content);
            }
        }
    }
}
