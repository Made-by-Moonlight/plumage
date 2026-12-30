use plumage_backend_app::{Change, ChatWriteError, ItemStoreError, SuspensionWrite, UpdateError};
use plumage_kernel::{PastSuspension, PlumeName, ProjectId, Suspension, UnixMillis};
use sqlx::SqliteConnection;

use crate::chat::{corrupt_chat, has_project, unwritable_chat};
use crate::row::{CorruptRow, bad_name};
use crate::{SqliteItemStore, apply_in, corrupt, unreadable};

#[derive(Debug, sqlx::FromRow)]
struct Row {
    by_name: String,
    at: i64,
    ends_sessions: bool,
    ended_by: Option<String>,
    ended_at: Option<i64>,
}

impl Row {
    fn read(self, project: &ProjectId) -> Result<PastSuspension, CorruptRow> {
        let row = format!("{project}/suspensions");
        let ended = match (self.ended_by, self.ended_at) {
            (Some(by), Some(at)) => Some((
                PlumeName::parse(&by).map_err(bad_name(&row, "ended_by"))?,
                UnixMillis::new(at),
            )),
            (_, None) | (None, _) => None,
        };
        Ok(PastSuspension {
            suspension: Suspension {
                by: PlumeName::parse(&self.by_name).map_err(bad_name(&row, "by_name"))?,
                at: UnixMillis::new(self.at),
                ends_sessions: self.ends_sessions,
            },
            ended,
        })
    }
}

pub async fn read(
    store: &SqliteItemStore,
    project: &ProjectId,
) -> Result<Vec<PastSuspension>, ItemStoreError> {
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT by_name, at, ends_sessions, ended_by, ended_at FROM project_suspensions \
         WHERE project = ?1 ORDER BY number",
    )
    .bind(project.as_str())
    .fetch_all(&store.pool)
    .await
    .map_err(unreadable)?;
    rows.into_iter()
        .map(|row| row.read(project))
        .collect::<Result<_, _>>()
        .map_err(corrupt)
}

pub async fn write(
    store: &SqliteItemStore,
    project: &ProjectId,
    expected: Option<&Suspension>,
    write: &SuspensionWrite,
    items: &[Change],
) -> Result<(), ChatWriteError> {
    let mut transaction = store
        .pool
        .begin_with("BEGIN IMMEDIATE")
        .await
        .map_err(unwritable_chat)?;
    if !has_project(&mut transaction, project).await? {
        return Err(ChatWriteError::UnknownProject);
    }
    if now(&mut transaction, project).await?.as_ref() != expected {
        return Err(ChatWriteError::Changed);
    }
    match write {
        SuspensionWrite::Begin(suspension) => {
            sqlx::query(
                "INSERT INTO project_suspensions (project, number, by_name, at, ends_sessions) \
                 SELECT ?1, COALESCE(MAX(number), 0) + 1, ?2, ?3, ?4 \
                 FROM project_suspensions WHERE project = ?1",
            )
            .bind(project.as_str())
            .bind(suspension.by.as_str())
            .bind(suspension.at.get())
            .bind(suspension.ends_sessions)
            .execute(&mut *transaction)
            .await
            .map_err(unwritable_chat)?;
        }
        SuspensionWrite::EndSessions => {
            sqlx::query(
                "UPDATE project_suspensions SET ends_sessions = ?2 \
                 WHERE project = ?1 AND ended_at IS NULL",
            )
            .bind(project.as_str())
            .bind(true)
            .execute(&mut *transaction)
            .await
            .map_err(unwritable_chat)?;
        }
        SuspensionWrite::TakeUp { by, at } => {
            sqlx::query(
                "UPDATE project_suspensions SET ended_by = ?2, ended_at = ?3 \
                 WHERE project = ?1 AND ended_at IS NULL",
            )
            .bind(project.as_str())
            .bind(by.as_str())
            .bind(at.get())
            .execute(&mut *transaction)
            .await
            .map_err(unwritable_chat)?;
        }
    }
    apply_in(&mut transaction, items)
        .await
        .map_err(|error| match error {
            UpdateError::Stale => ChatWriteError::Changed,
            UpdateError::Unavailable(fault) => ChatWriteError::Unavailable(fault),
        })?;
    sqlx::query("UPDATE items SET revision = revision + 1 WHERE project = ?1")
        .bind(project.as_str())
        .execute(&mut *transaction)
        .await
        .map_err(unwritable_chat)?;
    transaction.commit().await.map_err(unwritable_chat)
}

async fn now(
    connection: &mut SqliteConnection,
    project: &ProjectId,
) -> Result<Option<Suspension>, ChatWriteError> {
    let row: Option<Row> = sqlx::query_as(
        "SELECT by_name, at, ends_sessions, ended_by, ended_at FROM project_suspensions \
         WHERE project = ?1 AND ended_at IS NULL",
    )
    .bind(project.as_str())
    .fetch_optional(connection)
    .await
    .map_err(unwritable_chat)?;
    Ok(row
        .map(|row| row.read(project))
        .transpose()
        .map_err(corrupt_chat)?
        .map(|past| past.suspension))
}
