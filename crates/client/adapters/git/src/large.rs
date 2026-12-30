use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use plumage_client_app::RemoteAddress;
use plumage_kernel::CommitId;

use crate::command::{Call, REMOTE};
use crate::disk;
use crate::mirror::Mirror;
use crate::programs::{Program, Programs};
use crate::snapshot::paths;
use crate::trouble::{Trouble, at};

pub const STORE: &str = "lfs";
pub const GIT_LFS: &str = "git-lfs";

const ATTRIBUTE: &str = "filter=lfs";
const RULES: &str = ":(glob)**/.gitattributes";
const SETTINGS: &str = ".lfsconfig";
pub const LONGEST_POINTER: usize = 1024;
const HASH_LENGTH: usize = 64;
const NOWHERE: &str = "file:///dev/null";

pub const NOTHING_FROM_THE_REPO: [(&str, &str); 7] = [
    ("lfs.storage", STORE),
    ("lfs.url", NOWHERE),
    ("lfs.pushurl", NOWHERE),
    ("lfs.fetchinclude", ""),
    ("lfs.fetchexclude", ""),
    ("lfs.skipdownloaderrors", "false"),
    ("lfs.allowincompletepush", "false"),
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pointer {
    pub object: String,
    pub size: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LargeFile {
    pub path: PathBuf,
    pub executable: bool,
    pub blob: String,
    pub pointer: Pointer,
    pub kept: PathBuf,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source<'a> {
    Mirror(&'a Path),
    Nowhere,
}

struct Place<'a> {
    scheme: Option<&'a str>,
    host: &'a str,
}

impl LargeFile {
    pub fn index_line(&self) -> Vec<u8> {
        let mode = if self.executable { "100755" } else { "100644" };
        let mut line = format!("{mode} {}\t", self.blob).into_bytes();
        line.extend_from_slice(self.path.as_os_str().as_bytes());
        line.push(0);
        line
    }
}

impl Pointer {
    pub fn parse(text: &[u8]) -> Option<Self> {
        let Ok(text) = std::str::from_utf8(text) else {
            return None;
        };
        let mut lines = text.lines();
        lines.next()?.strip_prefix("version ")?;
        let (mut object, mut size) = (None, None);
        for line in lines {
            if let Some(hash) = line.strip_prefix("oid sha256:") {
                object = is_hash(hash).then(|| hash.to_owned());
            } else if let Some(count) = line.strip_prefix("size ") {
                size = match count.parse() {
                    Ok(count) => Some(count),
                    Err(_) => return None,
                };
            }
        }
        Some(Self {
            object: object?,
            size: size?,
        })
    }

    fn inside(&self, store: &Path) -> PathBuf {
        place_in(store, &self.object)
    }
}

fn is_extended(text: &[u8]) -> bool {
    text.starts_with(b"version ")
        && text
            .split(|byte| *byte == b'\n')
            .any(|line| line.starts_with(b"ext-"))
}

pub fn is_hash(text: &str) -> bool {
    text.len() == HASH_LENGTH
        && text
            .bytes()
            .all(|one| matches!(one, b'0'..=b'9' | b'a'..=b'f'))
}

fn place_in(store: &Path, object: &str) -> PathBuf {
    let folders = [object.get(..2), object.get(2..4), Some(object)];
    folders
        .into_iter()
        .flatten()
        .fold(store.join("objects"), |path, part| path.join(part))
}

fn missing_program() -> Trouble {
    Trouble::LargeFiles(
        "this repo keeps its large files with Git LFS, and git-lfs was not found on this machine; \
         install it (`brew install git-lfs`), or name its folder with `plumage toolchain --path \
         DIR`"
            .to_owned(),
    )
}

fn place(address: &str) -> Option<Place<'_>> {
    let (scheme, authority) = match address.split_once("://") {
        Some((scheme, rest)) => (Some(scheme), rest.split('/').next()?),
        None => (None, address.split_once(':')?.0),
    };
    let host = authority
        .rsplit_once('@')
        .map_or(authority, |(_user, host)| host);
    let is_named = !host.is_empty() && !host.contains('/');
    is_named.then_some(Place { scheme, host })
}

fn without_port(host: &str) -> &str {
    match host.rsplit_once(':') {
        Some((name, port)) if port.bytes().all(|one| one.is_ascii_digit()) => name,
        Some(_) | None => host,
    }
}

fn stays_at_home(address: &str, remote: &RemoteAddress) -> bool {
    let (Some(there), Some(home)) = (place(address), place(remote.as_str())) else {
        return false;
    };
    let same_scheme = there.scheme == home.scheme;
    let same_host = if same_scheme {
        there.host.eq_ignore_ascii_case(home.host)
    } else {
        without_port(there.host).eq_ignore_ascii_case(without_port(home.host))
    };
    same_host && (same_scheme || matches!(there.scheme, Some("https" | "ssh")))
}

fn objects_in(listing: &[u8]) -> BTreeMap<String, Vec<u8>> {
    let mut found = BTreeMap::new();
    let mut rest = listing;
    while let Some(end) = rest.iter().position(|byte| *byte == b'\n') {
        let (head, body) = rest.split_at(end);
        let head = String::from_utf8_lossy(head);
        let mut words = head.split(' ');
        let (id, _kind, size) = (words.next(), words.next(), words.next());
        let size = size.map_or(0, |size| size.parse().unwrap_or(0));
        let Some(content) = body.get(1..=size) else {
            break;
        };
        if let Some(id) = id {
            found.insert(id.to_owned(), content.to_vec());
        }
        rest = body.get(size + 2..).unwrap_or_default();
    }
    found
}

pub fn settings_for_a_workspace(program: &Program, source: Source<'_>) -> String {
    let url = match source {
        Source::Mirror(mirror) => file_url(mirror),
        Source::Nowhere => NOWHERE.to_owned(),
    };
    let filter = [
        ("process", "filter-process"),
        ("clean", "clean -- %f"),
        ("smudge", "smudge -- %f"),
    ]
    .map(|(key, arguments)| {
        let command = program.outside_the_repo_it_serves(arguments);
        let quoted = command.replace('\\', "\\\\").replace('"', "\\\"");
        format!("\t{key} = \"{quoted}\"\n")
    });
    let store = NOTHING_FROM_THE_REPO.map(|(key, value)| {
        let key = key.trim_start_matches("lfs.");
        let value = if key == "url" { &url } else { value };
        format!("\t{key} = \"{value}\"\n")
    });
    format!(
        "[filter \"lfs\"]\n\trequired = true\n{}[lfs]\n{}",
        filter.concat(),
        store.concat()
    )
}

fn lines<'t>(words: impl IntoIterator<Item = &'t str>) -> Vec<u8> {
    words
        .into_iter()
        .flat_map(|word| word.bytes().chain(*b"\n"))
        .collect()
}

fn file_url(path: &Path) -> String {
    let mut url = "file://".to_owned();
    for byte in path.as_os_str().as_bytes() {
        if byte.is_ascii_alphanumeric() || b"/-._~".contains(byte) {
            url.push(char::from(*byte));
        } else if write!(url, "%{byte:02X}").is_err() {
            return NOWHERE.to_owned();
        }
    }
    url
}

pub fn filter_settings(
    programs: &Programs,
    tree: &Path,
    leaving_pointers: bool,
) -> Vec<(String, String)> {
    let mut settings = vec![("filter.lfs.required".to_owned(), "true".to_owned())];
    if let Some(program) = programs.find(GIT_LFS)
        && let Some(tree) = tree.to_str()
    {
        let run = if leaving_pointers {
            "filter-process --skip"
        } else {
            "filter-process"
        };
        let run = program.outside_any_repo_but(tree, run);
        settings.push(("filter.lfs.process".to_owned(), run));
    }
    settings.extend(NOTHING_FROM_THE_REPO.map(|(key, value)| (key.to_owned(), value.to_owned())));
    settings
}

impl Mirror<'_> {
    fn store(&self) -> PathBuf {
        self.dir().join(STORE)
    }

    async fn keeps_large_files(&self, commit: &CommitId) -> Result<bool, Trouble> {
        let search = self
            .call(&["grep", "--quiet", "--fixed-strings", "-e", ATTRIBUTE])
            .arg(commit.as_str())
            .arg("--")
            .arg(RULES);
        let found = self.git.ask(search).await?;
        match found.code {
            Some(0) => Ok(true),
            Some(1) => Ok(false),
            Some(_) | None => Err(found.failure()),
        }
    }

    async fn contents(&self, objects: Vec<u8>) -> Result<BTreeMap<String, Vec<u8>>, Trouble> {
        let read = self.call(&["cat-file", "--batch"]).fed(objects);
        Ok(objects_in(&self.git.run(read).await?.output))
    }

    pub async fn large_files(&self, commit: &CommitId) -> Result<Option<Vec<LargeFile>>, Trouble> {
        if !self.keeps_large_files(commit).await? {
            return Ok(None);
        }
        let list = self.call(&["ls-tree", "-r", "-l", "-z", commit.as_str()]);
        let listed = self.git.run(list).await?.output;
        let mut small = BTreeMap::new();
        for line in listed.split(|byte| *byte == 0) {
            let Some(tab) = line.iter().position(|byte| *byte == b'\t') else {
                continue;
            };
            let (about, path) = line.split_at(tab);
            let about = String::from_utf8_lossy(about);
            let words: Vec<&str> = about.split_whitespace().collect();
            if let [mode @ ("100644" | "100755"), _kind, id, size] = words.as_slice()
                && size
                    .parse::<usize>()
                    .is_ok_and(|size| size <= LONGEST_POINTER)
            {
                small.insert(
                    path.get(1..).unwrap_or_default().to_vec(),
                    (*mode == "100755", (*id).to_owned()),
                );
            }
        }
        let mut names = Vec::new();
        for path in small.keys() {
            names.extend_from_slice(path);
            names.push(0);
        }
        let check = self
            .call(&["check-attr", "--stdin", "-z"])
            .arg(format!("--source={commit}"))
            .arg("filter")
            .fed(names);
        let checked = self.git.run(check).await?.output;
        let answers: Vec<&[u8]> = checked.split(|byte| *byte == 0).collect();
        let kept: BTreeSet<&[u8]> = answers
            .as_chunks::<3>()
            .0
            .iter()
            .filter(|[_path, _attribute, value]| *value == b"lfs")
            .map(|[path, _attribute, _value]| *path)
            .collect();
        small.retain(|path, _| kept.contains(path.as_slice()));
        let wanted: BTreeSet<&str> = small.values().map(|(_, id)| id.as_str()).collect();
        let contents = self.contents(lines(wanted)).await?;
        for (path, (_, id)) in &small {
            if contents.get(id).is_some_and(|text| is_extended(text)) {
                return Err(Trouble::LargeFiles(format!(
                    "{} was stored through a Git LFS extension, which is a program of its own \
                     that Plumage does not run; store it with plain Git LFS",
                    String::from_utf8_lossy(path)
                )));
            }
        }
        let store = self.store();
        let files = small.into_iter().filter_map(|(path, (executable, id))| {
            let text = contents.get(&id)?;
            let pointer = Pointer::parse(text)?;
            Some(LargeFile {
                path: paths(&path).into_iter().next()?,
                executable,
                kept: pointer.inside(&store),
                blob: id,
                pointer,
            })
        });
        Ok(Some(files.collect()))
    }

    fn missing(files: Vec<LargeFile>) -> Result<Vec<LargeFile>, Trouble> {
        let mut missing = Vec::new();
        for file in files {
            if !disk::is_file_of(&file.kept, file.pointer.size)? {
                missing.push(file);
            }
        }
        Ok(missing)
    }

    async fn served_from(
        &self,
        commit: &CommitId,
        remote: &RemoteAddress,
    ) -> Result<Vec<(String, String)>, Trouble> {
        if self.text_at(commit, SETTINGS).await?.is_none() {
            return Ok(Vec::new());
        }
        let read = self
            .call(&["config", "--null", "--list"])
            .arg(format!("--blob={commit}:{SETTINGS}"));
        let read = self.git.run(read).await?;
        let listed = String::from_utf8_lossy(&read.output).into_owned();
        let named = |key: &str| {
            listed
                .split('\0')
                .filter_map(|line| line.split_once('\n'))
                .filter(|(name, _)| *name == key)
                .map(|(_, value)| value.to_owned())
                .next_back()
        };
        let from = named("lfs.url").or_else(|| named("remote.origin.lfsurl"));
        let to = named("lfs.pushurl").or_else(|| from.clone());
        let mut settings = Vec::new();
        for (key, address) in [("lfs.url", from), ("lfs.pushurl", to)] {
            let Some(address) = address else { continue };
            if !stays_at_home(&address, remote) {
                let shown = RemoteAddress::new(address).shown();
                return Err(Trouble::LargeFiles(format!(
                    "the repo's {SETTINGS} keeps its large files at {shown}, which is not where \
                     the repo itself is, so no login and no file is sent there; take that address \
                     out of {SETTINGS}, or use one on the repo's own host"
                )));
            }
            settings.push((key.to_owned(), address));
        }
        Ok(settings)
    }

    async fn keep_them_here(&self) -> Result<(), Trouble> {
        let keep = self.call(&["config", "lfs.storage", STORE]);
        self.git.run(keep).await.map(|_set| ())
    }

    fn lfs<'c>(
        &'c self,
        program: Program,
        args: &[&str],
        served_from: &[(String, String)],
        remote: &'c RemoteAddress,
    ) -> Call<'c> {
        let mut call = self
            .call(args)
            .by(program)
            .configured("lfs.skipdownloaderrors", "false")
            .configured("lfs.allowincompletepush", "false")
            .configured("lfs.locksverify", "false")
            .reaching(remote)
            .carrying_large_files();
        for (key, value) in served_from {
            call = call.configured(key, value);
        }
        call
    }

    pub async fn bring_large_files(
        &self,
        remote: &RemoteAddress,
        commits: &[&CommitId],
    ) -> Result<(), Trouble> {
        let commits: BTreeSet<&str> = commits.iter().map(|commit| commit.as_str()).collect();
        for commit in commits {
            let Ok(commit) = CommitId::parse(commit) else {
                continue;
            };
            let Some(files) = self.large_files(&commit).await? else {
                continue;
            };
            let program = self
                .git
                .logins
                .programs
                .find(GIT_LFS)
                .ok_or_else(missing_program)?;
            if Self::missing(files.clone())?.is_empty() {
                continue;
            }
            let served_from = self.served_from(&commit, remote).await?;
            self.keep_them_here().await?;
            let args = ["fetch", "--include=", "--exclude=", REMOTE, commit.as_str()];
            let fetched = self
                .git
                .ask(self.lfs(program, &args, &served_from, remote))
                .await?;
            let missing = Self::missing(files)?;
            if let Some(first) = missing.first() {
                return Err(Trouble::LargeFiles(format!(
                    "{} large files could not be fetched, the first is {}; check that the login \
                     may read them and that they were pushed with `git lfs push`: {}",
                    missing.len(),
                    first.path.display(),
                    fetched.errors
                )));
            }
        }
        Ok(())
    }

    pub async fn share_large_files(
        &self,
        files: &[LargeFile],
        others: &[&CommitId],
        repo: &Path,
    ) -> Result<(), Trouble> {
        if let Some(first) = Self::missing(files.to_vec())?.first() {
            return Err(Trouble::LargeFiles(format!(
                "{} is not in this machine's copy of the repo",
                first.path.display()
            )));
        }
        let store = repo.join(STORE);
        let mut shared: BTreeMap<PathBuf, PathBuf> = BTreeMap::new();
        let mut add = |file: &LargeFile| {
            shared.insert(file.pointer.inside(&store), file.kept.clone());
        };
        files.iter().for_each(&mut add);
        for commit in others {
            for file in self.large_files(commit).await?.unwrap_or_default() {
                if disk::is_file_of(&file.kept, file.pointer.size)? {
                    add(&file);
                }
            }
        }
        disk::aside(&self.lock, move || {
            for (to, from) in &shared {
                disk::share(from, to)?;
            }
            Ok(())
        })
        .await
    }

    pub async fn take_in_large_files(&self, stores: Vec<PathBuf>) -> Result<(), Trouble> {
        let ours = self.store();
        disk::aside(&self.lock, move || {
            let draft = ours.join("plumage-incoming");
            for store in stores {
                for outer in disk::entries(&store.join("objects"))? {
                    for inner in disk::entries(&outer.path())? {
                        for object in disk::entries(&inner.path())? {
                            let name = object.file_name().to_string_lossy().into_owned();
                            let to = place_in(&ours, &name);
                            let is_file = at(&object.path(), object.file_type())?.is_file();
                            if !is_hash(&name) || !is_file || disk::exists(&to)? {
                                continue;
                            }
                            disk::copy_checked(&object.path(), &draft, &name, &to)?;
                        }
                    }
                }
            }
            Ok(())
        })
        .await
    }

    pub async fn push_large_files(
        &self,
        remote: &RemoteAddress,
        commit: &CommitId,
        known: &str,
    ) -> Result<(), Trouble> {
        if !self.keeps_large_files(commit).await? {
            return Ok(());
        }
        self.bring_large_files(remote, &[commit]).await?;
        let new = self
            .call(&["rev-list", "--objects", "--no-object-names"])
            .arg(format!("--filter=blob:limit={}", LONGEST_POINTER + 1))
            .args([commit.as_str(), "--not", "--remotes", "--tags", known]);
        let new = self.git.run(new).await?.output;
        let mut objects = BTreeSet::new();
        for text in self.contents(new).await?.values() {
            if let Some(pointer) = Pointer::parse(text)
                && disk::is_file_of(&pointer.inside(&self.store()), pointer.size)?
            {
                objects.insert(pointer.object);
            }
        }
        if objects.is_empty() {
            return Ok(());
        }
        let program = self
            .git
            .logins
            .programs
            .find(GIT_LFS)
            .ok_or_else(missing_program)?;
        let served_from = self.served_from(commit, remote).await?;
        let list = lines(objects.iter().map(String::as_str));
        self.keep_them_here().await?;
        let args = ["push", "--object-id", "--stdin", REMOTE];
        let push = self.lfs(program, &args, &served_from, remote).fed(list);
        let pushed = self.git.ask(push).await?;
        if pushed.success {
            Ok(())
        } else {
            Err(Trouble::Remote(format!(
                "the large files could not be pushed, so the branch was not either: {}",
                pushed.errors
            )))
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use plumage_client_app::RemoteAddress;

    use super::{Pointer, file_url, objects_in, stays_at_home};

    #[test]
    fn a_pointer_is_told_from_a_small_file() {
        let object = "4d".repeat(32);
        let text =
            format!("version https://git-lfs.github.com/spec/v1\noid sha256:{object}\nsize 12\n");
        let pointer = Pointer { object, size: 12 };
        assert_eq!(Pointer::parse(text.as_bytes()), Some(pointer));
        for other in [
            "hello",
            "version 2\nsize 12\n",
            "version x\noid sha256:../../etc\nsize 1\n",
            "",
        ] {
            assert_eq!(Pointer::parse(other.as_bytes()), None, "{other}");
        }
    }

    #[test]
    fn listed_objects_are_read_whole_with_any_bytes_in_them() {
        let listing = b"aa blob 3\n\n\0\n\nbb missing\ncc blob 0\n\ndd blob 2\nxy\n";
        let found = objects_in(&listing[..14]);
        assert_eq!(found["aa"], b"\n\0\n");
        let found = objects_in(b"cc blob 0\n\ndd blob 2\nxy\n");
        assert_eq!((found["cc"].len(), found["dd"].as_slice()), (0, &b"xy"[..]));
    }

    #[test]
    fn large_files_may_only_be_on_the_repos_own_host_and_never_less_safely() {
        for (remote, address, stays) in [
            ("https://a.org/x.git", "https://a.org/other/info/lfs", true),
            ("https://a.org/x.git", "https://b.org/x/info/lfs", false),
            ("https://a.org/x.git", "https://a.org.b.org/x", false),
            ("https://a.org/x.git", "https://a.org@b.org/x", false),
            ("https://a.org/x.git", "https://a.org:99/x", false),
            ("https://a.org/x.git", "http://a.org/x", false),
            ("https://a.org/x.git", "file:///etc", false),
            ("https://a.org/x.git", "/srv/other", false),
            ("git@a.org:x.git", "https://a.org/x/info/lfs", true),
            ("git@a.org:x.git", "https://b.org/x/info/lfs", false),
            ("ssh://git@a.org:22/x.git", "https://a.org/x", true),
            ("/srv/x.git", "https://a.org/x", false),
        ] {
            let remote = RemoteAddress::new(remote);
            assert_eq!(stays_at_home(address, &remote), stays, "{address}");
        }
    }

    #[test]
    fn a_folder_with_spaces_makes_a_whole_address() {
        let folder = Path::new("/home/Application Support/a%b");
        assert_eq!(file_url(folder), "file:///home/Application%20Support/a%25b");
    }
}
