use std::path::{Path, PathBuf};

use plumage_client_app::{Leftovers, SavedKind, SavedWork};
use plumage_kernel::{BranchName, CommitId, ItemName};
use serde::{Deserialize, Serialize};

use crate::disk;
use crate::trouble::{Broken, Trouble};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Held {
    pub item: ItemName,
    pub start: CommitId,
    pub submitted: Option<CommitId>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Record {
    pub held: Option<Held>,
    pub leftovers: Vec<Leftovers>,
    pub hidden: Vec<PathBuf>,
    pub moving_to: Option<PathBuf>,
    pub disposable: bool,
}

#[derive(Serialize, Deserialize)]
struct Stored {
    held: Option<StoredHeld>,
    leftovers: Vec<StoredLeftovers>,
    hidden: Vec<String>,
    #[serde(default)]
    moving_to: Option<String>,
    #[serde(default)]
    disposable: bool,
}

#[derive(Serialize, Deserialize)]
struct StoredHeld {
    item: String,
    start: String,
    #[serde(default)]
    submitted: Option<String>,
}

#[derive(Serialize, Deserialize)]
struct StoredLeftovers {
    item: String,
    saved: Vec<StoredWork>,
    kept: Option<String>,
    dropped: Vec<String>,
}

#[derive(Serialize, Deserialize)]
struct StoredWork {
    branch: String,
    commit: String,
    kind: StoredKind,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum StoredKind {
    Work,
    Stash,
    Ref(String),
    Unfinished,
}

fn text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

fn unreadable(path: &Path) -> Trouble {
    Trouble::Damaged(format!("the record {} makes no sense", path.display()))
}

impl Record {
    pub fn load(path: &Path) -> Result<Option<Self>, Trouble> {
        let Some(raw) = disk::read_plain(path)? else {
            return Ok(None);
        };
        let stored: Stored = serde_json::from_slice(&raw).map_err(|source| {
            Trouble::Broken(Broken::Record {
                path: path.to_owned(),
                source,
            })
        })?;
        let held = match stored.held {
            Some(held) => Some(Held {
                item: item(&held.item, path)?,
                start: commit(&held.start, path)?,
                submitted: held
                    .submitted
                    .as_deref()
                    .map(|raw| commit(raw, path))
                    .transpose()?,
            }),
            None => None,
        };
        let leftovers = stored
            .leftovers
            .into_iter()
            .map(|stored| leftovers(stored, path))
            .collect::<Result<_, _>>()?;
        Ok(Some(Self {
            held,
            leftovers,
            hidden: stored.hidden.into_iter().map(PathBuf::from).collect(),
            moving_to: stored.moving_to.map(PathBuf::from),
            disposable: stored.disposable,
        }))
    }

    pub fn store(&self, path: &Path) -> Result<(), Trouble> {
        let stored = Stored {
            held: self.held.as_ref().map(|held| StoredHeld {
                item: held.item.to_string(),
                start: held.start.to_string(),
                submitted: held.submitted.as_ref().map(ToString::to_string),
            }),
            leftovers: self.leftovers.iter().map(to_stored).collect(),
            hidden: self.hidden.iter().map(|path| text(path)).collect(),
            moving_to: self.moving_to.as_deref().map(text),
            disposable: self.disposable,
        };
        let raw = serde_json::to_vec_pretty(&stored).map_err(|source| {
            Trouble::Broken(Broken::Record {
                path: path.to_owned(),
                source,
            })
        })?;
        disk::write_safely(path, &raw)
    }
}

fn item(raw: &str, path: &Path) -> Result<ItemName, Trouble> {
    ItemName::parse(raw).map_err(|_not_a_name| unreadable(path))
}

fn commit(raw: &str, path: &Path) -> Result<CommitId, Trouble> {
    CommitId::parse(raw).map_err(|_not_a_commit| unreadable(path))
}

fn leftovers(stored: StoredLeftovers, path: &Path) -> Result<Leftovers, Trouble> {
    let saved = stored
        .saved
        .into_iter()
        .map(|work| {
            Ok(SavedWork {
                branch: BranchName::parse(&work.branch)
                    .map_err(|_not_a_branch| unreadable(path))?,
                commit: commit(&work.commit, path)?,
                kind: match work.kind {
                    StoredKind::Work => SavedKind::Work,
                    StoredKind::Stash => SavedKind::Stash,
                    StoredKind::Ref(name) => SavedKind::Ref(name),
                    StoredKind::Unfinished => SavedKind::Unfinished,
                },
            })
        })
        .collect::<Result<_, Trouble>>()?;
    Ok(Leftovers {
        item: item(&stored.item, path)?,
        saved,
        kept: stored.kept.map(PathBuf::from),
        dropped: stored.dropped.into_iter().map(PathBuf::from).collect(),
    })
}

fn to_stored(leftovers: &Leftovers) -> StoredLeftovers {
    StoredLeftovers {
        item: leftovers.item.to_string(),
        saved: leftovers
            .saved
            .iter()
            .map(|work| StoredWork {
                branch: work.branch.to_string(),
                commit: work.commit.to_string(),
                kind: match &work.kind {
                    SavedKind::Work => StoredKind::Work,
                    SavedKind::Stash => StoredKind::Stash,
                    SavedKind::Ref(name) => StoredKind::Ref(name.clone()),
                    SavedKind::Unfinished => StoredKind::Unfinished,
                },
            })
            .collect(),
        kept: leftovers.kept.as_deref().map(text),
        dropped: leftovers.dropped.iter().map(|path| text(path)).collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::{Held, Record};
    use plumage_client_app::{Leftovers, SavedKind, SavedWork};
    use plumage_kernel::{BranchName, CommitId, ItemName};
    use std::path::PathBuf;
    use tempfile::TempDir;

    #[test]
    fn reads_back_what_it_stored() {
        let folder = TempDir::new().unwrap();
        let path = folder.path().join("record.json");
        assert_eq!(Record::load(&path).unwrap(), None);

        let item = ItemName::parse("token-rotation").unwrap();
        let commit = CommitId::parse(&"ab".repeat(20)).unwrap();
        let saved = [
            SavedKind::Work,
            SavedKind::Stash,
            SavedKind::Ref("refs/heads/x".to_owned()),
            SavedKind::Unfinished,
        ]
        .map(|kind| SavedWork {
            branch: BranchName::for_item(&item),
            commit: commit.clone(),
            kind,
        });
        let record = Record {
            held: Some(Held {
                item: item.clone(),
                start: commit.clone(),
                submitted: Some(commit),
            }),
            leftovers: vec![Leftovers {
                item,
                saved: saved.to_vec(),
                kept: Some(PathBuf::from("/kept")),
                dropped: vec![PathBuf::from("notes")],
            }],
            hidden: vec![PathBuf::from("build")],
            moving_to: Some(PathBuf::from("/kept")),
            disposable: true,
        };
        record.store(&path).unwrap();
        assert_eq!(Record::load(&path).unwrap(), Some(record));
    }

    #[test]
    fn refuses_a_record_that_makes_no_sense() {
        let folder = TempDir::new().unwrap();
        let path = folder.path().join("record.json");
        for bad in [
            "",
            "{}",
            r#"{"held":{"item":"../x","start":"0"},"leftovers":[],"hidden":[]}"#,
        ] {
            std::fs::write(&path, bad).unwrap();
            assert!(Record::load(&path).is_err(), "{bad}");
        }
    }
}
