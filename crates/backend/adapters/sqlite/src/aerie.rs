use plumage_backend_app::{AerieStore, ItemStoreError};
use plumage_kernel::{AerieAct, AerieKind, AerieSwitches, Line, ProjectId, UnixMillis};

use crate::row::{CorruptRow, bad_text};
use crate::{SqliteItemStore, corrupt, unreadable};

#[derive(Debug, sqlx::FromRow)]
struct ActRow {
    kind: String,
    at: i64,
    woken_by: String,
    did: String,
    why: String,
}

fn kind_of(row: &str, slug: &str) -> Result<AerieKind, CorruptRow> {
    AerieKind::from_slug(slug).ok_or_else(|| CorruptRow::Aerie {
        row: row.to_owned(),
        value: slug.to_owned(),
    })
}

impl ActRow {
    fn read(self, project: &ProjectId) -> Result<AerieAct, CorruptRow> {
        let row = format!("{project}/aerie");
        Ok(AerieAct {
            kind: kind_of(&row, &self.kind)?,
            at: UnixMillis::new(self.at),
            woken_by: Line::parse(&self.woken_by).map_err(bad_text(&row, "woken_by"))?,
            did: Line::parse(&self.did).map_err(bad_text(&row, "did"))?,
            why: Line::parse(&self.why).map_err(bad_text(&row, "why"))?,
        })
    }
}

impl AerieStore for SqliteItemStore {
    async fn aerie_switches(&self, project: &ProjectId) -> Result<AerieSwitches, ItemStoreError> {
        let kept: Vec<String> = sqlx::query_scalar("SELECT kind FROM aerie_off WHERE project = ?1")
            .bind(project.as_str())
            .fetch_all(&self.pool)
            .await
            .map_err(unreadable)?;
        let row = format!("{project}/aerie");
        kept.iter()
            .map(|slug| kind_of(&row, slug))
            .collect::<Result<Vec<_>, _>>()
            .map(AerieSwitches::turned_off)
            .map_err(corrupt)
    }

    async fn set_aerie_allowed(
        &self,
        project: &ProjectId,
        kind: AerieKind,
        allowed: bool,
    ) -> Result<(), ItemStoreError> {
        let query = if allowed {
            "DELETE FROM aerie_off WHERE project = ?1 AND kind = ?2"
        } else {
            "INSERT INTO aerie_off (project, kind) VALUES (?1, ?2) ON CONFLICT DO NOTHING"
        };
        sqlx::query(query)
            .bind(project.as_str())
            .bind(kind.slug())
            .execute(&self.pool)
            .await
            .map(|_done| ())
            .map_err(unreadable)
    }

    async fn record_aerie_act(
        &self,
        project: &ProjectId,
        act: &AerieAct,
    ) -> Result<bool, ItemStoreError> {
        let done = sqlx::query(
            "INSERT INTO aerie_acts (project, kind, at, woken_by, did, why) \
             SELECT ?1, ?2, ?3, ?4, ?5, ?6 \
             WHERE NOT EXISTS (SELECT 1 FROM aerie_off WHERE project = ?1 AND kind = ?2)",
        )
        .bind(project.as_str())
        .bind(act.kind.slug())
        .bind(act.at.get())
        .bind(act.woken_by.as_str())
        .bind(act.did.as_str())
        .bind(act.why.as_str())
        .execute(&self.pool)
        .await
        .map_err(unreadable)?;
        Ok(done.rows_affected() == 1)
    }

    async fn aerie_acts(
        &self,
        project: &ProjectId,
        most: usize,
    ) -> Result<Vec<AerieAct>, ItemStoreError> {
        let limit = i64::try_from(most).unwrap_or(i64::MAX);
        let rows: Vec<ActRow> = sqlx::query_as(
            "SELECT kind, at, woken_by, did, why FROM aerie_acts WHERE project = ?1 \
             ORDER BY id DESC LIMIT ?2",
        )
        .bind(project.as_str())
        .bind(limit)
        .fetch_all(&self.pool)
        .await
        .map_err(unreadable)?;
        rows.into_iter()
            .map(|row| row.read(project))
            .collect::<Result<_, _>>()
            .map_err(corrupt)
    }
}
