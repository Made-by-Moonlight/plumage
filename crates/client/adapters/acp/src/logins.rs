use std::collections::BTreeSet;
use std::ffi::{OsStr, OsString};
use std::fmt;
use std::fs::{DirBuilder, File};
use std::io::{self, Read, Write};
use std::os::fd::OwnedFd;
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use plumage_client_app::{Keyring, KeyringEntry, KeyringError, OwnCopy};
use rustix::fs::{AtFlags, CWD, FileType, Mode, OFlags, fstat, openat, renameat, unlinkat};
use rustix::io::Errno;

const LARGEST_LOGIN: u64 = 1024 * 1024;
const TRIES_FOR_A_FRESH_NAME: u32 = 64;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Person {
    File(PathBuf),
    Keyring(KeyringEntry),
}

impl fmt::Display for Person {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::File(path) => write!(formatter, "the login at {}", path.display()),
            Self::Keyring(entry) => write!(formatter, "{entry}"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum NotKept {
    #[error(
        "a session put something other than a plain file at {copy}, so {person} was left as it was"
    )]
    NotAFile { copy: PathBuf, person: Person },
    #[error("a session's {copy} is larger than any login, so {person} was left as it was")]
    TooLarge { copy: PathBuf, person: Person },
    #[error(
        "a session's {copy} does not hold a login of the kind {person} held, so it was not written there"
    )]
    OtherKind { copy: PathBuf, person: Person },
    #[error("a session's renewed login could not be written to {person}: {reason}")]
    NotWritten { person: Person, reason: String },
}

#[derive(Debug, thiserror::Error)]
enum Unwritten {
    #[error(transparent)]
    File(io::Error),
    #[error(transparent)]
    Keyring(KeyringError),
}

#[derive(Debug, Clone)]
pub enum PersonsLogin {
    File(PathBuf),
    Keyring {
        keyring: Arc<dyn Keyring>,
        entry: KeyringEntry,
    },
}

impl PersonsLogin {
    fn shown(&self) -> Person {
        match self {
            Self::File(path) => Person::File(path.clone()),
            Self::Keyring { entry, .. } => Person::Keyring(entry.clone()),
        }
    }

    fn read(&self) -> Found {
        match self {
            Self::File(path) => read_person(path),
            Self::Keyring { keyring, entry } => match keyring.secret(entry) {
                Ok(secret) if u64::try_from(secret.len()).unwrap_or(u64::MAX) > LARGEST_LOGIN => {
                    Found::TooLarge
                }
                Ok(secret) => Found::Content(secret),
                Err(_) => Found::Nothing,
            },
        }
    }

    fn write(&self, content: &[u8]) -> Result<(), Unwritten> {
        match self {
            Self::File(path) => write_person(path, content).map_err(Unwritten::File),
            Self::Keyring { keyring, entry } => {
                keyring.replace(entry, content).map_err(Unwritten::Keyring)
            }
        }
    }
}

#[derive(Debug)]
struct Copy {
    folder: OwnedFd,
    name: OsString,
    shown: PathBuf,
}

struct Kept {
    person: PersonsLogin,
    copy: Copy,
    last: Option<Vec<u8>>,
    told: Option<(NotKept, Vec<u8>)>,
}

impl fmt::Debug for Kept {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Kept")
            .field("person", &self.person.shown())
            .field("copy", &self.copy.shown)
            .finish_non_exhaustive()
    }
}

#[derive(Debug, Default)]
pub struct Logins(Vec<Kept>);

enum Found {
    Nothing,
    Content(Vec<u8>),
    NotAFile,
    TooLarge,
}

enum Kind {
    Object(BTreeSet<String>),
    Text,
    Bytes,
}

fn private_folder(folder: &Path) -> io::Result<()> {
    DirBuilder::new().recursive(true).mode(0o700).create(folder)
}

fn split(path: &Path) -> io::Result<(&Path, &OsStr)> {
    match (path.parent(), path.file_name()) {
        (Some(folder), Some(name)) => Ok((folder, name)),
        _ => Err(io::Error::from(io::ErrorKind::InvalidInput)),
    }
}

fn reading() -> OFlags {
    OFlags::RDONLY | OFlags::NONBLOCK | OFlags::NOCTTY | OFlags::CLOEXEC
}

fn folder_flags() -> OFlags {
    OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC
}

fn read_from(file: OwnedFd) -> Found {
    let Ok(stat) = fstat(&file) else {
        return Found::Nothing;
    };
    if FileType::from_raw_mode(stat.st_mode) != FileType::RegularFile {
        return Found::NotAFile;
    }
    if u64::try_from(stat.st_size).unwrap_or(u64::MAX) > LARGEST_LOGIN {
        return Found::TooLarge;
    }
    let mut content = Vec::new();
    match File::from(file)
        .take(LARGEST_LOGIN + 1)
        .read_to_end(&mut content)
    {
        Ok(read) if u64::try_from(read).unwrap_or(u64::MAX) > LARGEST_LOGIN => Found::TooLarge,
        Ok(_) => Found::Content(content),
        Err(_) => Found::Nothing,
    }
}

fn opened(file: Result<OwnedFd, Errno>) -> Found {
    match file {
        Ok(file) => read_from(file),
        Err(Errno::LOOP) => Found::NotAFile,
        Err(_) => Found::Nothing,
    }
}

fn read_person(path: &Path) -> Found {
    opened(openat(CWD, path, reading(), Mode::empty()))
}

fn read_copy(copy: &Copy) -> Found {
    opened(openat(
        &copy.folder,
        &copy.name,
        reading() | OFlags::NOFOLLOW,
        Mode::empty(),
    ))
}

fn fresh_name(name: &OsStr, attempt: u32) -> OsString {
    let mut fresh = name.to_os_string();
    fresh.push(format!(".plumage-{}", std::process::id()));
    if attempt > 0 {
        fresh.push(format!("-{attempt}"));
    }
    fresh
}

fn written(mut file: File, content: &[u8]) -> io::Result<()> {
    file.write_all(content)?;
    file.sync_all()
}

fn replace_in(folder: &OwnedFd, name: &OsStr, content: &[u8]) -> io::Result<()> {
    let creating = OFlags::WRONLY
        | OFlags::CREATE
        | OFlags::EXCL
        | OFlags::NOFOLLOW
        | OFlags::NOCTTY
        | OFlags::CLOEXEC;
    for attempt in 0..TRIES_FOR_A_FRESH_NAME {
        let fresh = fresh_name(name, attempt);
        let file = match openat(folder, &fresh, creating, Mode::RUSR | Mode::WUSR) {
            Ok(file) => File::from(file),
            Err(Errno::EXIST) => continue,
            Err(error) => return Err(error.into()),
        };
        let replaced = written(file, content)
            .and_then(|()| renameat(folder, &fresh, folder, name).map_err(io::Error::from));
        if replaced.is_err() {
            unlinkat(folder, &fresh, AtFlags::empty()).unwrap_or(());
        }
        return replaced;
    }
    Err(io::Error::from(io::ErrorKind::AlreadyExists))
}

fn write_person(path: &Path, content: &[u8]) -> io::Result<()> {
    let target = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    let (folder, name) = split(&target)?;
    private_folder(folder)?;
    let folder = openat(CWD, folder, folder_flags(), Mode::empty())?;
    replace_in(&folder, name, content)
}

fn held(copy: &Path) -> io::Result<Copy> {
    let (folder, name) = split(copy)?;
    private_folder(folder)?;
    let folder = openat(
        CWD,
        folder,
        folder_flags() | OFlags::NOFOLLOW,
        Mode::empty(),
    )?;
    Ok(Copy {
        folder,
        name: name.to_os_string(),
        shown: copy.to_path_buf(),
    })
}

fn kind_of(content: &[u8]) -> Kind {
    if let Ok(serde_json::Value::Object(fields)) = serde_json::from_slice(content) {
        return Kind::Object(fields.into_iter().map(|(name, _)| name).collect());
    }
    if std::str::from_utf8(content).is_ok() && !content.contains(&0) {
        return Kind::Text;
    }
    Kind::Bytes
}

fn same_kind(before: Option<&[u8]>, now: &[u8]) -> bool {
    if now.is_empty() {
        return false;
    }
    match (before.map(kind_of), kind_of(now)) {
        (None, Kind::Object(_))
        | (Some(Kind::Text), Kind::Object(_) | Kind::Text)
        | (Some(Kind::Bytes), Kind::Object(_) | Kind::Text | Kind::Bytes) => true,
        (Some(Kind::Object(was)), Kind::Object(is)) => was.is_subset(&is),
        (None | Some(Kind::Object(_)), Kind::Text | Kind::Bytes)
        | (Some(Kind::Text), Kind::Bytes) => false,
    }
}

enum Looked {
    Unchanged,
    Refused(NotKept),
    Failed(NotKept),
    WrittenBack(Vec<u8>),
}

impl Kept {
    fn look(&self, found: Found) -> Looked {
        let copy = self.copy.shown.clone();
        let person = self.person.shown();
        match found {
            Found::Nothing => Looked::Unchanged,
            Found::Content(content) if self.last.as_deref() == Some(content.as_slice()) => {
                Looked::Unchanged
            }
            Found::Content(content) if !same_kind(self.last.as_deref(), &content) => {
                Looked::Refused(NotKept::OtherKind { copy, person })
            }
            Found::Content(content) => match self.person.write(&content) {
                Ok(()) => Looked::WrittenBack(content),
                Err(unwritten) => Looked::Failed(NotKept::NotWritten {
                    person,
                    reason: unwritten.to_string(),
                }),
            },
            Found::NotAFile => Looked::Refused(NotKept::NotAFile { copy, person }),
            Found::TooLarge => Looked::Refused(NotKept::TooLarge { copy, person }),
        }
    }

    fn keep(&mut self) -> Option<NotKept> {
        let found = read_copy(&self.copy);
        let seen = match &found {
            Found::Content(content) => content.clone(),
            Found::Nothing | Found::NotAFile | Found::TooLarge => Vec::new(),
        };
        let refused = match self.look(found) {
            Looked::WrittenBack(content) => {
                self.last = Some(content);
                return self.tell(None);
            }
            Looked::Failed(failed) => return self.tell(Some((failed, seen))),
            Looked::Refused(refused) => Some((refused, seen)),
            Looked::Unchanged => None,
        };
        if let Found::Content(content) = self.person.read()
            && self.last.as_deref() != Some(content.as_slice())
            && replace_in(&self.copy.folder, &self.copy.name, &content).is_ok()
        {
            self.last = Some(content);
        }
        self.tell(refused)
    }

    fn tell(&mut self, refused: Option<(NotKept, Vec<u8>)>) -> Option<NotKept> {
        let fresh = refused
            .clone()
            .filter(|now| self.told.as_ref() != Some(now))
            .map(|(not_kept, _)| not_kept);
        self.told = refused;
        fresh
    }
}

impl Logins {
    pub fn prepare(copies: &[OwnCopy], kept: Vec<(PersonsLogin, PathBuf)>) -> io::Result<Self> {
        for copy in copies {
            if copy.person.is_dir() {
                private_folder(&copy.copy)?;
            }
        }
        let mut logins = Vec::new();
        for (person, copy) in kept {
            let copy = held(&copy)?;
            let last = match person.read() {
                Found::Content(content) => Some(content),
                Found::Nothing | Found::NotAFile | Found::TooLarge => None,
            };
            if let Some(content) = &last {
                replace_in(&copy.folder, &copy.name, content)?;
            }
            logins.push(Kept {
                person,
                copy,
                last,
                told: None,
            });
        }
        Ok(Self(logins))
    }

    pub fn keep(&mut self) -> Vec<NotKept> {
        self.0.iter_mut().filter_map(Kept::keep).collect()
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::unix::fs::symlink;
    use std::path::{Path, PathBuf};
    use std::sync::mpsc;
    use std::time::Duration;

    use plumage_client_app::OwnCopy;
    use tempfile::TempDir;

    use super::{LARGEST_LOGIN, Logins, NotKept, Person, PersonsLogin, fresh_name};

    const FIRST: &str = r#"{"claudeAiOauth":{"accessToken":"first"}}"#;
    const RENEWED: &str = r#"{"claudeAiOauth":{"accessToken":"renewed"},"organization":"o"}"#;
    const BY_THE_PERSON: &str = r#"{"claudeAiOauth":{"accessToken":"by the person"}}"#;
    const SECRET: &str = r#"{"claudeAiOauth":{"accessToken":"stolen"}}"#;
    const NAME: &str = ".credentials.json";
    const A_WHILE: Duration = Duration::from_secs(10);

    struct Room {
        root: TempDir,
    }

    impl Room {
        fn new() -> Self {
            let room = Self {
                root: TempDir::new().unwrap(),
            };
            fs::create_dir_all(room.at("home/.claude")).unwrap();
            fs::write(room.login(), FIRST).unwrap();
            fs::create_dir_all(room.at("home/.ssh")).unwrap();
            fs::write(room.secret(), SECRET).unwrap();
            fs::write(room.at("home/.ssh").join(NAME), SECRET).unwrap();
            room
        }

        fn at(&self, path: &str) -> PathBuf {
            self.root.path().join(path)
        }

        fn login(&self) -> PathBuf {
            self.at("home/.claude").join(NAME)
        }

        fn secret(&self) -> PathBuf {
            self.at("home/.ssh/id")
        }

        fn copy_folder(&self, session: &str) -> PathBuf {
            self.at(&format!("{session}/own/0"))
        }

        fn copy(&self, session: &str) -> PathBuf {
            self.copy_folder(session).join(NAME)
        }

        fn session(&self, session: &str) -> Logins {
            let own = OwnCopy {
                person: self.at("home/.claude"),
                copy: self.copy_folder(session),
            };
            Logins::prepare(
                &[own],
                vec![(PersonsLogin::File(self.login()), self.copy(session))],
            )
            .unwrap()
        }

        fn untouched(&self) {
            assert_eq!(fs::read_to_string(self.secret()).unwrap(), SECRET);
            let beside = fs::read_to_string(self.at("home/.ssh").join(NAME)).unwrap();
            assert_eq!(beside, SECRET);
        }
    }

    fn read(path: &Path) -> String {
        fs::read_to_string(path).unwrap()
    }

    fn renew(path: &Path, content: &str) {
        let fresh = path.with_extension("fresh");
        fs::write(&fresh, content).unwrap();
        fs::rename(&fresh, path).unwrap();
    }

    fn not_a_file(room: &Room, session: &str) -> NotKept {
        NotKept::NotAFile {
            copy: room.copy(session),
            person: Person::File(room.login()),
        }
    }

    fn kept_in_time(mut logins: Logins) -> (Logins, Vec<NotKept>) {
        let (sent, received) = mpsc::channel();
        std::thread::spawn(move || {
            let told = logins.keep();
            drop(sent.send((logins, told)));
        });
        received
            .recv_timeout(A_WHILE)
            .expect("keeping the logins was blocked")
    }

    #[test]
    fn a_link_in_place_of_the_copy_reads_and_writes_nothing_of_its_target_with_two_sessions() {
        let room = Room::new();
        let mut linked = room.session("linked");
        let mut honest = room.session("honest");
        fs::remove_file(room.copy("linked")).unwrap();
        symlink(room.secret(), room.copy("linked")).unwrap();
        std::thread::scope(|both| {
            both.spawn(|| assert_eq!(linked.keep(), [not_a_file(&room, "linked")]));
            both.spawn(|| assert_eq!(honest.keep(), []));
        });
        assert_eq!(read(&room.login()), FIRST);
        room.untouched();
        renew(&room.copy("honest"), RENEWED);
        std::thread::scope(|both| {
            both.spawn(|| honest.keep());
            both.spawn(|| linked.keep());
        });
        assert_eq!(read(&room.login()), RENEWED);
        linked.keep();
        room.untouched();
        assert!(fs::symlink_metadata(room.copy("linked")).unwrap().is_file());
        assert_eq!(read(&room.copy("linked")), RENEWED);
        renew(&room.login(), BY_THE_PERSON);
        fs::remove_file(room.copy("linked")).unwrap();
        symlink(room.secret(), room.copy("linked")).unwrap();
        linked.keep();
        honest.keep();
        room.untouched();
        assert_eq!(read(&room.login()), BY_THE_PERSON);
        assert_eq!(read(&room.copy("honest")), BY_THE_PERSON);
    }

    #[test]
    fn a_link_in_place_of_a_folder_on_the_way_to_the_copy_is_never_followed() {
        let room = Room::new();
        let mut moved = room.session("moved");
        let mut honest = room.session("honest");
        let away = room.at("moved/own/away");
        fs::rename(room.copy_folder("moved"), &away).unwrap();
        symlink(room.at("home/.ssh"), room.copy_folder("moved")).unwrap();
        std::thread::scope(|both| {
            both.spawn(|| assert_eq!(moved.keep(), []));
            both.spawn(|| assert_eq!(honest.keep(), []));
        });
        assert_eq!(read(&room.login()), FIRST);
        room.untouched();
        renew(&room.login(), BY_THE_PERSON);
        std::thread::scope(|both| {
            both.spawn(|| moved.keep());
            both.spawn(|| honest.keep());
        });
        room.untouched();
        assert_eq!(read(&away.join(NAME)), BY_THE_PERSON);
        renew(&away.join(NAME), RENEWED);
        moved.keep();
        assert_eq!(read(&room.login()), RENEWED);
        room.untouched();
    }

    #[test]
    fn links_made_beforehand_at_the_names_of_the_fresh_files_are_not_followed() {
        let room = Room::new();
        let mut logins = room.session("planted");
        let planted: Vec<PathBuf> = (0..3)
            .map(|attempt| fresh_name(NAME.as_ref(), attempt))
            .flat_map(|name| {
                [
                    room.at("home/.claude").join(&name),
                    room.copy_folder("planted").join(&name),
                ]
            })
            .collect();
        for (index, link) in planted.iter().enumerate() {
            let target = room.at(&format!("target-{index}"));
            fs::write(&target, "kept").unwrap();
            symlink(&target, link).unwrap();
        }
        renew(&room.copy("planted"), RENEWED);
        assert_eq!(logins.keep(), []);
        assert_eq!(read(&room.login()), RENEWED);
        renew(&room.login(), BY_THE_PERSON);
        assert_eq!(logins.keep(), []);
        assert_eq!(read(&room.copy("planted")), BY_THE_PERSON);
        for index in 0..planted.len() {
            assert_eq!(read(&room.at(&format!("target-{index}"))), "kept");
        }
    }

    fn refused_in_time(room: &Room, session: &str, put: impl FnOnce(&Path)) -> Vec<NotKept> {
        let logins = room.session(session);
        fs::remove_file(room.copy(session)).unwrap();
        put(&room.copy(session));
        let (_, told) = kept_in_time(logins);
        assert_eq!(read(&room.login()), FIRST, "{session}");
        told
    }

    #[test]
    fn a_pipe_a_folder_or_a_huge_file_in_place_of_the_copy_neither_blocks_nor_is_written_back() {
        let room = Room::new();
        let piped = refused_in_time(&room, "piped", |copy| {
            let made = std::process::Command::new("mkfifo")
                .arg(copy)
                .status()
                .unwrap();
            assert!(made.success());
        });
        assert_eq!(piped, [not_a_file(&room, "piped")]);
        let folder = refused_in_time(&room, "folder", |copy| fs::create_dir(copy).unwrap());
        assert_eq!(folder, [not_a_file(&room, "folder")]);
        let huge = refused_in_time(&room, "huge", |copy| {
            let padding = "x".repeat(usize::try_from(LARGEST_LOGIN).unwrap());
            let huge = format!(r#"{{"claudeAiOauth":{{"accessToken":"{padding}"}}}}"#);
            fs::write(copy, huge).unwrap();
        });
        let too_large = NotKept::TooLarge {
            copy: room.copy("huge"),
            person: Person::File(room.login()),
        };
        assert_eq!(huge, [too_large]);
    }

    #[test]
    fn a_login_of_another_kind_is_not_written_back_and_is_told_once() {
        let room = Room::new();
        let mut logins = room.session("other");
        let other_kind = NotKept::OtherKind {
            copy: room.copy("other"),
            person: Person::File(room.login()),
        };
        for content in ["", "export TOKEN=stolen", r#"{"organization":"o"}"#, "[1]"] {
            renew(&room.copy("other"), content);
            assert_eq!(
                logins.keep(),
                std::slice::from_ref(&other_kind),
                "{content}"
            );
            assert_eq!(logins.keep(), [], "{content}");
            assert_eq!(read(&room.login()), FIRST, "{content}");
        }
        assert!(other_kind.to_string().contains("was not written there"));
        renew(&room.copy("other"), RENEWED);
        assert_eq!(logins.keep(), []);
        assert_eq!(read(&room.login()), RENEWED);
    }

    #[test]
    fn a_renewal_lasts_when_the_persons_login_is_a_link_and_the_link_stays() {
        let room = Room::new();
        let real = room.at("home/vault/credentials.json");
        fs::create_dir_all(real.parent().unwrap()).unwrap();
        fs::rename(room.login(), &real).unwrap();
        symlink(&real, room.login()).unwrap();
        let mut logins = room.session("linked-person");
        assert_eq!(read(&room.copy("linked-person")), FIRST);
        renew(&room.copy("linked-person"), RENEWED);
        assert_eq!(logins.keep(), []);
        assert_eq!(read(&real), RENEWED);
        assert!(fs::symlink_metadata(room.login()).unwrap().is_symlink());
        let failed = NotKept::NotWritten {
            person: Person::File(room.login()),
            reason: "denied".to_owned(),
        };
        assert!(failed.to_string().contains("could not be written"));
    }
}
