use plumage_backend_app::{ItemStoreError, UpdateError, WorkWaitStore};
use plumage_kernel::{ProjectId, WorkId, WorkRef, WorkWait};

use crate::row::{CorruptRow, bad_name};
use crate::{PgItemStore, corrupt, unreadable, unwritable};

#[derive(Debug, sqlx::FromRow)]
struct WaitRow {
    project: String,
    work: String,
    needs_project: String,
    needs_work: String,
}

fn feature(row: &str, project: &str, work: &str) -> Result<WorkRef, CorruptRow> {
    Ok(WorkRef {
        project: ProjectId::parse(project).map_err(bad_name(row, "project"))?,
        work: WorkId::parse(work).map_err(bad_name(row, "work"))?,
    })
}

impl WaitRow {
    fn into_wait(self) -> Result<WorkWait, CorruptRow> {
        let row = format!(
            "{}/{} -> {}/{}",
            self.project, self.work, self.needs_project, self.needs_work
        );
        Ok(WorkWait {
            work: feature(&row, &self.project, &self.work)?,
            needs: feature(&row, &self.needs_project, &self.needs_work)?,
        })
    }
}

pub(crate) async fn all(
    executor: impl sqlx::Executor<'_, Database = sqlx::Postgres>,
) -> Result<Vec<WorkWait>, ItemStoreError> {
    let rows = sqlx::query_as::<_, WaitRow>(
        "SELECT project, work, needs_project, needs_work FROM work_waits \
         ORDER BY project, work, needs_project, needs_work",
    )
    .fetch_all(executor)
    .await
    .map_err(unreadable)?;
    rows.into_iter()
        .map(WaitRow::into_wait)
        .collect::<Result<_, _>>()
        .map_err(corrupt)
}

impl WorkWaitStore for PgItemStore {
    async fn work_waits(&self) -> Result<Vec<WorkWait>, ItemStoreError> {
        all(&self.pool).await
    }

    async fn add_work_wait(&self, wait: &WorkWait, held: &[WorkWait]) -> Result<(), UpdateError> {
        let mut transaction = self.pool.begin().await.map_err(unwritable)?;
        sqlx::query("LOCK TABLE work_waits IN SHARE ROW EXCLUSIVE MODE")
            .execute(&mut *transaction)
            .await
            .map_err(unwritable)?;
        let kept = all(&mut *transaction)
            .await
            .map_err(|ItemStoreError::Unavailable(fault)| UpdateError::Unavailable(fault))?;
        if kept.len() != held.len() || !held.iter().all(|link| kept.contains(link)) {
            return Err(UpdateError::Stale);
        }
        sqlx::query(
            "INSERT INTO work_waits (project, work, needs_project, needs_work) \
             VALUES ($1, $2, $3, $4) ON CONFLICT DO NOTHING",
        )
        .bind(wait.work.project.as_str())
        .bind(wait.work.work.as_str())
        .bind(wait.needs.project.as_str())
        .bind(wait.needs.work.as_str())
        .execute(&mut *transaction)
        .await
        .map_err(unwritable)?;
        transaction.commit().await.map_err(unwritable)
    }

    async fn remove_work_wait(&self, wait: &WorkWait) -> Result<bool, ItemStoreError> {
        let done = sqlx::query(
            "DELETE FROM work_waits \
             WHERE project = $1 AND work = $2 AND needs_project = $3 AND needs_work = $4",
        )
        .bind(wait.work.project.as_str())
        .bind(wait.work.work.as_str())
        .bind(wait.needs.project.as_str())
        .bind(wait.needs.work.as_str())
        .execute(&self.pool)
        .await
        .map_err(unreadable)?;
        Ok(done.rows_affected() == 1)
    }
}
