use std::collections::BTreeSet;
use std::num::TryFromIntError;

use plumage_backend_app::{Revision, Stored};
use plumage_backend_domain::{Claim, Completion, Item, ItemState, Task};
use plumage_kernel::{ItemName, NameError, PlumeName, Tag, Title, TitleError, UnixMillis};

#[derive(Debug, sqlx::FromRow)]
pub struct ItemRow {
    name: String,
    title: String,
    verifies: Option<String>,
    tags: String,
    added_at: i64,
    state: String,
    plume: Option<String>,
    claimed_at: Option<i64>,
    renewed_at: Option<i64>,
    expires_at: Option<i64>,
    done_at: Option<i64>,
    revision: i64,
}

#[derive(Debug, thiserror::Error)]
pub enum CorruptRow {
    #[error("stored item {row:?} has an invalid name in `{column}`")]
    Name {
        row: String,
        column: &'static str,
        #[source]
        source: NameError,
    },
    #[error("stored item {row:?} has an invalid title")]
    Title {
        row: String,
        #[source]
        source: TitleError,
    },
    #[error("stored item {row:?} has no `{column}`")]
    Missing { row: String, column: &'static str },
    #[error("stored item {row:?} is in unknown state {state:?}")]
    State { row: String, state: String },
    #[error("stored item {row:?} has a negative revision")]
    Revision {
        row: String,
        #[source]
        source: TryFromIntError,
    },
}

pub struct Columns<'a> {
    pub name: &'a str,
    pub title: &'a str,
    pub verifies: Option<&'a str>,
    pub tags: String,
    pub added_at: i64,
    pub state: &'static str,
    pub plume: Option<&'a str>,
    pub claimed_at: Option<i64>,
    pub renewed_at: Option<i64>,
    pub expires_at: Option<i64>,
    pub done_at: Option<i64>,
}

pub fn revision_column(revision: Revision) -> i64 {
    i64::try_from(revision.0).unwrap_or(i64::MAX)
}

impl<'a> Columns<'a> {
    pub fn of(item: &'a Item) -> Self {
        let verifies = match &item.task {
            Task::Work => None,
            Task::Verify(work) => Some(work.as_str()),
        };
        let tags = item
            .tags
            .iter()
            .map(Tag::as_str)
            .collect::<Vec<_>>()
            .join(" ");
        let base = Columns {
            name: item.name.as_str(),
            title: item.title.as_str(),
            verifies,
            tags,
            added_at: item.added_at.get(),
            state: "open",
            plume: None,
            claimed_at: None,
            renewed_at: None,
            expires_at: None,
            done_at: None,
        };
        match &item.state {
            ItemState::Open => base,
            ItemState::Claimed(claim) => Columns {
                state: "claimed",
                plume: Some(claim.plume.as_str()),
                claimed_at: Some(claim.claimed_at.get()),
                renewed_at: Some(claim.renewed_at.get()),
                expires_at: Some(claim.expires_at.get()),
                ..base
            },
            ItemState::Done(done) => Columns {
                state: "done",
                plume: Some(done.by.as_str()),
                done_at: Some(done.at.get()),
                ..base
            },
        }
    }
}

impl ItemRow {
    pub fn into_stored(self) -> Result<Stored, CorruptRow> {
        let row = || self.name.clone();
        let bad_name = |column| {
            move |source| CorruptRow::Name {
                row: row(),
                column,
                source,
            }
        };
        let name = ItemName::parse(&self.name).map_err(bad_name("name"))?;
        let title =
            Title::parse(&self.title).map_err(|source| CorruptRow::Title { row: row(), source })?;
        let task = match &self.verifies {
            None => Task::Work,
            Some(work) => Task::Verify(ItemName::parse(work).map_err(bad_name("verifies"))?),
        };
        let tags = self
            .tags
            .split_whitespace()
            .map(Tag::parse)
            .collect::<Result<BTreeSet<_>, _>>()
            .map_err(bad_name("tags"))?;
        let missing = |column| CorruptRow::Missing { row: row(), column };
        let plume = || {
            self.plume
                .as_deref()
                .ok_or_else(|| missing("plume"))
                .and_then(|raw| PlumeName::parse(raw).map_err(bad_name("plume")))
        };
        let millis =
            |value: Option<i64>, column| value.map(UnixMillis::new).ok_or_else(|| missing(column));
        let state = match self.state.as_str() {
            "open" => ItemState::Open,
            "claimed" => ItemState::Claimed(Claim {
                plume: plume()?,
                claimed_at: millis(self.claimed_at, "claimed_at")?,
                renewed_at: millis(self.renewed_at, "renewed_at")?,
                expires_at: millis(self.expires_at, "expires_at")?,
            }),
            "done" => ItemState::Done(Completion {
                by: plume()?,
                at: millis(self.done_at, "done_at")?,
            }),
            other => {
                return Err(CorruptRow::State {
                    row: row(),
                    state: other.to_owned(),
                });
            }
        };
        let revision = u64::try_from(self.revision)
            .map_err(|source| CorruptRow::Revision { row: row(), source })?;
        Ok(Stored {
            item: Item {
                name,
                title,
                task,
                tags,
                added_at: UnixMillis::new(self.added_at),
                state,
            },
            revision: Revision(revision),
        })
    }
}
