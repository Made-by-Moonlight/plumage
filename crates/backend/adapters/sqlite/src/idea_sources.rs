use plumage_backend_app::{IdeaStore, ItemStoreError, UpdateError};
use plumage_kernel::{
    Idea, IdeaLevel, IdeaSource, IdeaText, ProjectId, Told, TrackerName, UnixMillis, WorkId,
};

use crate::row::{CorruptRow, bad_name};
use crate::{SqliteItemStore, corrupt, unreadable, unwritable};

#[derive(Debug, sqlx::FromRow)]
struct SourceRow {
    project: String,
    host: String,
    owner: String,
    repo: String,
    people: String,
    connected_at: i64,
    tag: Option<String>,
}

#[derive(Debug, sqlx::FromRow)]
struct IdeaRow {
    project: String,
    number: i64,
    level: String,
    level_at: i64,
    vouched_title: Option<String>,
    vouched_body: Option<String>,
    held: i64,
    sent: i64,
    work: Option<String>,
    told: String,
    blocked_by: String,
}

fn unreadable_value(row: &str, column: &'static str, value: &str) -> CorruptRow {
    CorruptRow::Idea {
        row: row.to_owned(),
        column,
        value: value.to_owned(),
    }
}

fn tracker_name(row: &str, column: &'static str, value: &str) -> Result<TrackerName, CorruptRow> {
    TrackerName::parse(value).map_err(|_unreadable| unreadable_value(row, column, value))
}

impl SourceRow {
    fn into_source(self) -> Result<(IdeaSource, Option<String>), CorruptRow> {
        let row = self.project.clone();
        let host = self
            .host
            .parse()
            .map_err(|_unreadable| unreadable_value(&row, "host", &self.host))?;
        let people = self
            .people
            .split(',')
            .filter(|login| !login.is_empty())
            .map(|login| tracker_name(&row, "people", login))
            .collect::<Result<_, _>>()?;
        Ok((
            IdeaSource {
                project: ProjectId::parse(&self.project).map_err(bad_name(&row, "project"))?,
                host,
                owner: TrackerName::parse_namespace(&self.owner)
                    .map_err(|_unreadable| unreadable_value(&row, "owner", &self.owner))?,
                repo: tracker_name(&row, "repo", &self.repo)?,
                people,
                connected_at: UnixMillis::new(self.connected_at),
            },
            self.tag,
        ))
    }
}

fn told_word(told: Told) -> &'static str {
    match told {
        Told::Nothing => "nothing",
        Told::Started => "started",
        Told::NeedsPerson => "needs-person",
        Told::Closed => "closed",
    }
}

fn level_word(level: IdeaLevel) -> String {
    level.to_string()
}

impl IdeaRow {
    fn into_idea(self) -> Result<Idea, CorruptRow> {
        let row = format!("{}#{}", self.project, self.number);
        let told = [
            Told::Nothing,
            Told::Started,
            Told::NeedsPerson,
            Told::Closed,
        ]
        .into_iter()
        .find(|told| told_word(*told) == self.told)
        .ok_or_else(|| unreadable_value(&row, "told", &self.told))?;
        let blocked_by = self
            .blocked_by
            .split(',')
            .filter(|number| !number.is_empty())
            .map(|number| {
                number
                    .parse::<u64>()
                    .map_err(|_unreadable| unreadable_value(&row, "blocked_by", number))
            })
            .collect::<Result<_, _>>()?;
        let vouched = match (self.vouched_title, self.vouched_body) {
            (Some(title), Some(body)) => Some(IdeaText { title, body }),
            (None, None) => None,
            (Some(_), None) => return Err(unreadable_value(&row, "vouched_body", "missing")),
            (None, Some(_)) => return Err(unreadable_value(&row, "vouched_title", "missing")),
        };
        let work = self
            .work
            .map(|work| WorkId::parse(&work).map_err(bad_name(&row, "work")))
            .transpose()?;
        Ok(Idea {
            project: ProjectId::parse(&self.project).map_err(bad_name(&row, "project"))?,
            number: u64::try_from(self.number)
                .map_err(|_negative| unreadable_value(&row, "number", &self.number.to_string()))?,
            level: self
                .level
                .parse()
                .map_err(|_unreadable| unreadable_value(&row, "level", &self.level))?,
            level_at: UnixMillis::new(self.level_at),
            vouched,
            held: self.held != 0,
            sent: self.sent != 0,
            work,
            told,
            blocked_by,
        })
    }
}

fn joined_numbers(numbers: &[u64]) -> String {
    numbers
        .iter()
        .map(u64::to_string)
        .collect::<Vec<_>>()
        .join(",")
}

async fn read(
    executor: impl sqlx::Executor<'_, Database = sqlx::Sqlite>,
    project: &ProjectId,
) -> Result<Vec<Idea>, ItemStoreError> {
    let rows = sqlx::query_as::<_, IdeaRow>(
        "SELECT project, number, level, level_at, vouched_title, vouched_body, held, sent, work, \
         told, blocked_by FROM ideas WHERE project = ?1 ORDER BY number",
    )
    .bind(project.as_str())
    .fetch_all(executor)
    .await
    .map_err(unreadable)?;
    rows.into_iter()
        .map(IdeaRow::into_idea)
        .collect::<Result<_, _>>()
        .map_err(corrupt)
}

impl IdeaStore for SqliteItemStore {
    async fn idea_sources(&self) -> Result<Vec<(IdeaSource, Option<String>)>, ItemStoreError> {
        let rows = sqlx::query_as::<_, SourceRow>(
            "SELECT project, host, owner, repo, people, connected_at, tag FROM idea_sources \
             ORDER BY project",
        )
        .fetch_all(&self.pool)
        .await
        .map_err(unreadable)?;
        rows.into_iter()
            .map(SourceRow::into_source)
            .collect::<Result<_, _>>()
            .map_err(corrupt)
    }

    async fn keep_idea_source(&self, source: &IdeaSource) -> Result<bool, ItemStoreError> {
        let mut transaction = self
            .pool
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(unreadable)?;
        let known: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM projects WHERE id = ?1")
            .bind(source.project.as_str())
            .fetch_one(&mut *transaction)
            .await
            .map_err(unreadable)?;
        if known == 0 {
            return Ok(false);
        }
        sqlx::query("DELETE FROM ideas WHERE project = ?1")
            .bind(source.project.as_str())
            .execute(&mut *transaction)
            .await
            .map_err(unreadable)?;
        sqlx::query("DELETE FROM idea_sources WHERE project = ?1")
            .bind(source.project.as_str())
            .execute(&mut *transaction)
            .await
            .map_err(unreadable)?;
        let people: Vec<&str> = source.people.iter().map(TrackerName::as_str).collect();
        sqlx::query(
            "INSERT INTO idea_sources (project, host, owner, repo, people, connected_at, tag) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, NULL)",
        )
        .bind(source.project.as_str())
        .bind(source.host.to_string())
        .bind(source.owner.as_str())
        .bind(source.repo.as_str())
        .bind(people.join(","))
        .bind(source.connected_at.get())
        .execute(&mut *transaction)
        .await
        .map_err(unreadable)?;
        transaction.commit().await.map_err(unreadable)?;
        Ok(true)
    }

    async fn drop_idea_source(&self, project: &ProjectId) -> Result<bool, ItemStoreError> {
        let mut transaction = self
            .pool
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(unreadable)?;
        sqlx::query("DELETE FROM ideas WHERE project = ?1")
            .bind(project.as_str())
            .execute(&mut *transaction)
            .await
            .map_err(unreadable)?;
        let dropped = sqlx::query("DELETE FROM idea_sources WHERE project = ?1")
            .bind(project.as_str())
            .execute(&mut *transaction)
            .await
            .map_err(unreadable)?;
        transaction.commit().await.map_err(unreadable)?;
        Ok(dropped.rows_affected() == 1)
    }

    async fn keep_idea_tag(
        &self,
        project: &ProjectId,
        tag: Option<&str>,
    ) -> Result<(), ItemStoreError> {
        sqlx::query("UPDATE idea_sources SET tag = ?2 WHERE project = ?1")
            .bind(project.as_str())
            .bind(tag)
            .execute(&self.pool)
            .await
            .map_err(unreadable)?;
        Ok(())
    }

    async fn ideas(&self, project: &ProjectId) -> Result<Vec<Idea>, ItemStoreError> {
        read(&self.pool, project).await
    }

    async fn swap_idea(&self, previous: Option<&Idea>, next: &Idea) -> Result<(), UpdateError> {
        let mut transaction = self
            .pool
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(unwritable)?;
        let kept = read(&mut *transaction, &next.project)
            .await
            .map_err(|ItemStoreError::Unavailable(fault)| UpdateError::Unavailable(fault))?
            .into_iter()
            .find(|idea| idea.number == next.number);
        if kept.as_ref() != previous {
            return Err(UpdateError::Stale);
        }
        let number = i64::try_from(next.number)
            .map_err(|error| UpdateError::Unavailable(plumage_kernel::Fault::new(error)))?;
        sqlx::query(
            "INSERT INTO ideas (project, number, level, level_at, vouched_title, vouched_body, \
             held, sent, work, told, blocked_by) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11) \
             ON CONFLICT (project, number) DO UPDATE SET level = ?3, level_at = ?4, \
             vouched_title = ?5, vouched_body = ?6, held = ?7, sent = ?8, work = ?9, told = ?10, \
             blocked_by = ?11",
        )
        .bind(next.project.as_str())
        .bind(number)
        .bind(level_word(next.level))
        .bind(next.level_at.get())
        .bind(next.vouched.as_ref().map(|text| text.title.as_str()))
        .bind(next.vouched.as_ref().map(|text| text.body.as_str()))
        .bind(i64::from(next.held))
        .bind(i64::from(next.sent))
        .bind(next.work.as_ref().map(WorkId::as_str))
        .bind(told_word(next.told))
        .bind(joined_numbers(&next.blocked_by))
        .execute(&mut *transaction)
        .await
        .map_err(unwritable)?;
        transaction.commit().await.map_err(unwritable)
    }
}
