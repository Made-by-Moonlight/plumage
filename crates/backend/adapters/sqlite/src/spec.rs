use plumage_backend_app::{ItemStoreError, SpecStore, UpdateError};
use plumage_kernel::{
    BuiltDifferently, ItemName, Line, PlumeName, ProjectId, Settlement, SpecCause, SpecLine,
    SpecLineId, SpecWording, UnixMillis, WorkId,
};

use crate::row::{CorruptRow, bad_name, bad_text};
use crate::{SqliteItemStore, corrupt, unreadable, unwritable};

#[derive(Debug, sqlx::FromRow)]
struct BuiltRow {
    line: i64,
    item: String,
    by_name: String,
    at: i64,
    how: String,
    settled_kind: String,
    settled_name: String,
}

impl BuiltRow {
    fn into_built(self, work: &WorkId) -> Result<BuiltDifferently, CorruptRow> {
        let row = format!("{work}/s{}/{}", self.line, self.item);
        Ok(BuiltDifferently {
            line: SpecLineId::of(work, number(&row, self.line)?),
            item: ItemName::parse(&self.item).map_err(bad_name(&row, "item"))?,
            by: PlumeName::parse(&self.by_name).map_err(bad_name(&row, "by_name"))?,
            at: UnixMillis::new(self.at),
            how: Line::parse(&self.how).map_err(bad_text(&row, "how"))?,
            settled: Settlement::from_parts(&self.settled_kind, &self.settled_name).map_err(
                |source| CorruptRow::SpecCause {
                    row: row.clone(),
                    source,
                },
            )?,
        })
    }
}

#[derive(Debug, sqlx::FromRow)]
struct WordingRow {
    line: i64,
    position: i64,
    by_name: String,
    at: i64,
    text: String,
    cause_kind: String,
    cause_name: String,
}

fn number(row: &str, raw: i64) -> Result<u32, CorruptRow> {
    u32::try_from(raw).map_err(|source| CorruptRow::Number {
        row: row.to_owned(),
        source,
    })
}

impl WordingRow {
    fn into_wording(self, work: &WorkId) -> Result<SpecWording, CorruptRow> {
        let row = format!("{work}/s{}/{}", self.line, self.position);
        Ok(SpecWording {
            by: PlumeName::parse(&self.by_name).map_err(bad_name(&row, "by_name"))?,
            at: UnixMillis::new(self.at),
            text: Line::parse(&self.text).map_err(bad_text(&row, "text"))?,
            cause: SpecCause::from_parts(&self.cause_kind, &self.cause_name).map_err(|source| {
                CorruptRow::SpecCause {
                    row: row.clone(),
                    source,
                }
            })?,
        })
    }
}

fn assembled(work: &WorkId, rows: Vec<WordingRow>) -> Result<Vec<SpecLine>, CorruptRow> {
    let mut lines: Vec<SpecLine> = Vec::new();
    for row in rows {
        let line = row.line;
        let at = row.position;
        let wording = row.into_wording(work)?;
        if at == 0 {
            lines.push(SpecLine {
                id: SpecLineId::of(work, number(&format!("{work}/s{line}"), line)?),
                first: wording,
                rewrites: Vec::new(),
            });
        } else if let Some(open) = lines.last_mut() {
            open.rewrites.push(wording);
        }
    }
    Ok(lines)
}

impl SpecStore for SqliteItemStore {
    async fn spec(
        &self,
        project: &ProjectId,
        work: &WorkId,
    ) -> Result<Vec<SpecLine>, ItemStoreError> {
        let rows = sqlx::query_as::<_, WordingRow>(
            "SELECT line, position, by_name, at, text, cause_kind, cause_name \
             FROM spec_wordings WHERE project = ?1 AND work = ?2 ORDER BY line, position",
        )
        .bind(project.as_str())
        .bind(work.as_str())
        .fetch_all(&self.pool)
        .await
        .map_err(unreadable)?;
        assembled(work, rows).map_err(corrupt)
    }

    async fn add_spec_line(&self, project: &ProjectId, line: &SpecLine) -> Result<(), UpdateError> {
        let mut transaction = self
            .pool
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(unwritable)?;
        for (position, wording) in (0_i64..).zip(line.wordings()) {
            let after = (position > 0).then_some(position - 1);
            let inserted = insert(
                &mut transaction,
                project,
                &line.id,
                position,
                wording,
                after,
            )
            .await?;
            if !inserted {
                return Err(UpdateError::Stale);
            }
        }
        transaction.commit().await.map_err(unwritable)
    }

    async fn add_spec_rewrite(
        &self,
        project: &ProjectId,
        line: &SpecLineId,
        held: usize,
        wording: &SpecWording,
    ) -> Result<(), UpdateError> {
        let position = i64::try_from(held + 1).map_err(|_huge| UpdateError::Stale)?;
        let mut transaction = self
            .pool
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(unwritable)?;
        let inserted = insert(
            &mut transaction,
            project,
            line,
            position,
            wording,
            Some(position - 1),
        )
        .await?;
        if !inserted {
            return Err(UpdateError::Stale);
        }
        transaction.commit().await.map_err(unwritable)
    }

    async fn built_differently(
        &self,
        project: &ProjectId,
        work: &WorkId,
    ) -> Result<Vec<BuiltDifferently>, ItemStoreError> {
        let rows = sqlx::query_as::<_, BuiltRow>(
            "SELECT line, item, by_name, at, how, settled_kind, settled_name \
             FROM spec_built_differently WHERE project = ?1 AND work = ?2 ORDER BY at, line, item",
        )
        .bind(project.as_str())
        .bind(work.as_str())
        .fetch_all(&self.pool)
        .await
        .map_err(unreadable)?;
        rows.into_iter()
            .map(|row| row.into_built(work))
            .collect::<Result<_, _>>()
            .map_err(corrupt)
    }

    async fn add_built_differently(
        &self,
        project: &ProjectId,
        built: &BuiltDifferently,
    ) -> Result<(), UpdateError> {
        let (kind, name) = built.settled.parts();
        let done = sqlx::query(
            "INSERT INTO spec_built_differently \
             (project, work, line, item, by_name, at, how, settled_kind, settled_name) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9) \
             ON CONFLICT DO NOTHING",
        )
        .bind(project.as_str())
        .bind(built.line.work().as_str())
        .bind(i64::from(built.line.number()))
        .bind(built.item.as_str())
        .bind(built.by.as_str())
        .bind(built.at.get())
        .bind(built.how.as_str())
        .bind(kind)
        .bind(name)
        .execute(&self.pool)
        .await
        .map_err(unwritable)?;
        if done.rows_affected() == 1 {
            Ok(())
        } else {
            Err(UpdateError::Stale)
        }
    }
}

async fn insert(
    transaction: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    project: &ProjectId,
    line: &SpecLineId,
    position: i64,
    wording: &SpecWording,
    after: Option<i64>,
) -> Result<bool, UpdateError> {
    let (kind, name) = wording.cause.parts();
    let done = sqlx::query(
        "INSERT INTO spec_wordings (project, work, line, position, by_name, at, text, cause_kind, cause_name) \
         SELECT ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9 \
         WHERE (?10 IS NULL OR EXISTS (SELECT 1 FROM spec_wordings WHERE project = ?1 AND work = ?2 \
         AND line = ?3 AND position = ?10)) ON CONFLICT DO NOTHING",
    )
    .bind(project.as_str())
    .bind(line.work().as_str())
    .bind(i64::from(line.number()))
    .bind(position)
    .bind(wording.by.as_str())
    .bind(wording.at.get())
    .bind(wording.text.as_str())
    .bind(kind)
    .bind(name)
    .bind(after)
    .execute(&mut **transaction)
    .await
    .map_err(unwritable)?;
    Ok(done.rows_affected() == 1)
}
