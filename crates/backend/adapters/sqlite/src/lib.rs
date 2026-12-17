mod history;
mod question;
mod row;

use std::str::FromStr;
use std::time::Duration;

use plumage_backend_app::{
    Change, Detail, InsertError, ItemStore, ItemStoreError, Revision, Stored, TakeError,
    UpdateError,
};
use plumage_backend_domain::{Item, ProgressEntry, Question, WorkResult};
use plumage_kernel::{
    BranchName, CheckOutput, CommitId, Fault, ItemName, PlumeName, Prose, QuestionId, UnixMillis,
};
use sqlx::query::Query;
use sqlx::sqlite::{SqliteArguments, SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions};
use sqlx::{Sqlite, SqliteConnection, SqlitePool, migrate::MigrateError};

use history::{CheckRunRow, ProgressRow, ResultRow};
use question::QuestionRow;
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
             expires_at, done_at, revision, given_up_by, paused_at, built_by, \
             needs_person, failed_tries, verdict, question_id, \
             question_plume, asked_at, question, considered, choices \
             FROM items LEFT JOIN (SELECT id AS question_id, item AS question_item, plume AS question_plume, \
             asked_at, question, considered, choices FROM questions WHERE answer IS NULL) AS waiting \
             ON question_item = name ",
            $rest
        )
    };
}

macro_rules! questions {
    ($rest:literal) => {
        concat!(
            "SELECT id, item, plume, asked_at, question, considered, choices, answer, answered_by, \
             answered_at FROM questions ",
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
        .bind(c.built_by)
        .bind(c.needs_person)
        .bind(c.failed_tries)
        .bind(c.verdict)
}

fn replace(item: &Item, expected: Revision) -> Query<'_, Sqlite, SqliteArguments> {
    bind(
        sqlx::query(
            "UPDATE items SET title = ?2, verifies = ?3, tags = ?4, outcome = ?5, why = ?6, repo = ?7, base_commit = ?8, \
                 paths = ?9, out_of_scope = ?10, checks = ?11, judge = ?12, parent = ?13, needs = ?14, \
                 reworks = ?15, decision = ?16, added_at = ?17, state = ?18, plume = ?19, claimed_at = ?20, \
                 renewed_at = ?21, expires_at = ?22, done_at = ?23, given_up_by = ?25, paused_at = ?26, \
                 built_by = ?27, needs_person = ?28, failed_tries = ?29, verdict = ?30, revision = revision + 1 \
                 WHERE name = ?1 AND revision = ?24",
        ),
        item,
        expected,
    )
}

fn add(item: &Item) -> Query<'_, Sqlite, SqliteArguments> {
    bind(
        sqlx::query(
            "INSERT INTO items (name, title, verifies, tags, outcome, why, repo, base_commit, paths, out_of_scope, checks, \
                 judge, parent, needs, reworks, decision, added_at, state, plume, claimed_at, renewed_at, \
                 expires_at, done_at, revision, given_up_by, paused_at, \
                 built_by, needs_person, failed_tries, verdict) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, \
                 ?21, ?22, ?23, ?24, ?25, ?26, ?27, ?28, ?29, ?30)",
        ),
        item,
        Revision::FIRST,
    )
}

fn is_taken(error: &sqlx::Error) -> bool {
    matches!(error, sqlx::Error::Database(db) if db.is_unique_violation())
}

async fn write_item(connection: &mut SqliteConnection, change: &Change) -> Result<(), UpdateError> {
    let written = match change.expected {
        None => add(&change.item).execute(connection).await,
        Some(expected) => replace(&change.item, expected).execute(connection).await,
    };
    match written {
        Ok(done) => applied(done.rows_affected()),
        Err(error) if change.expected.is_none() && is_taken(&error) => Err(UpdateError::Stale),
        Err(error) => Err(unwritable(error)),
    }
}

async fn write_progress(
    connection: &mut SqliteConnection,
    name: &ItemName,
    entry: &ProgressEntry,
    revision: Revision,
) -> Result<(), sqlx::Error> {
    let note = &entry.note;
    sqlx::query(
        "INSERT INTO item_progress (item, revision, plume, logged_at, done, learned, remaining, branch, commit_id) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
    )
    .bind(name.as_str())
    .bind(row::revision_column(revision))
    .bind(entry.by.as_str())
    .bind(entry.at.get())
    .bind(note.done.as_str())
    .bind(note.learned.as_ref().map(Prose::as_str))
    .bind(note.left.as_ref().map(Prose::as_str))
    .bind(note.branch.as_ref().map(BranchName::as_str))
    .bind(note.commit.as_ref().map(CommitId::as_str))
    .execute(connection)
    .await
    .map(|_| ())
}

async fn write_result(
    connection: &mut SqliteConnection,
    name: &ItemName,
    result: &WorkResult,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE items SET result_by = ?2, result_summary = ?3, result_commit = ?4, result_checked_at = ?5 \
         WHERE name = ?1",
    )
    .bind(name.as_str())
    .bind(result.by.as_ref().map(PlumeName::as_str))
    .bind(result.summary.as_str())
    .bind(result.final_commit.as_ref().map(CommitId::as_str))
    .bind(result.checked.as_ref().map(|checked| checked.at.get()))
    .execute(&mut *connection)
    .await?;
    sqlx::query("DELETE FROM item_check_runs WHERE item = ?1")
        .bind(name.as_str())
        .execute(&mut *connection)
        .await?;
    let runs = result
        .checked
        .iter()
        .flat_map(|checked| checked.runs.as_slice());
    for (position, run) in (0_i64..).zip(runs) {
        sqlx::query(
            "INSERT INTO item_check_runs (item, position, command, passed, output) \
             VALUES (?1, ?2, ?3, ?4, ?5)",
        )
        .bind(name.as_str())
        .bind(position)
        .bind(run.command.as_str())
        .bind(run.passed)
        .bind(run.output.as_ref().map(CheckOutput::as_str))
        .execute(&mut *connection)
        .await?;
    }
    Ok(())
}

async fn write_question(
    connection: &mut SqliteConnection,
    question: &Question,
) -> Result<(), sqlx::Error> {
    let answer = question.answer.as_ref();
    sqlx::query(
        "INSERT INTO questions (id, item, plume, asked_at, question, considered, choices, \
         answer, answered_by, answered_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10) \
         ON CONFLICT (id) DO UPDATE SET answer = excluded.answer, answered_by = excluded.answered_by, \
         answered_at = excluded.answered_at",
    )
    .bind(question.id.as_str())
    .bind(question.item.as_str())
    .bind(question.asked_by.as_str())
    .bind(question.asked_at.get())
    .bind(question.text.as_str())
    .bind(question.considered.as_str())
    .bind(question::choices_column(&question.choices))
    .bind(answer.map(|answer| answer.text.as_str()))
    .bind(answer.map(|answer| answer.by.as_str()))
    .bind(answer.map(|answer| answer.at.get()))
    .execute(connection)
    .await
    .map(|_| ())
}

fn read_questions(rows: Vec<QuestionRow>) -> Result<Vec<Question>, ItemStoreError> {
    rows.into_iter()
        .map(QuestionRow::into_question)
        .collect::<Result<_, _>>()
        .map_err(corrupt)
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
        let mut snapshot = self.pool.begin().await.map_err(unreadable)?;
        let row: Option<ItemRow> = sqlx::query_as(select!("WHERE name = ?1"))
            .bind(name.as_str())
            .fetch_optional(&mut *snapshot)
            .await
            .map_err(unreadable)?;
        let Some(row) = row else {
            return Ok(None);
        };
        let progress: Vec<ProgressRow> = sqlx::query_as(
            "SELECT item, plume, logged_at, done, learned, remaining, branch, commit_id \
             FROM item_progress WHERE item = ?1 ORDER BY revision",
        )
        .bind(name.as_str())
        .fetch_all(&mut *snapshot)
        .await
        .map_err(unreadable)?;
        let result: Option<ResultRow> = sqlx::query_as(
            "SELECT name, result_by, result_summary, result_commit, result_checked_at \
             FROM items WHERE name = ?1 AND result_summary IS NOT NULL",
        )
        .bind(name.as_str())
        .fetch_optional(&mut *snapshot)
        .await
        .map_err(unreadable)?;
        let runs: Vec<CheckRunRow> = sqlx::query_as(
            "SELECT item, command, passed, output FROM item_check_runs WHERE item = ?1 ORDER BY position",
        )
        .bind(name.as_str())
        .fetch_all(&mut *snapshot)
        .await
        .map_err(unreadable)?;
        let questions: Vec<QuestionRow> = sqlx::query_as(questions!(
            "WHERE item = ?1 ORDER BY asked_at, length(id), id"
        ))
        .bind(name.as_str())
        .fetch_all(&mut *snapshot)
        .await
        .map_err(unreadable)?;
        snapshot.commit().await.map_err(unreadable)?;
        Ok(Some(Detail {
            item: row.into_stored().map_err(corrupt)?.item,
            progress: progress
                .into_iter()
                .map(ProgressRow::into_entry)
                .collect::<Result<_, _>>()
                .map_err(corrupt)?,
            result: result
                .map(|row| row.into_result(runs))
                .transpose()
                .map_err(corrupt)?,
            questions: read_questions(questions)?,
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

    async fn question(&self, id: &QuestionId) -> Result<Option<Question>, ItemStoreError> {
        let row: Option<QuestionRow> = sqlx::query_as(questions!("WHERE id = ?1"))
            .bind(id.as_str())
            .fetch_optional(&self.pool)
            .await
            .map_err(unreadable)?;
        row.map(QuestionRow::into_question)
            .transpose()
            .map_err(corrupt)
    }

    async fn questions(&self, most_answered: usize) -> Result<Vec<Question>, ItemStoreError> {
        let rows: Vec<QuestionRow> = sqlx::query_as(questions!(
            "WHERE answer IS NULL OR id IN (SELECT id FROM questions WHERE answer IS NOT NULL \
             ORDER BY answered_at DESC, asked_at, id LIMIT ?1) \
             ORDER BY answer IS NOT NULL, answered_at DESC, asked_at, id"
        ))
        .bind(i64::try_from(most_answered).unwrap_or(i64::MAX))
        .fetch_all(&self.pool)
        .await
        .map_err(unreadable)?;
        read_questions(rows)
    }

    async fn insert(&self, item: &Item) -> Result<(), InsertError> {
        add(item)
            .execute(&self.pool)
            .await
            .map(|_| ())
            .map_err(|error| {
                if is_taken(&error) {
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

    async fn apply(&self, changes: &[Change]) -> Result<(), UpdateError> {
        let mut transaction = self
            .pool
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(unwritable)?;
        for change in changes {
            write_item(&mut transaction, change).await?;
            let name = &change.item.name;
            if let Some(entry) = &change.progress {
                let revision = change.expected.map_or(Revision::FIRST, Revision::next);
                write_progress(&mut transaction, name, entry, revision)
                    .await
                    .map_err(unwritable)?;
            }
            if let Some(question) = &change.question {
                write_question(&mut transaction, question)
                    .await
                    .map_err(unwritable)?;
            }
            if let Some(result) = &change.result {
                write_result(&mut transaction, name, result)
                    .await
                    .map_err(unwritable)?;
            }
        }
        transaction.commit().await.map_err(unwritable)
    }
}
