use plumage_backend_app::{ItemStoreError, UsageStore};
use plumage_backend_domain::{DesignUsage, ModelPrice, SessionUsage};
use plumage_kernel::{ItemName, Micros, PlumeName, ThreadId, TokenUsage, UnixMillis};

use crate::row::{CorruptRow, bad_name};
use crate::{SqliteItemStore, corrupt, unreadable};

#[derive(Debug, sqlx::FromRow)]
struct UsageRow {
    item: String,
    plume: String,
    session: String,
    started_at: i64,
    harness: String,
    model: Option<String>,
    input_tokens: Option<i64>,
    output_tokens: Option<i64>,
    cache_read_tokens: Option<i64>,
    cache_write_tokens: Option<i64>,
}

#[derive(Debug, sqlx::FromRow)]
struct DesignRow {
    thread: String,
    plume: String,
    session: String,
    started_at: i64,
    harness: String,
    model: Option<String>,
    input_tokens: Option<i64>,
    output_tokens: Option<i64>,
    cache_read_tokens: Option<i64>,
    cache_write_tokens: Option<i64>,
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
            harness: self.harness,
            model: self.model,
            usage,
        })
    }
}

impl DesignRow {
    fn into_usage(self) -> Result<DesignUsage, CorruptRow> {
        let row = format!("{}/{}", self.thread, self.session);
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
            thread: ThreadId::parse(&self.thread).map_err(bad_name(&row, "thread"))?,
            plume: PlumeName::parse(&self.plume).map_err(bad_name(&row, "plume"))?,
            session: self.session,
            started_at: UnixMillis::new(self.started_at),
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
    async fn record_usage(&self, usage: &SessionUsage) -> Result<(), ItemStoreError> {
        let tokens = usage.usage;
        sqlx::query(
            "INSERT INTO item_usage (item, plume, session, started_at, harness, model, input_tokens, \
             output_tokens, cache_read_tokens, cache_write_tokens) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10) \
             ON CONFLICT (item, plume, session, started_at) DO UPDATE SET harness = excluded.harness, \
             model = excluded.model, input_tokens = excluded.input_tokens, \
             output_tokens = excluded.output_tokens, cache_read_tokens = excluded.cache_read_tokens, \
             cache_write_tokens = excluded.cache_write_tokens",
        )
        .bind(usage.item.as_str())
        .bind(usage.plume.as_str())
        .bind(&usage.session)
        .bind(usage.started_at.get())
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
            "SELECT item, plume, session, started_at, harness, model, input_tokens, output_tokens, \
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
            "INSERT INTO design_usage (thread, plume, session, started_at, harness, model, \
             input_tokens, output_tokens, cache_read_tokens, cache_write_tokens) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10) \
             ON CONFLICT (thread, plume, session, started_at) DO UPDATE SET \
             harness = excluded.harness, model = excluded.model, \
             input_tokens = excluded.input_tokens, output_tokens = excluded.output_tokens, \
             cache_read_tokens = excluded.cache_read_tokens, \
             cache_write_tokens = excluded.cache_write_tokens",
        )
        .bind(usage.thread.as_str())
        .bind(usage.plume.as_str())
        .bind(&usage.session)
        .bind(usage.started_at.get())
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

    async fn design_usages(&self, thread: &ThreadId) -> Result<Vec<DesignUsage>, ItemStoreError> {
        let rows: Vec<DesignRow> = sqlx::query_as(
            "SELECT thread, plume, session, started_at, harness, model, input_tokens, \
             output_tokens, cache_read_tokens, cache_write_tokens FROM design_usage \
             WHERE thread = ?1 ORDER BY started_at, plume, session",
        )
        .bind(thread.as_str())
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
            "SELECT item, plume, session, started_at, harness, model, input_tokens, output_tokens, \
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
            "SELECT thread, plume, session, started_at, harness, model, input_tokens, \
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
