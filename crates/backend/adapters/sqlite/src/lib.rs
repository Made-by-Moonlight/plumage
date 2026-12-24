mod chat;
mod edit;
mod history;
mod ideas;
mod question;
mod row;
mod thread;
mod usage;

use std::str::FromStr;
use std::time::Duration;

use plumage_backend_app::WorkAsked;
use plumage_backend_app::{
    Change, Detail, InsertError, ItemStore, ItemStoreError, PresenceStore, Revision, Stored,
    StoredThread, TakeError, ThreadChange, ThreadStore, UpdateError,
};
use plumage_backend_domain::{Item, ProgressEntry, Question, StatusReport, WorkResult};
use plumage_kernel::{
    BranchName, CheckOutput, CommitId, DesignerSeen, Fault, ItemName, PlumeName, PlumePresence,
    Prose, QuestionId, Tag, ThreadId, UnixMillis,
};
use plumage_kernel::{EffortLevel, ItemEdit, Line, ModelName, RepoName};
use sqlx::query::Query;
use sqlx::sqlite::{SqliteArguments, SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions};
use sqlx::{Sqlite, SqliteConnection, SqlitePool, migrate::MigrateError};

use edit::{EditColumns, EditRow, into_edits};
use history::{CheckRunRow, ProgressRow, ResultRow, StatusRow};
use question::{TurnColumns, TurnRow, by_item, into_questions};
use row::{Columns, CorruptRow, ItemRow, PresenceRow};
use thread::{
    DesignerRow, DraftColumns, MessageRow, ProposalColumns, ProposalRow, ProposedDraftRow,
    ProposedThreadColumns, ProposedThreadRow, ThreadColumns, ThreadRow, ThreadRows, WordingRow,
    considered,
};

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
             needs_person, failed_tries, verdict, decided_in, withdrawn_by, withdrawn_at, \
             withdrawn_reason, claimed_before, reads, harness, model, effort, issues, verify_after_merge, level, priority, first_claimed_at, worked_ms FROM items ",
            $rest
        )
    };
}

macro_rules! turns {
    ($rest:literal) => {
        concat!(
            "SELECT id, item, kind, by_name, at, body, why_it_matters, facts, choices, leads_to \
             FROM questions JOIN question_turns ON question = id ",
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
        .bind(c.decided_in)
        .bind(c.withdrawn_by)
        .bind(c.withdrawn_at)
        .bind(c.withdrawn_reason)
        .bind(c.claimed_before)
        .bind(c.reads)
        .bind(c.harness)
        .bind(c.model)
        .bind(c.effort)
        .bind(c.issues)
        .bind(c.verify_after_merge)
        .bind(c.level)
        .bind(c.priority)
        .bind(c.first_claimed_at)
        .bind(c.worked_ms)
}

fn replace(item: &Item, expected: Revision) -> Query<'_, Sqlite, SqliteArguments> {
    bind(
        sqlx::query(
            "UPDATE items SET title = ?2, verifies = ?3, tags = ?4, outcome = ?5, why = ?6, repo = ?7, base_commit = ?8, \
                 paths = ?9, out_of_scope = ?10, checks = ?11, judge = ?12, parent = ?13, needs = ?14, \
                 reworks = ?15, decision = ?16, added_at = ?17, state = ?18, plume = ?19, claimed_at = ?20, \
                 renewed_at = ?21, expires_at = ?22, done_at = ?23, given_up_by = ?25, paused_at = ?26, \
                 built_by = ?27, needs_person = ?28, failed_tries = ?29, verdict = ?30, decided_in = ?31, \
                 withdrawn_by = ?32, withdrawn_at = ?33, withdrawn_reason = ?34, claimed_before = ?35, reads = ?36, harness = ?37, model = ?38, effort = ?39, issues = ?40, verify_after_merge = ?41, \
                 level = ?42, priority = ?43, first_claimed_at = ?44, worked_ms = ?45, revision = revision + 1 \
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
                 built_by, needs_person, failed_tries, verdict, decided_in, withdrawn_by, withdrawn_at, \
                 withdrawn_reason, claimed_before, reads, harness, model, effort, issues, verify_after_merge, level, priority, first_claimed_at, worked_ms) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, \
                 ?21, ?22, ?23, ?24, ?25, ?26, ?27, ?28, ?29, ?30, ?31, ?32, ?33, ?34, ?35, ?36, ?37, ?38, ?39, ?40, ?41, ?42, ?43, ?44, ?45)",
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

async fn write_status(
    connection: &mut SqliteConnection,
    table: &str,
    name: &ItemName,
    report: &StatusReport,
) -> Result<(), sqlx::Error> {
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "INSERT INTO {table} (item, plume, reported_at, phase, line, issue) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6) \
         ON CONFLICT (item) DO UPDATE SET plume = excluded.plume, reported_at = excluded.reported_at, \
         phase = excluded.phase, line = excluded.line, issue = excluded.issue"
    )))
    .bind(name.as_str())
    .bind(report.by.as_str())
    .bind(report.at.get())
    .bind(report.phase.name())
    .bind(report.line.as_str())
    .bind(report.issue.as_ref().map(Line::as_str))
    .execute(connection)
    .await
    .map(|_| ())
}

async fn read_status(
    connection: &mut SqliteConnection,
    table: &str,
    name: &ItemName,
) -> Result<Option<StatusRow>, ItemStoreError> {
    sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT item, plume, reported_at, phase, line, issue FROM {table} WHERE item = ?1"
    )))
    .bind(name.as_str())
    .fetch_optional(connection)
    .await
    .map_err(unreadable)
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
    sqlx::query(
        "INSERT INTO questions (id, item, settled_at) VALUES (?1, ?2, ?3) \
         ON CONFLICT (id) DO UPDATE SET settled_at = excluded.settled_at",
    )
    .bind(question.id.as_str())
    .bind(question.item.as_str())
    .bind(question.settled_at().map(UnixMillis::get))
    .execute(&mut *connection)
    .await?;
    for (number, turn) in (0_i64..).zip(TurnColumns::of(question)) {
        sqlx::query(
            "INSERT INTO question_turns (question, number, kind, by_name, at, body, why_it_matters, \
             facts, choices, leads_to) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10) \
             ON CONFLICT (question, number) DO NOTHING",
        )
        .bind(question.id.as_str())
        .bind(number)
        .bind(turn.kind)
        .bind(turn.by)
        .bind(turn.at)
        .bind(turn.body)
        .bind(turn.why_it_matters)
        .bind(turn.facts)
        .bind(turn.choices)
        .bind(turn.leads_to)
        .execute(&mut *connection)
        .await?;
    }
    Ok(())
}

fn read_questions(rows: Vec<TurnRow>) -> Result<Vec<Question>, ItemStoreError> {
    into_questions(rows).map_err(corrupt)
}

async fn read_item(
    connection: &mut SqliteConnection,
    name: &ItemName,
) -> Result<Option<Stored>, ItemStoreError> {
    let row: Option<ItemRow> = sqlx::query_as(select!("WHERE name = ?1"))
        .bind(name.as_str())
        .fetch_optional(&mut *connection)
        .await
        .map_err(unreadable)?;
    let Some(row) = row else {
        return Ok(None);
    };
    let open: Vec<TurnRow> = sqlx::query_as(turns!(
        "WHERE item = ?1 AND settled_at IS NULL ORDER BY number"
    ))
    .bind(name.as_str())
    .fetch_all(connection)
    .await
    .map_err(unreadable)?;
    let mut open = by_item(read_questions(open)?);
    row.into_stored(&mut open).map(Some).map_err(corrupt)
}

impl ItemStore for SqliteItemStore {
    async fn get(&self, name: &ItemName) -> Result<Option<Stored>, ItemStoreError> {
        let mut snapshot = self.pool.begin().await.map_err(unreadable)?;
        read_item(&mut snapshot, name).await
    }

    async fn detail(&self, name: &ItemName) -> Result<Option<Detail>, ItemStoreError> {
        let mut snapshot = self.pool.begin().await.map_err(unreadable)?;
        let Some(Stored { item, .. }) = read_item(&mut snapshot, name).await? else {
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
        let status = read_status(&mut snapshot, "item_status", name).await?;
        let observed = read_status(&mut snapshot, "item_observed", name).await?;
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
        let questions: Vec<TurnRow> =
            sqlx::query_as(turns!("WHERE item = ?1 ORDER BY length(id), id, number"))
                .bind(name.as_str())
                .fetch_all(&mut *snapshot)
                .await
                .map_err(unreadable)?;
        let edits: Vec<EditRow> = sqlx::query_as(
            "SELECT item, number, by_name, at, field, was FROM item_edits WHERE item = ?1 \
             ORDER BY number, position",
        )
        .bind(name.as_str())
        .fetch_all(&mut *snapshot)
        .await
        .map_err(unreadable)?;
        snapshot.commit().await.map_err(unreadable)?;
        Ok(Some(Detail {
            item,
            progress: progress
                .into_iter()
                .map(ProgressRow::into_entry)
                .collect::<Result<_, _>>()
                .map_err(corrupt)?,
            status: status
                .map(StatusRow::into_report)
                .transpose()
                .map_err(corrupt)?,
            observed: observed
                .map(StatusRow::into_report)
                .transpose()
                .map_err(corrupt)?,
            result: result
                .map(|row| row.into_result(runs))
                .transpose()
                .map_err(corrupt)?,
            questions: read_questions(questions)?,
            edits: into_edits(edits).map_err(corrupt)?,
        }))
    }

    async fn list(&self) -> Result<Vec<Stored>, ItemStoreError> {
        let mut snapshot = self.pool.begin().await.map_err(unreadable)?;
        let rows: Vec<ItemRow> = sqlx::query_as(select!("ORDER BY name"))
            .fetch_all(&mut *snapshot)
            .await
            .map_err(unreadable)?;
        let open: Vec<TurnRow> =
            sqlx::query_as(turns!("WHERE settled_at IS NULL ORDER BY id, number"))
                .fetch_all(&mut *snapshot)
                .await
                .map_err(unreadable)?;
        let mut open = by_item(read_questions(open)?);
        rows.into_iter()
            .map(|row| row.into_stored(&mut open))
            .collect::<Result<_, _>>()
            .map_err(corrupt)
    }

    async fn question(&self, id: &QuestionId) -> Result<Option<Question>, ItemStoreError> {
        let rows: Vec<TurnRow> = sqlx::query_as(turns!("WHERE id = ?1 ORDER BY number"))
            .bind(id.as_str())
            .fetch_all(&self.pool)
            .await
            .map_err(unreadable)?;
        read_questions(rows).map(|questions| questions.into_iter().next())
    }

    async fn questions(&self, most_settled: usize) -> Result<Vec<Question>, ItemStoreError> {
        let rows: Vec<TurnRow> = sqlx::query_as(turns!(
            "WHERE settled_at IS NULL OR id IN (SELECT id FROM questions WHERE settled_at IS NOT NULL \
             ORDER BY settled_at DESC, id LIMIT ?1) \
             ORDER BY settled_at IS NOT NULL, settled_at DESC, \
             (SELECT first.at FROM question_turns AS first WHERE first.question = id AND first.number = 0), \
             id, number"
        ))
        .bind(i64::try_from(most_settled).unwrap_or(i64::MAX))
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
        apply_in(&mut transaction, changes).await?;
        transaction.commit().await.map_err(unwritable)
    }

    async fn delete(&self, items: &[(ItemName, Revision)]) -> Result<(), UpdateError> {
        let mut transaction = self
            .pool
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(unwritable)?;
        delete_in(&mut transaction, items).await?;
        transaction.commit().await.map_err(unwritable)
    }

    async fn asked_for_work(&self, asked: &[WorkAsked]) -> Result<(), ItemStoreError> {
        for one in asked {
            sqlx::query(
                "INSERT INTO work_asked (repo, asked_at) VALUES (?1, ?2) \
                 ON CONFLICT (repo) DO UPDATE SET asked_at = excluded.asked_at",
            )
            .bind(one.repo.as_str())
            .bind(one.at.get())
            .execute(&self.pool)
            .await
            .map_err(unreadable)?;
        }
        Ok(())
    }

    async fn work_asked(&self) -> Result<Vec<WorkAsked>, ItemStoreError> {
        let rows: Vec<(String, i64)> =
            sqlx::query_as("SELECT repo, asked_at FROM work_asked ORDER BY repo")
                .fetch_all(&self.pool)
                .await
                .map_err(unreadable)?;
        rows.into_iter()
            .map(|(repo, at)| {
                let repo = RepoName::parse(&repo).map_err(row::bad_text(&repo, "repo"))?;
                Ok(WorkAsked {
                    repo,
                    at: UnixMillis::new(at),
                })
            })
            .collect::<Result<_, CorruptRow>>()
            .map_err(corrupt)
    }
}

async fn apply_in(
    connection: &mut SqliteConnection,
    changes: &[Change],
) -> Result<(), UpdateError> {
    for change in changes {
        write_item(connection, change).await?;
        let name = &change.item.name;
        if let Some(entry) = &change.progress {
            let revision = change.expected.map_or(Revision::FIRST, Revision::next);
            write_progress(connection, name, entry, revision)
                .await
                .map_err(unwritable)?;
        }
        if let Some(report) = &change.status {
            write_status(connection, "item_status", name, report)
                .await
                .map_err(unwritable)?;
        }
        if let Some(report) = &change.observed {
            write_status(connection, "item_observed", name, report)
                .await
                .map_err(unwritable)?;
        }
        if let Some(question) = &change.question {
            write_question(connection, question)
                .await
                .map_err(unwritable)?;
        }
        if let Some(result) = &change.result {
            write_result(connection, name, result)
                .await
                .map_err(unwritable)?;
        }
        if let Some(edit) = &change.edit {
            write_edit(connection, name, edit)
                .await
                .map_err(unwritable)?;
        }
    }
    Ok(())
}

async fn write_edit(
    connection: &mut SqliteConnection,
    name: &ItemName,
    edit: &ItemEdit,
) -> Result<(), sqlx::Error> {
    let number: i64 =
        sqlx::query_scalar("SELECT COALESCE(MAX(number) + 1, 0) FROM item_edits WHERE item = ?1")
            .bind(name.as_str())
            .fetch_one(&mut *connection)
            .await?;
    for change in EditColumns::of(edit) {
        sqlx::query(
            "INSERT INTO item_edits (item, number, position, by_name, at, field, was) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        )
        .bind(name.as_str())
        .bind(number)
        .bind(change.position)
        .bind(change.by)
        .bind(change.at)
        .bind(change.field)
        .bind(change.was)
        .execute(&mut *connection)
        .await?;
    }
    Ok(())
}

async fn delete_in(
    connection: &mut SqliteConnection,
    doomed: &[(ItemName, Revision)],
) -> Result<(), UpdateError> {
    let mut in_order: Vec<&(ItemName, Revision)> = doomed.iter().collect();
    in_order.sort_by(|a, b| a.0.cmp(&b.0));
    for (name, revision) in in_order {
        for statement in [
            "DELETE FROM item_edits WHERE item = ?1",
            "DELETE FROM item_progress WHERE item = ?1",
            "DELETE FROM item_status WHERE item = ?1",
            "DELETE FROM item_observed WHERE item = ?1",
            "DELETE FROM item_usage WHERE item = ?1",
            "DELETE FROM item_check_runs WHERE item = ?1",
            "DELETE FROM question_turns WHERE question IN (SELECT id FROM questions WHERE item = ?1)",
            "DELETE FROM questions WHERE item = ?1",
        ] {
            sqlx::query(statement)
                .bind(name.as_str())
                .execute(&mut *connection)
                .await
                .map_err(unwritable)?;
        }
        let deleted = sqlx::query("DELETE FROM items WHERE name = ?1 AND revision = ?2")
            .bind(name.as_str())
            .bind(row::revision_column(*revision))
            .execute(&mut *connection)
            .await
            .map_err(unwritable)?;
        applied(deleted.rows_affected())?;
    }
    Ok(())
}

async fn write_thread_row(
    connection: &mut SqliteConnection,
    change: &ThreadChange,
) -> Result<(), UpdateError> {
    let c = ThreadColumns::of(&change.thread);
    let written = match change.expected {
        None => sqlx::query(
            "INSERT INTO threads (id, title, tags, repo, started_by, started_at, closed_by, closed_at, revision, \
             design_agent, asked_at, held_by, held_since, held_until, reads, untitled, kind, follows, opened_for, issues) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20)",
        ),
        Some(_) => sqlx::query(
            "UPDATE threads SET title = ?2, tags = ?3, repo = ?4, started_by = ?5, started_at = ?6, \
             closed_by = ?7, closed_at = ?8, design_agent = ?10, asked_at = ?11, held_by = ?12, \
             held_since = ?13, held_until = ?14, reads = ?15, untitled = ?16, kind = ?17, follows = ?18, opened_for = ?19, issues = ?20, revision = revision + 1 WHERE id = ?1 AND revision = ?9",
        ),
    }
    .bind(c.id)
    .bind(c.title)
    .bind(c.tags)
    .bind(c.repo)
    .bind(c.started_by)
    .bind(c.started_at)
    .bind(c.closed_by)
    .bind(c.closed_at)
    .bind(row::revision_column(change.expected.unwrap_or(Revision::FIRST)))
    .bind(c.design_agent)
    .bind(c.asked_at)
    .bind(c.held_by)
    .bind(c.held_since)
    .bind(c.held_until)
    .bind(c.reads)
    .bind(c.untitled)
    .bind(c.kind)
    .bind(c.follows)
    .bind(c.opened_for)
    .bind(c.issues)
    .execute(connection)
    .await;
    match written {
        Ok(done) => applied(done.rows_affected()),
        Err(error) if change.expected.is_none() && is_taken(&error) => Err(UpdateError::Stale),
        Err(error) => Err(unwritable(error)),
    }
}

async fn write_thread_parts(
    connection: &mut SqliteConnection,
    thread: &plumage_kernel::Thread,
) -> Result<(), sqlx::Error> {
    let id = thread.id.as_str();
    for (number, message) in (0_i64..).zip(&thread.messages) {
        sqlx::query(
            "INSERT INTO thread_messages (thread, number, by_name, at, body, designer) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6) \
             ON CONFLICT (thread, number) DO NOTHING",
        )
        .bind(id)
        .bind(number)
        .bind(message.by.as_str())
        .bind(message.at.get())
        .bind(message.text.as_str())
        .bind(message.designer)
        .execute(&mut *connection)
        .await?;
    }
    for decision in &thread.decisions {
        let number = i64::from(decision.id.number());
        sqlx::query(
            "INSERT INTO decisions (thread, number, answers) VALUES (?1, ?2, ?3) \
             ON CONFLICT (thread, number) DO NOTHING",
        )
        .bind(id)
        .bind(number)
        .bind(decision.answers.as_ref().map(QuestionId::as_str))
        .execute(&mut *connection)
        .await?;
        for (wording_number, wording) in (0_i64..).zip(decision.wordings()) {
            sqlx::query(
                "INSERT INTO decision_wordings (thread, decision, number, by_name, at, decided, why, considered) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8) ON CONFLICT (thread, decision, number) DO NOTHING",
            )
            .bind(id)
            .bind(number)
            .bind(wording_number)
            .bind(wording.by.as_str())
            .bind(wording.at.get())
            .bind(wording.ruling.decided.as_str())
            .bind(wording.ruling.why.as_str())
            .bind(considered(&wording.ruling))
            .execute(&mut *connection)
            .await?;
        }
    }
    write_proposals(connection, thread).await?;
    sqlx::query("DELETE FROM thread_drafts WHERE thread = ?1")
        .bind(id)
        .execute(&mut *connection)
        .await?;
    let drafts = thread
        .drafts
        .iter()
        .map(|draft| DraftColumns::of(draft, None));
    let sent = thread
        .sent
        .iter()
        .map(|sent| DraftColumns::of(&sent.draft, Some(sent)));
    for (position, c) in (0_i64..).zip(drafts.chain(sent)) {
        sqlx::query(
            "INSERT INTO thread_drafts (thread, name, position, title, decision, tags, outcome, why, repo, \
             checks, paths, out_of_scope, needs, sent_by, sent_at, reads, issues, priority) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18)",
        )
        .bind(id)
        .bind(c.name)
        .bind(position)
        .bind(c.title)
        .bind(c.decision)
        .bind(c.tags)
        .bind(c.outcome)
        .bind(c.why)
        .bind(c.repo)
        .bind(c.checks)
        .bind(c.paths)
        .bind(c.out_of_scope)
        .bind(c.needs)
        .bind(c.sent_by)
        .bind(c.sent_at)
        .bind(c.reads)
        .bind(c.issues)
        .bind(c.priority)
        .execute(&mut *connection)
        .await?;
    }
    Ok(())
}

async fn write_proposals(
    connection: &mut SqliteConnection,
    thread: &plumage_kernel::Thread,
) -> Result<(), sqlx::Error> {
    let id = thread.id.as_str();
    for proposal in &thread.proposals {
        let c = ProposalColumns::of(proposal);
        sqlx::query(
            "INSERT INTO proposals (thread, number, by_name, at, decided, why, considered, handled_by, \
             handled_at, accepted, refused_by, refused_at, refusal, repos) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14) \
             ON CONFLICT (thread, number) DO UPDATE SET handled_by = excluded.handled_by, \
             handled_at = excluded.handled_at, accepted = excluded.accepted, \
             refused_by = excluded.refused_by, refused_at = excluded.refused_at, \
             refusal = excluded.refusal",
        )
        .bind(id)
        .bind(c.number)
        .bind(c.by)
        .bind(c.at)
        .bind(c.decided)
        .bind(c.why)
        .bind(c.considered)
        .bind(c.handled_by)
        .bind(c.handled_at)
        .bind(c.accepted)
        .bind(c.refused_by)
        .bind(c.refused_at)
        .bind(c.refusal)
        .bind(c.repos)
        .execute(&mut *connection)
        .await?;
        for (position, draft) in (0_i64..).zip(&proposal.drafts) {
            let d = DraftColumns::of(draft, None);
            sqlx::query(
                "INSERT INTO proposed_drafts (thread, proposal, name, position, title, decision, tags, \
                 outcome, why, repo, checks, paths, out_of_scope, needs, reads, issues, priority) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17) \
                 ON CONFLICT (thread, proposal, name) DO NOTHING",
            )
            .bind(id)
            .bind(c.number)
            .bind(d.name)
            .bind(position)
            .bind(d.title)
            .bind(d.decision)
            .bind(d.tags)
            .bind(d.outcome)
            .bind(d.why)
            .bind(d.repo)
            .bind(d.checks)
            .bind(d.paths)
            .bind(d.out_of_scope)
            .bind(d.needs)
            .bind(d.reads)
            .bind(d.issues)
            .bind(d.priority)
            .execute(&mut *connection)
            .await?;
        }
        for (position, split) in (0_i64..).zip(&proposal.threads) {
            let t = ProposedThreadColumns::of(split);
            sqlx::query(
                "INSERT INTO proposed_threads (thread, proposal, position, title, about, follows) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6) \
                 ON CONFLICT (thread, proposal, position) DO UPDATE SET follows = excluded.follows",
            )
            .bind(id)
            .bind(c.number)
            .bind(position)
            .bind(t.title)
            .bind(t.about)
            .bind(t.follows)
            .execute(&mut *connection)
            .await?;
        }
    }
    Ok(())
}

async fn read_thread(
    connection: &mut SqliteConnection,
    id: &str,
) -> Result<Option<StoredThread>, ItemStoreError> {
    let thread: Option<ThreadRow> = sqlx::query_as(
        "SELECT id, title, tags, repo, started_by, started_at, closed_by, closed_at, revision, \
         design_agent, asked_at, held_by, held_since, held_until, reads, untitled, kind, follows, opened_for, issues FROM threads WHERE id = ?1",
    )
    .bind(id)
    .fetch_optional(&mut *connection)
    .await
    .map_err(unreadable)?;
    let Some(thread) = thread else {
        return Ok(None);
    };
    let messages: Vec<MessageRow> = sqlx::query_as(
        "SELECT by_name, at, body, designer FROM thread_messages WHERE thread = ?1 ORDER BY number",
    )
    .bind(id)
    .fetch_all(&mut *connection)
    .await
    .map_err(unreadable)?;
    let wordings: Vec<WordingRow> = sqlx::query_as(
        "SELECT decisions.number AS decision, answers, by_name, at, decided, why, considered \
         FROM decisions JOIN decision_wordings \
         ON decision_wordings.thread = decisions.thread AND decision_wordings.decision = decisions.number \
         WHERE decisions.thread = ?1 ORDER BY decisions.number, decision_wordings.number",
    )
    .bind(id)
    .fetch_all(&mut *connection)
    .await
    .map_err(unreadable)?;
    let drafts = sqlx::query_as(
        "SELECT name, title, decision, tags, outcome, why, repo, checks, paths, out_of_scope, needs, \
         sent_by, sent_at, reads, issues, priority FROM thread_drafts WHERE thread = ?1 ORDER BY position",
    )
    .bind(id)
    .fetch_all(&mut *connection)
    .await
    .map_err(unreadable)?;
    let proposals: Vec<ProposalRow> = sqlx::query_as(
        "SELECT number, by_name, at, decided, why, considered, handled_by, handled_at, accepted, \
         refused_by, refused_at, refusal, repos FROM proposals WHERE thread = ?1 ORDER BY number",
    )
    .bind(id)
    .fetch_all(&mut *connection)
    .await
    .map_err(unreadable)?;
    let proposed: Vec<ProposedDraftRow> = sqlx::query_as(
        "SELECT proposal, name, title, decision, tags, outcome, why, repo, checks, paths, out_of_scope, \
         needs, NULL AS sent_by, NULL AS sent_at, reads, issues, priority FROM proposed_drafts WHERE thread = ?1 \
         ORDER BY proposal, position",
    )
    .bind(id)
    .fetch_all(&mut *connection)
    .await
    .map_err(unreadable)?;
    let splits: Vec<ProposedThreadRow> = sqlx::query_as(
        "SELECT proposal, title, about, follows FROM proposed_threads WHERE thread = ?1 \
         ORDER BY proposal, position",
    )
    .bind(id)
    .fetch_all(&mut *connection)
    .await
    .map_err(unreadable)?;
    let rows = ThreadRows {
        thread,
        messages,
        wordings,
        drafts,
        proposals,
        proposed,
        splits,
    };
    rows.into_stored().map(Some).map_err(corrupt)
}

impl PresenceStore for SqliteItemStore {
    async fn note_plume(&self, presence: &PlumePresence) -> Result<(), ItemStoreError> {
        let tags = row::joined(presence.tags.iter().map(Tag::as_str), " ");
        sqlx::query(
            "INSERT INTO plumes (plume, role, repos, tags, asked_at, harness, model, effort) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8) \
             ON CONFLICT (plume) DO UPDATE SET role = excluded.role, repos = excluded.repos, \
             tags = excluded.tags, asked_at = excluded.asked_at, harness = excluded.harness, \
             model = excluded.model, effort = excluded.effort",
        )
        .bind(presence.plume.as_str())
        .bind(presence.role.as_str())
        .bind(row::joined(
            presence.repos.iter().map(RepoName::as_str),
            " ",
        ))
        .bind(tags)
        .bind(presence.asked_at.get())
        .bind(presence.craft.as_ref().map(|craft| craft.harness.as_str()))
        .bind(presence.craft.as_ref().and_then(|craft| craft.model.as_ref().map(ModelName::as_str)))
        .bind(presence.craft.as_ref().and_then(|craft| craft.effort.as_ref().map(EffortLevel::as_str)))
        .execute(&self.pool)
        .await
        .map(|_| ())
        .map_err(unreadable)
    }

    async fn plumes(&self) -> Result<Vec<PlumePresence>, ItemStoreError> {
        let rows: Vec<PresenceRow> =
            sqlx::query_as("SELECT plume, role, repos, tags, asked_at, harness, model, effort FROM plumes ORDER BY plume")
                .fetch_all(&self.pool)
                .await
                .map_err(unreadable)?;
        rows.into_iter()
            .map(PresenceRow::into_presence)
            .collect::<Result<_, _>>()
            .map_err(corrupt)
    }
}

impl ThreadStore for SqliteItemStore {
    async fn thread(&self, id: &ThreadId) -> Result<Option<StoredThread>, ItemStoreError> {
        let mut snapshot = self.pool.begin().await.map_err(unreadable)?;
        read_thread(&mut snapshot, id.as_str()).await
    }

    async fn threads(&self) -> Result<Vec<StoredThread>, ItemStoreError> {
        let mut snapshot = self.pool.begin().await.map_err(unreadable)?;
        let ids: Vec<String> = sqlx::query_scalar("SELECT id FROM threads ORDER BY id")
            .fetch_all(&mut *snapshot)
            .await
            .map_err(unreadable)?;
        let mut threads = Vec::new();
        for id in ids {
            threads.extend(read_thread(&mut snapshot, &id).await?);
        }
        Ok(threads)
    }

    async fn write_thread(
        &self,
        change: &ThreadChange,
        items: &[Change],
    ) -> Result<(), UpdateError> {
        let mut transaction = self
            .pool
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(unwritable)?;
        write_thread_row(&mut transaction, change).await?;
        write_thread_parts(&mut transaction, &change.thread)
            .await
            .map_err(unwritable)?;
        apply_in(&mut transaction, items).await?;
        transaction.commit().await.map_err(unwritable)
    }

    async fn seen_designer(&self, seen: &DesignerSeen) -> Result<(), ItemStoreError> {
        sqlx::query(
            "INSERT INTO designers (plume, repo, seen_at) VALUES (?1, ?2, ?3) \
             ON CONFLICT (plume, repo) DO UPDATE SET seen_at = excluded.seen_at",
        )
        .bind(seen.plume.as_str())
        .bind(seen.repo.as_str())
        .bind(seen.at.get())
        .execute(&self.pool)
        .await
        .map(|_| ())
        .map_err(unreadable)
    }

    async fn designers(&self) -> Result<Vec<DesignerSeen>, ItemStoreError> {
        let rows: Vec<DesignerRow> =
            sqlx::query_as("SELECT plume, repo, seen_at FROM designers ORDER BY plume, repo")
                .fetch_all(&self.pool)
                .await
                .map_err(unreadable)?;
        rows.into_iter()
            .map(DesignerRow::into_seen)
            .collect::<Result<_, _>>()
            .map_err(corrupt)
    }
}
