mod aerie;
mod chat;
mod draft;
mod edit;
mod history;
mod idea_sources;
mod ideas;
mod question;
mod row;
mod spec;
mod suspension;
mod usage;
mod work_waits;

use std::str::FromStr;
use std::time::Duration;

use plumage_backend_app::WorkAsked;
use plumage_backend_app::{
    Change, Detail, InsertError, ItemStore, ItemStoreError, PresenceStore, Revision, Stored,
    TakeError, UpdateError,
};
use plumage_backend_domain::{Item, ProgressEntry, Question, StatusReport, WorkResult};
use plumage_kernel::{
    BranchName, CheckOutput, CommitId, Fault, ItemName, PlumeName, PlumePresence, Prose,
    QuestionId, Tag, UnixMillis,
};
use plumage_kernel::{EffortLevel, Finding, ItemEdit, Line, ModelName, RepoName, Results};
use sqlx::query::Query;
use sqlx::sqlite::{SqliteArguments, SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions};
use sqlx::{Sqlite, SqliteConnection, SqlitePool, migrate::MigrateError};

use edit::{EditColumns, EditRow, into_edits};
use history::{CheckRunRow, PointResultRow, ProgressRow, ResultRow, SmallDifferenceRow, StatusRow};
use question::{TurnColumns, TurnRow, by_item, into_questions};
use row::{Columns, CorruptRow, ItemRow, PresenceRow};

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
             withdrawn_reason, claimed_before, reads, harness, model, effort, issues, verify_after_merge, level, priority, first_claimed_at, worked_ms, merge_why, merge_pull, held_back_by, design_project, design_name, merge_gate, project, paused_for, listing, hold_for_approval, \
             (SELECT by_name FROM project_suspensions aside WHERE aside.project = items.project AND aside.ended_at IS NULL) AS suspended_by, \
             (SELECT at FROM project_suspensions aside WHERE aside.project = items.project AND aside.ended_at IS NULL) AS suspended_at, \
             (SELECT ends_sessions FROM project_suspensions aside WHERE aside.project = items.project AND aside.ended_at IS NULL) AS ends_sessions \
             FROM items ",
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
        .bind(c.merge_why)
        .bind(c.merge_pull)
        .bind(c.held_back_by)
        .bind(c.design_project)
        .bind(c.design_name)
        .bind(c.merge_gate)
        .bind(c.project)
        .bind(c.paused_for)
        .bind(c.listing)
        .bind(c.hold_for_approval)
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
                 level = ?42, priority = ?43, first_claimed_at = ?44, worked_ms = ?45, merge_why = ?46, merge_pull = ?47, held_back_by = ?48, design_project = ?49, design_name = ?50, merge_gate = ?51, project = ?52, paused_for = ?53, listing = ?54, hold_for_approval = ?55, revision = revision + 1 \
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
                 withdrawn_reason, claimed_before, reads, harness, model, effort, issues, verify_after_merge, level, priority, first_claimed_at, worked_ms, merge_why, merge_pull, held_back_by, design_project, design_name, merge_gate, project, paused_for, listing, hold_for_approval) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, \
                 ?21, ?22, ?23, ?24, ?25, ?26, ?27, ?28, ?29, ?30, ?31, ?32, ?33, ?34, ?35, ?36, ?37, ?38, ?39, ?40, ?41, ?42, ?43, ?44, ?45, ?46, ?47, ?48, ?49, ?50, ?51, ?52, ?53, ?54, ?55)",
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
        "UPDATE items SET result_by = ?2, result_summary = ?3, result_commit = ?4, result_checked_at = ?5, \
         result_judged = ?6, result_other = ?7 WHERE name = ?1",
    )
    .bind(name.as_str())
    .bind(result.by.as_ref().map(PlumeName::as_str))
    .bind(result.summary.as_str())
    .bind(result.final_commit.as_ref().map(CommitId::as_str))
    .bind(result.checked.as_ref().map(|checked| checked.at.get()))
    .bind(result.results.is_some())
    .bind(
        result
            .results
            .as_ref()
            .and_then(Results::other)
            .map(Prose::as_str),
    )
    .execute(&mut *connection)
    .await?;
    sqlx::query("DELETE FROM item_point_results WHERE item = ?1")
        .bind(name.as_str())
        .execute(&mut *connection)
        .await?;
    for given in result.results.iter().flat_map(Results::points) {
        let (wrong, to_do) = match &given.finding {
            Finding::Passed => (None, None),
            Finding::Failed { wrong, to_do } => (Some(wrong.as_str()), Some(to_do.as_str())),
        };
        sqlx::query(
            "INSERT INTO item_point_results (item, point, passed, wrong, to_do) \
             VALUES (?1,?2,?3,?4,?5)",
        )
        .bind(name.as_str())
        .bind(i64::try_from(given.point).unwrap_or(i64::MAX))
        .bind(wrong.is_none())
        .bind(wrong)
        .bind(to_do)
        .execute(&mut *connection)
        .await?;
    }
    sqlx::query("DELETE FROM item_small_differences WHERE item = ?1")
        .bind(name.as_str())
        .execute(&mut *connection)
        .await?;
    for (position, difference) in result.results.iter().flat_map(Results::small).enumerate() {
        sqlx::query(
            "INSERT INTO item_small_differences (item, position, screen, what) \
             VALUES (?1,?2,?3,?4)",
        )
        .bind(name.as_str())
        .bind(i64::try_from(position).unwrap_or(i64::MAX))
        .bind(difference.screen.as_str())
        .bind(difference.what.as_str())
        .execute(&mut *connection)
        .await?;
    }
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
            "SELECT name, result_by, result_summary, result_commit, result_checked_at, \
                    result_judged, result_other \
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
        let points: Vec<PointResultRow> = sqlx::query_as(
            "SELECT item, point, passed, wrong, to_do FROM item_point_results WHERE item = ?1 ORDER BY point",
        )
        .bind(name.as_str())
        .fetch_all(&mut *snapshot)
        .await
        .map_err(unreadable)?;
        let small: Vec<SmallDifferenceRow> = sqlx::query_as(
            "SELECT item, screen, what FROM item_small_differences WHERE item = ?1 ORDER BY position",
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
                .map(|row| row.into_result(runs, points, small))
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
            "SELECT EXISTS (SELECT 1 FROM items WHERE state = 'claimed' AND plume = ?1 AND expires_at > ?2 AND paused_for IS NULL)",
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

    async fn delete(
        &self,
        changes: &[Change],
        items: &[(ItemName, Revision)],
    ) -> Result<(), UpdateError> {
        let mut transaction = self
            .pool
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(unwritable)?;
        apply_in(&mut transaction, changes).await?;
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
            "DELETE FROM item_steps WHERE item = ?1",
            "DELETE FROM item_check_runs WHERE item = ?1",
            "DELETE FROM item_point_results WHERE item = ?1",
            "DELETE FROM item_pictures WHERE item = ?1",
            "DELETE FROM item_small_differences WHERE item = ?1",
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
