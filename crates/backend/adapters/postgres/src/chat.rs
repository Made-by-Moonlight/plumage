use std::collections::HashMap;

use plumage_backend_app::{
    Change, ChatStore, ChatWriteError, IdeasWrite, ItemStoreError, SuspensionWrite,
};
use plumage_kernel::{
    Awaited, ChatImage, ChatMessage, Design, DesignPreview, DesignVersion, Fault, Gate, GateRecord,
    KeptDesign, Line, MergeGates, PastSuspension, PlumeName, Preview, PreviewFailure, Previewed,
    Project, ProjectId, Prose, QuestionId, ReplyHold, SignOff, Suspension, TextError, Title,
    ToldBuilder, UnixMillis, Work, WorkId, WorkIdeas, WorkState, WorkWait,
};
use sqlx::PgConnection;

use crate::ideas;
use crate::row::{CorruptRow, bad_image, bad_name, bad_text};
use crate::suspension;
use crate::work_waits;
use crate::{PgItemStore, corrupt, fault, unreadable};

#[derive(Debug, sqlx::FromRow)]
struct ProjectRow {
    id: String,
    title: String,
    created_at: i64,
    suspended_by: Option<String>,
    suspended_at: Option<i64>,
    ends_sessions: Option<bool>,
}

#[derive(Debug, sqlx::FromRow)]
struct WorkRow {
    project: String,
    id: String,
    label: String,
    done: bool,
    waiting: Option<String>,
    archived: bool,
    awaited_at: Option<i64>,
    held_by: Option<String>,
    held_since: Option<i64>,
    held_until: Option<i64>,
}

#[derive(Debug, sqlx::FromRow)]
struct ImageRow {
    number: i64,
    name: String,
    data: Vec<u8>,
}

#[derive(Debug, sqlx::FromRow)]
struct GateRecordRow {
    by_name: String,
    at: i64,
    what: String,
}

fn gates_of(project: &ProjectId, kept: &[String]) -> Result<MergeGates, CorruptRow> {
    let row = format!("{project}/gates");
    let gates = kept
        .iter()
        .map(|text| {
            Gate::parse(text).map_err(|_unreadable| CorruptRow::Gate {
                row: row.clone(),
                value: text.clone(),
            })
        })
        .collect::<Result<Vec<_>, _>>()?;
    MergeGates::parse(gates).map_err(|source| CorruptRow::Gates { row, source })
}

#[derive(Debug, sqlx::FromRow)]
struct DesignRow {
    name: String,
    version: i64,
    by_name: String,
    at: i64,
}

#[derive(Debug, sqlx::FromRow)]
struct KeptDesignRow {
    name: String,
    version: i64,
    by_name: String,
    at: i64,
    html: String,
}

#[derive(Debug, sqlx::FromRow)]
struct PreviewedRow {
    name: String,
    version: i64,
}

#[derive(Debug, sqlx::FromRow)]
struct PreviewRow {
    picture: Option<Vec<u8>>,
    reason: Option<String>,
    link: Option<String>,
}

fn count_of(row: &str, version: i64) -> Result<u32, CorruptRow> {
    u32::try_from(version).map_err(|source| CorruptRow::Count {
        row: row.to_owned(),
        column: "version",
        source,
    })
}

impl PreviewRow {
    fn into_preview(
        self,
        project: &ProjectId,
        name: &Line,
        version: u32,
    ) -> Result<DesignPreview, CorruptRow> {
        let row = format!("{project}/{name}");
        let preview = match (self.picture, self.reason, self.link) {
            (Some(bytes), _, _) => {
                Preview::Picture(ChatImage::parse(name.as_str(), bytes).map_err(bad_image(&row))?)
            }
            (None, Some(reason), Some(link)) => Preview::Failed(PreviewFailure {
                reason: Prose::parse(&reason).map_err(bad_text(&row, "reason"))?,
                link: Prose::parse(&link).map_err(bad_text(&row, "link"))?,
            }),
            (None, _, _) => {
                return Err(CorruptRow::Text {
                    row,
                    column: "reason",
                    source: TextError::Blank,
                });
            }
        };
        Ok(DesignPreview {
            name: name.clone(),
            version,
            preview,
        })
    }
}

#[derive(Debug, sqlx::FromRow)]
struct MessageRow {
    project: String,
    number: i64,
    work: String,
    by_name: String,
    at: i64,
    body: String,
    told_decided: Option<String>,
    told_text: Option<String>,
}

impl ProjectRow {
    fn into_project(self) -> Result<Project, CorruptRow> {
        let suspended = match (&self.suspended_by, self.suspended_at) {
            (Some(by), Some(at)) => Some(Suspension {
                by: PlumeName::parse(by).map_err(bad_name(&self.id, "suspended_by"))?,
                at: UnixMillis::new(at),
                ends_sessions: self.ends_sessions.unwrap_or_default(),
            }),
            (_, None) | (None, _) => None,
        };
        Ok(Project {
            suspended,
            id: ProjectId::parse(&self.id).map_err(bad_name(&self.id, "id"))?,
            title: Title::parse(&self.title).map_err(|source| CorruptRow::Title {
                row: self.id.clone(),
                source,
            })?,
            created_at: UnixMillis::new(self.created_at),
        })
    }
}

impl WorkRow {
    fn into_work(self) -> Result<Work, CorruptRow> {
        let row = format!("{}/{}", self.project, self.id);
        Ok(Work {
            id: WorkId::parse(&self.id).map_err(bad_name(&row, "id"))?,
            project: ProjectId::parse(&self.project).map_err(bad_name(&row, "project"))?,
            label: Title::parse(&self.label).map_err(|source| CorruptRow::Title {
                row: row.clone(),
                source,
            })?,
            state: if self.done {
                WorkState::Done
            } else {
                WorkState::Open
            },
            waiting: self
                .waiting
                .as_deref()
                .map(QuestionId::parse)
                .transpose()
                .map_err(bad_name(&row, "waiting"))?,
            archived: self.archived,
            awaited: self.awaited(&row)?,
        })
    }

    fn awaited(&self, row: &str) -> Result<Option<Awaited>, CorruptRow> {
        let hold = match (&self.held_by, self.held_since, self.held_until) {
            (Some(by), Some(since), Some(until)) => Some(ReplyHold {
                by: PlumeName::parse(by).map_err(bad_name(row, "held_by"))?,
                since: UnixMillis::new(since),
                until: UnixMillis::new(until),
            }),
            (None, None, None) => None,
            (Some(_) | None, Some(_) | None, Some(_) | None) => {
                return Err(CorruptRow::Missing {
                    row: row.to_owned(),
                    column: "held_until",
                });
            }
        };
        match (self.awaited_at, hold) {
            (Some(asked_at), hold) => Ok(Some(Awaited {
                asked_at: UnixMillis::new(asked_at),
                hold,
            })),
            (None, None) => Ok(None),
            (None, Some(_)) => Err(CorruptRow::Missing {
                row: row.to_owned(),
                column: "awaited_at",
            }),
        }
    }
}

fn design_version(
    project: &ProjectId,
    name: &str,
    version: i64,
    by_name: &str,
    at: i64,
) -> Result<DesignVersion, CorruptRow> {
    let row = format!("{project}/{name}");
    Ok(DesignVersion {
        name: Line::parse(name).map_err(bad_text(&row, "name"))?,
        version: u32::try_from(version).map_err(|source| CorruptRow::Count {
            row: row.clone(),
            column: "version",
            source,
        })?,
        by: PlumeName::parse(by_name).map_err(bad_name(&row, "by_name"))?,
        at: UnixMillis::new(at),
    })
}

impl MessageRow {
    fn into_message(self, images: Vec<ChatImage>) -> Result<ChatMessage, CorruptRow> {
        let row = format!("{}/{}", self.project, self.work);
        Ok(ChatMessage {
            work: WorkId::parse(&self.work).map_err(bad_name(&row, "work"))?,
            by: PlumeName::parse(&self.by_name).map_err(bad_name(&row, "by_name"))?,
            at: UnixMillis::new(self.at),
            text: Prose::parse(&self.body).map_err(bad_text(&row, "body"))?,
            images,
            told: match (self.told_decided, self.told_text) {
                (Some(decided), Some(told)) => Some(ToldBuilder {
                    decided: Line::parse(&decided).map_err(bad_text(&row, "told_decided"))?,
                    told: Prose::parse(&told).map_err(bad_text(&row, "told_text"))?,
                }),
                (None, _) | (_, None) => None,
            },
        })
    }
}

async fn insert_message(
    connection: &mut PgConnection,
    project: &ProjectId,
    message: &ChatMessage,
) -> Result<(), ChatWriteError> {
    if !has_project(connection, project).await?
        || !has_work(connection, project, &message.work).await?
    {
        return Err(ChatWriteError::UnknownWork);
    }
    let number: i64 = sqlx::query_scalar(
        "INSERT INTO chat_messages (project, number, work, by_name, at, body, told_decided, told_text) \
         VALUES ($1, (SELECT COALESCE(MAX(number), 0) + 1 FROM chat_messages WHERE project = $1), \
             $2, $3, $4, $5, $6, $7) RETURNING number",
    )
    .bind(project.as_str())
    .bind(message.work.as_str())
    .bind(message.by.as_str())
    .bind(message.at.get())
    .bind(message.text.as_str())
    .bind(message.told.as_ref().map(|told| told.decided.as_str()))
    .bind(message.told.as_ref().map(|told| told.told.as_str()))
    .fetch_one(&mut *connection)
    .await
    .map_err(unwritable_chat)?;
    for (position, image) in (0_i64..).zip(&message.images) {
        sqlx::query(
            "INSERT INTO chat_images (project, number, position, name, media_type, data) \
             VALUES ($1, $2, $3, $4, $5, $6)",
        )
        .bind(project.as_str())
        .bind(number)
        .bind(position)
        .bind(image.name.as_str())
        .bind(image.kind.media_type())
        .bind(image.bytes.as_slice())
        .execute(&mut *connection)
        .await
        .map_err(unwritable_chat)?;
    }
    Ok(())
}

async fn insert_designs(
    connection: &mut PgConnection,
    project: &ProjectId,
    message: &ChatMessage,
    designs: &[Design],
) -> Result<Vec<DesignVersion>, ChatWriteError> {
    let mut kept = Vec::with_capacity(designs.len());
    for design in designs {
        let version: i64 = sqlx::query_scalar(
            "INSERT INTO chat_designs (project, name, version, by_name, at, html) \
             VALUES ($1, $2, \
                 (SELECT COALESCE(MAX(version), 0) + 1 FROM chat_designs \
                     WHERE project = $1 AND name = $2), \
                 $3, $4, $5) RETURNING version",
        )
        .bind(project.as_str())
        .bind(design.name.as_str())
        .bind(message.by.as_str())
        .bind(message.at.get())
        .bind(design.html.as_str())
        .fetch_one(&mut *connection)
        .await
        .map_err(unwritable_chat)?;
        let version = design_version(
            project,
            design.name.as_str(),
            version,
            message.by.as_str(),
            message.at.get(),
        )
        .map_err(corrupt_chat)?;
        kept.push(version);
    }
    Ok(kept)
}

async fn remove_aerie(
    connection: &mut PgConnection,
    project: &ProjectId,
) -> Result<(), ChatWriteError> {
    for statement in [
        "DELETE FROM aerie_off WHERE project = $1",
        "DELETE FROM aerie_acts WHERE project = $1",
        "DELETE FROM aerie_wakes WHERE project = $1",
        "DELETE FROM aerie_limits WHERE project = $1",
    ] {
        sqlx::query(statement)
            .bind(project.as_str())
            .execute(&mut *connection)
            .await
            .map_err(unwritable_chat)?;
    }
    Ok(())
}

pub(crate) async fn has_project(
    connection: &mut PgConnection,
    project: &ProjectId,
) -> Result<bool, ChatWriteError> {
    let found: Option<String> =
        sqlx::query_scalar("SELECT id FROM projects WHERE id = $1 FOR UPDATE")
            .bind(project.as_str())
            .fetch_optional(connection)
            .await
            .map_err(unwritable_chat)?;
    Ok(found.is_some())
}

pub(crate) async fn has_work(
    connection: &mut PgConnection,
    project: &ProjectId,
    work: &WorkId,
) -> Result<bool, ChatWriteError> {
    let found: Option<String> =
        sqlx::query_scalar("SELECT id FROM chat_work WHERE project = $1 AND id = $2")
            .bind(project.as_str())
            .bind(work.as_str())
            .fetch_optional(connection)
            .await
            .map_err(unwritable_chat)?;
    Ok(found.is_some())
}

async fn insert_work(connection: &mut PgConnection, work: &Work) -> Result<(), ChatWriteError> {
    sqlx::query(
            "INSERT INTO chat_work (project, id, position, label, done, waiting, archived, awaited_at, held_by, \
                 held_since, held_until) \
             VALUES ($1, $2, \
                 (SELECT COALESCE(MAX(position), 0) + 1 FROM chat_work WHERE project = $1), \
                 $3, $4, $5, $6, $7, $8, $9, $10)",
        )
        .bind(work.project.as_str())
        .bind(work.id.as_str())
        .bind(work.label.as_str())
        .bind(work.state == WorkState::Done)
        .bind(work.waiting.as_ref().map(QuestionId::as_str))
        .bind(work.archived)
        .bind(work.awaited.as_ref().map(|awaited| awaited.asked_at.get()))
        .bind(held(work).map(|hold| hold.by.as_str()))
        .bind(held(work).map(|hold| hold.since.get()))
        .bind(held(work).map(|hold| hold.until.get()))
        .execute(connection)
        .await
        .map_err(unwritable_chat)?;
    Ok(())
}

async fn swap_awaited_on(
    connection: &mut PgConnection,
    project: &ProjectId,
    work: &WorkId,
    expected: Option<&Awaited>,
    next: Option<&Awaited>,
) -> Result<bool, ChatWriteError> {
    sqlx::query(
        "UPDATE chat_work SET awaited_at = $5, held_by = $6, held_since = $7, held_until = $8 \
             WHERE project = $1 AND id = $2 \
             AND awaited_at IS NOT DISTINCT FROM $3::bigint \
             AND held_by IS NOT DISTINCT FROM $4::text \
             AND held_since IS NOT DISTINCT FROM $9::bigint \
             AND held_until IS NOT DISTINCT FROM $10::bigint",
    )
    .bind(project.as_str())
    .bind(work.as_str())
    .bind(expected.map(|awaited| awaited.asked_at.get()))
    .bind(
        expected
            .and_then(|awaited| awaited.hold.as_ref())
            .map(|hold| hold.by.as_str()),
    )
    .bind(next.map(|awaited| awaited.asked_at.get()))
    .bind(
        next.and_then(|awaited| awaited.hold.as_ref())
            .map(|hold| hold.by.as_str()),
    )
    .bind(
        next.and_then(|awaited| awaited.hold.as_ref())
            .map(|hold| hold.since.get()),
    )
    .bind(
        next.and_then(|awaited| awaited.hold.as_ref())
            .map(|hold| hold.until.get()),
    )
    .bind(
        expected
            .and_then(|awaited| awaited.hold.as_ref())
            .map(|hold| hold.since.get()),
    )
    .bind(
        expected
            .and_then(|awaited| awaited.hold.as_ref())
            .map(|hold| hold.until.get()),
    )
    .execute(connection)
    .await
    .map(|done| done.rows_affected() == 1)
    .map_err(unwritable_chat)
}

fn held(work: &Work) -> Option<&ReplyHold> {
    work.awaited.as_ref()?.hold.as_ref()
}

pub(crate) fn corrupt_chat(error: CorruptRow) -> ChatWriteError {
    ChatWriteError::Unavailable(Fault::new(error))
}

pub(crate) fn unwritable_chat(error: sqlx::Error) -> ChatWriteError {
    ChatWriteError::Unavailable(fault(error))
}

async fn move_waits(
    transaction: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    project_id: &str,
    from: &str,
    into: &str,
) -> Result<(), ChatWriteError> {
    sqlx::query("LOCK TABLE work_waits IN SHARE ROW EXCLUSIVE MODE")
        .execute(&mut **transaction)
        .await
        .map_err(unwritable_chat)?;
    let kept = work_waits::all(&mut **transaction)
        .await
        .map_err(|ItemStoreError::Unavailable(fault)| ChatWriteError::Unavailable(fault))?;
    let row = format!("{project_id}: {from} -> {into}");
    let project = ProjectId::parse(project_id)
        .map_err(bad_name(&row, "project"))
        .map_err(corrupt_chat)?;
    let from = WorkId::parse(from)
        .map_err(bad_name(&row, "work"))
        .map_err(corrupt_chat)?;
    let into = WorkId::parse(into)
        .map_err(bad_name(&row, "work"))
        .map_err(corrupt_chat)?;
    let joined = WorkWait::joined(&kept, &project, &from, &into)
        .map_err(|_looped| ChatWriteError::Changed)?;
    sqlx::query("DELETE FROM work_waits WHERE (project = $1 AND work = $2) OR (needs_project = $1 AND needs_work = $2)")
        .bind(project_id)
        .bind(from.as_str())
        .execute(&mut **transaction)
        .await
        .map_err(unwritable_chat)?;
    for link in joined {
        sqlx::query(
            "INSERT INTO work_waits (project, work, needs_project, needs_work) \
             VALUES ($1, $2, $3, $4) ON CONFLICT DO NOTHING",
        )
        .bind(link.work.project.as_str())
        .bind(link.work.work.as_str())
        .bind(link.needs.project.as_str())
        .bind(link.needs.work.as_str())
        .execute(&mut **transaction)
        .await
        .map_err(unwritable_chat)?;
    }
    Ok(())
}

async fn move_spec(
    transaction: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    project_id: &str,
    from: &str,
    into: &str,
    decisions: i64,
) -> Result<(), ChatWriteError> {
    let lines = after(
        transaction,
        "SELECT COALESCE(MAX(line), 0) FROM spec_wordings WHERE project = $1 AND work = $2",
        project_id,
        into,
    )
    .await?;
    for sql in [
        "UPDATE spec_wordings SET work = $3, line = line + $5, \
                 cause_name = CASE WHEN cause_kind = 'agreed' THEN \
                     $3 || '-d' || (CAST(substr(cause_name, length($2) + 3) AS BIGINT) + $4) \
                 ELSE cause_name END \
             WHERE project = $1 AND work = $2",
        "UPDATE spec_built_differently SET work = $3, line = line + $5, \
                 settled_name = CASE WHEN settled_kind = 'agreed' THEN \
                     $3 || '-d' || (CAST(substr(settled_name, length($2) + 3) AS BIGINT) + $4) \
                 ELSE settled_name END \
             WHERE project = $1 AND work = $2",
    ] {
        sqlx::query(sql)
            .bind(project_id)
            .bind(from)
            .bind(into)
            .bind(decisions)
            .bind(lines)
            .execute(&mut **transaction)
            .await
            .map_err(unwritable_chat)?;
    }
    Ok(())
}

impl ChatStore for PgItemStore {
    async fn projects(&self) -> Result<Vec<Project>, ItemStoreError> {
        let rows: Vec<ProjectRow> =
            sqlx::query_as("SELECT id, title, created_at, aside.by_name AS suspended_by, aside.at AS suspended_at, \
                 aside.ends_sessions AS ends_sessions FROM projects \
                 LEFT JOIN project_suspensions aside ON aside.project = id AND aside.ended_at IS NULL \
                 ORDER BY id")
                .fetch_all(&self.pool)
                .await
                .map_err(unreadable)?;
        rows.into_iter()
            .map(ProjectRow::into_project)
            .collect::<Result<_, _>>()
            .map_err(corrupt)
    }

    async fn project_work(&self, project: &ProjectId) -> Result<Vec<Work>, ItemStoreError> {
        let rows: Vec<WorkRow> = sqlx::query_as(
            "SELECT project, id, label, done, waiting, archived, awaited_at, held_by, held_since, \
             held_until FROM chat_work \
             WHERE project = $1 ORDER BY position",
        )
        .bind(project.as_str())
        .fetch_all(&self.pool)
        .await
        .map_err(unreadable)?;
        rows.into_iter()
            .map(WorkRow::into_work)
            .collect::<Result<_, _>>()
            .map_err(corrupt)
    }

    async fn chat_messages(
        &self,
        project: &ProjectId,
        only: Option<&WorkId>,
    ) -> Result<Vec<ChatMessage>, ItemStoreError> {
        let rows: Vec<MessageRow> = sqlx::query_as(
            "SELECT project, number, work, by_name, at, body, told_decided, told_text FROM chat_messages \
             WHERE project = $1 AND ($2::text IS NULL OR work = $2) ORDER BY number",
        )
        .bind(project.as_str())
        .bind(only.map(WorkId::as_str))
        .fetch_all(&self.pool)
        .await
        .map_err(unreadable)?;
        let pictures: Vec<ImageRow> = sqlx::query_as(
            "SELECT i.number, i.name, i.data FROM chat_images i \
             JOIN chat_messages m ON m.project = i.project AND m.number = i.number \
             WHERE i.project = $1 AND ($2::text IS NULL OR m.work = $2) \
             ORDER BY i.number, i.position",
        )
        .bind(project.as_str())
        .bind(only.map(WorkId::as_str))
        .fetch_all(&self.pool)
        .await
        .map_err(unreadable)?;
        let mut kept: HashMap<i64, Vec<ChatImage>> = HashMap::new();
        for picture in pictures {
            let row = format!("{project}/{}", picture.number);
            let image = ChatImage::parse(&picture.name, picture.data)
                .map_err(bad_image(&row))
                .map_err(corrupt)?;
            kept.entry(picture.number).or_default().push(image);
        }
        rows.into_iter()
            .map(|row| {
                let images = kept.remove(&row.number).unwrap_or_default();
                row.into_message(images)
            })
            .collect::<Result<_, _>>()
            .map_err(corrupt)
    }

    async fn work_ideas(&self, project: &ProjectId) -> Result<Vec<WorkIdeas>, ItemStoreError> {
        ideas::read(self, project).await
    }

    async fn write_ideas(
        &self,
        project: &ProjectId,
        work: &WorkId,
        write: &IdeasWrite,
        items: &[Change],
    ) -> Result<(), ChatWriteError> {
        ideas::write(self, project, work, write, items).await
    }

    async fn add_project(&self, project: &Project) -> Result<(), ChatWriteError> {
        let mut transaction = self.pool.begin().await.map_err(unwritable_chat)?;
        let added = sqlx::query(
            "INSERT INTO projects (id, title, created_at) VALUES ($1, $2, $3) \
             ON CONFLICT (id) DO NOTHING",
        )
        .bind(project.id.as_str())
        .bind(project.title.as_str())
        .bind(project.created_at.get())
        .execute(&mut *transaction)
        .await
        .map_err(unwritable_chat)?;
        if added.rows_affected() == 0 {
            return Err(ChatWriteError::AlreadyExists);
        }
        transaction.commit().await.map_err(unwritable_chat)
    }

    async fn add_work(&self, work: &Work) -> Result<(), ChatWriteError> {
        let mut transaction = self.pool.begin().await.map_err(unwritable_chat)?;
        if !has_project(&mut transaction, &work.project).await? {
            return Err(ChatWriteError::UnknownProject);
        }
        if has_work(&mut transaction, &work.project, &work.id).await? {
            return Err(ChatWriteError::AlreadyExists);
        }
        insert_work(&mut transaction, work).await?;
        transaction.commit().await.map_err(unwritable_chat)
    }

    async fn replace_work(&self, work: &Work) -> Result<(), ChatWriteError> {
        let replaced = sqlx::query(
            "UPDATE chat_work SET label = $3, done = $4, waiting = $5 \
             WHERE project = $1 AND id = $2",
        )
        .bind(work.project.as_str())
        .bind(work.id.as_str())
        .bind(work.label.as_str())
        .bind(work.state == WorkState::Done)
        .bind(work.waiting.as_ref().map(QuestionId::as_str))
        .execute(&self.pool)
        .await
        .map_err(unwritable_chat)?;
        if replaced.rows_affected() == 1 {
            Ok(())
        } else {
            Err(ChatWriteError::UnknownWork)
        }
    }

    async fn swap_awaited(
        &self,
        project: &ProjectId,
        work: &WorkId,
        expected: Option<&Awaited>,
        next: Option<&Awaited>,
    ) -> Result<(), ChatWriteError> {
        let mut connection = self.pool.acquire().await.map_err(unwritable_chat)?;
        if swap_awaited_on(&mut connection, project, work, expected, next).await? {
            return Ok(());
        }
        if has_work(&mut connection, project, work).await? {
            Err(ChatWriteError::Changed)
        } else {
            Err(ChatWriteError::UnknownWork)
        }
    }

    async fn file_message(
        &self,
        project: &ProjectId,
        message: &ChatMessage,
    ) -> Result<(), ChatWriteError> {
        let mut transaction = self.pool.begin().await.map_err(unwritable_chat)?;
        insert_message(&mut transaction, project, message).await?;
        transaction.commit().await.map_err(unwritable_chat)
    }

    async fn file_designed_message(
        &self,
        project: &ProjectId,
        message: &ChatMessage,
        designs: &[Design],
    ) -> Result<Vec<DesignVersion>, ChatWriteError> {
        let mut transaction = self.pool.begin().await.map_err(unwritable_chat)?;
        insert_message(&mut transaction, project, message).await?;
        let kept = insert_designs(&mut transaction, project, message, designs).await?;
        transaction.commit().await.map_err(unwritable_chat)?;
        Ok(kept)
    }

    async fn designs(&self, project: &ProjectId) -> Result<Vec<DesignVersion>, ItemStoreError> {
        let rows: Vec<DesignRow> = sqlx::query_as(
            "SELECT name, version, by_name, at FROM chat_designs \
             WHERE project = $1 ORDER BY name, version",
        )
        .bind(project.as_str())
        .fetch_all(&self.pool)
        .await
        .map_err(unreadable)?;
        rows.into_iter()
            .map(|row| design_version(project, &row.name, row.version, &row.by_name, row.at))
            .collect::<Result<_, _>>()
            .map_err(corrupt)
    }

    async fn design(
        &self,
        project: &ProjectId,
        name: &Line,
        version: Option<u32>,
    ) -> Result<Option<KeptDesign>, ItemStoreError> {
        let row: Option<KeptDesignRow> = sqlx::query_as(
            "SELECT name, version, by_name, at, html FROM chat_designs \
             WHERE project = $1 AND name = $2 AND ($3::bigint IS NULL OR version = $3) \
             ORDER BY version DESC LIMIT 1",
        )
        .bind(project.as_str())
        .bind(name.as_str())
        .bind(version.map(i64::from))
        .fetch_optional(&self.pool)
        .await
        .map_err(unreadable)?;
        row.map(|row| {
            Ok(KeptDesign {
                version: design_version(project, &row.name, row.version, &row.by_name, row.at)?,
                html: row.html,
            })
        })
        .transpose()
        .map_err(corrupt)
    }

    async fn keep_preview(
        &self,
        project: &ProjectId,
        preview: &DesignPreview,
    ) -> Result<(), ChatWriteError> {
        let (picture, reason, link) = match &preview.preview {
            Preview::Picture(image) => (Some(image.bytes.as_slice()), None, None),
            Preview::Failed(failure) => (
                None,
                Some(failure.reason.as_str()),
                Some(failure.link.as_str()),
            ),
        };
        let made = sqlx::query(
            "INSERT INTO design_previews (project, name, version, picture, reason, link) \
             SELECT $1, $2, $3, $4::bytea, $5::text, $6::text FROM chat_designs \
             WHERE project = $1 AND name = $2 AND version = $3 \
             ON CONFLICT (project, name, version) DO UPDATE SET \
                 picture = excluded.picture, reason = excluded.reason, link = excluded.link",
        )
        .bind(project.as_str())
        .bind(preview.name.as_str())
        .bind(i64::from(preview.version))
        .bind(picture)
        .bind(reason)
        .bind(link)
        .execute(&self.pool)
        .await
        .map_err(unwritable_chat)?;
        if made.rows_affected() == 0 {
            return Err(ChatWriteError::UnknownWork);
        }
        Ok(())
    }

    async fn previewed(&self, project: &ProjectId) -> Result<Vec<Previewed>, ItemStoreError> {
        let rows: Vec<PreviewedRow> = sqlx::query_as(
            "SELECT name, version FROM design_previews WHERE project = $1 ORDER BY name, version",
        )
        .bind(project.as_str())
        .fetch_all(&self.pool)
        .await
        .map_err(unreadable)?;
        rows.into_iter()
            .map(|row| {
                let at = format!("{project}/{}", row.name);
                Ok(Previewed {
                    name: Line::parse(&row.name).map_err(bad_text(&at, "name"))?,
                    version: count_of(&at, row.version)?,
                })
            })
            .collect::<Result<_, CorruptRow>>()
            .map_err(corrupt)
    }

    async fn preview(
        &self,
        project: &ProjectId,
        name: &Line,
        version: u32,
    ) -> Result<Option<DesignPreview>, ItemStoreError> {
        let row: Option<PreviewRow> = sqlx::query_as(
            "SELECT picture, reason, link FROM design_previews \
             WHERE project = $1 AND name = $2 AND version = $3",
        )
        .bind(project.as_str())
        .bind(name.as_str())
        .bind(i64::from(version))
        .fetch_optional(&self.pool)
        .await
        .map_err(unreadable)?;
        row.map(|row| row.into_preview(project, name, version))
            .transpose()
            .map_err(corrupt)
    }

    async fn sign_off(
        &self,
        project: &ProjectId,
        sign_off: &SignOff,
    ) -> Result<(), ChatWriteError> {
        let made = sqlx::query(
            "INSERT INTO design_sign_offs (project, name, version, by_name, at) \
             SELECT $1, $2, $3::bigint, $4, $5::bigint FROM chat_designs \
             WHERE project = $1 AND name = $2 AND version = $3 \
             ON CONFLICT (project, name) DO UPDATE SET \
                 version = excluded.version, by_name = excluded.by_name, at = excluded.at",
        )
        .bind(project.as_str())
        .bind(sign_off.name.as_str())
        .bind(i64::from(sign_off.version))
        .bind(sign_off.by.as_str())
        .bind(sign_off.at.get())
        .execute(&self.pool)
        .await
        .map_err(unwritable_chat)?;
        if made.rows_affected() == 0 {
            return Err(ChatWriteError::UnknownWork);
        }
        Ok(())
    }

    async fn sign_offs(&self, project: &ProjectId) -> Result<Vec<SignOff>, ItemStoreError> {
        let rows: Vec<DesignRow> = sqlx::query_as(
            "SELECT name, version, by_name, at FROM design_sign_offs \
             WHERE project = $1 ORDER BY name",
        )
        .bind(project.as_str())
        .fetch_all(&self.pool)
        .await
        .map_err(unreadable)?;
        rows.into_iter()
            .map(|row| {
                design_version(project, &row.name, row.version, &row.by_name, row.at).map(
                    |signed| SignOff {
                        name: signed.name,
                        version: signed.version,
                        by: signed.by,
                        at: signed.at,
                    },
                )
            })
            .collect::<Result<_, _>>()
            .map_err(corrupt)
    }

    async fn merge_gates(&self, project: &ProjectId) -> Result<Option<MergeGates>, ItemStoreError> {
        let known: Option<String> = sqlx::query_scalar("SELECT id FROM projects WHERE id = $1")
            .bind(project.as_str())
            .fetch_optional(&self.pool)
            .await
            .map_err(unreadable)?;
        if known.is_none() {
            return Ok(None);
        }
        let kept: Vec<String> =
            sqlx::query_scalar("SELECT gate FROM project_gates WHERE project = $1 ORDER BY place")
                .bind(project.as_str())
                .fetch_all(&self.pool)
                .await
                .map_err(unreadable)?;
        if kept.is_empty() {
            return Ok(Some(MergeGates::standard()));
        }
        gates_of(project, &kept).map(Some).map_err(corrupt)
    }

    async fn change_merge_gates(
        &self,
        project: &ProjectId,
        expected: &MergeGates,
        gates: &MergeGates,
        record: &GateRecord,
    ) -> Result<(), ChatWriteError> {
        let mut transaction = self.pool.begin().await.map_err(unwritable_chat)?;
        if !has_project(&mut transaction, project).await? {
            return Err(ChatWriteError::UnknownProject);
        }
        let kept: Vec<String> =
            sqlx::query_scalar("SELECT gate FROM project_gates WHERE project = $1 ORDER BY place")
                .bind(project.as_str())
                .fetch_all(&mut *transaction)
                .await
                .map_err(unwritable_chat)?;
        let now = if kept.is_empty() {
            MergeGates::standard()
        } else {
            gates_of(project, &kept).map_err(corrupt_chat)?
        };
        if &now != expected {
            return Err(ChatWriteError::Changed);
        }
        sqlx::query("DELETE FROM project_gates WHERE project = $1")
            .bind(project.as_str())
            .execute(&mut *transaction)
            .await
            .map_err(unwritable_chat)?;
        for (index, gate) in gates.gates().iter().enumerate() {
            sqlx::query("INSERT INTO project_gates (project, place, gate) VALUES ($1, $2, $3)")
                .bind(project.as_str())
                .bind(i64::try_from(index).unwrap_or(i64::MAX))
                .bind(gate.text())
                .execute(&mut *transaction)
                .await
                .map_err(unwritable_chat)?;
        }
        sqlx::query(
            "INSERT INTO project_gate_changes (project, number, by_name, at, what) \
             SELECT $1, COALESCE(MAX(number), 0) + 1, $2, $3::bigint, $4 \
             FROM project_gate_changes WHERE project = $1",
        )
        .bind(project.as_str())
        .bind(record.by.as_str())
        .bind(record.at.get())
        .bind(record.what.as_str())
        .execute(&mut *transaction)
        .await
        .map_err(unwritable_chat)?;
        transaction.commit().await.map_err(unwritable_chat)
    }

    async fn suspensions(
        &self,
        project: &ProjectId,
    ) -> Result<Vec<PastSuspension>, ItemStoreError> {
        suspension::read(self, project).await
    }

    async fn write_suspension(
        &self,
        project: &ProjectId,
        expected: Option<&Suspension>,
        write: &SuspensionWrite,
        items: &[Change],
    ) -> Result<(), ChatWriteError> {
        suspension::write(self, project, expected, write, items).await
    }

    async fn merge_gate_changes(
        &self,
        project: &ProjectId,
    ) -> Result<Vec<GateRecord>, ItemStoreError> {
        let rows: Vec<GateRecordRow> = sqlx::query_as(
            "SELECT by_name, at, what FROM project_gate_changes WHERE project = $1 ORDER BY number",
        )
        .bind(project.as_str())
        .fetch_all(&self.pool)
        .await
        .map_err(unreadable)?;
        rows.into_iter()
            .map(|row| {
                let at = format!("{project}/gates");
                Ok(GateRecord {
                    by: PlumeName::parse(&row.by_name).map_err(bad_name(&at, "by_name"))?,
                    at: UnixMillis::new(row.at),
                    what: Line::parse(&row.what).map_err(bad_text(&at, "what"))?,
                })
            })
            .collect::<Result<_, CorruptRow>>()
            .map_err(corrupt)
    }

    async fn refile_work(
        &self,
        project: &ProjectId,
        from: &WorkId,
        into: &Work,
    ) -> Result<(), ChatWriteError> {
        let mut transaction = self.pool.begin().await.map_err(unwritable_chat)?;
        if into.project != *project || !has_work(&mut transaction, project, from).await? {
            return Err(ChatWriteError::UnknownWork);
        }
        if has_work(&mut transaction, project, &into.id).await? {
            return Err(ChatWriteError::Changed);
        }
        insert_work(&mut transaction, into).await?;
        sqlx::query("UPDATE chat_messages SET work = $3 WHERE project = $1 AND work = $2")
            .bind(project.as_str())
            .bind(from.as_str())
            .bind(into.id.as_str())
            .execute(&mut *transaction)
            .await
            .map_err(unwritable_chat)?;
        move_spec(
            &mut transaction,
            project.as_str(),
            from.as_str(),
            into.id.as_str(),
            0,
        )
        .await?;
        move_waits(
            &mut transaction,
            project.as_str(),
            from.as_str(),
            into.id.as_str(),
        )
        .await?;
        sqlx::query("DELETE FROM chat_work WHERE project = $1 AND id = $2")
            .bind(project.as_str())
            .bind(from.as_str())
            .execute(&mut *transaction)
            .await
            .map_err(unwritable_chat)?;
        transaction.commit().await.map_err(unwritable_chat)
    }

    async fn join_work(
        &self,
        project: &ProjectId,
        from: &WorkId,
        into: &WorkId,
    ) -> Result<(), ChatWriteError> {
        let mut transaction = self.pool.begin().await.map_err(unwritable_chat)?;
        if !has_work(&mut transaction, project, from).await?
            || !has_work(&mut transaction, project, into).await?
        {
            return Err(ChatWriteError::UnknownWork);
        }
        let project_id = project.as_str();
        let (from, into) = (from.as_str(), into.as_str());
        let decisions = after(
            &mut transaction,
            "SELECT COALESCE(MAX(number), 0) FROM chat_decisions WHERE project = $1 AND work = $2",
            project_id,
            into,
        )
        .await?;
        let proposals = after(
            &mut transaction,
            "SELECT COALESCE(MAX(number), 0) FROM chat_proposals WHERE project = $1 AND work = $2",
            project_id,
            into,
        )
        .await?;
        let sent = after(
            &mut transaction,
            "SELECT COALESCE(MAX(sent_position), 0) FROM chat_drafts WHERE project = $1 AND work = $2",
            project_id,
            into,
        )
        .await?;
        move_spec(&mut transaction, project_id, from, into, decisions).await?;
        move_waits(&mut transaction, project_id, from, into).await?;
        for sql in [
            "UPDATE chat_work SET \
                 waiting = COALESCE(waiting, (SELECT waiting FROM chat_work WHERE project = $1 AND id = $2)), \
                 awaited_at = CASE WHEN awaited_at IS NULL THEN \
                     (SELECT awaited_at FROM chat_work WHERE project = $1 AND id = $2) ELSE awaited_at END, \
                 held_by = CASE WHEN awaited_at IS NULL THEN \
                     (SELECT held_by FROM chat_work WHERE project = $1 AND id = $2) ELSE held_by END, \
                 held_since = CASE WHEN awaited_at IS NULL THEN \
                     (SELECT held_since FROM chat_work WHERE project = $1 AND id = $2) ELSE held_since END, \
                 held_until = CASE WHEN awaited_at IS NULL THEN \
                     (SELECT held_until FROM chat_work WHERE project = $1 AND id = $2) ELSE held_until END \
             WHERE project = $1 AND id = $3",
            "UPDATE chat_messages SET work = $3 WHERE project = $1 AND work = $2",
            "UPDATE design_usage SET work = $3 WHERE work = $2",
            "UPDATE items SET decided_in = $3 || '-d' || (CAST(substr(decided_in, length($2) + 3) AS BIGINT) + $4), \
                 revision = revision + 1 \
             WHERE substr(decided_in, 1, length($2) + 2) = $2 || '-d' \
                 AND substr(decided_in, length($2) + 3) <> '' \
                 AND substr(decided_in, length($2) + 3) !~ '[^0-9]'",
            "INSERT INTO chat_decisions (project, work, number, by_name, at, decided, why, considered, answers) \
             SELECT project, $3, number + $4, by_name, at, decided, why, considered, answers \
             FROM chat_decisions WHERE project = $1 AND work = $2",
            "INSERT INTO chat_decision_edits (project, work, decision, number, by_name, at, decided, why, considered) \
             SELECT project, $3, decision + $4, number, by_name, at, decided, why, considered \
             FROM chat_decision_edits WHERE project = $1 AND work = $2",
            "INSERT INTO chat_proposals (project, work, number, by_name, at, decided, why, considered, \
                 handled_by, handled_at, accepted) \
             SELECT project, $3, number + $5, by_name, at, decided, why, considered, handled_by, handled_at, accepted \
             FROM chat_proposals WHERE project = $1 AND work = $2",
            "INSERT INTO chat_drafts (project, work, proposal, name, position, title, decision, tags, outcome, \
                 why, repo, checks, paths, out_of_scope, needs, reads, issues, priority, judge, sent_by, sent_at, \
                 sent_position) \
             SELECT project, $3, proposal + $5, name, position, title, decision + $4, tags, outcome, why, repo, \
                 checks, paths, out_of_scope, needs, reads, issues, priority, judge, sent_by, sent_at, \
                 CASE WHEN sent_position IS NULL THEN NULL ELSE sent_position + $6 END \
             FROM chat_drafts WHERE project = $1 AND work = $2",
            "DELETE FROM chat_drafts WHERE project = $1 AND work = $2",
            "DELETE FROM chat_proposals WHERE project = $1 AND work = $2",
            "DELETE FROM chat_decision_edits WHERE project = $1 AND work = $2",
            "DELETE FROM chat_decisions WHERE project = $1 AND work = $2",
            "DELETE FROM chat_work WHERE project = $1 AND id = $2",
        ] {
            let mut query = sqlx::query(sql);
            for number in 1..=placeholders(sql) {
                query = match number {
                    1 => query.bind(project_id),
                    2 => query.bind(from),
                    3 => query.bind(into),
                    4 => query.bind(decisions),
                    5 => query.bind(proposals),
                    _ => query.bind(sent),
                };
            }
            query
                .execute(&mut *transaction)
                .await
                .map_err(unwritable_chat)?;
        }
        transaction.commit().await.map_err(unwritable_chat)
    }

    async fn set_archived(
        &self,
        project: &ProjectId,
        work: &[WorkId],
        archived: bool,
    ) -> Result<(), ChatWriteError> {
        let mut transaction = self.pool.begin().await.map_err(unwritable_chat)?;
        for id in work {
            if !has_work(&mut transaction, project, id).await? {
                return Err(ChatWriteError::UnknownWork);
            }
            sqlx::query("UPDATE chat_work SET archived = $3 WHERE project = $1 AND id = $2")
                .bind(project.as_str())
                .bind(id.as_str())
                .bind(archived)
                .execute(&mut *transaction)
                .await
                .map_err(unwritable_chat)?;
        }
        transaction.commit().await.map_err(unwritable_chat)
    }

    async fn remove_work(&self, project: &ProjectId, work: &WorkId) -> Result<(), ChatWriteError> {
        let mut transaction = self.pool.begin().await.map_err(unwritable_chat)?;
        if !has_project(&mut transaction, project).await?
            || !has_work(&mut transaction, project, work).await?
        {
            return Err(ChatWriteError::UnknownWork);
        }
        ideas::remove(&mut transaction, project, Some(work)).await?;
        sqlx::query(
            "DELETE FROM work_waits WHERE (project = $1 AND work = $2) \
                 OR (needs_project = $1 AND needs_work = $2)",
        )
        .bind(project.as_str())
        .bind(work.as_str())
        .execute(&mut *transaction)
        .await
        .map_err(unwritable_chat)?;
        sqlx::query("DELETE FROM spec_built_differently WHERE project = $1 AND work = $2")
            .bind(project.as_str())
            .bind(work.as_str())
            .execute(&mut *transaction)
            .await
            .map_err(unwritable_chat)?;
        sqlx::query("DELETE FROM spec_wordings WHERE project = $1 AND work = $2")
            .bind(project.as_str())
            .bind(work.as_str())
            .execute(&mut *transaction)
            .await
            .map_err(unwritable_chat)?;
        sqlx::query("DELETE FROM chat_messages WHERE project = $1 AND work = $2")
            .bind(project.as_str())
            .bind(work.as_str())
            .execute(&mut *transaction)
            .await
            .map_err(unwritable_chat)?;
        sqlx::query("DELETE FROM chat_work WHERE project = $1 AND id = $2")
            .bind(project.as_str())
            .bind(work.as_str())
            .execute(&mut *transaction)
            .await
            .map_err(unwritable_chat)?;
        transaction.commit().await.map_err(unwritable_chat)
    }

    async fn remove_project(&self, project: &ProjectId) -> Result<(), ChatWriteError> {
        let mut transaction = self.pool.begin().await.map_err(unwritable_chat)?;
        if !has_project(&mut transaction, project).await? {
            return Err(ChatWriteError::UnknownProject);
        }
        ideas::remove(&mut transaction, project, None).await?;
        sqlx::query("DELETE FROM ideas WHERE project = $1")
            .bind(project.as_str())
            .execute(&mut *transaction)
            .await
            .map_err(unwritable_chat)?;
        sqlx::query("DELETE FROM idea_sources WHERE project = $1")
            .bind(project.as_str())
            .execute(&mut *transaction)
            .await
            .map_err(unwritable_chat)?;
        sqlx::query("DELETE FROM work_waits WHERE project = $1 OR needs_project = $1")
            .bind(project.as_str())
            .execute(&mut *transaction)
            .await
            .map_err(unwritable_chat)?;
        remove_aerie(&mut transaction, project).await?;
        sqlx::query("DELETE FROM project_suspensions WHERE project = $1")
            .bind(project.as_str())
            .execute(&mut *transaction)
            .await
            .map_err(unwritable_chat)?;
        sqlx::query("DELETE FROM spec_built_differently WHERE project = $1")
            .bind(project.as_str())
            .execute(&mut *transaction)
            .await
            .map_err(unwritable_chat)?;
        sqlx::query("DELETE FROM spec_wordings WHERE project = $1")
            .bind(project.as_str())
            .execute(&mut *transaction)
            .await
            .map_err(unwritable_chat)?;
        sqlx::query("DELETE FROM chat_messages WHERE project = $1")
            .bind(project.as_str())
            .execute(&mut *transaction)
            .await
            .map_err(unwritable_chat)?;
        sqlx::query("DELETE FROM chat_work WHERE project = $1")
            .bind(project.as_str())
            .execute(&mut *transaction)
            .await
            .map_err(unwritable_chat)?;
        sqlx::query("DELETE FROM project_gates WHERE project = $1")
            .bind(project.as_str())
            .execute(&mut *transaction)
            .await
            .map_err(unwritable_chat)?;
        sqlx::query("DELETE FROM project_gate_changes WHERE project = $1")
            .bind(project.as_str())
            .execute(&mut *transaction)
            .await
            .map_err(unwritable_chat)?;
        sqlx::query("DELETE FROM design_sign_offs WHERE project = $1")
            .bind(project.as_str())
            .execute(&mut *transaction)
            .await
            .map_err(unwritable_chat)?;
        sqlx::query("DELETE FROM design_previews WHERE project = $1")
            .bind(project.as_str())
            .execute(&mut *transaction)
            .await
            .map_err(unwritable_chat)?;
        sqlx::query("DELETE FROM chat_designs WHERE project = $1")
            .bind(project.as_str())
            .execute(&mut *transaction)
            .await
            .map_err(unwritable_chat)?;
        sqlx::query("UPDATE items SET project = NULL, revision = revision + 1 WHERE project = $1")
            .bind(project.as_str())
            .execute(&mut *transaction)
            .await
            .map_err(unwritable_chat)?;
        sqlx::query("DELETE FROM projects WHERE id = $1")
            .bind(project.as_str())
            .execute(&mut *transaction)
            .await
            .map_err(unwritable_chat)?;
        transaction.commit().await.map_err(unwritable_chat)
    }
}

async fn after(
    connection: &mut PgConnection,
    sql: &'static str,
    project: &str,
    work: &str,
) -> Result<i64, ChatWriteError> {
    sqlx::query_scalar(sql)
        .bind(project)
        .bind(work)
        .fetch_one(connection)
        .await
        .map_err(unwritable_chat)
}

fn placeholders(sql: &str) -> usize {
    (1..=6)
        .rev()
        .find(|number| sql.contains(&format!("${number}")))
        .unwrap_or(0)
}
