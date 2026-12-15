mod row;

use std::str::FromStr;
use std::time::Duration;

use plumage_backend_app::{InsertError, ItemStore, ItemStoreError, Revision, Stored, UpdateError};
use plumage_backend_domain::Item;
use plumage_kernel::{Fault, ItemName};
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions};
use sqlx::{SqlitePool, migrate::MigrateError};

use row::{Columns, ItemRow};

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
        concat!("SELECT name, title, verifies, tags, added_at, state, plume, claimed_at, renewed_at, expires_at, done_at, revision FROM items ", $rest)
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

impl ItemStore for SqliteItemStore {
    async fn get(&self, name: &ItemName) -> Result<Option<Stored>, ItemStoreError> {
        let row: Option<ItemRow> = sqlx::query_as(select!("WHERE name = ?1"))
            .bind(name.as_str())
            .fetch_optional(&self.pool)
            .await
            .map_err(|error| ItemStoreError::Unavailable(fault(error)))?;
        row.map(ItemRow::into_stored)
            .transpose()
            .map_err(|corrupt| ItemStoreError::Unavailable(Fault::new(corrupt)))
    }

    async fn list(&self) -> Result<Vec<Stored>, ItemStoreError> {
        let rows: Vec<ItemRow> = sqlx::query_as(select!("ORDER BY name"))
            .fetch_all(&self.pool)
            .await
            .map_err(|error| ItemStoreError::Unavailable(fault(error)))?;
        rows.into_iter()
            .map(ItemRow::into_stored)
            .collect::<Result<_, _>>()
            .map_err(|corrupt| ItemStoreError::Unavailable(Fault::new(corrupt)))
    }

    async fn insert(&self, item: &Item) -> Result<(), InsertError> {
        let c = Columns::of(item);
        sqlx::query(
            "INSERT INTO items (name, title, verifies, tags, added_at, state, plume, claimed_at, renewed_at, expires_at, done_at, revision) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
        )
        .bind(c.name)
        .bind(c.title)
        .bind(c.verifies)
        .bind(c.tags)
        .bind(c.added_at)
        .bind(c.state)
        .bind(c.plume)
        .bind(c.claimed_at)
        .bind(c.renewed_at)
        .bind(c.expires_at)
        .bind(c.done_at)
        .bind(row::revision_column(Revision::FIRST))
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
        let c = Columns::of(item);
        let done = sqlx::query(
            "UPDATE items SET title = ?2, verifies = ?3, tags = ?4, added_at = ?5, state = ?6, plume = ?7, \
             claimed_at = ?8, renewed_at = ?9, expires_at = ?10, done_at = ?11, revision = revision + 1 \
             WHERE name = ?1 AND revision = ?12",
        )
        .bind(c.name)
        .bind(c.title)
        .bind(c.verifies)
        .bind(c.tags)
        .bind(c.added_at)
        .bind(c.state)
        .bind(c.plume)
        .bind(c.claimed_at)
        .bind(c.renewed_at)
        .bind(c.expires_at)
        .bind(c.done_at)
        .bind(row::revision_column(expected))
        .execute(&self.pool)
        .await
        .map_err(|error| UpdateError::Unavailable(fault(error)))?;
        if done.rows_affected() == 1 {
            Ok(())
        } else {
            Err(UpdateError::Stale)
        }
    }
}
