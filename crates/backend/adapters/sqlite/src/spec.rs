use plumage_backend_app::{ItemStoreError, SpecStore, UpdateError};
use plumage_kernel::{
    Line, PlumeName, SpecCause, SpecLine, SpecLineId, SpecWording, UnixMillis, WorkId,
};

use crate::row::{CorruptRow, bad_name, bad_text};
use crate::{SqliteItemStore, corrupt, unreadable, unwritable};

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
    async fn spec(&self, work: &WorkId) -> Result<Vec<SpecLine>, ItemStoreError> {
        let rows = sqlx::query_as::<_, WordingRow>(
            "SELECT line, position, by_name, at, text, cause_kind, cause_name \
             FROM spec_wordings WHERE work = ?1 ORDER BY line, position",
        )
        .bind(work.as_str())
        .fetch_all(&self.pool)
        .await
        .map_err(unreadable)?;
        assembled(work, rows).map_err(corrupt)
    }

    async fn add_spec_line(&self, line: &SpecLine) -> Result<(), UpdateError> {
        let inserted = insert(self, &line.id, 0, &line.first, None).await?;
        let mut position = 0;
        for rewrite in &line.rewrites {
            position += 1;
            insert(self, &line.id, position, rewrite, Some(position - 1)).await?;
        }
        if inserted {
            Ok(())
        } else {
            Err(UpdateError::Stale)
        }
    }

    async fn add_spec_rewrite(
        &self,
        line: &SpecLineId,
        held: usize,
        wording: &SpecWording,
    ) -> Result<(), UpdateError> {
        let position = i64::try_from(held + 1).map_err(|_huge| UpdateError::Stale)?;
        let inserted = insert(self, line, position, wording, Some(position - 1)).await?;
        if inserted {
            Ok(())
        } else {
            Err(UpdateError::Stale)
        }
    }
}

async fn insert(
    store: &SqliteItemStore,
    line: &SpecLineId,
    position: i64,
    wording: &SpecWording,
    after: Option<i64>,
) -> Result<bool, UpdateError> {
    let (kind, name) = wording.cause.parts();
    let done = sqlx::query(
        "INSERT INTO spec_wordings (work, line, position, by_name, at, text, cause_kind, cause_name) \
         SELECT ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8 \
         WHERE (?9 IS NULL OR EXISTS (SELECT 1 FROM spec_wordings WHERE work = ?1 AND line = ?2 \
         AND position = ?9)) ON CONFLICT DO NOTHING",
    )
    .bind(line.work().as_str())
    .bind(i64::from(line.number()))
    .bind(position)
    .bind(wording.by.as_str())
    .bind(wording.at.get())
    .bind(wording.text.as_str())
    .bind(kind)
    .bind(name)
    .bind(after)
    .execute(&store.pool)
    .await
    .map_err(unwritable)?;
    Ok(done.rows_affected() == 1)
}
