use std::collections::BTreeSet;

use plumage_backend_app::{Revision, StoredThread};
use plumage_kernel::{
    Awaited, CheckCommand, Closing, Decision, DecisionId, DesignerSeen, DraftItem, Handled,
    ItemName, Line, Message, Outcome, PlumeName, Proposal, ProposalId, ProposedRepo,
    ProposedThread, Prose, QuestionId, Recorded, Refusal, ReplyHold, RepoName, Ruling, SentItem,
    Tag, Thread, ThreadId, ThreadKind, Title, UnixMillis,
};

use crate::row::{CorruptRow, bad_name, bad_text, issue_lines, issues, joined, lines, optional};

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
    design_agent: bool,
    asked_at: Option<i64>,
    held_by: Option<String>,
    held_since: Option<i64>,
    held_until: Option<i64>,
    reads: String,
    untitled: bool,
    kind: String,
    follows: String,
    opened_for: Option<String>,
    issues: String,
}

#[derive(Debug, sqlx::FromRow)]
pub struct MessageRow {
    by_name: String,
    at: i64,
    body: String,
    designer: bool,
}

#[derive(Debug, sqlx::FromRow)]
pub struct ProposalRow {
    number: i64,
    by_name: String,
    at: i64,
    decided: Option<String>,
    why: Option<String>,
    considered: Option<String>,
    handled_by: Option<String>,
    handled_at: Option<i64>,
    accepted: Option<bool>,
    refused_by: Option<String>,
    refused_at: Option<i64>,
    refusal: Option<String>,
    repos: String,
}

#[derive(Debug, sqlx::FromRow)]
pub struct ProposedDraftRow {
    proposal: i64,
    #[sqlx(flatten)]
    draft: DraftRow,
}

#[derive(Debug, sqlx::FromRow)]
pub struct DesignerRow {
    plume: String,
    repo: String,
    seen_at: i64,
}

impl DesignerRow {
    pub fn into_seen(self) -> Result<DesignerSeen, CorruptRow> {
        let row = self.plume.clone();
        Ok(DesignerSeen {
            plume: PlumeName::parse(&self.plume).map_err(bad_name(&row, "plume"))?,
            repo: RepoName::parse(&self.repo).map_err(bad_text(&row, "repo"))?,
            at: UnixMillis::new(self.seen_at),
        })
    }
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
    reads: String,
    issues: String,
    priority: bool,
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
    pub design_agent: bool,
    pub asked_at: Option<i64>,
    pub held_by: Option<&'a str>,
    pub held_since: Option<i64>,
    pub held_until: Option<i64>,
    pub reads: String,
    pub untitled: bool,
    pub kind: &'static str,
    pub follows: String,
    pub opened_for: Option<&'a str>,
    pub issues: String,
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
            design_agent: thread.design_agent,
            asked_at: thread
                .awaited
                .as_ref()
                .map(|awaited| awaited.asked_at.get()),
            held_by: hold(thread).map(|hold| hold.by.as_str()),
            held_since: hold(thread).map(|hold| hold.since.get()),
            held_until: hold(thread).map(|hold| hold.until.get()),
            reads: joined(thread.reads.iter().map(RepoName::as_str), "\n"),
            untitled: thread.untitled,
            kind: match thread.kind {
                ThreadKind::Feature => FEATURE,
                ThreadKind::BigPicture => BIG_PICTURE,
            },
            follows: decision_ids(&thread.follows),
            opened_for: thread.opened_for.as_ref().map(ItemName::as_str),
            issues: issue_lines(&thread.issues),
        }
    }
}

const FEATURE: &str = "feature";
const BIG_PICTURE: &str = "big-picture";

fn decision_ids(ids: &BTreeSet<DecisionId>) -> String {
    ids.iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join("\n")
}

fn kind(row: &str, raw: &str) -> Result<ThreadKind, CorruptRow> {
    match raw {
        FEATURE => Ok(ThreadKind::Feature),
        BIG_PICTURE => Ok(ThreadKind::BigPicture),
        other => Err(CorruptRow::State {
            row: row.to_owned(),
            state: other.to_owned(),
        }),
    }
}

fn followed(row: &str, raw: &str) -> Result<BTreeSet<DecisionId>, CorruptRow> {
    raw.split('\n')
        .filter(|line| !line.is_empty())
        .map(|line| DecisionId::parse(line).map_err(bad_name(row, "follows")))
        .collect()
}

#[derive(Debug, sqlx::FromRow)]
pub struct ProposedThreadRow {
    proposal: i64,
    title: String,
    about: String,
    follows: String,
}

impl ProposedThreadRow {
    fn into_split(self, row: &str) -> Result<(i64, ProposedThread), CorruptRow> {
        let split = ProposedThread {
            title: Title::parse(&self.title).map_err(|source| CorruptRow::Title {
                row: row.to_owned(),
                source,
            })?,
            about: Prose::parse(&self.about).map_err(bad_text(row, "about"))?,
            follows: followed(row, &self.follows)?,
        };
        Ok((self.proposal, split))
    }
}

pub struct ProposedThreadColumns<'a> {
    pub title: &'a str,
    pub about: &'a str,
    pub follows: String,
}

impl<'a> ProposedThreadColumns<'a> {
    pub fn of(split: &'a ProposedThread) -> Self {
        Self {
            title: split.title.as_str(),
            about: split.about.as_str(),
            follows: decision_ids(&split.follows),
        }
    }
}

fn hold(thread: &Thread) -> Option<&ReplyHold> {
    thread.awaited.as_ref()?.hold.as_ref()
}

pub struct ProposalColumns<'a> {
    pub number: i64,
    pub by: &'a str,
    pub at: i64,
    pub decided: Option<&'a str>,
    pub why: Option<&'a str>,
    pub considered: Option<String>,
    pub handled_by: Option<&'a str>,
    pub handled_at: Option<i64>,
    pub accepted: Option<bool>,
    pub refused_by: Option<&'a str>,
    pub refused_at: Option<i64>,
    pub refusal: Option<&'a str>,
    pub repos: String,
}

impl<'a> ProposalColumns<'a> {
    pub fn of(proposal: &'a Proposal) -> Self {
        let ruling = proposal.ruling.as_ref();
        let handled = proposal.handled.as_ref();
        let refused = proposal.refused.as_ref();
        Self {
            number: i64::from(proposal.id.number()),
            by: proposal.by.as_str(),
            at: proposal.at.get(),
            decided: ruling.map(|ruling| ruling.decided.as_str()),
            why: ruling.map(|ruling| ruling.why.as_str()),
            considered: ruling.map(considered),
            handled_by: handled.map(|handled| handled.by.as_str()),
            handled_at: handled.map(|handled| handled.at.get()),
            accepted: handled.map(|handled| handled.accepted),
            refused_by: refused.map(|refused| refused.by.as_str()),
            refused_at: refused.map(|refused| refused.at.get()),
            refusal: refused.map(|refused| refused.reason.as_str()),
            repos: proposed_repos(&proposal.repos),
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
    pub reads: String,
    pub issues: String,
    pub priority: bool,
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
            reads: joined(draft.reads.iter().map(RepoName::as_str), "\n"),
            issues: issue_lines(&draft.issues),
            priority: draft.priority,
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
            designer: self.designer,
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
    pub(crate) fn into_draft(
        self,
        id: &ThreadId,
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

impl ProposalRow {
    fn into_proposal(
        self,
        id: &ThreadId,
        drafts: Vec<DraftItem>,
        threads: Vec<ProposedThread>,
    ) -> Result<Proposal, CorruptRow> {
        let row = id.as_str();
        let ruling = match (self.decided, self.why, self.considered) {
            (Some(decided), Some(why), Some(considered)) => Some(Ruling {
                decided: Line::parse(&decided).map_err(bad_text(row, "decided"))?,
                why: Prose::parse(&why).map_err(bad_text(row, "why"))?,
                considered: lines(&considered, Line::parse).map_err(bad_text(row, "considered"))?,
            }),
            (None, None, None) => None,
            (Some(_) | None, Some(_) | None, Some(_) | None) => {
                return Err(CorruptRow::Missing {
                    row: row.to_owned(),
                    column: "why",
                });
            }
        };
        let handled = match (self.handled_by, self.handled_at, self.accepted) {
            (Some(by), Some(at), Some(accepted)) => Some(Handled {
                by: PlumeName::parse(&by).map_err(bad_name(row, "handled_by"))?,
                at: UnixMillis::new(at),
                accepted,
            }),
            (None, None, None) => None,
            (Some(_) | None, Some(_) | None, Some(_) | None) => {
                return Err(CorruptRow::Missing {
                    row: row.to_owned(),
                    column: "handled_at",
                });
            }
        };
        let refused = match (self.refused_by, self.refused_at, self.refusal) {
            (Some(by), Some(at), Some(reason)) => Some(Refusal {
                by: PlumeName::parse(&by).map_err(bad_name(row, "refused_by"))?,
                at: UnixMillis::new(at),
                reason: Prose::parse(&reason).map_err(bad_text(row, "refusal"))?,
            }),
            (None, None, None) => None,
            (Some(_) | None, Some(_) | None, Some(_) | None) => {
                return Err(CorruptRow::Missing {
                    row: row.to_owned(),
                    column: "refusal",
                });
            }
        };
        Ok(Proposal {
            id: ProposalId::of(id, number(row, self.number)?),
            by: PlumeName::parse(&self.by_name).map_err(bad_name(row, "by_name"))?,
            at: UnixMillis::new(self.at),
            ruling,
            drafts,
            threads,
            repos: lines(&self.repos, |line| proposed_repo(row, line))?,
            handled,
            refused,
        })
    }
}

fn proposed_repos(repos: &[ProposedRepo]) -> String {
    let each: Vec<String> = repos
        .iter()
        .map(|repo| format!("{} {}", repo.name, repo.remote.as_str()))
        .collect();
    each.join("\n")
}

fn proposed_repo(row: &str, line: &str) -> Result<ProposedRepo, CorruptRow> {
    let Some((name, remote)) = line.split_once(' ') else {
        return Err(CorruptRow::Missing {
            row: row.to_owned(),
            column: "repos",
        });
    };
    Ok(ProposedRepo {
        name: RepoName::parse(name).map_err(bad_text(row, "repos"))?,
        remote: Line::parse(remote).map_err(bad_text(row, "repos"))?,
    })
}

fn awaited(row: &ThreadRow) -> Result<Option<Awaited>, CorruptRow> {
    let hold = match (&row.held_by, row.held_since, row.held_until) {
        (Some(by), Some(since), Some(until)) => Some(ReplyHold {
            by: PlumeName::parse(by).map_err(bad_name(&row.id, "held_by"))?,
            since: UnixMillis::new(since),
            until: UnixMillis::new(until),
        }),
        (None, None, None) => None,
        (Some(_) | None, Some(_) | None, Some(_) | None) => {
            return Err(CorruptRow::Missing {
                row: row.id.clone(),
                column: "held_until",
            });
        }
    };
    match (row.asked_at, hold) {
        (Some(asked_at), hold) => Ok(Some(Awaited {
            asked_at: UnixMillis::new(asked_at),
            hold,
        })),
        (None, None) => Ok(None),
        (None, Some(_)) => Err(CorruptRow::Missing {
            row: row.id.clone(),
            column: "asked_at",
        }),
    }
}

pub struct ThreadRows {
    pub thread: ThreadRow,
    pub messages: Vec<MessageRow>,
    pub wordings: Vec<WordingRow>,
    pub drafts: Vec<DraftRow>,
    pub proposals: Vec<ProposalRow>,
    pub proposed: Vec<ProposedDraftRow>,
    pub splits: Vec<ProposedThreadRow>,
}

impl ThreadRows {
    pub fn into_stored(self) -> Result<StoredThread, CorruptRow> {
        let ThreadRows {
            thread,
            messages,
            wordings,
            drafts,
            proposals,
            proposed,
            splits,
        } = self;
        let row = thread.id.clone();
        let awaited = awaited(&thread)?;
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
        let mut proposed_drafts = Vec::new();
        for proposed in proposed {
            let (draft, _) = proposed.draft.into_draft(&id)?;
            proposed_drafts.push((proposed.proposal, draft));
        }
        let splits = splits
            .into_iter()
            .map(|split| split.into_split(&row))
            .collect::<Result<Vec<_>, _>>()?;
        let mut made = Vec::new();
        for proposal in proposals {
            let number = proposal.number;
            let drafts = proposed_drafts
                .iter()
                .filter(|(of, _)| *of == number)
                .map(|(_, draft)| draft.clone())
                .collect();
            let threads = splits
                .iter()
                .filter(|(of, _)| *of == number)
                .map(|(_, split)| split.clone())
                .collect();
            made.push(proposal.into_proposal(&id, drafts, threads)?);
        }
        let revision = u64::try_from(thread.revision).map_err(|source| CorruptRow::Revision {
            row: row.clone(),
            source,
        })?;
        Ok(StoredThread {
            thread: Thread {
                opened_for: optional(thread.opened_for.as_deref(), ItemName::parse)
                    .map_err(bad_name(&row, "opened_for"))?,
                title: Title::parse(&thread.title).map_err(|source| CorruptRow::Title {
                    row: row.clone(),
                    source,
                })?,
                tags: tags(&row, &thread.tags)?,
                repo: optional(thread.repo.as_deref(), RepoName::parse)
                    .map_err(bad_text(&row, "repo"))?,
                reads: lines(&thread.reads, RepoName::parse)
                    .map_err(bad_text(&row, "reads"))?
                    .into_iter()
                    .collect(),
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
                design_agent: thread.design_agent,
                awaited,
                proposals: made,
                untitled: thread.untitled,
                kind: kind(&row, &thread.kind)?,
                follows: followed(&row, &thread.follows)?,
                issues: issues(&row, "issues", &thread.issues)?,
                id,
            },
            revision: Revision(revision),
        })
    }
}
