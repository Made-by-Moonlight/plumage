use std::collections::BTreeSet;

use plumage_kernel::{
    CheckCommand, DecisionId, DraftItem, ItemName, Line, Outcome, PlumeName, Prose, RepoName,
    Ruling, SentItem, Tag, Title, UnixMillis, WorkId,
};

use crate::row::{CorruptRow, bad_name, bad_text, issue_lines, issues, joined, lines, optional};

#[derive(Debug, Clone, sqlx::FromRow)]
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
    judge: String,
    reads: String,
    issues: String,
    priority: bool,
    needs: String,
    sent_by: Option<String>,
    sent_at: Option<i64>,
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
    pub judge: String,
    pub reads: String,
    pub issues: String,
    pub priority: bool,
    pub needs: String,
}

impl<'a> DraftColumns<'a> {
    pub fn of(draft: &'a DraftItem) -> Self {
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
            judge: joined(draft.judge.iter().map(Line::as_str), "\n"),
            reads: joined(draft.reads.iter().map(RepoName::as_str), "\n"),
            issues: issue_lines(&draft.issues),
            priority: draft.priority,
            needs: joined(draft.needs.iter().map(ItemName::as_str), " "),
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

impl DraftRow {
    pub(crate) fn into_draft(
        self,
        id: &WorkId,
    ) -> Result<(DraftItem, Option<SentItem>), CorruptRow> {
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
            judge: lines(&self.judge, Line::parse).map_err(bad_text(row, "judge"))?,
            reads: lines(&self.reads, RepoName::parse)
                .map_err(bad_text(row, "reads"))?
                .into_iter()
                .collect(),
            needs: self
                .needs
                .split_whitespace()
                .map(ItemName::parse)
                .collect::<Result<_, _>>()
                .map_err(bad_name(row, "needs"))?,
            issues: issues(row, "issues", &self.issues)?,
            priority: self.priority,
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
