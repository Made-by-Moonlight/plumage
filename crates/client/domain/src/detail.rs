use std::collections::BTreeSet;
use std::time::Duration;

use plumage_kernel::ItemCost;
use plumage_kernel::{
    BranchName, CheckCommand, CheckOutput, CommitId, Decision, DecisionId, IssueRef, ItemEdit,
    ItemName, Line, Outcome, PlumeName, Prose, Question, RepoName, SessionCost, ThreadId,
    TokenUsage, UnixMillis, VerifyWhen,
};

use crate::{Card, CardState, age_label};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Brief {
    pub outcome: Option<Outcome>,
    pub why: Option<Prose>,
    pub repo: Option<RepoName>,
    pub base_commit: Option<CommitId>,
    pub paths: Vec<Line>,
    pub out_of_scope: Vec<Line>,
    pub checks: Vec<CheckCommand>,
    pub judge: Vec<Line>,
    pub reads: Vec<RepoName>,
    pub verify: VerifyWhen,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Links {
    pub parent: Option<ItemName>,
    pub needs: Vec<ItemName>,
    pub reworks: Option<ItemName>,
    pub decision: Option<Line>,
    pub decided_in: Option<DecisionId>,
    pub issues: BTreeSet<IssueRef>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProgressEntry {
    pub plume: PlumeName,
    pub at: UnixMillis,
    pub done: Prose,
    pub learned: Option<Prose>,
    pub left: Option<Prose>,
    pub branch: Option<BranchName>,
    pub commit: Option<CommitId>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckRun {
    pub command: CheckCommand,
    pub passed: bool,
    pub output: Option<CheckOutput>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Checked {
    pub at: UnixMillis,
    pub runs: Vec<CheckRun>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkResult {
    pub summary: Prose,
    pub final_commit: Option<CommitId>,
    pub checked: Option<Checked>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItemDetail {
    pub now: UnixMillis,
    pub card: Card,
    pub brief: Brief,
    pub links: Links,
    pub progress: Vec<ProgressEntry>,
    pub result: Option<WorkResult>,
    pub questions: Vec<Question>,
    pub decision: Option<Decision>,
    pub edits: Vec<ItemEdit>,
    pub repos: Vec<RepoWanted>,
    pub sessions: Vec<RunCost>,
    pub cost: ItemCost,
    pub shared_design: Vec<SharedDesign>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunCost {
    pub item: Option<ItemName>,
    pub thread: Option<ThreadId>,
    pub plume: PlumeName,
    pub harness: String,
    pub model: Option<String>,
    pub started_at: UnixMillis,
    pub tokens: Option<TokenUsage>,
    pub cost: SessionCost,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SharedDesign {
    pub thread: ThreadId,
    pub items: u32,
    pub cost: ItemCost,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepoWanted {
    pub repo: RepoName,
    pub asked_at: Option<UnixMillis>,
}

pub const ROOST_SILENT: Duration = Duration::from_mins(10);

impl ItemDetail {
    pub fn repos_unserved(&self) -> Vec<&RepoWanted> {
        if !matches!(self.card.state, CardState::Open) || self.card.withdrawn.is_some() {
            return Vec::new();
        }
        self.repos
            .iter()
            .filter(|wanted| {
                wanted
                    .asked_at
                    .is_none_or(|at| self.now.since(at) > ROOST_SILENT)
            })
            .collect()
    }

    pub fn waits_for_repos(&self) -> Option<String> {
        let unserved = self.repos_unserved();
        if unserved.is_empty() {
            return None;
        }
        let each: Vec<String> = unserved
            .iter()
            .map(|wanted| match wanted.asked_at {
                Some(at) => format!("{} (last {} ago)", wanted.repo, age_label(self.now, at)),
                None => format!("{} (never)", wanted.repo),
            })
            .collect();
        Some(format!(
            "it waits for a roost with every repo it needs; none asked for work lately in {}; \
             add a repo to a roost with `plumage repo add NAME REMOTE`",
            each.join(" or ")
        ))
    }
}

#[cfg(test)]
mod tests {
    use plumage_kernel::{ItemKind, ItemName, PlumeName, RepoName, Title, UnixMillis};

    use super::{Brief, ItemDetail, Links, ROOST_SILENT, RepoWanted};
    use crate::{Card, CardState};

    const MINUTE: i64 = 60_000;

    fn detail(state: CardState, repos: &[(&str, Option<i64>)]) -> ItemDetail {
        ItemDetail {
            sessions: Vec::new(),
            cost: plumage_kernel::ItemCost::default(),
            shared_design: Vec::new(),
            now: UnixMillis::new(60 * MINUTE),
            card: Card {
                given_up: Vec::new(),
                after_merge: None,
                name: ItemName::parse("frame").unwrap(),
                title: Title::parse("Frame the board").unwrap(),
                kind: ItemKind::Work,
                level: plumage_kernel::ItemLevel::Standard,
                verifies: None,
                tags: Vec::new(),
                added_at: UnixMillis::new(0),
                state,
                needs_person: false,
                to_explain: None,
                withdrawn: None,
                waits_on_withdrawn: Vec::new(),
                needs: Vec::new(),
                reworks: None,
                decided_in: None,
                decision: None,
                claimed_before: false,
            },
            brief: Brief::default(),
            links: Links::default(),
            progress: Vec::new(),
            result: None,
            questions: Vec::new(),
            decision: None,
            edits: Vec::new(),
            repos: repos
                .iter()
                .map(|(repo, at)| RepoWanted {
                    repo: RepoName::parse(repo).unwrap(),
                    asked_at: at.map(UnixMillis::new),
                })
                .collect(),
        }
    }

    fn unserved(detail: &ItemDetail) -> Vec<&str> {
        let wanted = detail.repos_unserved();
        wanted.iter().map(|one| one.repo.as_str()).collect()
    }

    #[test]
    fn an_open_item_waits_for_repos_no_roost_asked_for_work_in_lately() {
        let silent = i64::try_from(ROOST_SILENT.as_millis()).unwrap();
        let open = detail(
            CardState::Open,
            &[
                ("plumage", Some(60 * MINUTE - MINUTE)),
                ("design", Some(60 * MINUTE - silent - 1)),
                ("docs", None),
            ],
        );
        assert_eq!(unserved(&open), ["design", "docs"]);
        let claimed = detail(
            CardState::Claimed {
                craft: None,
                plume: PlumeName::parse("wren").unwrap(),
                renewed_at: UnixMillis::new(0),
                paused: None,
                failed_tries: 0,
            },
            &[("docs", None)],
        );
        assert_eq!(unserved(&claimed), Vec::<&str>::new());
        assert_eq!(claimed.waits_for_repos(), None);
        assert_eq!(
            open.waits_for_repos().unwrap(),
            "it waits for a roost with every repo it needs; none asked for work lately in design \
             (last 10 min ago) or docs (never); add a repo to a roost with `plumage repo add NAME \
             REMOTE`"
        );
    }
}
