use std::collections::BTreeSet;

use plumage_backend_app::{Revision, StoredThread};
use plumage_kernel::{
    CheckCommand, Closing, Decision, DecisionId, DraftItem, ItemName, Line, Message, Outcome,
    PlumeName, Prose, QuestionId, Recorded, RepoName, Ruling, SentItem, Tag, Thread, ThreadId,
    Title, UnixMillis,
};

use crate::row::{CorruptRow, bad_name, bad_text, joined, lines, optional};

#[derive(Debug, sqlx::FromRow)]
pub struct ThreadRow {
    id: String,
    title: String,
    tags: String,
    repo: Option<String>,
    started_by: String,
    started_at: i64,
    closed_by: Option<String>,
    closed_at: Option<i64>,
    revision: i64,
}

#[derive(Debug, sqlx::FromRow)]
pub struct MessageRow {
    by_name: String,
    at: i64,
    body: String,
}

#[derive(Debug, sqlx::FromRow)]
pub struct WordingRow {
    decision: i64,
    answers: Option<String>,
    by_name: String,
    at: i64,
    decided: String,
    why: String,
    considered: String,
}

#[derive(Debug, sqlx::FromRow)]
pub struct DraftRow {
    name: String,
    title: String,
    decision: i64,
    tags: String,
    outcome: String,
    why: Option<String>,
    repo: Option<String>,
    checks: String,
    paths: String,
    out_of_scope: String,
    needs: String,
    sent_by: Option<String>,
    sent_at: Option<i64>,
}

pub struct ThreadColumns<'a> {
    pub id: &'a str,
    pub title: &'a str,
    pub tags: String,
    pub repo: Option<&'a str>,
    pub started_by: &'a str,
    pub started_at: i64,
    pub closed_by: Option<&'a str>,
    pub closed_at: Option<i64>,
}

impl<'a> ThreadColumns<'a> {
    pub fn of(thread: &'a Thread) -> Self {
        Self {
            id: thread.id.as_str(),
            title: thread.title.as_str(),
            tags: joined(thread.tags.iter().map(Tag::as_str), " "),
            repo: thread.repo.as_ref().map(RepoName::as_str),
            started_by: thread.started_by.as_str(),
            started_at: thread.started_at.get(),
            closed_by: thread.closed.as_ref().map(|closing| closing.by.as_str()),
            closed_at: thread.closed.as_ref().map(|closing| closing.at.get()),
        }
    }
}

pub struct DraftColumns<'a> {
    pub name: &'a str,
    pub title: &'a str,
    pub decision: i64,
    pub tags: String,
    pub outcome: &'a str,
    pub why: Option<&'a str>,
    pub repo: Option<&'a str>,
    pub checks: String,
    pub paths: String,
    pub out_of_scope: String,
    pub needs: String,
    pub sent_by: Option<&'a str>,
    pub sent_at: Option<i64>,
}

impl<'a> DraftColumns<'a> {
    pub fn of(draft: &'a DraftItem, sent: Option<&'a SentItem>) -> Self {
        Self {
            name: draft.name.as_str(),
            title: draft.title.as_str(),
            decision: i64::from(draft.decision.number()),
            tags: joined(draft.tags.iter().map(Tag::as_str), " "),
            outcome: draft.outcome.as_str(),
            why: draft.why.as_ref().map(Prose::as_str),
            repo: draft.repo.as_ref().map(RepoName::as_str),
            checks: joined(draft.checks.iter().map(CheckCommand::as_str), "\n"),
            paths: joined(draft.paths.iter().map(Line::as_str), "\n"),
            out_of_scope: joined(draft.out_of_scope.iter().map(Line::as_str), "\n"),
            needs: joined(draft.needs.iter().map(ItemName::as_str), " "),
            sent_by: sent.map(|sent| sent.by.as_str()),
            sent_at: sent.map(|sent| sent.at.get()),
        }
    }
}

pub fn considered(ruling: &Ruling) -> String {
    joined(ruling.considered.iter().map(Line::as_str), "\n")
}

fn tags(row: &str, raw: &str) -> Result<BTreeSet<Tag>, CorruptRow> {
    raw.split_whitespace()
        .map(Tag::parse)
        .collect::<Result<_, _>>()
        .map_err(bad_name(row, "tags"))
}

fn number(row: &str, raw: i64) -> Result<u32, CorruptRow> {
    u32::try_from(raw).map_err(|source| CorruptRow::Number {
        row: row.to_owned(),
        source,
    })
}

impl MessageRow {
    fn into_message(self, row: &str) -> Result<Message, CorruptRow> {
        Ok(Message {
            by: PlumeName::parse(&self.by_name).map_err(bad_name(row, "by_name"))?,
            at: UnixMillis::new(self.at),
            text: Prose::parse(&self.body).map_err(bad_text(row, "body"))?,
        })
    }
}

impl WordingRow {
    fn recorded(&self, row: &str) -> Result<Recorded, CorruptRow> {
        Ok(Recorded {
            by: PlumeName::parse(&self.by_name).map_err(bad_name(row, "by_name"))?,
            at: UnixMillis::new(self.at),
            ruling: Ruling {
                decided: Line::parse(&self.decided).map_err(bad_text(row, "decided"))?,
                why: Prose::parse(&self.why).map_err(bad_text(row, "why"))?,
                considered: lines(&self.considered, Line::parse)
                    .map_err(bad_text(row, "considered"))?,
            },
        })
    }
}

fn decisions(id: &ThreadId, rows: Vec<WordingRow>) -> Result<Vec<Decision>, CorruptRow> {
    let row = id.as_str();
    let mut decisions: Vec<Decision> = Vec::new();
    for wording in rows {
        let decision = DecisionId::of(id, number(row, wording.decision)?);
        let recorded = wording.recorded(row)?;
        match decisions.last_mut() {
            Some(last) if last.id == decision => last.edits.push(recorded),
            Some(_) | None => decisions.push(Decision {
                id: decision,
                answers: optional(wording.answers.as_deref(), QuestionId::parse)
                    .map_err(bad_name(row, "answers"))?,
                first: recorded,
                edits: Vec::new(),
            }),
        }
    }
    Ok(decisions)
}

impl DraftRow {
    fn into_draft(self, id: &ThreadId) -> Result<(DraftItem, Option<SentItem>), CorruptRow> {
        let row = id.as_str();
        let draft = DraftItem {
            name: ItemName::parse(&self.name).map_err(bad_name(row, "name"))?,
            title: Title::parse(&self.title).map_err(|source| CorruptRow::Title {
                row: row.to_owned(),
                source,
            })?,
            decision: DecisionId::of(id, number(row, self.decision)?),
            tags: tags(row, &self.tags)?,
            outcome: Outcome::parse(&self.outcome).map_err(bad_text(row, "outcome"))?,
            why: optional(self.why.as_deref(), Prose::parse).map_err(bad_text(row, "why"))?,
            repo: optional(self.repo.as_deref(), RepoName::parse).map_err(bad_text(row, "repo"))?,
            checks: lines(&self.checks, CheckCommand::parse).map_err(bad_text(row, "checks"))?,
            paths: lines(&self.paths, Line::parse).map_err(bad_text(row, "paths"))?,
            out_of_scope: lines(&self.out_of_scope, Line::parse)
                .map_err(bad_text(row, "out_of_scope"))?,
            needs: self
                .needs
                .split_whitespace()
                .map(ItemName::parse)
                .collect::<Result<_, _>>()
                .map_err(bad_name(row, "needs"))?,
        };
        let sent = match (self.sent_by, self.sent_at) {
            (Some(by), Some(at)) => Some(SentItem {
                draft: draft.clone(),
                by: PlumeName::parse(&by).map_err(bad_name(row, "sent_by"))?,
                at: UnixMillis::new(at),
            }),
            (None, None) => None,
            (Some(_), None) | (None, Some(_)) => {
                return Err(CorruptRow::Missing {
                    row: row.to_owned(),
                    column: "sent_at",
                });
            }
        };
        Ok((draft, sent))
    }
}

pub struct ThreadRows {
    pub thread: ThreadRow,
    pub messages: Vec<MessageRow>,
    pub wordings: Vec<WordingRow>,
    pub drafts: Vec<DraftRow>,
}

impl ThreadRows {
    pub fn into_stored(self) -> Result<StoredThread, CorruptRow> {
        let ThreadRows {
            thread,
            messages,
            wordings,
            drafts,
        } = self;
        let row = thread.id.clone();
        let id = ThreadId::parse(&row).map_err(bad_name(&row, "id"))?;
        let closed = match (thread.closed_by, thread.closed_at) {
            (Some(by), Some(at)) => Some(Closing {
                by: PlumeName::parse(&by).map_err(bad_name(&row, "closed_by"))?,
                at: UnixMillis::new(at),
            }),
            (None, None) => None,
            (Some(_), None) | (None, Some(_)) => {
                return Err(CorruptRow::Missing {
                    row,
                    column: "closed_at",
                });
            }
        };
        let mut waiting = Vec::new();
        let mut sent = Vec::new();
        for draft in drafts {
            match draft.into_draft(&id)? {
                (_, Some(item)) => sent.push(item),
                (draft, None) => waiting.push(draft),
            }
        }
        let revision = u64::try_from(thread.revision).map_err(|source| CorruptRow::Revision {
            row: row.clone(),
            source,
        })?;
        Ok(StoredThread {
            thread: Thread {
                title: Title::parse(&thread.title).map_err(|source| CorruptRow::Title {
                    row: row.clone(),
                    source,
                })?,
                tags: tags(&row, &thread.tags)?,
                repo: optional(thread.repo.as_deref(), RepoName::parse)
                    .map_err(bad_text(&row, "repo"))?,
                started_by: PlumeName::parse(&thread.started_by)
                    .map_err(bad_name(&row, "started_by"))?,
                started_at: UnixMillis::new(thread.started_at),
                messages: messages
                    .into_iter()
                    .map(|message| message.into_message(&row))
                    .collect::<Result<_, _>>()?,
                decisions: decisions(&id, wordings)?,
                drafts: waiting,
                sent,
                closed,
                id,
            },
            revision: Revision(revision),
        })
    }
}
