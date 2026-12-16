mod history;
mod row;

use std::str::FromStr;
use std::time::Duration;

use plumage_backend_app::{
    Detail, InsertError, ItemStore, ItemStoreError, Revision, Stored, TakeError, UpdateError,
};
use plumage_backend_domain::{Item, ProgressEntry, WorkResult};
use plumage_kernel::{
    BranchName, CheckOutput, CommitId, Fault, ItemName, PlumeName, Prose, UnixMillis,
};
use sqlx::query::Query;
use sqlx::sqlite::{SqliteArguments, SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions};
use sqlx::{Sqlite, SqlitePool, migrate::MigrateError};

use history::{ProgressRow, ResultRow};
use row::{Columns, CorruptRow, ItemRow};

#[derive(Debug, thiserror::Error)]
pub enum OpenError {
    #[error("{url} is not a SQLite database URL")]
    BadUrl {
        url: String,
        #[source]
        source: sqlx::Error,
    },
    #[error("could not open the SQLite database")]
    Connect(#[source] sqlx::Error),
    #[error("could not bring the SQLite schema up to date")]
    Migrate(#[source] MigrateError),
}

#[derive(Debug, Clone)]
pub struct SqliteItemStore {
    pool: SqlitePool,
}

macro_rules! select {
    ($rest:literal) => {
        concat!(
            "SELECT name, title, verifies, tags, outcome, why, repo, base_commit, paths, out_of_scope, checks, \
             judge, parent, needs, reworks, decision, added_at, state, plume, claimed_at, renewed_at, \
             expires_at, done_at, revision, given_up_by, paused_at FROM items ",
            $rest
        )
    };
}

impl SqliteItemStore {
    pub async fn open(url: &str) -> Result<Self, OpenError> {
        let options = SqliteConnectOptions::from_str(url)
            .map_err(|source| OpenError::BadUrl {
                url: url.to_owned(),
                source,
            })?
            .create_if_missing(true)
            .journal_mode(SqliteJournalMode::Wal)
            .busy_timeout(Duration::from_secs(5));
        let pool = SqlitePoolOptions::new()
            .connect_with(options)
            .await
            .map_err(OpenError::Connect)?;
        sqlx::migrate!("./migrations")
            .run(&pool)
            .await
            .map_err(OpenError::Migrate)?;
        Ok(Self { pool })
    }
}

fn fault(error: sqlx::Error) -> Fault {
    Fault::new(error)
}

fn unreadable(error: sqlx::Error) -> ItemStoreError {
    ItemStoreError::Unavailable(fault(error))
}

fn corrupt(error: CorruptRow) -> ItemStoreError {
    ItemStoreError::Unavailable(Fault::new(error))
}

fn unwritable(error: sqlx::Error) -> UpdateError {
    UpdateError::Unavailable(fault(error))
}

fn untakeable(error: sqlx::Error) -> TakeError {
    TakeError::Unavailable(fault(error))
}

fn applied(rows: u64) -> Result<(), UpdateError> {
    if rows == 1 {
        Ok(())
    } else {
        Err(UpdateError::Stale)
    }
}

fn bind<'q>(
    query: Query<'q, Sqlite, SqliteArguments>,
    item: &'q Item,
    revision: Revision,
) -> Query<'q, Sqlite, SqliteArguments> {
    let c = Columns::of(item);
    query
        .bind(c.name)
        .bind(c.title)
        .bind(c.verifies)
        .bind(c.tags)
        .bind(c.outcome)
        .bind(c.why)
        .bind(c.repo)
        .bind(c.base_commit)
        .bind(c.paths)
        .bind(c.out_of_scope)
        .bind(c.checks)
        .bind(c.judge)
        .bind(c.parent)
        .bind(c.needs)
        .bind(c.reworks)
        .bind(c.decision)
        .bind(c.added_at)
        .bind(c.state)
        .bind(c.plume)
        .bind(c.claimed_at)
        .bind(c.renewed_at)
        .bind(c.expires_at)
        .bind(c.done_at)
        .bind(row::revision_column(revision))
        .bind(c.given_up_by)
        .bind(c.paused_at)
}

fn replace(item: &Item, expected: Revision) -> Query<'_, Sqlite, SqliteArguments> {
    bind(
        sqlx::query(
            "UPDATE items SET title = ?2, verifies = ?3, tags = ?4, outcome = ?5, why = ?6, repo = ?7, base_commit = ?8, \
                 paths = ?9, out_of_scope = ?10, checks = ?11, judge = ?12, parent = ?13, needs = ?14, \
                 reworks = ?15, decision = ?16, added_at = ?17, state = ?18, plume = ?19, claimed_at = ?20, \
                 renewed_at = ?21, expires_at = ?22, done_at = ?23, given_up_by = ?25, paused_at = ?26, \
                 revision = revision + 1 \
                 WHERE name = ?1 AND revision = ?24",
        ),
        item,
        expected,
    )
}

impl ItemStore for SqliteItemStore {
    async fn get(&self, name: &ItemName) -> Result<Option<Stored>, ItemStoreError> {
        let row: Option<ItemRow> = sqlx::query_as(select!("WHERE name = ?1"))
            .bind(name.as_str())
            .fetch_optional(&self.pool)
            .await
            .map_err(unreadable)?;
        row.map(ItemRow::into_stored).transpose().map_err(corrupt)
    }

    async fn detail(&self, name: &ItemName) -> Result<Option<Detail>, ItemStoreError> {
        let Some(stored) = self.get(name).await? else {
            return Ok(None);
        };
        let progress: Vec<ProgressRow> = sqlx::query_as(
            "SELECT item, plume, logged_at, done, learned, remaining, branch, commit_id \
             FROM item_progress WHERE item = ?1 ORDER BY revision",
        )
        .bind(name.as_str())
        .fetch_all(&self.pool)
        .await
        .map_err(unreadable)?;
        let result: Option<ResultRow> = sqlx::query_as(
            "SELECT name, result_summary, result_commit, result_check_output \
             FROM items WHERE name = ?1 AND result_summary IS NOT NULL",
        )
        .bind(name.as_str())
        .fetch_optional(&self.pool)
        .await
        .map_err(unreadable)?;
        Ok(Some(Detail {
            item: stored.item,
            progress: progress
                .into_iter()
                .map(ProgressRow::into_entry)
                .collect::<Result<_, _>>()
                .map_err(corrupt)?,
            result: result
                .map(ResultRow::into_result)
                .transpose()
                .map_err(corrupt)?,
        }))
    }

    async fn list(&self) -> Result<Vec<Stored>, ItemStoreError> {
        let rows: Vec<ItemRow> = sqlx::query_as(select!("ORDER BY name"))
            .fetch_all(&self.pool)
            .await
            .map_err(unreadable)?;
        rows.into_iter()
            .map(ItemRow::into_stored)
            .collect::<Result<_, _>>()
            .map_err(corrupt)
    }

    async fn insert(&self, item: &Item) -> Result<(), InsertError> {
        bind(
            sqlx::query(
                "INSERT INTO items (name, title, verifies, tags, outcome, why, repo, base_commit, paths, out_of_scope, checks, \
                 judge, parent, needs, reworks, decision, added_at, state, plume, claimed_at, renewed_at, \
                 expires_at, done_at, revision, given_up_by, paused_at) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, \
                 ?21, ?22, ?23, ?24, ?25, ?26)",
            ),
            item,
            Revision::FIRST,
        )
        .execute(&self.pool)
        .await
        .map(|_| ())
        .map_err(|error| {
            if let sqlx::Error::Database(db) = &error
                && db.is_unique_violation()
            {
                InsertError::AlreadyExists
            } else {
                InsertError::Unavailable(fault(error))
            }
        })
    }

    async fn update(&self, item: &Item, expected: Revision) -> Result<(), UpdateError> {
        replace(item, expected)
            .execute(&self.pool)
            .await
            .map_err(unwritable)
            .and_then(|done| applied(done.rows_affected()))
    }

    async fn take(
        &self,
        item: &Item,
        plume: &PlumeName,
        now: UnixMillis,
        expected: Revision,
    ) -> Result<(), TakeError> {
        let mut transaction = self
            .pool
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(untakeable)?;
        let holding: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM items WHERE state = 'claimed' AND plume = ?1 AND expires_at > ?2)",
        )
        .bind(plume.as_str())
        .bind(now.get())
        .fetch_one(&mut *transaction)
        .await
        .map_err(untakeable)?;
        if holding {
            return Err(TakeError::AlreadyHolding);
        }
        let taken = replace(item, expected)
            .execute(&mut *transaction)
            .await
            .map_err(untakeable)?;
        if taken.rows_affected() != 1 {
            return Err(TakeError::Stale);
        }
        transaction.commit().await.map_err(untakeable)
    }

    async fn append_progress(
        &self,
        name: &ItemName,
        entry: &ProgressEntry,
        expected: Revision,
    ) -> Result<(), UpdateError> {
        let note = &entry.note;
        let mut transaction = self.pool.begin().await.map_err(unwritable)?;
        let bumped = sqlx::query(
            "UPDATE items SET revision = revision + 1 WHERE name = ?1 AND revision = ?2",
        )
        .bind(name.as_str())
        .bind(row::revision_column(expected))
        .execute(&mut *transaction)
        .await
        .map_err(unwritable)?;
        applied(bumped.rows_affected())?;
        sqlx::query(
            "INSERT INTO item_progress (item, revision, plume, logged_at, done, learned, remaining, branch, commit_id) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        )
        .bind(name.as_str())
        .bind(row::revision_column(expected.next()))
        .bind(entry.by.as_str())
        .bind(entry.at.get())
        .bind(note.done.as_str())
        .bind(note.learned.as_ref().map(Prose::as_str))
        .bind(note.left.as_ref().map(Prose::as_str))
        .bind(note.branch.as_ref().map(BranchName::as_str))
        .bind(note.commit.as_ref().map(CommitId::as_str))
        .execute(&mut *transaction)
        .await
        .map_err(unwritable)?;
        transaction.commit().await.map_err(unwritable)
    }

    async fn record_result(
        &self,
        name: &ItemName,
        result: &WorkResult,
        expected: Revision,
    ) -> Result<(), UpdateError> {
        sqlx::query(
            "UPDATE items SET result_summary = ?3, result_commit = ?4, result_check_output = ?5, \
             revision = revision + 1 WHERE name = ?1 AND revision = ?2",
        )
        .bind(name.as_str())
        .bind(row::revision_column(expected))
        .bind(result.summary.as_str())
        .bind(result.final_commit.as_ref().map(CommitId::as_str))
        .bind(result.check_output.as_ref().map(CheckOutput::as_str))
        .execute(&self.pool)
        .await
        .map_err(unwritable)
        .and_then(|done| applied(done.rows_affected()))
    }
}
