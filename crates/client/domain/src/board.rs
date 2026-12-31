use std::collections::BTreeSet;
use std::time::Duration;

use plumage_kernel::{
    Craft, DecisionId, DesignWait, GateKind, ItemKind, ItemLevel, ItemName, Line, MergeWait,
    PlumeName, ProjectId, Question, RepoName, Stage, Suspension, Tag, Title, UnixMillis, Verdict,
    Withdrawal,
};

use std::collections::BTreeMap;

use crate::board_links::{CardLinks, DecisionGroup, decision_groups, links_of};
use crate::{age_label, span_label};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pausing {
    pub since: UnixMillis,
    pub until: UnixMillis,
    pub for_checks: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CardState {
    Open,
    Waiting(Box<Question>),
    Claimed {
        plume: PlumeName,
        renewed_at: UnixMillis,
        paused: Option<Pausing>,
        failed_tries: u32,
        craft: Option<Craft>,
    },
    Done {
        plume: PlumeName,
        at: UnixMillis,
        verdict: Option<Verdict>,
        craft: Option<Craft>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GaveUp {
    pub plume: PlumeName,
    pub until: UnixMillis,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeldBack {
    pub plume: PlumeName,
    pub until: UnixMillis,
    pub behind: Vec<ItemName>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AfterMerge {
    pub reason: Line,
    pub verified: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RepoGap {
    NamesNone,
    Unserved(Vec<RepoName>),
    Busy { paused: bool },
}

impl RepoGap {
    pub fn reason(&self) -> String {
        match self {
            Self::NamesNone => "Names no repo, so no plume can take it".to_owned(),
            Self::Unserved(repos) => {
                let names: Vec<&str> = repos.iter().map(RepoName::as_str).collect();
                format!(
                    "No machine has the repo {}, so no plume can take it; add it with `plumage \
                     repo add NAME REMOTE`",
                    names.join(" or ")
                )
            }
            Self::Busy { paused: true } => {
                "Plumage is paused, so none of the plumes that have the repo can take it".to_owned()
            }
            Self::Busy { paused: false } => {
                "All plumes that have the repo are busy, so none can take it yet".to_owned()
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AwaitedDesign {
    pub wait: DesignWait,
    pub signed_off: bool,
}

impl AwaitedDesign {
    pub fn reason(&self) -> Option<String> {
        (!self.signed_off).then(|| {
            format!(
                "Waits for a person to sign off the design {} at the gate {}",
                self.wait.name,
                GateKind::DesignSignOff.title()
            )
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Card {
    pub name: ItemName,
    pub title: Title,
    pub kind: ItemKind,
    pub level: ItemLevel,
    pub priority: bool,
    pub verifies: Option<ItemName>,
    pub tags: Vec<Tag>,
    pub added_at: UnixMillis,
    pub state: CardState,
    pub needs_person: bool,
    pub to_explain: Option<Box<Question>>,
    pub withdrawn: Option<Withdrawal>,
    pub waits_on_withdrawn: Vec<ItemName>,
    pub suspended: Option<Box<Suspension>>,
    pub waits_on_suspended: Vec<(ItemName, ProjectId)>,
    pub repo_gap: Option<RepoGap>,
    pub needs: Vec<ItemName>,
    pub reworks: Option<ItemName>,
    pub decided_in: Option<DecisionId>,
    pub project: Option<ProjectId>,
    pub decision: Option<Line>,
    pub claimed_before: bool,
    pub picked_up_at: Option<UnixMillis>,
    pub given_up: Vec<GaveUp>,
    pub held_back: Vec<HeldBack>,
    pub after_merge: Option<AfterMerge>,
    pub merge_wait: Option<MergeWait>,
    pub design: Option<Box<AwaitedDesign>>,
}

impl Card {
    pub fn holder(&self) -> Option<&PlumeName> {
        match &self.state {
            CardState::Open | CardState::Waiting(_) => None,
            CardState::Claimed { plume, .. } | CardState::Done { plume, .. } => Some(plume),
        }
    }

    pub fn craft(&self) -> Option<&Craft> {
        match &self.state {
            CardState::Open | CardState::Waiting(_) => None,
            CardState::Claimed { craft, .. } | CardState::Done { craft, .. } => craft.as_ref(),
        }
    }

    pub fn hands(&self) -> String {
        match &self.state {
            CardState::Open => "unclaimed".to_owned(),
            CardState::Waiting(_) => "waiting".to_owned(),
            CardState::Claimed { craft, .. } => with_craft("in progress", craft.as_ref()),
            CardState::Done { .. } if self.merge_wait.is_some() => "waiting".to_owned(),
            CardState::Done { craft, .. } => with_craft("done", craft.as_ref()),
        }
    }

    pub fn question(&self) -> Option<&Question> {
        match &self.state {
            CardState::Waiting(question) => Some(question),
            CardState::Open | CardState::Claimed { .. } | CardState::Done { .. } => None,
        }
    }

    pub fn can_change(&self) -> bool {
        matches!(self.state, CardState::Open) && self.withdrawn.is_none()
    }

    pub fn can_delete(&self) -> bool {
        self.withdrawn.is_some() || (matches!(self.state, CardState::Open) && !self.claimed_before)
    }

    pub fn subtitle(&self) -> String {
        if let Some(withdrawal) = &self.withdrawn {
            return format!("Withdrawn: {}", one_line(withdrawal.reason.as_str()));
        }
        if !self.waits_on_withdrawn.is_empty() {
            let names: Vec<&str> = self
                .waits_on_withdrawn
                .iter()
                .map(ItemName::as_str)
                .collect();
            return format!(
                "Waits on withdrawn {}; a person decides what to do",
                names.join(", ")
            );
        }
        if let Some(reason) = self.suspended_reason() {
            return reason;
        }
        if let Some(gap) = &self.repo_gap {
            return gap.reason();
        }
        if let Some(reason) = self.design_reason() {
            return reason;
        }
        if let Some(question) = self.question() {
            return format!("Paused on: {}", in_one_line(question));
        }
        if let Some(wait) = &self.merge_wait {
            let gate = wait
                .gate
                .map_or_else(String::new, |gate| format!(" at the gate {}", gate.title()));
            return format!(
                "Needs a person to merge it{gate}: {} ({})",
                one_line(wait.why.as_str()),
                wait.pull_request
            );
        }
        if let Some(question) = &self.to_explain {
            return format!("To explain first: {}", in_one_line(question));
        }
        if let Some(reason) = self.merged_and_verifying() {
            return format!("Merged, verifying: {}", one_line(reason.as_str()));
        }
        match &self.verifies {
            Some(work) => format!("Checks {work}"),
            None => self.title.as_str().to_owned(),
        }
    }

    pub(crate) fn reason_for_person(&self) -> Option<String> {
        if !self.waits_on_withdrawn.is_empty() {
            let names: Vec<&str> = self
                .waits_on_withdrawn
                .iter()
                .map(ItemName::as_str)
                .collect();
            return Some(format!(
                "Waits on withdrawn {}; a person decides what to do",
                names.join(", ")
            ));
        }
        if let Some(reason) = self.design_reason() {
            return Some(reason);
        }
        if let Some(question) = self.question() {
            return Some(format!("Paused on: {}", in_one_line(question)));
        }
        if let Some(wait) = &self.merge_wait {
            return Some(format!(
                "Needs a person to merge it: {} ({})",
                one_line(wait.why.as_str()),
                wait.pull_request
            ));
        }
        self.needs_person
            .then(|| "Waits for a person to allow it".to_owned())
    }

    pub fn suspended_at_once(&self) -> Option<&Suspension> {
        self.suspended
            .as_deref()
            .filter(|suspension| suspension.ends_sessions)
    }

    pub fn suspended_reason(&self) -> Option<String> {
        let idle = matches!(self.state, CardState::Open);
        if !idle || self.withdrawn.is_some() {
            return None;
        }
        if let Some(suspension) = &self.suspended {
            let project = self
                .project
                .as_ref()
                .map_or_else(|| "Its project".to_owned(), ToString::to_string);
            return Some(format!("{project} was suspended by {}", suspension.by));
        }
        let mut projects: BTreeMap<&ProjectId, Vec<&str>> = BTreeMap::new();
        for (item, project) in &self.waits_on_suspended {
            projects.entry(project).or_default().push(item.as_str());
        }
        let behind: Vec<String> = projects
            .into_iter()
            .map(|(project, items)| {
                format!("{} in {project}, which is suspended", items.join(", "))
            })
            .collect();
        (!behind.is_empty()).then(|| format!("Waits on {}", behind.join(", and on ")))
    }

    fn design_reason(&self) -> Option<String> {
        match self.state {
            CardState::Open => self.design.as_deref().and_then(AwaitedDesign::reason),
            CardState::Waiting(_) | CardState::Claimed { .. } | CardState::Done { .. } => None,
        }
    }

    pub fn merged_and_verifying(&self) -> Option<&Line> {
        let after = self.after_merge.as_ref()?;
        let done = matches!(self.state, CardState::Done { .. });
        (done && !after.verified).then_some(&after.reason)
    }

    fn waiting_for_work_to_end(&self) -> String {
        let mut behind: Vec<&ItemName> = self
            .held_back
            .iter()
            .flat_map(|held| held.behind.iter())
            .collect();
        behind.sort();
        behind.dedup();
        if behind.is_empty() {
            return "waits for work in progress to end".to_owned();
        }
        let names: Vec<&str> = behind.into_iter().map(ItemName::as_str).collect();
        format!("waits for {} to end", names.join(", "))
    }

    pub fn when(&self, now: UnixMillis) -> String {
        if let Some(withdrawal) = &self.withdrawn {
            return format!(
                "withdrawn by {} {} ago",
                withdrawal.by,
                age_label(now, withdrawal.at)
            );
        }
        match &self.state {
            CardState::Open if !self.waits_on_withdrawn.is_empty() => {
                "waits for a person to decide".to_owned()
            }
            CardState::Open if self.suspended.is_some() => "its project is suspended".to_owned(),
            CardState::Open if !self.waits_on_suspended.is_empty() => {
                "waits on a suspended project".to_owned()
            }
            CardState::Open
                if self
                    .design
                    .as_ref()
                    .is_some_and(|design| !design.signed_off) =>
            {
                "waits for a design to be signed off".to_owned()
            }
            CardState::Open if self.needs_person => "waits for a person to allow it".to_owned(),
            CardState::Open if !self.held_back.is_empty() => self.waiting_for_work_to_end(),
            CardState::Open => format!("added {} ago", age_label(now, self.added_at)),
            CardState::Waiting(question) => format!(
                "{}, asked {} ago",
                match question.stage() {
                    Stage::AwaitsPerson => "waits for your answer",
                    Stage::AwaitsPlume { .. } | Stage::Settled(_) =>
                        "waits for more context on its question",
                },
                age_label(now, question.opening.at)
            ),
            CardState::Claimed {
                paused:
                    Some(Pausing {
                        since,
                        for_checks: true,
                        ..
                    }),
                ..
            } => format!(
                "handed in {} ago, waiting for its checks",
                age_label(now, *since)
            ),
            CardState::Claimed {
                paused: Some(Pausing { since, .. }),
                ..
            } => format!("paused {} ago", age_label(now, *since)),
            CardState::Claimed { renewed_at, .. } => match self.picked_up_at {
                Some(started) => format!("started {} ago", age_label(now, started)),
                None => format!("renewed {} ago", age_label(now, *renewed_at)),
            },
            CardState::Done { at, .. } if self.merge_wait.is_some() => {
                format!(
                    "waits for a person to merge it, done {} ago",
                    age_label(now, *at)
                )
            }
            CardState::Done { at, verdict, .. } => {
                let how = match verdict {
                    _ if self.merged_and_verifying().is_some() => "merged",
                    None => "done",
                    Some(Verdict::Pass) => "passed",
                    Some(Verdict::Fail) => "failed",
                };
                match self.picked_up_at {
                    Some(started) => format!("{how}, took {}", span_label(at.since(started))),
                    None => format!("{how}, time not known"),
                }
            }
        }
    }
}

fn in_one_line(question: &Question) -> String {
    one_line(question.statement().question.as_str())
}

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColumnKind {
    WaitingForAnswer,
    InProgress,
    Open,
    DoneRecently,
    Withdrawn,
}

impl ColumnKind {
    pub fn heading(self) -> &'static str {
        match self {
            ColumnKind::WaitingForAnswer => "Waiting for a person",
            ColumnKind::InProgress => "In progress",
            ColumnKind::Open => "Open",
            ColumnKind::DoneRecently => "Done in the last day",
            ColumnKind::Withdrawn => "Withdrawn",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Column {
    pub kind: ColumnKind,
    pub cards: Vec<Card>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BoardView {
    pub now: UnixMillis,
    pub waiting: Column,
    pub columns: [Column; 3],
    pub withdrawn: Column,
    pub links: BTreeMap<ItemName, CardLinks>,
    pub decisions: Vec<DecisionGroup>,
}

const RECENT: Duration = Duration::from_hours(24);

impl BoardView {
    pub fn arrange(now: UnixMillis, mut cards: Vec<Card>) -> Self {
        let passed: BTreeSet<ItemName> = cards
            .iter()
            .filter(|card| {
                matches!(
                    card.state,
                    CardState::Done {
                        verdict: Some(Verdict::Pass),
                        ..
                    }
                )
            })
            .filter_map(|card| card.verifies.clone())
            .collect();
        for card in &mut cards {
            if let Some(after) = &mut card.after_merge {
                after.verified |= passed.contains(&card.name);
            }
        }
        let links = links_of(&cards);
        let mut waiting = Vec::new();
        let mut in_progress = Vec::new();
        let mut open = Vec::new();
        let mut done = Vec::new();
        let mut withdrawn = Vec::new();
        for card in cards {
            match &card.state {
                CardState::Open | CardState::Done { .. } if card.withdrawn.is_some() => {
                    withdrawn.push(card);
                }
                CardState::Claimed { .. } => in_progress.push(card),
                CardState::Open if !card.waits_on_withdrawn.is_empty() => waiting.push(card),
                CardState::Open => open.push(card),
                CardState::Waiting(_) => waiting.push(card),
                CardState::Done { .. } if card.merge_wait.is_some() => waiting.push(card),
                CardState::Done { at, .. } if now.since(*at) < RECENT => done.push(card),
                CardState::Done { .. } => {}
            }
        }
        waiting.sort_by_key(|card| (!card.priority, waiting_since(card)));
        in_progress.sort_by(|a, b| {
            b.priority
                .cmp(&a.priority)
                .then_with(|| a.name.cmp(&b.name))
        });
        open.sort_by(|a, b| {
            b.priority
                .cmp(&a.priority)
                .then_with(|| b.added_at.cmp(&a.added_at))
                .then_with(|| a.name.cmp(&b.name))
        });
        done.sort_by_key(|card| std::cmp::Reverse(done_at(card)));
        withdrawn.sort_by_key(|card| {
            std::cmp::Reverse(card.withdrawn.as_ref().map(|withdrawal| withdrawal.at))
        });
        let shown: Vec<&Card> = [&waiting, &in_progress, &open, &done, &withdrawn]
            .into_iter()
            .flatten()
            .collect();
        let decisions = decision_groups(&shown);
        Self {
            now,
            waiting: Column {
                kind: ColumnKind::WaitingForAnswer,
                cards: waiting,
            },
            columns: [
                Column {
                    kind: ColumnKind::InProgress,
                    cards: in_progress,
                },
                Column {
                    kind: ColumnKind::Open,
                    cards: open,
                },
                Column {
                    kind: ColumnKind::DoneRecently,
                    cards: done,
                },
            ],
            withdrawn: Column {
                kind: ColumnKind::Withdrawn,
                cards: withdrawn,
            },
            links,
            decisions,
        }
    }

    pub fn card(&self, name: &ItemName) -> Option<&Card> {
        let columns = std::iter::once(&self.waiting)
            .chain(&self.columns)
            .chain(std::iter::once(&self.withdrawn));
        columns
            .flat_map(|column| &column.cards)
            .find(|card| &card.name == name)
    }

    pub fn card_count(&self) -> usize {
        let columns = std::iter::once(&self.waiting)
            .chain(&self.columns)
            .chain(std::iter::once(&self.withdrawn));
        columns.map(|column| column.cards.len()).sum()
    }
}

fn waiting_since(card: &Card) -> UnixMillis {
    match &card.state {
        CardState::Waiting(question) => question.opening.at,
        CardState::Done { at, .. } => *at,
        CardState::Open | CardState::Claimed { .. } => UnixMillis::new(0),
    }
}

fn done_at(card: &Card) -> UnixMillis {
    match &card.state {
        CardState::Done { at, .. } => *at,
        CardState::Open | CardState::Waiting(_) | CardState::Claimed { .. } => UnixMillis::new(0),
    }
}

fn with_craft(state: &str, craft: Option<&Craft>) -> String {
    match craft {
        Some(craft) => format!("{state} with {craft}"),
        None => state.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use plumage_kernel::{
        Choices, Craft, ItemKind, ItemName, Opening, PlumeName, ProjectId, Question, QuestionId,
        Statement, Suspension, Title, UnixMillis, Verdict,
    };

    use plumage_kernel::{Remark, Withdrawal};

    use plumage_kernel::{Line, RepoName};

    use super::{AfterMerge, BoardView, Card, CardState, ColumnKind, RepoGap};
    use crate::BoardWork;

    const HOUR: i64 = 3_600_000;

    fn card(name: &str, added_at: i64, state: CardState) -> Card {
        Card {
            given_up: Vec::new(),
            held_back: Vec::new(),
            after_merge: None,
            merge_wait: None,
            design: None,
            name: ItemName::parse(name).unwrap(),
            title: Title::parse("Rotate plume tokens daily").unwrap(),
            kind: ItemKind::Work,
            level: super::ItemLevel::Standard,
            verifies: None,
            tags: Vec::new(),
            added_at: UnixMillis::new(added_at),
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
        }
    }

    fn claimed(failed_tries: u32) -> CardState {
        CardState::Claimed {
            plume: PlumeName::parse("tawny").unwrap(),
            renewed_at: UnixMillis::new(0),
            paused: None,
            failed_tries,
            craft: None,
        }
    }

    #[test]
    fn board_work_is_under_way_waiting_or_stuck_by_the_card_alone() {
        let under_way = BoardWork::of(&card("a", 0, claimed(0))).unwrap();
        assert!(under_way.under_way && !under_way.waits_for_person && !under_way.stuck);

        let failing = BoardWork::of(&card("b", 0, claimed(2))).unwrap();
        assert!(failing.stuck);

        let mut gapped = card("c", 0, CardState::Open);
        gapped.repo_gap = Some(RepoGap::NamesNone);
        assert!(BoardWork::of(&gapped).unwrap().stuck);

        let mut gave_up = card("d", 0, CardState::Open);
        gave_up.given_up.push(super::GaveUp {
            plume: PlumeName::parse("tawny").unwrap(),
            until: UnixMillis::new(5),
        });
        assert!(BoardWork::of(&gave_up).unwrap().stuck);

        let mut behind_withdrawn = card("e", 0, CardState::Open);
        behind_withdrawn.waits_on_withdrawn = vec![ItemName::parse("gone").unwrap()];
        let behind = BoardWork::of(&behind_withdrawn).unwrap();
        assert!(behind.stuck && behind.waits_for_person);

        let mut allowed = card("f", 0, CardState::Open);
        allowed.needs_person = true;
        assert!(BoardWork::of(&allowed).unwrap().waits_for_person);

        let mut withdrawn = card("g", 0, CardState::Open);
        withdrawn.withdrawn = Some(Withdrawal {
            by: PlumeName::parse("ana").unwrap(),
            at: UnixMillis::new(0),
            reason: Remark::parse("Not needed.").unwrap(),
        });
        assert_eq!(BoardWork::of(&withdrawn), None);

        let done = CardState::Done {
            plume: PlumeName::parse("tawny").unwrap(),
            at: UnixMillis::new(0),
            verdict: None,
            craft: None,
        };
        assert_eq!(BoardWork::of(&card("h", 0, done)), None);
    }

    #[test]
    fn a_card_of_a_suspended_project_says_so_and_one_that_needs_it_names_it() {
        let ana = PlumeName::parse("ana").unwrap();
        let now = UnixMillis::new(60_000);
        let finch: ProjectId = "finch".parse().unwrap();
        let mut idle = card("song", 0, CardState::Open);
        assert_eq!(idle.suspended_reason(), None);
        idle.project = Some(finch.clone());
        idle.suspended = Some(Box::new(Suspension {
            by: ana.clone(),
            at: UnixMillis::new(0),
            ends_sessions: true,
        }));
        assert_eq!(idle.subtitle(), "finch was suspended by ana");
        assert_eq!(idle.when(now), "its project is suspended");
        assert!(idle.suspended_at_once().is_some());

        let mut behind = card("choir", 0, CardState::Open);
        behind.waits_on_suspended = vec![
            (ItemName::parse("song").unwrap(), finch.clone()),
            (ItemName::parse("tune").unwrap(), finch),
        ];
        assert_eq!(
            behind.subtitle(),
            "Waits on song, tune in finch, which is suspended"
        );
        assert_eq!(behind.when(now), "waits on a suspended project");

        idle.withdrawn = Some(Withdrawal {
            by: ana,
            at: UnixMillis::new(0),
            reason: "Not now.".parse().unwrap(),
        });
        assert_eq!(idle.suspended_reason(), None);
        idle.withdrawn = None;
        idle.state = CardState::Done {
            plume: tawny(),
            at: UnixMillis::new(0),
            verdict: None,
            craft: None,
        };
        assert_eq!(idle.suspended_reason(), None);
    }

    #[test]
    fn a_card_names_its_holder_with_the_craft_it_worked_with_when_it_has_one() {
        let held = |craft| {
            card(
                "a",
                0,
                CardState::Claimed {
                    plume: PlumeName::parse("tawny").unwrap(),
                    renewed_at: UnixMillis::new(0),
                    paused: None,
                    failed_tries: 0,
                    craft,
                },
            )
        };
        let craft = Craft::parse("claude", Some("opus"), Some("high")).unwrap();
        assert_eq!(
            held(Some(craft.clone())).hands(),
            "in progress with claude opus (high)"
        );
        assert_eq!(held(Some(craft.clone())).craft(), Some(&craft));
        assert_eq!(held(None).hands(), "in progress");
        assert_eq!(held(None).craft(), None);
        let finished = card(
            "b",
            0,
            CardState::Done {
                plume: PlumeName::parse("snowy").unwrap(),
                at: UnixMillis::new(0),
                verdict: None,
                craft: Some(craft),
            },
        );
        assert_eq!(finished.hands(), "done with claude opus (high)");
    }

    #[test]
    fn withdrawn_cards_leave_the_columns_for_their_own_section() {
        let withdrawn = Card {
            withdrawn: Some(Withdrawal {
                by: PlumeName::parse("kit").unwrap(),
                at: UnixMillis::new(HOUR),
                reason: Remark::parse("Not needed.").unwrap(),
            }),
            ..card("gone", 0, CardState::Open)
        };
        let view = BoardView::arrange(
            UnixMillis::new(2 * HOUR),
            vec![withdrawn, card("live", 0, CardState::Open)],
        );
        assert_eq!(view.withdrawn.kind, ColumnKind::Withdrawn);
        assert_eq!(view.withdrawn.kind.heading(), "Withdrawn");
        assert_eq!(view.withdrawn.cards.len(), 1);
        assert_eq!(view.withdrawn.cards[0].name.as_str(), "gone");
        assert_eq!(view.columns[1].cards.len(), 1);
        assert_eq!(view.columns[1].cards[0].name.as_str(), "live");
        assert_eq!(view.card_count(), 2);
        assert!(view.card(&withdrawn_name()).is_some());
    }

    fn withdrawn_name() -> ItemName {
        ItemName::parse("gone").unwrap()
    }

    #[test]
    fn a_withdrawn_card_says_who_withdrew_it_and_why_and_cannot_be_changed() {
        let withdrawn = Card {
            withdrawn: Some(Withdrawal {
                by: PlumeName::parse("kit").unwrap(),
                at: UnixMillis::new(HOUR),
                reason: Remark::parse("Its checks\ncannot run.").unwrap(),
            }),
            ..card("first", 0, CardState::Open)
        };
        assert_eq!(withdrawn.subtitle(), "Withdrawn: Its checks cannot run.");
        assert_eq!(
            withdrawn.when(UnixMillis::new(3 * HOUR)),
            "withdrawn by kit 2 h ago"
        );
        assert!(!withdrawn.can_change());
        assert!(withdrawn.can_delete());
        let claimed_then_withdrawn = Card {
            claimed_before: true,
            ..withdrawn
        };
        assert!(claimed_then_withdrawn.can_delete());
        let waiting = Card {
            waits_on_withdrawn: vec![ItemName::parse("first").unwrap()],
            repo_gap: None,
            needs: Vec::new(),
            reworks: None,
            decided_in: None,
            project: None,
            decision: None,
            claimed_before: true,
            ..card("second", 0, CardState::Open)
        };
        assert_eq!(
            waiting.subtitle(),
            "Waits on withdrawn first; a person decides what to do"
        );
        assert_eq!(
            waiting.when(UnixMillis::new(HOUR)),
            "waits for a person to decide"
        );
        assert!(waiting.can_change());
        assert!(!waiting.can_delete());
    }

    #[test]
    fn an_open_card_no_plume_can_take_says_which_repo_is_missing() {
        let nameless = Card {
            repo_gap: Some(RepoGap::NamesNone),
            ..card("a", 0, CardState::Open)
        };
        assert_eq!(
            nameless.subtitle(),
            "Names no repo, so no plume can take it"
        );
        let unserved = Card {
            repo_gap: Some(RepoGap::Unserved(vec![
                RepoName::parse("docs").unwrap(),
                RepoName::parse("design").unwrap(),
            ])),
            ..card("b", 0, CardState::Open)
        };
        assert_eq!(
            unserved.subtitle(),
            "No machine has the repo docs or design, so no plume can take it; add it with \
             `plumage repo add NAME REMOTE`"
        );
        let busy = Card {
            repo_gap: Some(RepoGap::Busy { paused: false }),
            ..card("c", 0, CardState::Open)
        };
        assert_eq!(
            busy.subtitle(),
            "All plumes that have the repo are busy, so none can take it yet"
        );
        let paused = Card {
            repo_gap: Some(RepoGap::Busy { paused: true }),
            ..card("d", 0, CardState::Open)
        };
        assert_eq!(
            paused.subtitle(),
            "Plumage is paused, so none of the plumes that have the repo can take it"
        );
    }

    fn tawny() -> PlumeName {
        PlumeName::parse("tawny").unwrap()
    }

    fn names(view: &BoardView, column: usize) -> Vec<&str> {
        view.columns[column]
            .cards
            .iter()
            .map(|card| card.name.as_str())
            .collect()
    }

    #[test]
    fn priority_cards_come_first_in_their_column() {
        let priority = |name: &str, added_at: i64| Card {
            priority: true,
            ..card(name, added_at, CardState::Open)
        };
        let view = BoardView::arrange(
            UnixMillis::new(HOUR),
            vec![
                card("newest", 3, CardState::Open),
                priority("urgent-old", 1),
                card("newer", 2, CardState::Open),
                priority("urgent-new", 2),
            ],
        );

        assert_eq!(
            names(&view, 1),
            ["urgent-new", "urgent-old", "newest", "newer"]
        );
    }

    #[test]
    fn sorts_cards_into_columns() {
        let now = UnixMillis::new(48 * HOUR);
        let view = BoardView::arrange(
            now,
            vec![
                card("old-open", 0, CardState::Open),
                card("new-open", HOUR, CardState::Open),
                card(
                    "working",
                    0,
                    CardState::Claimed {
                        craft: None,
                        plume: tawny(),
                        renewed_at: now,
                        paused: None,
                        failed_tries: 0,
                    },
                ),
                card(
                    "done-early",
                    0,
                    CardState::Done {
                        craft: None,
                        plume: tawny(),
                        at: UnixMillis::new(40 * HOUR),
                        verdict: None,
                    },
                ),
                card(
                    "done-late",
                    0,
                    CardState::Done {
                        craft: None,
                        plume: tawny(),
                        at: UnixMillis::new(47 * HOUR),
                        verdict: None,
                    },
                ),
                card(
                    "done-long-ago",
                    0,
                    CardState::Done {
                        craft: None,
                        plume: tawny(),
                        at: UnixMillis::new(HOUR),
                        verdict: None,
                    },
                ),
            ],
        );

        assert_eq!(
            view.columns.clone().map(|c| c.kind),
            [
                ColumnKind::InProgress,
                ColumnKind::Open,
                ColumnKind::DoneRecently
            ]
        );
        assert_eq!(names(&view, 0), ["working"]);
        assert_eq!(names(&view, 1), ["new-open", "old-open"]);
        assert_eq!(names(&view, 2), ["done-late", "done-early"]);
        assert_eq!(view.card_count(), 5);
    }

    fn asked(name: &str, at: i64) -> Card {
        let item = ItemName::parse(name).unwrap();
        let question = Question {
            id: QuestionId::of(&item, 1),
            item,
            opening: Opening {
                by: tawny(),
                at: UnixMillis::new(at),
                statement: Statement {
                    question: plumage_kernel::QuestionText::parse_stored("Hello\nor hi?").unwrap(),
                    why_it_matters: "Every page starts with it.".parse().unwrap(),
                    facts: "Both are used.".parse().unwrap(),
                    choices: Choices::default(),
                },
            },
            later: Vec::new(),
        };
        card(name, 0, CardState::Waiting(Box::new(question)))
    }

    #[test]
    fn items_with_an_open_question_stand_apart_longest_waiting_first() {
        let now = UnixMillis::new(3 * HOUR);
        let view = BoardView::arrange(now, vec![asked("a", 2 * HOUR), asked("b", HOUR)]);
        let waiting = &view.waiting.cards;
        assert_eq!(view.waiting.kind.heading(), "Waiting for a person");
        assert_eq!(view.card_count(), 2);
        assert_eq!(waiting[0].name.as_str(), "b");
        assert_eq!(waiting[0].subtitle(), "Paused on: Hello or hi?");
        assert_eq!(waiting[0].when(now), "waits for your answer, asked 2 h ago");
        assert_eq!(waiting[0].holder(), None);
        assert_eq!(waiting[0].hands(), "waiting");
    }

    #[test]
    fn withdrawn_cards_leave_the_open_column_but_can_still_be_found() {
        let gone = Card {
            withdrawn: Some(Withdrawal {
                by: PlumeName::parse("kit").unwrap(),
                at: UnixMillis::new(HOUR),
                reason: Remark::parse("Not needed.").unwrap(),
            }),
            ..card("gone", 0, CardState::Open)
        };
        let view = BoardView::arrange(
            UnixMillis::new(2 * HOUR),
            vec![gone.clone(), card("kept", 0, CardState::Open)],
        );
        assert_eq!(view.columns[1].cards.len(), 1);
        assert_eq!(view.columns[1].cards[0].name.as_str(), "kept");
        assert_eq!(view.withdrawn.kind, ColumnKind::Withdrawn);
        assert_eq!(view.withdrawn.cards, [gone]);
        assert_eq!(view.card_count(), 2);
        assert!(view.card(&ItemName::parse("gone").unwrap()).is_some());
    }

    #[test]
    fn an_item_that_waits_on_withdrawn_work_is_listed_under_waiting_for_a_person() {
        let stopped = Card {
            waits_on_withdrawn: vec![ItemName::parse("first").unwrap()],
            ..card("second", 0, CardState::Open)
        };
        let view = BoardView::arrange(
            UnixMillis::new(HOUR),
            vec![stopped.clone(), card("free", 0, CardState::Open)],
        );

        assert_eq!(view.waiting.cards, [stopped]);
        assert_eq!(view.card_count(), 2);
    }

    #[test]
    fn work_that_waits_for_a_person_to_merge_it_stands_apart_with_why_and_its_link() {
        let now = UnixMillis::new(100 * HOUR);
        let done = CardState::Done {
            plume: tawny(),
            at: UnixMillis::new(HOUR),
            verdict: Some(Verdict::Pass),
            craft: None,
        };
        let unmerged = Card {
            merge_wait: Some(plumage_kernel::MergeWait {
                why: Line::parse("it changes guarded files: Cargo.toml").unwrap(),
                pull_request: Line::parse("https://forge.test/pull/7").unwrap(),
                gate: None,
            }),
            ..card("a", 0, done.clone())
        };
        let view = BoardView::arrange(
            now,
            vec![unmerged.clone(), card("b", 0, done), asked("c", 2 * HOUR)],
        );

        assert_eq!(view.card_count(), 2);
        assert_eq!(view.waiting.cards[0], unmerged);
        assert_eq!(unmerged.hands(), "waiting");
        assert_eq!(
            unmerged.subtitle(),
            "Needs a person to merge it: it changes guarded files: Cargo.toml \
             (https://forge.test/pull/7)"
        );
        assert_eq!(
            unmerged.when(now),
            "waits for a person to merge it, done 4 d ago"
        );
        assert_eq!(view.waiting.cards[1].name.as_str(), "c");
    }

    #[test]
    fn work_held_at_a_gate_names_the_gate_and_so_does_a_design_that_holds_it() {
        let done = CardState::Done {
            plume: tawny(),
            at: UnixMillis::new(HOUR),
            verdict: Some(Verdict::Pass),
            craft: None,
        };
        let held = Card {
            merge_wait: Some(plumage_kernel::MergeWait {
                why: Line::parse("it changes guarded files: Cargo.toml").unwrap(),
                pull_request: Line::parse("https://forge.test/pull/7").unwrap(),
                gate: Some(plumage_kernel::GateKind::YourApproval),
            }),
            ..card("a", 0, done)
        };
        assert_eq!(
            held.subtitle(),
            "Needs a person to merge it at the gate Your approval: it changes guarded files: \
             Cargo.toml (https://forge.test/pull/7)"
        );
        let design = super::AwaitedDesign {
            wait: plumage_kernel::DesignWait {
                project: "shop".parse().unwrap(),
                name: "checkout".parse().unwrap(),
            },
            signed_off: false,
        };
        assert_eq!(
            design.reason().as_deref(),
            Some("Waits for a person to sign off the design checkout at the gate Design sign-off")
        );
    }

    #[test]
    fn an_item_to_explain_is_anyones_and_says_so() {
        let now = UnixMillis::new(HOUR);
        let waiting = asked("a", 0);
        let unclear = Card {
            to_explain: waiting.question().cloned().map(Box::new),
            state: CardState::Open,
            ..waiting
        };
        let view = BoardView::arrange(now, vec![unclear.clone()]);
        assert_eq!(view.waiting.cards, []);
        assert_eq!(view.columns[1].cards, std::slice::from_ref(&unclear));
        assert_eq!(unclear.subtitle(), "To explain first: Hello or hi?");
    }

    #[test]
    fn describes_each_card() {
        let now = UnixMillis::new(HOUR);
        let mut verification = card(
            "verify-x",
            0,
            CardState::Claimed {
                craft: None,
                plume: tawny(),
                renewed_at: UnixMillis::new(HOUR - 20_000),
                paused: None,
                failed_tries: 0,
            },
        );
        verification.kind = ItemKind::Verification;
        verification.verifies = Some(ItemName::parse("x").unwrap());

        assert_eq!(verification.subtitle(), "Checks x");
        assert_eq!(verification.when(now), "renewed 20 s ago");
        assert_eq!(verification.holder(), Some(&tawny()));
        assert_eq!(
            card("x", 0, CardState::Open).subtitle(),
            "Rotate plume tokens daily"
        );
        assert_eq!(card("x", 0, CardState::Open).when(now), "added 1 h ago");
        assert_eq!(
            card(
                "x",
                0,
                CardState::Done {
                    craft: None,
                    plume: tawny(),
                    at: UnixMillis::new(0),
                    verdict: None,
                }
            )
            .when(now),
            "done, time not known"
        );
        assert_eq!(ColumnKind::InProgress.heading(), "In progress");
    }

    #[test]
    fn says_how_a_verification_went_and_what_waits_for_a_person() {
        let now = UnixMillis::new(HOUR);
        for (verdict, when) in [
            (Verdict::Pass, "passed, time not known"),
            (Verdict::Fail, "failed, time not known"),
        ] {
            let state = CardState::Done {
                craft: None,
                plume: tawny(),
                at: UnixMillis::new(0),
                verdict: Some(verdict),
            };
            assert_eq!(card("verify-x", 0, state).when(now), when);
        }
        let mut waiting = card("x-rework-4", 0, CardState::Open);
        waiting.needs_person = true;
        assert_eq!(waiting.when(now), "waits for a person to allow it");
    }

    #[test]
    fn an_open_card_held_back_says_which_work_it_waits_for() {
        let now = UnixMillis::new(HOUR);
        let behind_of = |behind: &[&str]| crate::HeldBack {
            plume: tawny(),
            until: UnixMillis::new(2 * HOUR),
            behind: behind
                .iter()
                .map(|raw| ItemName::parse(raw).unwrap())
                .collect(),
        };
        let mut card_held = card("x", 0, CardState::Open);
        card_held.held_back = vec![behind_of(&["other"]), behind_of(&["other", "third"])];
        assert_eq!(card_held.when(now), "waits for other, third to end");
        card_held.held_back = vec![behind_of(&[])];
        assert_eq!(card_held.when(now), "waits for work in progress to end");
    }

    #[test]
    fn work_in_progress_says_when_it_was_first_picked_up_and_done_work_how_long_it_took() {
        let now = UnixMillis::new(2 * HOUR);
        let mut working = card(
            "x",
            0,
            CardState::Claimed {
                craft: None,
                plume: tawny(),
                renewed_at: UnixMillis::new(2 * HOUR - 1_000),
                paused: None,
                failed_tries: 0,
            },
        );
        working.picked_up_at = Some(UnixMillis::new(2 * HOUR - 20 * 60_000));
        assert_eq!(working.when(now), "started 20 min ago");

        let mut finished = card(
            "x",
            0,
            CardState::Done {
                craft: None,
                plume: tawny(),
                at: UnixMillis::new(HOUR + 12 * 60_000),
                verdict: Some(Verdict::Pass),
            },
        );
        finished.picked_up_at = Some(UnixMillis::new(0));
        assert_eq!(finished.when(now), "passed, took 1 h 12 min");
    }

    fn merged_work() -> Card {
        let done = CardState::Done {
            plume: tawny(),
            at: UnixMillis::new(0),
            verdict: None,
            craft: None,
        };
        Card {
            after_merge: Some(AfterMerge {
                reason: Line::parse("the install trial runs on main").unwrap(),
                verified: false,
            }),
            ..card("pack", 0, done)
        }
    }

    #[test]
    fn work_merged_before_its_verification_shows_as_merged_and_verifying() {
        let merged = merged_work();
        assert_eq!(
            merged.subtitle(),
            "Merged, verifying: the install trial runs on main"
        );
        assert_eq!(merged.when(UnixMillis::new(HOUR)), "merged, time not known");
    }

    #[test]
    fn merged_work_is_verifying_until_a_verification_of_it_passes() {
        let now = UnixMillis::new(HOUR);
        let verification = |verdict| Card {
            kind: ItemKind::Verification,
            verifies: Some(ItemName::parse("pack").unwrap()),
            ..card(
                "verify-pack-1",
                0,
                CardState::Done {
                    plume: tawny(),
                    at: UnixMillis::new(0),
                    verdict,
                    craft: None,
                },
            )
        };
        let shown = |verdict| {
            let board = BoardView::arrange(now, vec![merged_work(), verification(verdict)]);
            let work = board.columns[2]
                .cards
                .iter()
                .find(|card| card.name.as_str() == "pack")
                .unwrap()
                .clone();
            work.merged_and_verifying().is_some()
        };
        assert!(shown(Some(Verdict::Fail)));
        assert!(shown(None));
        assert!(!shown(Some(Verdict::Pass)));
    }
}
