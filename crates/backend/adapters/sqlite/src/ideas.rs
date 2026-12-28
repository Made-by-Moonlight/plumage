use plumage_backend_app::{Change, ChatWriteError, IdeasWrite, ItemStoreError, UpdateError};
use plumage_kernel::{
    ChatProposal, Decision, DecisionId, DraftItem, Handled, Line, PlumeName, ProjectId, ProposalId,
    Prose, QuestionId, Recorded, Ruling, SentItem, UnixMillis, WorkId, WorkIdeas,
};
use sqlx::SqliteConnection;

use crate::chat::{has_work, unwritable_chat};
use crate::draft::{DraftColumns, DraftRow, considered};
use crate::row::{CorruptRow, bad_name, bad_text, lines, optional};
use crate::{SqliteItemStore, apply_in, corrupt, unreadable};

#[derive(Debug, Clone, sqlx::FromRow)]
struct DecisionRow {
    work: String,
    number: i64,
    by_name: String,
    at: i64,
    decided: String,
    why: String,
    considered: String,
    answers: Option<String>,
}

#[derive(Debug, Clone, sqlx::FromRow)]
struct EditRow {
    work: String,
    decision: i64,
    by_name: String,
    at: i64,
    decided: String,
    why: String,
    considered: String,
}

impl EditRow {
    fn into_recorded(self) -> Result<Recorded, CorruptRow> {
        let row = format!("{}/{}", self.work, self.decision);
        Ok(Recorded {
            by: PlumeName::parse(&self.by_name).map_err(bad_name(&row, "by_name"))?,
            at: UnixMillis::new(self.at),
            ruling: ruling(&row, &self.decided, &self.why, &self.considered)?,
        })
    }
}

#[derive(Debug, Clone, sqlx::FromRow)]
struct ProposalRow {
    work: String,
    number: i64,
    by_name: String,
    at: i64,
    decided: Option<String>,
    why: Option<String>,
    considered: Option<String>,
    handled_by: Option<String>,
    handled_at: Option<i64>,
    accepted: Option<bool>,
}

#[derive(Debug, sqlx::FromRow)]
struct IdeaDraftRow {
    work: String,
    proposal: i64,
    sent_position: Option<i64>,
    #[sqlx(flatten)]
    draft: DraftRow,
}

fn number(row: &str, raw: i64) -> Result<u32, CorruptRow> {
    u32::try_from(raw).map_err(|source| CorruptRow::Number {
        row: row.to_owned(),
        source,
    })
}

fn ruling(row: &str, decided: &str, why: &str, considered: &str) -> Result<Ruling, CorruptRow> {
    Ok(Ruling {
        decided: Line::parse(decided).map_err(bad_text(row, "decided"))?,
        why: Prose::parse(why).map_err(bad_text(row, "why"))?,
        considered: lines(considered, Line::parse).map_err(bad_text(row, "considered"))?,
    })
}

impl DecisionRow {
    fn into_decision(self, work: &WorkId, edits: Vec<Recorded>) -> Result<Decision, CorruptRow> {
        let row = format!("{}/{}", self.work, self.number);
        Ok(Decision {
            id: DecisionId::of(work, number(&row, self.number)?),
            answers: optional(self.answers.as_deref(), QuestionId::parse)
                .map_err(bad_name(&row, "answers"))?,
            first: Recorded {
                by: PlumeName::parse(&self.by_name).map_err(bad_name(&row, "by_name"))?,
                at: UnixMillis::new(self.at),
                ruling: ruling(&row, &self.decided, &self.why, &self.considered)?,
            },
            edits,
        })
    }
}

impl ProposalRow {
    fn into_proposal(
        self,
        work: &WorkId,
        drafts: Vec<DraftItem>,
    ) -> Result<ChatProposal, CorruptRow> {
        let row = format!("{}/p{}", self.work, self.number);
        let ruled = match (&self.decided, &self.why, &self.considered) {
            (Some(decided), Some(why), Some(considered)) => {
                Some(ruling(&row, decided, why, considered)?)
            }
            (None, None, None) => None,
            (Some(_) | None, Some(_) | None, Some(_) | None) => {
                return Err(CorruptRow::Missing { row, column: "why" });
            }
        };
        let handled = match (&self.handled_by, self.handled_at, self.accepted) {
            (Some(by), Some(at), Some(accepted)) => Some(Handled {
                by: PlumeName::parse(by).map_err(bad_name(&row, "handled_by"))?,
                at: UnixMillis::new(at),
                accepted,
            }),
            (None, None, None) => None,
            (Some(_) | None, Some(_) | None, Some(_) | None) => {
                return Err(CorruptRow::Missing {
                    row,
                    column: "handled_at",
                });
            }
        };
        Ok(ChatProposal {
            id: ProposalId::of(work, number(&row, self.number)?),
            by: PlumeName::parse(&self.by_name).map_err(bad_name(&row, "by_name"))?,
            at: UnixMillis::new(self.at),
            ruling: ruled,
            drafts,
            handled,
        })
    }
}

fn assembled(
    works: &[String],
    decisions: &[DecisionRow],
    edits: &[EditRow],
    proposals: &[ProposalRow],
    drafts: &[IdeaDraftRow],
) -> Result<Vec<WorkIdeas>, CorruptRow> {
    let mut all = Vec::new();
    for raw in works {
        let work = WorkId::parse(raw).map_err(bad_name(raw, "work"))?;
        let mut ideas = WorkIdeas::none(&work);
        for row in decisions.iter().filter(|row| &row.work == raw) {
            let own = edits
                .iter()
                .filter(|edit| &edit.work == raw && edit.decision == row.number)
                .map(|edit| edit.clone().into_recorded())
                .collect::<Result<_, _>>()?;
            ideas.decisions.push(row.clone().into_decision(&work, own)?);
        }
        let mut sent = Vec::new();
        let mut proposed = Vec::new();
        for row in drafts.iter().filter(|row| &row.work == raw) {
            let (draft, sold) = row.draft.clone().into_draft(&work)?;
            if let (Some(position), Some(item)) = (row.sent_position, sold) {
                sent.push((position, item));
            }
            proposed.push((row.proposal, draft));
        }
        for row in proposals.iter().filter(|row| &row.work == raw) {
            let own = proposed
                .iter()
                .filter(|(of, _)| *of == row.number)
                .map(|(_, draft)| draft.clone())
                .collect();
            ideas.proposals.push(row.clone().into_proposal(&work, own)?);
        }
        sent.sort_by_key(|(position, _)| *position);
        ideas.sent = sent.into_iter().map(|(_, item)| item).collect();
        if !ideas.decisions.is_empty() || !ideas.proposals.is_empty() {
            all.push(ideas);
        }
    }
    Ok(all)
}

async fn insert_proposal(
    connection: &mut SqliteConnection,
    project: &ProjectId,
    work: &WorkId,
    proposal: &ChatProposal,
) -> Result<(), ChatWriteError> {
    let ruling = proposal.ruling.as_ref();
    let inserted = sqlx::query(
        "INSERT INTO chat_proposals (project, work, number, by_name, at, decided, why, considered) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8) ON CONFLICT DO NOTHING",
    )
    .bind(project.as_str())
    .bind(work.as_str())
    .bind(i64::from(proposal.id.number()))
    .bind(proposal.by.as_str())
    .bind(proposal.at.get())
    .bind(ruling.map(|it| it.decided.as_str()))
    .bind(ruling.map(|it| it.why.as_str()))
    .bind(ruling.map(considered))
    .execute(&mut *connection)
    .await
    .map_err(unwritable_chat)?;
    if inserted.rows_affected() == 0 {
        return Err(ChatWriteError::Changed);
    }
    for (position, draft) in (0_i64..).zip(&proposal.drafts) {
        let c = DraftColumns::of(draft);
        sqlx::query(
            "INSERT INTO chat_drafts (project, work, proposal, name, position, title, decision, tags, \
             outcome, why, repo, checks, paths, out_of_scope, needs, reads, issues, priority, judge) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19)",
        )
        .bind(project.as_str())
        .bind(work.as_str())
        .bind(i64::from(proposal.id.number()))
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
        .bind(c.reads)
        .bind(c.issues)
        .bind(c.priority)
        .bind(c.judge)
        .execute(&mut *connection)
        .await
        .map_err(unwritable_chat)?;
    }
    Ok(())
}

async fn handle(
    connection: &mut SqliteConnection,
    project: &ProjectId,
    work: &WorkId,
    proposal: &ProposalId,
    handled: &Handled,
) -> Result<(), ChatWriteError> {
    let updated = sqlx::query(
        "UPDATE chat_proposals SET handled_by = ?4, handled_at = ?5, accepted = ?6 \
         WHERE project = ?1 AND work = ?2 AND number = ?3 AND handled_by IS NULL",
    )
    .bind(project.as_str())
    .bind(work.as_str())
    .bind(i64::from(proposal.number()))
    .bind(handled.by.as_str())
    .bind(handled.at.get())
    .bind(handled.accepted)
    .execute(connection)
    .await
    .map_err(unwritable_chat)?;
    if updated.rows_affected() == 1 {
        Ok(())
    } else {
        Err(ChatWriteError::Changed)
    }
}

async fn record(
    connection: &mut SqliteConnection,
    project: &ProjectId,
    work: &WorkId,
    decision: &Decision,
) -> Result<(), ChatWriteError> {
    let ruling = &decision.first.ruling;
    let inserted = sqlx::query(
        "INSERT INTO chat_decisions (project, work, number, by_name, at, decided, why, considered, \
         answers) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9) ON CONFLICT DO NOTHING",
    )
    .bind(project.as_str())
    .bind(work.as_str())
    .bind(i64::from(decision.id.number()))
    .bind(decision.first.by.as_str())
    .bind(decision.first.at.get())
    .bind(ruling.decided.as_str())
    .bind(ruling.why.as_str())
    .bind(considered(ruling))
    .bind(decision.answers.as_ref().map(QuestionId::as_str))
    .execute(connection)
    .await
    .map_err(unwritable_chat)?;
    if inserted.rows_affected() == 0 {
        return Err(ChatWriteError::Changed);
    }
    Ok(())
}

async fn send(
    connection: &mut SqliteConnection,
    project: &ProjectId,
    work: &WorkId,
    proposal: &ProposalId,
    sent: &SentItem,
) -> Result<(), ChatWriteError> {
    let updated = sqlx::query(
        "UPDATE chat_drafts SET decision = ?5, sent_by = ?6, sent_at = ?7, \
         sent_position = (SELECT COALESCE(MAX(sent_position), 0) + 1 FROM chat_drafts \
             WHERE project = ?1 AND work = ?2) \
         WHERE project = ?1 AND work = ?2 AND proposal = ?3 AND name = ?4",
    )
    .bind(project.as_str())
    .bind(work.as_str())
    .bind(i64::from(proposal.number()))
    .bind(sent.draft.name.as_str())
    .bind(i64::from(sent.draft.decision.number()))
    .bind(sent.by.as_str())
    .bind(sent.at.get())
    .execute(connection)
    .await
    .map_err(unwritable_chat)?;
    if updated.rows_affected() == 1 {
        Ok(())
    } else {
        Err(ChatWriteError::Changed)
    }
}

pub async fn write(
    store: &SqliteItemStore,
    project: &ProjectId,
    work: &WorkId,
    write: &IdeasWrite,
    items: &[Change],
) -> Result<(), ChatWriteError> {
    let mut transaction = store
        .pool
        .begin_with("BEGIN IMMEDIATE")
        .await
        .map_err(unwritable_chat)?;
    if !has_work(&mut transaction, project, work).await? {
        return Err(ChatWriteError::UnknownWork);
    }
    match write {
        IdeasWrite::Propose(proposal) => {
            insert_proposal(&mut transaction, project, work, proposal).await?;
        }
        IdeasWrite::Accept {
            proposal,
            decision,
            sent,
            handled,
        } => {
            handle(&mut transaction, project, work, proposal, handled).await?;
            if let Some(decision) = decision {
                record(&mut transaction, project, work, decision).await?;
            }
            for item in sent {
                send(&mut transaction, project, work, proposal, item).await?;
            }
        }
        IdeasWrite::Discard { proposal, handled } => {
            handle(&mut transaction, project, work, proposal, handled).await?;
        }
    }
    apply_in(&mut transaction, items)
        .await
        .map_err(|error| match error {
            UpdateError::Stale => ChatWriteError::Changed,
            UpdateError::Unavailable(fault) => ChatWriteError::Unavailable(fault),
        })?;
    transaction.commit().await.map_err(unwritable_chat)
}

pub async fn read(
    store: &SqliteItemStore,
    project: &ProjectId,
) -> Result<Vec<WorkIdeas>, ItemStoreError> {
    let works: Vec<String> =
        sqlx::query_scalar("SELECT id FROM chat_work WHERE project = ?1 ORDER BY position")
            .bind(project.as_str())
            .fetch_all(&store.pool)
            .await
            .map_err(unreadable)?;
    let decisions: Vec<DecisionRow> = sqlx::query_as(
        "SELECT work, number, by_name, at, decided, why, considered, answers FROM chat_decisions \
         WHERE project = ?1 ORDER BY number",
    )
    .bind(project.as_str())
    .fetch_all(&store.pool)
    .await
    .map_err(unreadable)?;
    let edits: Vec<EditRow> = sqlx::query_as(
        "SELECT work, decision, by_name, at, decided, why, considered FROM chat_decision_edits \
         WHERE project = ?1 ORDER BY decision, number",
    )
    .bind(project.as_str())
    .fetch_all(&store.pool)
    .await
    .map_err(unreadable)?;
    let proposals: Vec<ProposalRow> = sqlx::query_as(
        "SELECT work, number, by_name, at, decided, why, considered, handled_by, handled_at, accepted \
         FROM chat_proposals WHERE project = ?1 ORDER BY number",
    )
    .bind(project.as_str())
    .fetch_all(&store.pool)
    .await
    .map_err(unreadable)?;
    let drafts: Vec<IdeaDraftRow> = sqlx::query_as(
        "SELECT work, proposal, sent_position, name, title, decision, tags, outcome, why, repo, checks, \
         paths, out_of_scope, reads, issues, priority, judge, needs, sent_by, sent_at FROM chat_drafts \
         WHERE project = ?1 ORDER BY proposal, position",
    )
    .bind(project.as_str())
    .fetch_all(&store.pool)
    .await
    .map_err(unreadable)?;
    assembled(&works, &decisions, &edits, &proposals, &drafts).map_err(corrupt)
}

pub async fn remove(
    connection: &mut SqliteConnection,
    project: &ProjectId,
    work: Option<&WorkId>,
) -> Result<(), ChatWriteError> {
    let work = work.map(WorkId::as_str);
    sqlx::query("DELETE FROM chat_decision_edits WHERE project = ?1 AND (?2 IS NULL OR work = ?2)")
        .bind(project.as_str())
        .bind(work)
        .execute(&mut *connection)
        .await
        .map_err(unwritable_chat)?;
    sqlx::query("DELETE FROM chat_drafts WHERE project = ?1 AND (?2 IS NULL OR work = ?2)")
        .bind(project.as_str())
        .bind(work)
        .execute(&mut *connection)
        .await
        .map_err(unwritable_chat)?;
    sqlx::query("DELETE FROM chat_proposals WHERE project = ?1 AND (?2 IS NULL OR work = ?2)")
        .bind(project.as_str())
        .bind(work)
        .execute(&mut *connection)
        .await
        .map_err(unwritable_chat)?;
    sqlx::query("DELETE FROM chat_decisions WHERE project = ?1 AND (?2 IS NULL OR work = ?2)")
        .bind(project.as_str())
        .bind(work)
        .execute(connection)
        .await
        .map_err(unwritable_chat)?;
    Ok(())
}
