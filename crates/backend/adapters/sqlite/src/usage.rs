use plumage_backend_app::{ItemStoreError, UsageStore};
use plumage_backend_domain::{DesignUsage, LandedPictures, MarkedStep, ModelPrice, SessionUsage};
use plumage_kernel::{ItemName, Line, Micros, PlumeName, StepKind, TokenUsage, UnixMillis, WorkId};

use crate::row::{CorruptRow, bad_name, bad_text};
use crate::{SqliteItemStore, corrupt, unreadable};

fn landed_from(rows: Vec<(String, String, i64)>) -> Result<Vec<LandedPictures>, ItemStoreError> {
    let mut landed: Vec<LandedPictures> = Vec::new();
    for (item, path, at) in rows {
        let name = ItemName::parse(&item)
            .map_err(bad_name(&item, "item"))
            .map_err(corrupt)?;
        let picture = Line::parse(&path)
            .map_err(bad_text(&item, "path"))
            .map_err(corrupt)?;
        match landed.iter_mut().find(|one| one.item == name) {
            Some(one) => one.pictures.push(picture),
            None => landed.push(LandedPictures {
                item: name,
                at: UnixMillis::new(at),
                pictures: vec![picture],
            }),
        }
    }
    Ok(landed)
}

#[derive(Debug, sqlx::FromRow)]
struct UsageRow {
    item: String,
    plume: String,
    session: String,
    started_at: i64,
    ended_at: Option<i64>,
    harness: String,
    model: Option<String>,
    input_tokens: Option<i64>,
    output_tokens: Option<i64>,
    cache_read_tokens: Option<i64>,
    cache_write_tokens: Option<i64>,
}

#[derive(Debug, sqlx::FromRow)]
struct DesignRow {
    work: String,
    plume: String,
    session: String,
    started_at: i64,
    ended_at: Option<i64>,
    harness: String,
    model: Option<String>,
    input_tokens: Option<i64>,
    output_tokens: Option<i64>,
    cache_read_tokens: Option<i64>,
    cache_write_tokens: Option<i64>,
}

#[derive(Debug, sqlx::FromRow)]
struct StepRow {
    kind: String,
    started_at: i64,
    ended_at: Option<i64>,
}

impl StepRow {
    fn into_step(self, item: &ItemName) -> Result<MarkedStep, CorruptRow> {
        let row = format!("{item}/{}", self.started_at);
        let kind = StepKind::named(&self.kind).ok_or_else(|| CorruptRow::StepKind {
            row,
            kind: self.kind.clone(),
        })?;
        Ok(MarkedStep {
            kind,
            started_at: UnixMillis::new(self.started_at),
            ended_at: self.ended_at.map(UnixMillis::new),
        })
    }
}

#[derive(Debug, sqlx::FromRow)]
struct PriceRow {
    model: String,
    input_micros: i64,
    output_micros: i64,
    cache_read_micros: Option<i64>,
    cache_write_micros: Option<i64>,
    set_at: i64,
}

fn count(row: &str, column: &'static str, value: i64) -> Result<u64, CorruptRow> {
    u64::try_from(value).map_err(|source| CorruptRow::Count {
        row: row.to_owned(),
        column,
        source,
    })
}

fn tokens_of(row: &str, columns: [Option<i64>; 4]) -> Result<Option<TokenUsage>, CorruptRow> {
    match columns {
        [
            Some(input),
            Some(output),
            Some(cache_read),
            Some(cache_write),
        ] => Ok(Some(TokenUsage {
            input: count(row, "input_tokens", input)?,
            output: count(row, "output_tokens", output)?,
            cache_read: count(row, "cache_read_tokens", cache_read)?,
            cache_write: count(row, "cache_write_tokens", cache_write)?,
        })),
        _ => Ok(None),
    }
}

fn column(value: u64) -> i64 {
    i64::try_from(value).unwrap_or(i64::MAX)
}

impl UsageRow {
    fn into_usage(self) -> Result<SessionUsage, CorruptRow> {
        let row = format!("{}/{}", self.item, self.session);
        let usage = tokens_of(
            &row,
            [
                self.input_tokens,
                self.output_tokens,
                self.cache_read_tokens,
                self.cache_write_tokens,
            ],
        )?;
        Ok(SessionUsage {
            item: ItemName::parse(&self.item).map_err(bad_name(&row, "item"))?,
            plume: PlumeName::parse(&self.plume).map_err(bad_name(&row, "plume"))?,
            session: self.session,
            started_at: UnixMillis::new(self.started_at),
            ended_at: self.ended_at.map(UnixMillis::new),
            harness: self.harness,
            model: self.model,
            usage,
        })
    }
}

impl DesignRow {
    fn into_usage(self) -> Result<DesignUsage, CorruptRow> {
        let row = format!("{}/{}", self.work, self.session);
        let usage = tokens_of(
            &row,
            [
                self.input_tokens,
                self.output_tokens,
                self.cache_read_tokens,
                self.cache_write_tokens,
            ],
        )?;
        Ok(DesignUsage {
            work: WorkId::parse(&self.work).map_err(bad_name(&row, "work"))?,
            plume: PlumeName::parse(&self.plume).map_err(bad_name(&row, "plume"))?,
            session: self.session,
            started_at: UnixMillis::new(self.started_at),
            ended_at: self.ended_at.map(UnixMillis::new),
            harness: self.harness,
            model: self.model,
            usage,
        })
    }
}

impl PriceRow {
    fn into_price(self) -> Result<ModelPrice, CorruptRow> {
        let micros = |column, value| count(&self.model, column, value).map(Micros);
        Ok(ModelPrice {
            input: micros("input_micros", self.input_micros)?,
            output: micros("output_micros", self.output_micros)?,
            cache_read: self
                .cache_read_micros
                .map(|value| micros("cache_read_micros", value))
                .transpose()?,
            cache_write: self
                .cache_write_micros
                .map(|value| micros("cache_write_micros", value))
                .transpose()?,
            set_at: UnixMillis::new(self.set_at),
            model: self.model.clone(),
        })
    }
}

impl UsageStore for SqliteItemStore {
    async fn begin_step(
        &self,
        item: &ItemName,
        kind: StepKind,
        at: UnixMillis,
    ) -> Result<(), ItemStoreError> {
        sqlx::query(
            "INSERT INTO item_steps (item, kind, started_at) SELECT ?1, ?2, ?3 \
             WHERE NOT EXISTS (SELECT 1 FROM item_steps WHERE item = ?1 AND kind = ?2 \
             AND ended_at IS NULL)",
        )
        .bind(item.as_str())
        .bind(kind.name())
        .bind(at.get())
        .execute(&self.pool)
        .await
        .map(|_| ())
        .map_err(unreadable)
    }

    async fn end_steps(
        &self,
        item: &ItemName,
        kind: StepKind,
        at: UnixMillis,
    ) -> Result<(), ItemStoreError> {
        sqlx::query(
            "UPDATE item_steps SET ended_at = ?1 WHERE item = ?2 AND kind = ?3 \
             AND ended_at IS NULL",
        )
        .bind(at.get())
        .bind(item.as_str())
        .bind(kind.name())
        .execute(&self.pool)
        .await
        .map(|_| ())
        .map_err(unreadable)
    }

    async fn marked_steps(&self, item: &ItemName) -> Result<Vec<MarkedStep>, ItemStoreError> {
        let rows: Vec<StepRow> = sqlx::query_as(
            "SELECT kind, started_at, ended_at FROM item_steps WHERE item = ?1 \
             ORDER BY started_at, kind, seq",
        )
        .bind(item.as_str())
        .fetch_all(&self.pool)
        .await
        .map_err(unreadable)?;
        rows.into_iter()
            .map(|row| row.into_step(item))
            .collect::<Result<_, _>>()
            .map_err(corrupt)
    }

    async fn keep_pictures(
        &self,
        item: &ItemName,
        at: UnixMillis,
        pictures: &[Line],
    ) -> Result<(), ItemStoreError> {
        let mut transaction = self.pool.begin().await.map_err(unreadable)?;
        let kept: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM item_pictures WHERE item = ?1")
            .bind(item.as_str())
            .fetch_one(&mut *transaction)
            .await
            .map_err(unreadable)?;
        if kept == 0 {
            for picture in pictures {
                sqlx::query(
                    "INSERT INTO item_pictures (item, path, at) VALUES (?1, ?2, ?3) \
                     ON CONFLICT DO NOTHING",
                )
                .bind(item.as_str())
                .bind(picture.as_str())
                .bind(at.get())
                .execute(&mut *transaction)
                .await
                .map_err(unreadable)?;
            }
        }
        transaction.commit().await.map_err(unreadable)
    }

    async fn landed_pictures(
        &self,
        since: UnixMillis,
    ) -> Result<Vec<LandedPictures>, ItemStoreError> {
        let rows: Vec<(String, String, i64)> = sqlx::query_as(
            "SELECT item, path, at FROM item_pictures WHERE at >= ?1 ORDER BY at, item, path",
        )
        .bind(since.get())
        .fetch_all(&self.pool)
        .await
        .map_err(unreadable)?;
        landed_from(rows)
    }

    async fn record_usage(&self, usage: &SessionUsage) -> Result<(), ItemStoreError> {
        let tokens = usage.usage;
        sqlx::query(
            "INSERT INTO item_usage (item, plume, session, started_at, ended_at, harness, model, input_tokens, \
             output_tokens, cache_read_tokens, cache_write_tokens) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11) \
             ON CONFLICT (item, plume, session, started_at) DO UPDATE SET ended_at = excluded.ended_at, harness = excluded.harness, \
             model = excluded.model, input_tokens = excluded.input_tokens, \
             output_tokens = excluded.output_tokens, cache_read_tokens = excluded.cache_read_tokens, \
             cache_write_tokens = excluded.cache_write_tokens",
        )
        .bind(usage.item.as_str())
        .bind(usage.plume.as_str())
        .bind(&usage.session)
        .bind(usage.started_at.get())
        .bind(usage.ended_at.map(UnixMillis::get))
        .bind(&usage.harness)
        .bind(usage.model.as_deref())
        .bind(tokens.map(|tokens| column(tokens.input)))
        .bind(tokens.map(|tokens| column(tokens.output)))
        .bind(tokens.map(|tokens| column(tokens.cache_read)))
        .bind(tokens.map(|tokens| column(tokens.cache_write)))
        .execute(&self.pool)
        .await
        .map(|_| ())
        .map_err(unreadable)
    }

    async fn usages(&self, item: &ItemName) -> Result<Vec<SessionUsage>, ItemStoreError> {
        let rows: Vec<UsageRow> = sqlx::query_as(
            "SELECT item, plume, session, started_at, ended_at, harness, model, input_tokens, output_tokens, \
             cache_read_tokens, cache_write_tokens FROM item_usage WHERE item = ?1 \
             ORDER BY started_at, plume, session",
        )
        .bind(item.as_str())
        .fetch_all(&self.pool)
        .await
        .map_err(unreadable)?;
        rows.into_iter()
            .map(UsageRow::into_usage)
            .collect::<Result<_, _>>()
            .map_err(corrupt)
    }

    async fn record_design_usage(&self, usage: &DesignUsage) -> Result<(), ItemStoreError> {
        let tokens = usage.usage;
        sqlx::query(
            "INSERT INTO design_usage (work, plume, session, started_at, ended_at, harness, model, \
             input_tokens, output_tokens, cache_read_tokens, cache_write_tokens) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11) \
             ON CONFLICT (work, plume, session, started_at) DO UPDATE SET \
             ended_at = excluded.ended_at, harness = excluded.harness, model = excluded.model, \
             input_tokens = excluded.input_tokens, output_tokens = excluded.output_tokens, \
             cache_read_tokens = excluded.cache_read_tokens, \
             cache_write_tokens = excluded.cache_write_tokens",
        )
        .bind(usage.work.as_str())
        .bind(usage.plume.as_str())
        .bind(&usage.session)
        .bind(usage.started_at.get())
        .bind(usage.ended_at.map(UnixMillis::get))
        .bind(&usage.harness)
        .bind(usage.model.as_deref())
        .bind(tokens.map(|tokens| column(tokens.input)))
        .bind(tokens.map(|tokens| column(tokens.output)))
        .bind(tokens.map(|tokens| column(tokens.cache_read)))
        .bind(tokens.map(|tokens| column(tokens.cache_write)))
        .execute(&self.pool)
        .await
        .map(|_| ())
        .map_err(unreadable)
    }

    async fn design_usages(&self, work: &WorkId) -> Result<Vec<DesignUsage>, ItemStoreError> {
        let rows: Vec<DesignRow> = sqlx::query_as(
            "SELECT work, plume, session, started_at, ended_at, harness, model, input_tokens, \
             output_tokens, cache_read_tokens, cache_write_tokens FROM design_usage \
             WHERE work = ?1 ORDER BY started_at, plume, session",
        )
        .bind(work.as_str())
        .fetch_all(&self.pool)
        .await
        .map_err(unreadable)?;
        rows.into_iter()
            .map(DesignRow::into_usage)
            .collect::<Result<_, _>>()
            .map_err(corrupt)
    }

    async fn usages_since(&self, since: UnixMillis) -> Result<Vec<SessionUsage>, ItemStoreError> {
        let rows: Vec<UsageRow> = sqlx::query_as(
            "SELECT item, plume, session, started_at, ended_at, harness, model, input_tokens, output_tokens, \
             cache_read_tokens, cache_write_tokens FROM item_usage WHERE started_at >= ?1 \
             ORDER BY started_at, plume, session",
        )
        .bind(since.get())
        .fetch_all(&self.pool)
        .await
        .map_err(unreadable)?;
        rows.into_iter()
            .map(UsageRow::into_usage)
            .collect::<Result<_, _>>()
            .map_err(corrupt)
    }

    async fn design_usages_since(
        &self,
        since: UnixMillis,
    ) -> Result<Vec<DesignUsage>, ItemStoreError> {
        let rows: Vec<DesignRow> = sqlx::query_as(
            "SELECT work, plume, session, started_at, ended_at, harness, model, input_tokens, \
             output_tokens, cache_read_tokens, cache_write_tokens FROM design_usage \
             WHERE started_at >= ?1 ORDER BY started_at, plume, session",
        )
        .bind(since.get())
        .fetch_all(&self.pool)
        .await
        .map_err(unreadable)?;
        rows.into_iter()
            .map(DesignRow::into_usage)
            .collect::<Result<_, _>>()
            .map_err(corrupt)
    }

    async fn prices(&self) -> Result<Vec<ModelPrice>, ItemStoreError> {
        let rows: Vec<PriceRow> = sqlx::query_as(
            "SELECT model, input_micros, output_micros, cache_read_micros, cache_write_micros, set_at \
             FROM model_prices ORDER BY model",
        )
        .fetch_all(&self.pool)
        .await
        .map_err(unreadable)?;
        rows.into_iter()
            .map(PriceRow::into_price)
            .collect::<Result<_, _>>()
            .map_err(corrupt)
    }

    async fn replace_price(&self, price: &ModelPrice) -> Result<(), ItemStoreError> {
        sqlx::query(
            "INSERT INTO model_prices (model, input_micros, output_micros, cache_read_micros, \
             cache_write_micros, set_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6) \
             ON CONFLICT (model) DO UPDATE SET input_micros = excluded.input_micros, \
             output_micros = excluded.output_micros, \
             cache_read_micros = excluded.cache_read_micros, \
             cache_write_micros = excluded.cache_write_micros, set_at = excluded.set_at",
        )
        .bind(&price.model)
        .bind(column(price.input.0))
        .bind(column(price.output.0))
        .bind(price.cache_read.map(|price| column(price.0)))
        .bind(price.cache_write.map(|price| column(price.0)))
        .bind(price.set_at.get())
        .execute(&self.pool)
        .await
        .map(|_| ())
        .map_err(unreadable)
    }
}
