use plumage_backend_app::{ChatStore, ChatWriteError, ItemStoreError};
use plumage_kernel::{
    ChatMessage, PlumeName, Project, ProjectId, Prose, QuestionId, Title, UnixMillis, Work, WorkId,
    WorkState,
};
use sqlx::SqliteConnection;

use crate::row::{CorruptRow, bad_name, bad_text};
use crate::{SqliteItemStore, corrupt, fault, unreadable};

#[derive(Debug, sqlx::FromRow)]
struct ProjectRow {
    id: String,
    title: String,
    created_at: i64,
}

#[derive(Debug, sqlx::FromRow)]
struct WorkRow {
    project: String,
    id: String,
    label: String,
    done: bool,
    waiting: Option<String>,
    archived: bool,
}

#[derive(Debug, sqlx::FromRow)]
struct MessageRow {
    project: String,
    work: String,
    by_name: String,
    at: i64,
    body: String,
}

impl ProjectRow {
    fn into_project(self) -> Result<Project, CorruptRow> {
        Ok(Project {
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
        })
    }
}

impl MessageRow {
    fn into_message(self) -> Result<ChatMessage, CorruptRow> {
        let row = format!("{}/{}", self.project, self.work);
        Ok(ChatMessage {
            work: WorkId::parse(&self.work).map_err(bad_name(&row, "work"))?,
            by: PlumeName::parse(&self.by_name).map_err(bad_name(&row, "by_name"))?,
            at: UnixMillis::new(self.at),
            text: Prose::parse(&self.body).map_err(bad_text(&row, "body"))?,
        })
    }
}

async fn has_project(
    connection: &mut SqliteConnection,
    project: &ProjectId,
) -> Result<bool, ChatWriteError> {
    let found: Option<String> = sqlx::query_scalar("SELECT id FROM projects WHERE id = ?1")
        .bind(project.as_str())
        .fetch_optional(connection)
        .await
        .map_err(unwritable_chat)?;
    Ok(found.is_some())
}

async fn has_work(
    connection: &mut SqliteConnection,
    project: &ProjectId,
    work: &WorkId,
) -> Result<bool, ChatWriteError> {
    let found: Option<String> =
        sqlx::query_scalar("SELECT id FROM chat_work WHERE project = ?1 AND id = ?2")
            .bind(project.as_str())
            .bind(work.as_str())
            .fetch_optional(connection)
            .await
            .map_err(unwritable_chat)?;
    Ok(found.is_some())
}

fn unwritable_chat(error: sqlx::Error) -> ChatWriteError {
    ChatWriteError::Unavailable(fault(error))
}

impl ChatStore for SqliteItemStore {
    async fn projects(&self) -> Result<Vec<Project>, ItemStoreError> {
        let rows: Vec<ProjectRow> =
            sqlx::query_as("SELECT id, title, created_at FROM projects ORDER BY id")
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
            "SELECT project, id, label, done, waiting, archived FROM chat_work \
             WHERE project = ?1 ORDER BY position",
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
            "SELECT project, work, by_name, at, body FROM chat_messages \
             WHERE project = ?1 AND (?2 IS NULL OR work = ?2) ORDER BY number",
        )
        .bind(project.as_str())
        .bind(only.map(WorkId::as_str))
        .fetch_all(&self.pool)
        .await
        .map_err(unreadable)?;
        rows.into_iter()
            .map(MessageRow::into_message)
            .collect::<Result<_, _>>()
            .map_err(corrupt)
    }

    async fn add_project(&self, project: &Project) -> Result<(), ChatWriteError> {
        let mut transaction = self
            .pool
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(unwritable_chat)?;
        if has_project(&mut transaction, &project.id).await? {
            return Err(ChatWriteError::AlreadyExists);
        }
        sqlx::query("INSERT INTO projects (id, title, created_at) VALUES (?1, ?2, ?3)")
            .bind(project.id.as_str())
            .bind(project.title.as_str())
            .bind(project.created_at.get())
            .execute(&mut *transaction)
            .await
            .map_err(unwritable_chat)?;
        transaction.commit().await.map_err(unwritable_chat)
    }

    async fn add_work(&self, work: &Work) -> Result<(), ChatWriteError> {
        let mut transaction = self
            .pool
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(unwritable_chat)?;
        if !has_project(&mut transaction, &work.project).await? {
            return Err(ChatWriteError::UnknownProject);
        }
        if has_work(&mut transaction, &work.project, &work.id).await? {
            return Err(ChatWriteError::AlreadyExists);
        }
        sqlx::query(
            "INSERT INTO chat_work (project, id, position, label, done, waiting, archived) \
             VALUES (?1, ?2, \
                 (SELECT COALESCE(MAX(position), 0) + 1 FROM chat_work WHERE project = ?1), \
                 ?3, ?4, ?5, ?6)",
        )
        .bind(work.project.as_str())
        .bind(work.id.as_str())
        .bind(work.label.as_str())
        .bind(work.state == WorkState::Done)
        .bind(work.waiting.as_ref().map(QuestionId::as_str))
        .bind(work.archived)
        .execute(&mut *transaction)
        .await
        .map_err(unwritable_chat)?;
        transaction.commit().await.map_err(unwritable_chat)
    }

    async fn replace_work(&self, work: &Work) -> Result<(), ChatWriteError> {
        let replaced = sqlx::query(
            "UPDATE chat_work SET label = ?3, done = ?4, waiting = ?5 \
             WHERE project = ?1 AND id = ?2",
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

    async fn file_message(
        &self,
        project: &ProjectId,
        message: &ChatMessage,
    ) -> Result<(), ChatWriteError> {
        let mut transaction = self
            .pool
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(unwritable_chat)?;
        if !has_work(&mut transaction, project, &message.work).await? {
            return Err(ChatWriteError::UnknownWork);
        }
        sqlx::query(
            "INSERT INTO chat_messages (project, number, work, by_name, at, body) \
             VALUES (?1, (SELECT COALESCE(MAX(number), 0) + 1 FROM chat_messages WHERE project = ?1), \
                 ?2, ?3, ?4, ?5)",
        )
        .bind(project.as_str())
        .bind(message.work.as_str())
        .bind(message.by.as_str())
        .bind(message.at.get())
        .bind(message.text.as_str())
        .execute(&mut *transaction)
        .await
        .map_err(unwritable_chat)?;
        transaction.commit().await.map_err(unwritable_chat)
    }

    async fn set_archived(
        &self,
        project: &ProjectId,
        work: &[WorkId],
        archived: bool,
    ) -> Result<(), ChatWriteError> {
        let mut transaction = self
            .pool
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(unwritable_chat)?;
        for id in work {
            if !has_work(&mut transaction, project, id).await? {
                return Err(ChatWriteError::UnknownWork);
            }
            sqlx::query("UPDATE chat_work SET archived = ?3 WHERE project = ?1 AND id = ?2")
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
        let mut transaction = self
            .pool
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(unwritable_chat)?;
        if !has_work(&mut transaction, project, work).await? {
            return Err(ChatWriteError::UnknownWork);
        }
        sqlx::query("DELETE FROM chat_messages WHERE project = ?1 AND work = ?2")
            .bind(project.as_str())
            .bind(work.as_str())
            .execute(&mut *transaction)
            .await
            .map_err(unwritable_chat)?;
        sqlx::query("DELETE FROM chat_work WHERE project = ?1 AND id = ?2")
            .bind(project.as_str())
            .bind(work.as_str())
            .execute(&mut *transaction)
            .await
            .map_err(unwritable_chat)?;
        transaction.commit().await.map_err(unwritable_chat)
    }

    async fn remove_project(&self, project: &ProjectId) -> Result<(), ChatWriteError> {
        let mut transaction = self
            .pool
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(unwritable_chat)?;
        if !has_project(&mut transaction, project).await? {
            return Err(ChatWriteError::UnknownProject);
        }
        sqlx::query("DELETE FROM chat_messages WHERE project = ?1")
            .bind(project.as_str())
            .execute(&mut *transaction)
            .await
            .map_err(unwritable_chat)?;
        sqlx::query("DELETE FROM chat_work WHERE project = ?1")
            .bind(project.as_str())
            .execute(&mut *transaction)
            .await
            .map_err(unwritable_chat)?;
        sqlx::query("DELETE FROM projects WHERE id = ?1")
            .bind(project.as_str())
            .execute(&mut *transaction)
            .await
            .map_err(unwritable_chat)?;
        transaction.commit().await.map_err(unwritable_chat)
    }
}
