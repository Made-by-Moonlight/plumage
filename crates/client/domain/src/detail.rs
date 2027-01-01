use std::collections::BTreeSet;
use std::time::Duration;

use plumage_kernel::ItemCost;
use plumage_kernel::{
    BranchName, CheckCommand, CheckOutput, CommitId, Decision, DecisionId, DesignWait, Giver,
    IssueRef, ItemEdit, ItemName, Line, Outcome, Phase, PlumeName, ProjectId, Prose, Question,
    QuestionId, RepoName, SessionCost, StepKind, TokenUsage, UnixMillis, VerifyWhen, WorkId,
};

use crate::{Card, CardState, RepoGap, age_label, span_label};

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
    pub hold_for_approval: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Links {
    pub parent: Option<ItemName>,
    pub needs: Vec<ItemName>,
    pub reworks: Option<ItemName>,
    pub decision: Option<Line>,
    pub decided_in: Option<DecisionId>,
    pub project: Option<ProjectId>,
    pub issues: BTreeSet<IssueRef>,
    pub design: Option<DesignWait>,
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
    pub reported: Option<ShownStatus>,
    pub observed: Option<ShownStatus>,
    pub result: Option<WorkResult>,
    pub questions: Vec<Question>,
    pub answered_by: Vec<(QuestionId, Giver)>,
    pub decision: Option<Decision>,
    pub edits: Vec<ItemEdit>,
    pub repos: Vec<RepoWanted>,
    pub sessions: Vec<RunCost>,
    pub cost: ItemCost,
    pub shared_design: Vec<SharedDesign>,
    pub taking: Option<Taking>,
    pub steps: Vec<ItemStep>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItemStep {
    pub kind: StepKind,
    pub started_at: UnixMillis,
    pub ended_at: Option<UnixMillis>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Taking {
    pub started_at: UnixMillis,
    pub total: Duration,
    pub split: Option<Split>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Split {
    pub building: Duration,
    pub checking: Duration,
    pub waiting: Duration,
}

impl Taking {
    pub fn summary(&self) -> String {
        match &self.split {
            Some(split) => format!(
                "{} in all: building {}, checking {}, waiting {}",
                span_label(self.total),
                span_label(split.building),
                span_label(split.checking),
                span_label(split.waiting)
            ),
            None => format!("{} in all, not split", span_label(self.total)),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShownStatus {
    pub plume: PlumeName,
    pub at: UnixMillis,
    pub phase: Phase,
    pub line: Line,
    pub issue: Option<Line>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatusRow {
    pub label: &'static str,
    pub line: String,
    pub age: String,
    pub problem: Option<String>,
}

impl ShownStatus {
    fn row(&self, label: &'static str, now: UnixMillis) -> StatusRow {
        StatusRow {
            label,
            line: format!("{}: {}", self.phase.name(), self.line),
            age: age_label(now, self.at),
            problem: self.issue.as_ref().map(Line::to_string),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunCost {
    pub item: Option<ItemName>,
    pub work: Option<WorkId>,
    pub plume: PlumeName,
    pub harness: String,
    pub model: Option<String>,
    pub started_at: UnixMillis,
    pub tokens: Option<TokenUsage>,
    pub cost: SessionCost,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SharedDesign {
    pub work: WorkId,
    pub items: u32,
    pub cost: ItemCost,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepoWanted {
    pub repo: RepoName,
    pub asked_at: Option<UnixMillis>,
}

pub use plumage_kernel::ROOST_SILENT;

impl ItemDetail {
    pub fn answerer(&self, question: &QuestionId) -> Option<&Giver> {
        self.answered_by
            .iter()
            .find_map(|(id, giver)| (id == question).then_some(giver))
    }

    pub fn status_rows(&self) -> Vec<StatusRow> {
        [(&self.reported, "reported"), (&self.observed, "observed")]
            .into_iter()
            .filter_map(|(status, label)| Some(status.as_ref()?.row(label, self.now)))
            .collect()
    }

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
        if self.card.repo_gap == Some(RepoGap::NamesNone) {
            return Some(
                "it names no repo, so no plume can take it; give it one with `plumage edit NAME \
                 --repo REPO`"
                    .to_owned(),
            );
        }
        if let Some(gap @ RepoGap::Busy { .. }) = &self.card.repo_gap {
            return Some(gap.reason());
        }
        let unserved: Vec<&RepoWanted> = self
            .repos_unserved()
            .into_iter()
            .filter(|wanted| match &self.card.repo_gap {
                Some(RepoGap::Unserved(names)) => names.contains(&wanted.repo),
                None | Some(RepoGap::NamesNone | RepoGap::Busy { .. }) => true,
            })
            .collect();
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
            "it waits for a machine with every repo it needs; none asked for work lately in {}; \
             add the repo with `plumage repo add NAME REMOTE`",
            each.join(" or ")
        ))
    }

    pub fn given_back(&self) -> Vec<String> {
        self.card
            .given_up
            .iter()
            .map(|gave_up| {
                format!(
                    "A plume that gave it up is not offered it for {} more, unless it changes first",
                    age_label(gave_up.until, self.now)
                )
            })
            .collect()
    }

    pub fn held_back(&self) -> Vec<String> {
        self.card
            .held_back
            .iter()
            .map(|held| {
                let behind = held
                    .behind
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>();
                let work = if behind.is_empty() {
                    "work in progress".to_owned()
                } else {
                    behind.join(", ")
                };
                format!(
                    "A plume put it back because it changes the same files as {work}; it is not \
                     offered it until that work ends, or after {} more",
                    age_label(held.until, self.now)
                )
            })
            .collect()
    }

    pub fn needs_person_reason(&self) -> Option<String> {
        if self.card.withdrawn.is_some() {
            return None;
        }
        match &self.card.state {
            CardState::Waiting(question) => Some(format!(
                "waits for an answer to {}: {}",
                question.id,
                question.statement().question
            )),
            CardState::Open if self.card.needs_person => {
                if let Some(entry) = self.progress.last().filter(|entry| is_reason_note(entry)) {
                    return Some(entry.done.to_string());
                }
                if self.card.given_up.len() >= 2 {
                    let givers = self.card.given_up.len();
                    return Some(Prose::given_up_by_several(givers).to_string());
                }
                Some("No plume may take this item until a person allows it.".to_owned())
            }
            CardState::Done { .. } => self.card.merge_wait.as_ref().map(|wait| {
                let gate = wait
                    .gate
                    .map_or_else(String::new, |gate| format!(" at the gate {}", gate.title()));
                let link = wait.pull_request.as_str();
                let what = if link.contains("/-/merge_requests/") {
                    "merge request"
                } else {
                    "pull request"
                };
                format!(
                    "waits{gate} for a person to merge its {what}, {link}: {}",
                    wait.why
                )
            }),
            CardState::Open | CardState::Claimed { .. } => None,
        }
    }
}

fn is_reason_note(entry: &ProgressEntry) -> bool {
    entry.learned.is_none()
        && entry.left.is_none()
        && entry.branch.is_none()
        && entry.commit.is_none()
}

#[cfg(test)]
mod tests {
    use plumage_kernel::{
        Choices, ItemKind, ItemName, Line, Opening, Phase, PlumeName, Prose, Question, QuestionId,
        Remark, RepoName, Statement, Title, UnixMillis, Withdrawal,
    };

    use std::time::Duration;

    use super::{
        Brief, ItemDetail, Links, ProgressEntry, ROOST_SILENT, RepoWanted, ShownStatus, Split,
        Taking,
    };
    use crate::{Card, CardState, GaveUp, HeldBack, RepoGap};

    const MINUTE: i64 = 60_000;

    #[test]
    fn a_taking_without_a_split_says_only_its_total() {
        let total = Duration::from_mins(72);
        let unsplit = Taking {
            started_at: UnixMillis::new(0),
            total,
            split: None,
        };
        assert_eq!(unsplit.summary(), "1 h 12 min in all, not split");
        let split = Taking {
            split: Some(Split {
                building: Duration::from_mins(60),
                checking: Duration::from_mins(10),
                waiting: Duration::from_mins(2),
            }),
            ..unsplit
        };
        assert_eq!(
            split.summary(),
            "1 h 12 min in all: building 1 h, checking 10 min, waiting 2 min"
        );
    }

    fn detail(state: CardState, repos: &[(&str, Option<i64>)]) -> ItemDetail {
        ItemDetail {
            sessions: Vec::new(),
            cost: plumage_kernel::ItemCost::default(),
            shared_design: Vec::new(),
            taking: None,
            steps: Vec::new(),
            now: UnixMillis::new(60 * MINUTE),
            card: Card {
                given_up: Vec::new(),
                held_back: Vec::new(),
                after_merge: None,
                merge_wait: None,
                design: None,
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
                suspended: None,
                waits_on_suspended: Vec::new(),
                repo_gap: None,
                needs: Vec::new(),
                reworks: None,
                decided_in: None,
                project: None,
                decision: None,
                claimed_before: false,
                picked_up_at: None,
                priority: false,
            },
            brief: Brief::default(),
            links: Links::default(),
            progress: Vec::new(),
            reported: None,
            observed: None,
            result: None,
            questions: Vec::new(),
            answered_by: Vec::new(),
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

    fn said(phase: Phase, line: &str, issue: Option<&str>, minutes_ago: i64) -> ShownStatus {
        ShownStatus {
            plume: PlumeName::parse("tawny").unwrap(),
            at: UnixMillis::new(60 * MINUTE - minutes_ago * MINUTE),
            phase,
            line: Line::parse(line).unwrap(),
            issue: issue.map(|raw| Line::parse(raw).unwrap()),
        }
    }

    #[test]
    fn status_rows_show_the_plume_then_the_roost_each_with_its_age() {
        let mut item = detail(CardState::Open, &[]);
        assert_eq!(item.status_rows().len(), 0);

        item.observed = Some(said(Phase::Stuck, "in a tool", Some("gone quiet"), 0));
        let only_observed = item.status_rows();
        assert_eq!(only_observed.len(), 1);
        assert_eq!(only_observed[0].label, "observed");
        assert_eq!(only_observed[0].problem.as_deref(), Some("gone quiet"));

        item.reported = Some(said(Phase::Reading, "reading the brief", None, 7));
        let both = item.status_rows();
        assert_eq!(both[0].label, "reported");
        assert_eq!(both[0].line, "reading: reading the brief");
        assert_eq!(both[0].age, "7 min");
        assert_eq!(both[0].problem, None);
        assert_eq!(both[1].label, "observed");
        assert_eq!(both[1].age, "0 s");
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
            "it waits for a machine with every repo it needs; none asked for work lately in design \
             (last 10 min ago) or docs (never); add the repo with `plumage repo add NAME REMOTE`"
        );
    }

    #[test]
    fn an_open_item_names_only_the_repo_no_machine_has_when_others_are_busy() {
        let silent = i64::try_from(ROOST_SILENT.as_millis()).unwrap();
        let mut mixed = detail(
            CardState::Open,
            &[("plumage", Some(60 * MINUTE - silent - 1)), ("docs", None)],
        );
        mixed.card.repo_gap = Some(RepoGap::Unserved(vec![RepoName::parse("docs").unwrap()]));
        assert_eq!(
            mixed.waits_for_repos().unwrap(),
            "it waits for a machine with every repo it needs; none asked for work lately in docs \
             (never); add the repo with `plumage repo add NAME REMOTE`"
        );
    }

    #[test]
    fn an_open_item_whose_repos_are_busy_says_all_plumes_are_busy_or_plumage_is_paused() {
        let silent = i64::try_from(ROOST_SILENT.as_millis()).unwrap();
        let mut busy = detail(
            CardState::Open,
            &[("plumage", Some(60 * MINUTE - silent - 1))],
        );
        busy.card.repo_gap = Some(RepoGap::Busy { paused: false });
        assert_eq!(
            busy.waits_for_repos().unwrap(),
            "All plumes that have the repo are busy, so none can take it yet"
        );
        busy.card.repo_gap = Some(RepoGap::Busy { paused: true });
        assert_eq!(
            busy.waits_for_repos().unwrap(),
            "Plumage is paused, so none of the plumes that have the repo can take it"
        );
    }

    #[test]
    fn an_open_item_naming_no_repo_says_no_plume_can_take_it() {
        let mut nameless = detail(CardState::Open, &[]);
        assert_eq!(nameless.waits_for_repos(), None);
        nameless.card.repo_gap = Some(RepoGap::NamesNone);
        assert_eq!(
            nameless.waits_for_repos().unwrap(),
            "it names no repo, so no plume can take it; give it one with `plumage edit NAME \
             --repo REPO`"
        );
    }

    #[test]
    fn lists_who_gave_an_item_back_and_for_how_long() {
        let mut open = detail(CardState::Open, &[]);
        assert_eq!(open.given_back(), Vec::<String>::new());
        open.card.given_up = vec![
            GaveUp {
                plume: PlumeName::parse("snowy").unwrap(),
                until: UnixMillis::new(60 * MINUTE + 30 * MINUTE),
            },
            GaveUp {
                plume: PlumeName::parse("tawny").unwrap(),
                until: UnixMillis::new(60 * MINUTE + 15 * MINUTE),
            },
        ];
        let mut unmerged = detail(
            CardState::Done {
                plume: PlumeName::parse("tawny").unwrap(),
                at: UnixMillis::new(MINUTE),
                verdict: None,
                craft: None,
            },
            &[],
        );
        assert_eq!(unmerged.needs_person_reason(), None);
        unmerged.card.merge_wait = Some(plumage_kernel::MergeWait {
            why: Line::parse("it changes guarded files: Cargo.toml").unwrap(),
            pull_request: Line::parse("https://forge.test/pull/7").unwrap(),
            gate: None,
        });
        assert_eq!(
            unmerged.needs_person_reason().as_deref(),
            Some(
                "waits for a person to merge its pull request, https://forge.test/pull/7: it \
                 changes guarded files: Cargo.toml"
            )
        );
        unmerged.card.merge_wait = Some(plumage_kernel::MergeWait {
            why: Line::parse("it changes guarded files: Cargo.toml").unwrap(),
            pull_request: Line::parse("https://forge.test/pull/7").unwrap(),
            gate: Some(plumage_kernel::GateKind::YourApproval),
        });
        assert_eq!(
            unmerged.needs_person_reason().as_deref(),
            Some(
                "waits at the gate Your approval for a person to merge its pull request, \
                 https://forge.test/pull/7: it changes guarded files: Cargo.toml"
            )
        );
        unmerged.card.merge_wait = Some(plumage_kernel::MergeWait {
            why: Line::parse("it is a draft").unwrap(),
            pull_request: Line::parse("https://gitlab.test/a/b/-/merge_requests/7").unwrap(),
            gate: None,
        });
        assert_eq!(
            unmerged.needs_person_reason().as_deref(),
            Some(
                "waits for a person to merge its merge request, \
                 https://gitlab.test/a/b/-/merge_requests/7: it is a draft"
            )
        );
        assert_eq!(
            open.given_back(),
            [
                "A plume that gave it up is not offered it for 30 min more, unless it changes first",
                "A plume that gave it up is not offered it for 15 min more, unless it changes first",
            ]
        );
    }

    #[test]
    fn says_which_work_a_held_back_item_waits_for() {
        let mut open = detail(CardState::Open, &[]);
        assert_eq!(open.held_back(), Vec::<String>::new());
        open.card.held_back = vec![
            HeldBack {
                plume: PlumeName::parse("snowy").unwrap(),
                until: UnixMillis::new(60 * MINUTE + 4 * MINUTE),
                behind: vec![ItemName::parse("a").unwrap(), ItemName::parse("b").unwrap()],
            },
            HeldBack {
                plume: PlumeName::parse("tawny").unwrap(),
                until: UnixMillis::new(60 * MINUTE + 2 * MINUTE),
                behind: Vec::new(),
            },
        ];
        assert_eq!(
            open.held_back(),
            [
                "A plume put it back because it changes the same files as a, b; it is not offered it until that work ends, or after 4 min more",
                "A plume put it back because it changes the same files as work in progress; it is not offered it until that work ends, or after 2 min more",
            ]
        );
    }

    #[test]
    fn explains_why_an_item_needs_a_person() {
        let snowy = PlumeName::parse("snowy").unwrap();
        let tawny = PlumeName::parse("tawny").unwrap();
        let open = detail(CardState::Open, &[]);
        assert_eq!(open.needs_person_reason(), None);

        let mut recorded = detail(CardState::Open, &[]);
        recorded.card.needs_person = true;
        recorded.progress = vec![ProgressEntry {
            plume: snowy.clone(),
            at: UnixMillis::new(55 * MINUTE),
            done: Prose::given_up_by_several(2),
            learned: None,
            left: None,
            branch: None,
            commit: None,
        }];
        assert_eq!(
            recorded.needs_person_reason().as_deref(),
            Some(
                "2 plumes each gave this feature up, so no plume may take it until a person allows it."
            )
        );

        let mut from_give_ups = detail(CardState::Open, &[]);
        from_give_ups.card.needs_person = true;
        from_give_ups.card.given_up = vec![
            GaveUp {
                plume: snowy.clone(),
                until: UnixMillis::new(90 * MINUTE),
            },
            GaveUp {
                plume: tawny.clone(),
                until: UnixMillis::new(80 * MINUTE),
            },
        ];
        assert_eq!(
            from_give_ups.needs_person_reason().as_deref(),
            Some(
                "2 plumes each gave this feature up, so no plume may take it until a person allows it."
            )
        );

        let mut bare_flag = detail(CardState::Open, &[]);
        bare_flag.card.needs_person = true;
        assert_eq!(
            bare_flag.needs_person_reason().as_deref(),
            Some("No plume may take this item until a person allows it.")
        );

        let item = ItemName::parse("frame").unwrap();
        let question = Question {
            id: QuestionId::of(&item, 1),
            item,
            opening: Opening {
                by: tawny.clone(),
                at: UnixMillis::new(50 * MINUTE),
                statement: Statement {
                    question: "Hello or hi?".parse().unwrap(),
                    why_it_matters: "Every page starts with it.".parse().unwrap(),
                    facts: "Both are used.".parse().unwrap(),
                    choices: Choices::default(),
                },
            },
            later: Vec::new(),
        };
        let mut waiting = detail(CardState::Waiting(Box::new(question)), &[]);
        waiting.card.needs_person = true;
        assert_eq!(
            waiting.needs_person_reason().as_deref(),
            Some("waits for an answer to frame-q1: Hello or hi?")
        );

        let mut withdrawn = recorded;
        withdrawn.card.withdrawn = Some(Withdrawal {
            by: snowy,
            at: UnixMillis::new(59 * MINUTE),
            reason: Remark::parse("Superseded.").unwrap(),
        });
        assert_eq!(withdrawn.needs_person_reason(), None);
    }
}
