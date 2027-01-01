use std::collections::{BTreeMap, BTreeSet};
use std::num::TryFromIntError;
use std::time::Duration;

use plumage_backend_app::{Revision, Stored};
use plumage_backend_domain::{
    Brief, CheckRunsError, Claim, Completion, Item, ItemState, Links, Listing, Stage, Task, Term,
};
use plumage_kernel::{
    CheckCommand, ChoicesError, CommitId, CommitIdError, DecisionId, DesignWait, ImageError,
    IssueRef, IssueRefError, ItemLevel, ItemName, Line, NameError, Outcome, PlumeName, ProjectId,
    Prose, Remark, RepoName, ResultsError, Suspension, Tag, TextError, Title, TitleError,
    UnixMillis, Verdict, VerifyWhen,
};
use plumage_kernel::{
    Craft, EffortLevel, GateKind, MergeWait, ModelName, PlumePresence, PlumeRole, Withdrawal,
};

use crate::question::OpenQuestions;

const FOR_CHECKS: &str = "checks";
const HELD_FOR_APPROVAL: &str = "held";

#[derive(Debug, sqlx::FromRow)]
pub struct ItemRow {
    name: String,
    title: String,
    verifies: Option<String>,
    tags: String,
    outcome: Option<String>,
    why: Option<String>,
    repo: Option<String>,
    base_commit: Option<String>,
    paths: String,
    out_of_scope: String,
    checks: String,
    judge: String,
    reads: String,
    verify_after_merge: Option<String>,
    parent: Option<String>,
    needs: String,
    reworks: Option<String>,
    decision: Option<String>,
    decided_in: Option<String>,
    added_at: i64,
    state: String,
    plume: Option<String>,
    claimed_at: Option<i64>,
    renewed_at: Option<i64>,
    expires_at: Option<i64>,
    done_at: Option<i64>,
    revision: i64,
    given_up_by: String,
    paused_at: Option<i64>,
    paused_for: Option<String>,
    built_by: String,
    needs_person: bool,
    failed_tries: i64,
    verdict: Option<String>,
    withdrawn_by: Option<String>,
    withdrawn_at: Option<i64>,
    withdrawn_reason: Option<String>,
    claimed_before: bool,
    first_claimed_at: Option<i64>,
    worked_ms: Option<i64>,
    merge_why: Option<String>,
    merge_pull: Option<String>,
    held_back_by: String,
    design_project: Option<String>,
    design_name: Option<String>,
    merge_gate: Option<String>,
    project: Option<String>,
    suspended_by: Option<String>,
    suspended_at: Option<i64>,
    ends_sessions: Option<bool>,
    listing: String,
    hold_for_approval: Option<String>,
    harness: Option<String>,
    model: Option<String>,
    effort: Option<String>,
    issues: String,
    level: String,
    priority: bool,
}

fn held_at(item: &Item) -> Option<&'static str> {
    item.merge_wait
        .as_ref()
        .and_then(|wait| wait.gate)
        .map(GateKind::slug)
}

#[derive(Debug, thiserror::Error)]
pub enum CorruptRow {
    #[error("stored item {row:?} has an invalid name in `{column}`")]
    Name {
        row: String,
        column: &'static str,
        #[source]
        source: NameError,
    },
    #[error("stored item {row:?} has an invalid title")]
    Title {
        row: String,
        #[source]
        source: TitleError,
    },
    #[error("stored item {row:?} has invalid text in `{column}`")]
    Text {
        row: String,
        column: &'static str,
        #[source]
        source: TextError,
    },
    #[error("stored idea {row:?} has an unreadable `{column}`: {value:?}")]
    Idea {
        row: String,
        column: &'static str,
        value: String,
    },
    #[error("stored Aerie row {row:?} names no kind of act {value:?}")]
    Aerie { row: String, value: String },
    #[error("stored gates {row:?} name no gate {value:?}")]
    Gate { row: String, value: String },
    #[error("stored gates {row:?} are not a valid list")]
    Gates {
        row: String,
        #[source]
        source: plumage_kernel::GateError,
    },
    #[error("stored picture of message {row:?} is not valid")]
    Image {
        row: String,
        #[source]
        source: ImageError,
    },
    #[error("stored item {row:?} has an invalid commit id in `{column}`")]
    Commit {
        row: String,
        column: &'static str,
        #[source]
        source: CommitIdError,
    },
    #[error("stored item {row:?} has a negative count in `{column}`")]
    Count {
        row: String,
        column: &'static str,
        #[source]
        source: TryFromIntError,
    },
    #[error("stored item {row:?} has an invalid issue link in `{column}`")]
    Issue {
        row: String,
        column: &'static str,
        #[source]
        source: IssueRefError,
    },
    #[error("stored item {row:?} has no `{column}`")]
    Missing { row: String, column: &'static str },
    #[error("stored item {row:?} is in unknown state {state:?}")]
    State { row: String, state: String },
    #[error("stored item {row:?} has a status in unknown phase {phase:?}")]
    Phase { row: String, phase: String },
    #[error("stored step {row:?} is of unknown kind {kind:?}")]
    StepKind { row: String, kind: String },
    #[error("stored spec line {row:?} has a cause that cannot be read")]
    SpecCause {
        row: String,
        #[source]
        source: plumage_kernel::CauseParts,
    },
    #[error("stored item {row:?} has unknown verdict {verdict:?}")]
    Verdict { row: String, verdict: String },
    #[error("stored item {row:?} has unknown listing {listing:?}")]
    Listing { row: String, listing: String },
    #[error("stored item {row:?} has unknown level {level:?}")]
    Level { row: String, level: String },
    #[error("stored item {row:?} has an impossible number of failed tries")]
    FailedTries {
        row: String,
        #[source]
        source: TryFromIntError,
    },
    #[error("stored item {row:?} has impossible check results")]
    CheckRuns {
        row: String,
        #[source]
        source: CheckRunsError,
    },
    #[error("stored item {row:?} has impossible results for its points")]
    PointResults {
        row: String,
        #[source]
        source: ResultsError,
    },
    #[error("stored item {row:?} has a result for a point that is not a number")]
    PointNumber {
        row: String,
        #[source]
        source: TryFromIntError,
    },
    #[error("stored item {row:?} has a point that failed with nothing said about it")]
    PointFailedBlank { row: String },
    #[error("stored item {row:?} has an edit to an unknown field {field:?}")]
    EditField { row: String, field: String },
    #[error("stored item {row:?} has a question with an unknown kind of turn {kind:?}")]
    Turn { row: String, kind: String },
    #[error("stored item {row:?} has a question with impossible choices")]
    Choices {
        row: String,
        #[source]
        source: ChoicesError,
    },
    #[error("stored row {row:?} has an impossible number")]
    Number {
        row: String,
        #[source]
        source: TryFromIntError,
    },
    #[error("stored plume {row:?} has an unknown role {role:?}")]
    Role { row: String, role: String },
    #[error("stored item {row:?} has a negative revision")]
    Revision {
        row: String,
        #[source]
        source: TryFromIntError,
    },
}

pub struct Columns<'a> {
    pub name: &'a str,
    pub title: &'a str,
    pub verifies: Option<&'a str>,
    pub tags: String,
    pub outcome: Option<&'a str>,
    pub why: Option<&'a str>,
    pub repo: Option<&'a str>,
    pub base_commit: Option<&'a str>,
    pub paths: String,
    pub out_of_scope: String,
    pub checks: String,
    pub judge: String,
    pub reads: String,
    pub verify_after_merge: Option<&'a str>,
    pub parent: Option<&'a str>,
    pub needs: String,
    pub reworks: Option<&'a str>,
    pub decision: Option<&'a str>,
    pub decided_in: Option<String>,
    pub issues: String,
    pub added_at: i64,
    pub state: &'static str,
    pub plume: Option<&'a str>,
    pub claimed_at: Option<i64>,
    pub renewed_at: Option<i64>,
    pub expires_at: Option<i64>,
    pub done_at: Option<i64>,
    pub given_up_by: String,
    pub paused_at: Option<i64>,
    pub paused_for: Option<&'static str>,
    pub built_by: String,
    pub needs_person: bool,
    pub failed_tries: i64,
    pub verdict: Option<&'static str>,
    pub withdrawn_by: Option<&'a str>,
    pub withdrawn_at: Option<i64>,
    pub withdrawn_reason: Option<&'a str>,
    pub claimed_before: bool,
    pub first_claimed_at: Option<i64>,
    pub worked_ms: Option<i64>,
    pub merge_why: Option<&'a str>,
    pub merge_pull: Option<&'a str>,
    pub held_back_by: String,
    pub design_project: Option<&'a str>,
    pub design_name: Option<&'a str>,
    pub merge_gate: Option<&'a str>,
    pub project: Option<&'a str>,
    pub listing: &'static str,
    pub hold_for_approval: Option<&'static str>,
    pub harness: Option<&'a str>,
    pub model: Option<&'a str>,
    pub effort: Option<&'a str>,
    pub level: &'static str,
    pub priority: bool,
}

fn verified(task: &Task) -> Option<&str> {
    match task {
        Task::Work => None,
        Task::Verify(work) => Some(work.as_str()),
    }
}

pub fn revision_column(revision: Revision) -> i64 {
    i64::try_from(revision.0).unwrap_or(i64::MAX)
}

pub fn joined<'t>(parts: impl Iterator<Item = &'t str>, separator: &str) -> String {
    parts.collect::<Vec<_>>().join(separator)
}

impl<'a> Columns<'a> {
    pub fn of(item: &'a Item) -> Self {
        let Item { brief, links, .. } = item;
        let merge = item.merge_wait.as_ref();
        let base = Columns {
            name: item.name.as_str(),
            title: item.title.as_str(),
            verifies: verified(&item.task),
            tags: joined(item.tags.iter().map(Tag::as_str), " "),
            outcome: brief.outcome.as_ref().map(Outcome::as_str),
            why: brief.why.as_ref().map(Prose::as_str),
            repo: brief.repo.as_ref().map(RepoName::as_str),
            base_commit: brief.base_commit.as_ref().map(CommitId::as_str),
            paths: joined(brief.paths.iter().map(Line::as_str), "\n"),
            out_of_scope: joined(brief.out_of_scope.iter().map(Line::as_str), "\n"),
            checks: joined(brief.checks.iter().map(CheckCommand::as_str), "\n"),
            judge: joined(brief.judge.iter().map(Line::as_str), "\n"),
            reads: joined(brief.reads.iter().map(RepoName::as_str), "\n"),
            verify_after_merge: brief.verify.reason().map(Line::as_str),
            parent: links.parent.as_ref().map(ItemName::as_str),
            needs: joined(links.needs.iter().map(ItemName::as_str), " "),
            reworks: links.reworks.as_ref().map(ItemName::as_str),
            decision: links.decision.as_ref().map(Line::as_str),
            decided_in: links.decided_in.as_ref().map(ToString::to_string),
            issues: issue_lines(&links.issues),
            added_at: item.added_at.get(),
            state: "open",
            plume: None,
            claimed_at: None,
            renewed_at: None,
            expires_at: None,
            done_at: None,
            given_up_by: given_up_column(&item.given_up_by),
            held_back_by: given_up_column(&item.held_back_by),
            design_project: links.design.as_ref().map(|wait| wait.project.as_str()),
            design_name: links.design.as_ref().map(|wait| wait.name.as_str()),
            paused_at: None,
            paused_for: None,
            built_by: joined(item.built_by.iter().map(PlumeName::as_str), " "),
            needs_person: item.needs_person,
            failed_tries: 0,
            verdict: None,
            withdrawn_by: item.withdrawn.as_ref().map(|w| w.by.as_str()),
            withdrawn_at: item.withdrawn.as_ref().map(|w| w.at.get()),
            withdrawn_reason: item.withdrawn.as_ref().map(|w| w.reason.as_str()),
            claimed_before: item.claimed_before,
            first_claimed_at: item.first_claimed_at.map(UnixMillis::get),
            worked_ms: item.worked.map(whole_ms),
            merge_why: merge.map(|wait| wait.why.as_str()),
            merge_gate: held_at(item),
            project: links.project.as_ref().map(ProjectId::as_str),
            merge_pull: merge.map(|wait| wait.pull_request.as_str()),
            listing: item.listing.as_str(),
            hold_for_approval: brief.hold_for_approval.then_some(HELD_FOR_APPROVAL),
            harness: None,
            model: None,
            effort: None,
            level: item.level.as_str(),
            priority: item.priority,
        };
        match &item.state {
            ItemState::Open | ItemState::Waiting(_) => base,
            ItemState::Claimed(claim) => Columns {
                state: "claimed",
                plume: Some(claim.plume.as_str()),
                claimed_at: Some(claim.claimed_at.get()),
                renewed_at: Some(claim.renewed_at.get()),
                expires_at: Some(claim.lapses_at().get()),
                paused_at: match claim.term {
                    Term::Leased { .. } => None,
                    Term::Paused { since, .. } => Some(since.get()),
                },
                paused_for: (!claim.keeps_from_other_work()).then_some(FOR_CHECKS),
                failed_tries: i64::from(claim.failed_tries),
                harness: claim.craft.as_ref().map(|craft| craft.harness.as_str()),
                model: claim
                    .craft
                    .as_ref()
                    .and_then(|craft| craft.model.as_ref().map(ModelName::as_str)),
                effort: claim
                    .craft
                    .as_ref()
                    .and_then(|craft| craft.effort.as_ref().map(EffortLevel::as_str)),
                ..base
            },
            ItemState::Done(done) => Columns {
                state: "done",
                plume: Some(done.by.as_str()),
                done_at: Some(done.at.get()),
                verdict: done.verdict.map(Verdict::as_str),
                harness: done.craft.as_ref().map(|craft| craft.harness.as_str()),
                model: done
                    .craft
                    .as_ref()
                    .and_then(|craft| craft.model.as_ref().map(ModelName::as_str)),
                effort: done
                    .craft
                    .as_ref()
                    .and_then(|craft| craft.effort.as_ref().map(EffortLevel::as_str)),
                ..base
            },
        }
    }
}

fn whole_ms(spent: Duration) -> i64 {
    i64::try_from(spent.as_millis()).unwrap_or(i64::MAX)
}

pub fn craft_of(
    row: &str,
    harness: Option<&str>,
    model: Option<&str>,
    effort: Option<&str>,
) -> Result<Option<Craft>, CorruptRow> {
    harness
        .map(|harness| Craft::parse(harness, model, effort))
        .transpose()
        .map_err(bad_text(row, "harness"))
}

pub fn optional<T, E>(
    raw: Option<&str>,
    parse: impl Fn(&str) -> Result<T, E>,
) -> Result<Option<T>, E> {
    raw.map(parse).transpose()
}

pub fn issue_lines(issues: &BTreeSet<IssueRef>) -> String {
    issues
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join("\n")
}

pub fn issues(
    row: &str,
    column: &'static str,
    raw: &str,
) -> Result<BTreeSet<IssueRef>, CorruptRow> {
    lines(raw, IssueRef::parse)
        .map_err(|source| CorruptRow::Issue {
            row: row.to_owned(),
            column,
            source,
        })
        .map(|found| found.into_iter().collect())
}

pub fn lines<T, E>(raw: &str, parse: impl Fn(&str) -> Result<T, E>) -> Result<Vec<T>, E> {
    raw.split('\n')
        .filter(|line| !line.is_empty())
        .map(parse)
        .collect()
}

fn plumes(raw: &str) -> Result<BTreeSet<PlumeName>, NameError> {
    raw.split_whitespace().map(PlumeName::parse).collect()
}

const GAVE_UP_AT: char = '@';

fn given_up_column(given_up: &BTreeMap<PlumeName, UnixMillis>) -> String {
    let entries: Vec<String> = given_up
        .iter()
        .map(|(plume, at)| format!("{plume}{GAVE_UP_AT}{}", at.get()))
        .collect();
    entries.join(" ")
}

fn given_up(raw: &str) -> Result<BTreeMap<PlumeName, UnixMillis>, NameError> {
    raw.split_whitespace()
        .map(|entry| {
            let (plume, at) = entry.split_once(GAVE_UP_AT).unwrap_or((entry, ""));
            let at = at.parse().map_or(UnixMillis::new(0), UnixMillis::new);
            PlumeName::parse(plume).map(|plume| (plume, at))
        })
        .collect()
}

pub fn bad_name(row: &str, column: &'static str) -> impl Fn(NameError) -> CorruptRow {
    move |source| CorruptRow::Name {
        row: row.to_owned(),
        column,
        source,
    }
}

pub fn bad_text(row: &str, column: &'static str) -> impl Fn(TextError) -> CorruptRow {
    move |source| CorruptRow::Text {
        row: row.to_owned(),
        column,
        source,
    }
}

pub fn bad_image(row: &str) -> impl Fn(ImageError) -> CorruptRow {
    move |source| CorruptRow::Image {
        row: row.to_owned(),
        source,
    }
}

pub fn bad_commit(row: &str, column: &'static str) -> impl Fn(CommitIdError) -> CorruptRow {
    move |source| CorruptRow::Commit {
        row: row.to_owned(),
        column,
        source,
    }
}

impl ItemRow {
    pub fn into_stored(self, open: &mut OpenQuestions) -> Result<Stored, CorruptRow> {
        let question = open.remove(&self.name).map(Box::new);
        let awaits_person = question
            .as_ref()
            .is_some_and(|question| question.stage() == Stage::AwaitsPerson);
        let state = self.state()?;
        let (state, to_explain) = match (state, question) {
            (ItemState::Open, Some(question)) if awaits_person => {
                (ItemState::Waiting(question), None)
            }
            (state, question) => (state, question),
        };
        let row = self.name.as_str();
        let name = ItemName::parse(row).map_err(bad_name(row, "name"))?;
        let title = Title::parse(&self.title).map_err(|source| CorruptRow::Title {
            row: row.to_owned(),
            source,
        })?;
        let task = match &self.verifies {
            None => Task::Work,
            Some(work) => Task::Verify(ItemName::parse(work).map_err(bad_name(row, "verifies"))?),
        };
        let tags = self
            .tags
            .split_whitespace()
            .map(Tag::parse)
            .collect::<Result<BTreeSet<_>, _>>()
            .map_err(bad_name(row, "tags"))?;
        let level = ItemLevel::parse(&self.level).ok_or_else(|| CorruptRow::Level {
            row: row.to_owned(),
            level: self.level.clone(),
        })?;
        let listing = Listing::parse(&self.listing).ok_or_else(|| CorruptRow::Listing {
            row: row.to_owned(),
            listing: self.listing.clone(),
        })?;
        let revision = u64::try_from(self.revision).map_err(|source| CorruptRow::Revision {
            row: row.to_owned(),
            source,
        })?;
        Ok(Stored {
            item: Item {
                name,
                title,
                task,
                level,
                priority: self.priority,
                tags,
                brief: self.brief()?,
                links: self.links()?,
                added_at: UnixMillis::new(self.added_at),
                state,
                given_up_by: given_up(&self.given_up_by).map_err(bad_name(row, "given_up_by"))?,
                held_back_by: given_up(&self.held_back_by)
                    .map_err(bad_name(row, "held_back_by"))?,
                built_by: plumes(&self.built_by).map_err(bad_name(row, "built_by"))?,
                needs_person: self.needs_person,
                to_explain,
                withdrawn: self.withdrawal()?,
                claimed_before: self.claimed_before,
                listing,
                first_claimed_at: self.first_claimed_at.map(UnixMillis::new),
                worked: self
                    .worked_ms
                    .map(|spent| Duration::from_millis(u64::try_from(spent).unwrap_or(0))),
                merge_wait: self.merge_wait()?,
                suspended: self.suspension()?,
            },
            revision: Revision(revision),
        })
    }

    fn brief(&self) -> Result<Brief, CorruptRow> {
        let row = self.name.as_str();
        Ok(Brief {
            outcome: optional(self.outcome.as_deref(), Outcome::parse)
                .map_err(bad_text(row, "outcome"))?,
            why: optional(self.why.as_deref(), Prose::parse).map_err(bad_text(row, "why"))?,
            repo: optional(self.repo.as_deref(), RepoName::parse).map_err(bad_text(row, "repo"))?,
            base_commit: optional(self.base_commit.as_deref(), CommitId::parse)
                .map_err(bad_commit(row, "base_commit"))?,
            paths: lines(&self.paths, Line::parse).map_err(bad_text(row, "paths"))?,
            out_of_scope: lines(&self.out_of_scope, Line::parse)
                .map_err(bad_text(row, "out_of_scope"))?,
            checks: lines(&self.checks, CheckCommand::parse).map_err(bad_text(row, "checks"))?,
            judge: lines(&self.judge, Line::parse).map_err(bad_text(row, "judge"))?,
            reads: lines(&self.reads, RepoName::parse)
                .map_err(bad_text(row, "reads"))?
                .into_iter()
                .collect(),
            verify: match optional(self.verify_after_merge.as_deref(), Line::parse)
                .map_err(bad_text(row, "verify_after_merge"))?
            {
                Some(reason) => VerifyWhen::AfterMerge { reason },
                None => VerifyWhen::BeforeMerge,
            },
            hold_for_approval: self.hold_for_approval.is_some(),
        })
    }

    fn merge_wait(&self) -> Result<Option<Box<MergeWait>>, CorruptRow> {
        let row = self.name.as_str();
        let (Some(why), Some(pull)) = (self.merge_why.as_deref(), self.merge_pull.as_deref())
        else {
            return Ok(None);
        };
        Ok(Some(Box::new(MergeWait {
            why: Line::parse(why).map_err(bad_text(row, "merge_why"))?,
            pull_request: Line::parse(pull).map_err(bad_text(row, "merge_pull"))?,
            gate: self
                .merge_gate
                .as_deref()
                .map(|slug| {
                    GateKind::from_slug(slug).ok_or_else(|| CorruptRow::Gate {
                        row: row.to_owned(),
                        value: slug.to_owned(),
                    })
                })
                .transpose()?,
        })))
    }

    fn suspension(&self) -> Result<Option<Suspension>, CorruptRow> {
        let (Some(by), Some(at)) = (self.suspended_by.as_deref(), self.suspended_at) else {
            return Ok(None);
        };
        Ok(Some(Suspension {
            by: PlumeName::parse(by).map_err(bad_name(&self.name, "suspended_by"))?,
            at: UnixMillis::new(at),
            ends_sessions: self.ends_sessions.unwrap_or_default(),
        }))
    }

    fn withdrawal(&self) -> Result<Option<Withdrawal>, CorruptRow> {
        let row = self.name.as_str();
        let Some(by) = self.withdrawn_by.as_deref() else {
            return Ok(None);
        };
        let missing = |column| CorruptRow::Missing {
            row: row.to_owned(),
            column,
        };
        Ok(Some(Withdrawal {
            by: PlumeName::parse(by).map_err(bad_name(row, "withdrawn_by"))?,
            at: UnixMillis::new(self.withdrawn_at.ok_or_else(|| missing("withdrawn_at"))?),
            reason: Remark::parse(
                self.withdrawn_reason
                    .as_deref()
                    .ok_or_else(|| missing("withdrawn_reason"))?,
            )
            .map_err(bad_text(row, "withdrawn_reason"))?,
        }))
    }

    fn links(&self) -> Result<Links, CorruptRow> {
        let row = self.name.as_str();
        Ok(Links {
            project: optional(self.project.as_deref(), ProjectId::parse)
                .map_err(bad_name(row, "project"))?,
            parent: optional(self.parent.as_deref(), ItemName::parse)
                .map_err(bad_name(row, "parent"))?,
            needs: self
                .needs
                .split_whitespace()
                .map(ItemName::parse)
                .collect::<Result<_, _>>()
                .map_err(bad_name(row, "needs"))?,
            reworks: optional(self.reworks.as_deref(), ItemName::parse)
                .map_err(bad_name(row, "reworks"))?,
            decision: optional(self.decision.as_deref(), Line::parse)
                .map_err(bad_text(row, "decision"))?,
            decided_in: optional(self.decided_in.as_deref(), DecisionId::parse)
                .map_err(bad_name(row, "decided_in"))?,
            issues: issues(row, "issues", &self.issues)?,
            design: self.design(row)?,
        })
    }

    fn design(&self, row: &str) -> Result<Option<DesignWait>, CorruptRow> {
        let project = optional(self.design_project.as_deref(), ProjectId::parse)
            .map_err(bad_name(row, "design_project"))?;
        let name = optional(self.design_name.as_deref(), Line::parse)
            .map_err(bad_text(row, "design_name"))?;
        Ok(project
            .zip(name)
            .map(|(project, name)| DesignWait { project, name }))
    }

    fn craft(&self) -> Result<Option<Craft>, CorruptRow> {
        craft_of(
            &self.name,
            self.harness.as_deref(),
            self.model.as_deref(),
            self.effort.as_deref(),
        )
    }

    fn state(&self) -> Result<ItemState, CorruptRow> {
        let row = self.name.as_str();
        let missing = |column| CorruptRow::Missing {
            row: row.to_owned(),
            column,
        };
        let plume = || {
            self.plume
                .as_deref()
                .ok_or_else(|| missing("plume"))
                .and_then(|raw| PlumeName::parse(raw).map_err(bad_name(row, "plume")))
        };
        let millis =
            |value: Option<i64>, column| value.map(UnixMillis::new).ok_or_else(|| missing(column));
        match self.state.as_str() {
            "open" => Ok(ItemState::Open),
            "claimed" => Ok(ItemState::Claimed(Claim {
                plume: plume()?,
                claimed_at: millis(self.claimed_at, "claimed_at")?,
                renewed_at: millis(self.renewed_at, "renewed_at")?,
                term: {
                    let lapses_at = millis(self.expires_at, "expires_at")?;
                    match self.paused_at.map(UnixMillis::new) {
                        None => Term::Leased {
                            expires_at: lapses_at,
                        },
                        Some(since) => Term::Paused {
                            since,
                            until: lapses_at,
                            for_checks: self.paused_for.as_deref() == Some(FOR_CHECKS),
                        },
                    }
                },
                failed_tries: u32::try_from(self.failed_tries).map_err(|source| {
                    CorruptRow::FailedTries {
                        row: row.to_owned(),
                        source,
                    }
                })?,
                craft: self.craft()?,
            })),
            "done" => Ok(ItemState::Done(Completion {
                by: plume()?,
                at: millis(self.done_at, "done_at")?,
                craft: self.craft()?,
                verdict: match self.verdict.as_deref() {
                    None => None,
                    Some("pass") => Some(Verdict::Pass),
                    Some("fail") => Some(Verdict::Fail),
                    Some(other) => {
                        return Err(CorruptRow::Verdict {
                            row: row.to_owned(),
                            verdict: other.to_owned(),
                        });
                    }
                },
            })),
            other => Err(CorruptRow::State {
                row: row.to_owned(),
                state: other.to_owned(),
            }),
        }
    }
}

#[derive(Debug, sqlx::FromRow)]
pub struct PresenceRow {
    plume: String,
    role: String,
    repos: String,
    tags: String,
    asked_at: i64,
    harness: Option<String>,
    model: Option<String>,
    effort: Option<String>,
}

impl PresenceRow {
    pub fn into_presence(self) -> Result<PlumePresence, CorruptRow> {
        let row = self.plume.clone();
        let role = PlumeRole::parse(&self.role).ok_or_else(|| CorruptRow::Role {
            row: row.clone(),
            role: self.role.clone(),
        })?;
        Ok(PlumePresence {
            plume: PlumeName::parse(&self.plume).map_err(bad_name(&row, "plume"))?,
            role,
            repos: self
                .repos
                .split_whitespace()
                .map(RepoName::parse)
                .collect::<Result<BTreeSet<_>, _>>()
                .map_err(bad_text(&row, "repos"))?,
            tags: self
                .tags
                .split_whitespace()
                .map(Tag::parse)
                .collect::<Result<BTreeSet<_>, _>>()
                .map_err(bad_name(&row, "tags"))?,
            asked_at: UnixMillis::new(self.asked_at),
            craft: craft_of(
                &row,
                self.harness.as_deref(),
                self.model.as_deref(),
                self.effort.as_deref(),
            )?,
        })
    }
}
