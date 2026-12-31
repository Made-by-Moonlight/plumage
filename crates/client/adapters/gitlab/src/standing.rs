use plumage_client_app::MergeError;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Standing {
    Mergeable,
    NeedsRebase,
    Conflicts,
    Computing,
    Held(&'static str),
    Unknown,
}

impl Standing {
    pub fn of(status: &str) -> Self {
        match status {
            "mergeable" => Self::Mergeable,
            "need_rebase" => Self::NeedsRebase,
            "conflict" | "broken_status" => Self::Conflicts,
            "unchecked" | "checking" | "preparing" | "approvals_syncing" | "ci_still_running" => {
                Self::Computing
            }
            "not_approved" => Self::Held("it needs an approval, so ask someone to approve it"),
            "requested_changes" => {
                Self::Held("a reviewer asked for changes, and has to approve it or be removed")
            }
            "discussions_not_resolved" => {
                Self::Held("it has open threads, and all of them must be resolved first")
            }
            "draft_status" => Self::Held("it is a draft, so mark it as ready first"),
            "ci_must_pass" => Self::Held(
                "the project only merges after a successful pipeline, and it has none for this \
                 commit",
            ),
            "commits_status" => Self::Held("its branch is gone or holds no commits"),
            "not_open" => Self::Held("it is not open"),
            "merge_request_blocked" => {
                Self::Held("it depends on another merge request, which must be merged first")
            }
            "merge_time" => Self::Held("it is set to be merged only after a later time"),
            "security_policy_violations" | "security_policy_pipeline_check" | "policies_denied" => {
                Self::Held("a security policy of the project does not allow it yet")
            }
            "status_checks_must_pass" => {
                Self::Held("an external status check of the project has not passed")
            }
            "locked_paths" => Self::Held("it changes files that someone else has locked"),
            "locked_lfs_files" => Self::Held("it changes large files that someone else has locked"),
            "jira_association_missing" => {
                Self::Held("its title or description must name a Jira issue")
            }
            "title_regex" => Self::Held("its title does not have the form the project asks for"),
            _other => Self::Unknown,
        }
    }
}

pub fn not_clean(state: impl Into<String>) -> MergeError {
    MergeError::NotClean {
        state: state.into(),
    }
}
