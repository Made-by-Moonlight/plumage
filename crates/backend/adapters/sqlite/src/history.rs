use plumage_backend_domain::{
    CheckRun, CheckRuns, Checked, ProgressEntry, ProgressNote, StatusReport, WorkResult,
};
use plumage_kernel::{
    BranchName, CheckCommand, CheckOutput, CommitId, Line, Phase, PlumeName, Prose, UnixMillis,
};

use crate::row::{CorruptRow, bad_commit, bad_name, bad_text, optional};

#[derive(Debug, sqlx::FromRow)]
pub struct ProgressRow {
    item: String,
    plume: String,
    logged_at: i64,
    done: String,
    learned: Option<String>,
    remaining: Option<String>,
    branch: Option<String>,
    commit_id: Option<String>,
}

impl ProgressRow {
    pub fn into_entry(self) -> Result<ProgressEntry, CorruptRow> {
        let row = self.item.as_str();
        Ok(ProgressEntry {
            by: PlumeName::parse(&self.plume).map_err(bad_name(row, "plume"))?,
            at: UnixMillis::new(self.logged_at),
            note: ProgressNote {
                done: Prose::parse(&self.done).map_err(bad_text(row, "done"))?,
                learned: optional(self.learned.as_deref(), Prose::parse)
                    .map_err(bad_text(row, "learned"))?,
                left: optional(self.remaining.as_deref(), Prose::parse)
                    .map_err(bad_text(row, "remaining"))?,
                branch: optional(self.branch.as_deref(), BranchName::parse_stored)
                    .map_err(bad_text(row, "branch"))?
                    .flatten(),
                commit: optional(self.commit_id.as_deref(), CommitId::parse)
                    .map_err(bad_commit(row, "commit_id"))?,
            },
        })
    }
}

#[derive(Debug, sqlx::FromRow)]
pub struct StatusRow {
    item: String,
    plume: String,
    reported_at: i64,
    phase: String,
    line: String,
    issue: Option<String>,
}

impl StatusRow {
    pub fn into_report(self) -> Result<StatusReport, CorruptRow> {
        let row = self.item.as_str();
        Ok(StatusReport {
            by: PlumeName::parse(&self.plume).map_err(bad_name(row, "plume"))?,
            at: UnixMillis::new(self.reported_at),
            phase: Phase::named(&self.phase).ok_or_else(|| CorruptRow::Phase {
                row: row.to_owned(),
                phase: self.phase.clone(),
            })?,
            line: Line::parse(&self.line).map_err(bad_text(row, "line"))?,
            issue: optional(self.issue.as_deref(), Line::parse).map_err(bad_text(row, "issue"))?,
        })
    }
}

#[derive(Debug, sqlx::FromRow)]
pub struct CheckRunRow {
    item: String,
    command: String,
    passed: bool,
    output: Option<String>,
}

impl CheckRunRow {
    fn into_run(self) -> Result<CheckRun, CorruptRow> {
        let row = self.item.as_str();
        Ok(CheckRun {
            command: CheckCommand::parse(&self.command).map_err(bad_text(row, "command"))?,
            passed: self.passed,
            output: optional(self.output.as_deref(), CheckOutput::parse)
                .map_err(bad_text(row, "output"))?,
        })
    }
}

#[derive(Debug, sqlx::FromRow)]
pub struct ResultRow {
    name: String,
    result_by: Option<String>,
    result_summary: String,
    result_commit: Option<String>,
    result_checked_at: Option<i64>,
}

impl ResultRow {
    pub fn into_result(self, runs: Vec<CheckRunRow>) -> Result<WorkResult, CorruptRow> {
        let row = self.name.as_str();
        let checked = match self.result_checked_at {
            None => None,
            Some(at) => {
                let runs = runs
                    .into_iter()
                    .map(CheckRunRow::into_run)
                    .collect::<Result<_, _>>()?;
                Some(Checked {
                    at: UnixMillis::new(at),
                    runs: CheckRuns::new(runs).map_err(|source| CorruptRow::CheckRuns {
                        row: row.to_owned(),
                        source,
                    })?,
                })
            }
        };
        Ok(WorkResult {
            by: optional(self.result_by.as_deref(), PlumeName::parse)
                .map_err(bad_name(row, "result_by"))?,
            summary: Prose::parse(&self.result_summary).map_err(bad_text(row, "result_summary"))?,
            final_commit: optional(self.result_commit.as_deref(), CommitId::parse)
                .map_err(bad_commit(row, "result_commit"))?,
            checked,
        })
    }
}
