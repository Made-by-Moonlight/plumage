use plumage_backend_app::{
    Detail, InsertError, ItemStore, ItemStoreError, Revision, Stored, TakeError, UpdateError,
};
use plumage_backend_domain::{Item, ProgressEntry, WorkResult};
use plumage_backend_postgres::PgItemStore;
use plumage_backend_sqlite::SqliteItemStore;
use plumage_kernel::{ItemName, PlumeName, UnixMillis};

pub enum AnyStore {
    Sqlite(SqliteItemStore),
    Postgres(PgItemStore),
}

#[derive(Debug, thiserror::Error)]
pub enum OpenStoreError {
    #[error("{0:?} is neither a sqlite:// nor a postgres:// URL")]
    UnknownScheme(String),
    #[error("could not open SQLite")]
    Sqlite(#[source] plumage_backend_sqlite::OpenError),
    #[error("could not open Postgres")]
    Postgres(#[source] plumage_backend_postgres::OpenError),
}

impl AnyStore {
    pub async fn open(url: &str) -> Result<Self, OpenStoreError> {
        if url.starts_with("sqlite:") {
            SqliteItemStore::open(url)
                .await
                .map(AnyStore::Sqlite)
                .map_err(OpenStoreError::Sqlite)
        } else if url.starts_with("postgres:") || url.starts_with("postgresql:") {
            PgItemStore::open(url)
                .await
                .map(AnyStore::Postgres)
                .map_err(OpenStoreError::Postgres)
        } else {
            Err(OpenStoreError::UnknownScheme(url.to_owned()))
        }
    }
}

impl ItemStore for AnyStore {
    async fn get(&self, name: &ItemName) -> Result<Option<Stored>, ItemStoreError> {
        match self {
            AnyStore::Sqlite(store) => store.get(name).await,
            AnyStore::Postgres(store) => store.get(name).await,
        }
    }

    async fn detail(&self, name: &ItemName) -> Result<Option<Detail>, ItemStoreError> {
        match self {
            AnyStore::Sqlite(store) => store.detail(name).await,
            AnyStore::Postgres(store) => store.detail(name).await,
        }
    }

    async fn list(&self) -> Result<Vec<Stored>, ItemStoreError> {
        match self {
            AnyStore::Sqlite(store) => store.list().await,
            AnyStore::Postgres(store) => store.list().await,
        }
    }

    async fn insert(&self, item: &Item) -> Result<(), InsertError> {
        match self {
            AnyStore::Sqlite(store) => store.insert(item).await,
            AnyStore::Postgres(store) => store.insert(item).await,
        }
    }

    async fn update(&self, item: &Item, expected: Revision) -> Result<(), UpdateError> {
        match self {
            AnyStore::Sqlite(store) => store.update(item, expected).await,
            AnyStore::Postgres(store) => store.update(item, expected).await,
        }
    }

    async fn take(
        &self,
        item: &Item,
        plume: &PlumeName,
        now: UnixMillis,
        expected: Revision,
    ) -> Result<(), TakeError> {
        match self {
            AnyStore::Sqlite(store) => store.take(item, plume, now, expected).await,
            AnyStore::Postgres(store) => store.take(item, plume, now, expected).await,
        }
    }

    async fn append_progress(
        &self,
        name: &ItemName,
        entry: &ProgressEntry,
        expected: Revision,
    ) -> Result<(), UpdateError> {
        match self {
            AnyStore::Sqlite(store) => store.append_progress(name, entry, expected).await,
            AnyStore::Postgres(store) => store.append_progress(name, entry, expected).await,
        }
    }

    async fn record_result(
        &self,
        name: &ItemName,
        result: &WorkResult,
        expected: Revision,
    ) -> Result<(), UpdateError> {
        match self {
            AnyStore::Sqlite(store) => store.record_result(name, result, expected).await,
            AnyStore::Postgres(store) => store.record_result(name, result, expected).await,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{AnyStore, OpenStoreError};

    #[tokio::test]
    async fn rejects_unknown_database_urls() {
        assert!(matches!(
            AnyStore::open("mysql://localhost/board").await,
            Err(OpenStoreError::UnknownScheme(_))
        ));
    }
}
