use plumage_backend_domain::{ProgressEntry, ProgressNote, WorkResult};
use plumage_kernel::{BranchName, CheckOutput, CommitId, PlumeName, Prose, UnixMillis};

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
pub struct ResultRow {
    name: String,
    result_summary: String,
    result_commit: Option<String>,
    result_check_output: Option<String>,
}

impl ResultRow {
    pub fn into_result(self) -> Result<WorkResult, CorruptRow> {
        let row = self.name.as_str();
        Ok(WorkResult {
            summary: Prose::parse(&self.result_summary).map_err(bad_text(row, "result_summary"))?,
            final_commit: optional(self.result_commit.as_deref(), CommitId::parse)
                .map_err(bad_commit(row, "result_commit"))?,
            check_output: optional(self.result_check_output.as_deref(), CheckOutput::parse)
                .map_err(bad_text(row, "result_check_output"))?,
        })
    }
}
