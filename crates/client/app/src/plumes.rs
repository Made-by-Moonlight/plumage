use std::collections::{BTreeMap, BTreeSet};
use std::num::NonZeroU32;

use plumage_client_domain::age_label;
use plumage_kernel::{ItemCost, PlumeName, PlumePresence, PlumeRole, UnixMillis};

use crate::{
    BoardActions, BoardApi, BoardView, DiskUse, Doing, ListPlumesError, PlumeStatus, RoostControl,
    RoostStatus,
};

/// How a plume's status dot is coloured in the Plumes screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlumeActivity {
    Working,
    Replying,
    Idle,
    Attention,
}

/// One row on the Plumes screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlumeRow {
    pub plume: PlumeName,
    pub activity: PlumeActivity,
    pub doing: String,
    pub running_on: Option<String>,
    /// What it works on, when it is at work on something.
    pub work: Option<String>,
    /// Whether it is in a session on this machine that a person can watch.
    pub at_work_here: bool,
    /// Whether it holds work that is paused on this machine, with the session it had still to
    /// be seen.
    pub paused_here: bool,
    /// Whether the plume is waiting for work, not stopped, paused or busy.
    pub awaiting_work: bool,
    /// What this plume spent since local midnight, or `None` when costs could not be loaded.
    pub today: Option<ItemCost>,
}

/// Everything the Plumes screen shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlumesView {
    pub paused_since: Option<UnixMillis>,
    pub plumes: Vec<PlumeRow>,
    /// Whether this machine's roost answered, so that its limit can be shown and changed.
    pub roost_here: bool,
    /// How many plumes of this machine may be at work at once; `None` if there is no limit.
    pub work_limit: Option<NonZeroU32>,
    /// What the workspaces take and when they were cleaned last; `None` until the roost cleaned.
    pub disk: Option<DiskUse>,
    pub now: UnixMillis,
}

impl PlumesView {
    /// Combines this machine's roost, plumes the board server has seen, and what each plume spent
    /// since local midnight. Every plume with a cost today is listed even if it is not running
    /// right now.
    pub fn build(
        roost: Option<&RoostStatus>,
        presence: &[PlumePresence],
        costs: Option<&BTreeMap<PlumeName, ItemCost>>,
        now: UnixMillis,
    ) -> Self {
        let mut rows: BTreeMap<PlumeName, PlumeRow> = BTreeMap::new();
        if let Some(roost) = roost {
            for status in &roost.plumes {
                rows.insert(status.plume.clone(), from_roost(status, costs, now));
            }
        }
        let designers: BTreeSet<&PlumeName> = presence
            .iter()
            .filter(|seen| seen.role == PlumeRole::Designer)
            .map(|seen| &seen.plume)
            .chain(roost.and_then(|status| status.designer.as_ref().map(|one| &one.plume)))
            .collect();
        for seen in presence
            .iter()
            .filter(|seen| !designers.contains(&seen.plume))
        {
            rows.entry(seen.plume.clone())
                .or_insert_with(|| from_presence(seen, costs, now));
        }
        if let Some(by_plume) = costs {
            for (plume, cost) in by_plume
                .iter()
                .filter(|(plume, _)| !designers.contains(plume))
            {
                rows.entry(plume.clone()).or_insert_with(|| PlumeRow {
                    plume: plume.clone(),
                    activity: PlumeActivity::Idle,
                    doing: "not running".to_owned(),
                    running_on: None,
                    work: None,
                    at_work_here: false,
                    paused_here: false,
                    awaiting_work: false,
                    today: Some(*cost),
                });
            }
        }
        Self {
            paused_since: roost.and_then(|status| status.paused),
            plumes: rows.into_values().collect(),
            roost_here: roost.is_some(),
            work_limit: roost.and_then(|status| status.work_limit),
            disk: roost.and_then(|status| status.disk.clone()),
            now,
        }
    }
}

impl PlumesView {
    /// When every plume on this machine is idle and features wait for a person's answer, says so
    /// on each idle plume, naming those features.
    pub fn say_what_idle_plumes_wait_for(&mut self, board: &BoardView) {
        let local: Vec<&mut PlumeRow> = self
            .plumes
            .iter_mut()
            .filter(|row| row.running_on.is_some())
            .collect();
        if local.is_empty() || local.iter().any(|row| !row.awaiting_work) {
            return;
        }
        let titles: Vec<&str> = board
            .waiting
            .cards
            .iter()
            .map(|card| card.title.as_str())
            .collect();
        if titles.is_empty() {
            return;
        }
        let words = format!(
            "idle until you answer the questions on: {}",
            titles.join(", ")
        );
        for row in local {
            row.doing.clone_from(&words);
        }
    }
}

/// Loads the Plumes screen from this machine's roost (when available) and the board server.
pub struct PlumesActions<'a, A, R> {
    pub board: &'a A,
    pub roost: Option<&'a R>,
}

impl<A: BoardApi, R: RoostControl> PlumesActions<'_, A, R> {
    /// Reads the plumes and what each spent since `since` (local midnight on the person's machine).
    pub async fn load(
        &self,
        since: UnixMillis,
        now: UnixMillis,
    ) -> Result<PlumesView, ListPlumesError> {
        let mut roost = None;
        if let Some(local) = self.roost
            && let Ok(status) = local.status().await
        {
            roost = Some(status);
        }
        let actions = BoardActions { api: self.board };
        let presence = actions.plumes().await?;
        let costs = actions.plume_costs(since).await?;
        let mut view = PlumesView::build(roost.as_ref(), &presence, Some(&costs), now);
        if let Ok(board) = actions.load().await {
            view.say_what_idle_plumes_wait_for(&board);
        }
        Ok(view)
    }
}

fn from_roost(
    status: &PlumeStatus,
    costs: Option<&BTreeMap<PlumeName, ItemCost>>,
    now: UnixMillis,
) -> PlumeRow {
    PlumeRow {
        plume: status.plume.clone(),
        activity: activity_of(&status.doing),
        doing: with_waiting_work(status, now),
        running_on: Some(status.harness.clone()),
        work: status.doing.work_name(),
        at_work_here: status.doing.is_at_work(),
        paused_here: matches!(status.doing, Doing::Paused { item: Some(_), .. }),
        awaiting_work: status.doing == Doing::Idle && status.waiting.is_empty(),
        today: costs.map(|by_plume| by_plume.get(&status.plume).copied().unwrap_or_default()),
    }
}

fn with_waiting_work(status: &PlumeStatus, now: UnixMillis) -> String {
    let waiting = status.waiting.iter().map(|one| one.words.clone());
    let all: Vec<String> = std::iter::once(status.doing.short_words(now))
        .chain(waiting)
        .collect();
    all.join("; ")
}

fn from_presence(
    seen: &PlumePresence,
    costs: Option<&BTreeMap<PlumeName, ItemCost>>,
    now: UnixMillis,
) -> PlumeRow {
    PlumeRow {
        plume: seen.plume.clone(),
        activity: PlumeActivity::Idle,
        doing: format!(
            "{}, seen {} ago",
            seen.role.as_str(),
            age_label(now, seen.asked_at)
        ),
        running_on: None,
        work: None,
        at_work_here: false,
        paused_here: false,
        awaiting_work: false,
        today: costs.map(|by_plume| by_plume.get(&seen.plume).copied().unwrap_or_default()),
    }
}

fn activity_of(doing: &Doing) -> PlumeActivity {
    match doing {
        Doing::ClearingUp
        | Doing::Starting { .. }
        | Doing::Working { .. }
        | Doing::AwaitingCheck { .. }
        | Doing::Checking { .. }
        | Doing::Merging { .. } => PlumeActivity::Working,
        Doing::Answering { .. } => PlumeActivity::Replying,
        Doing::Paused { .. }
        | Doing::Held { .. }
        | Doing::Faulty { .. }
        | Doing::Removing { waiting: Some(_) } => PlumeActivity::Attention,
        Doing::LookingForWork
        | Doing::Idle
        | Doing::WaitingForUpdate
        | Doing::WaitingForPlace { .. }
        | Doing::Removing { waiting: None }
        | Doing::Stopped => PlumeActivity::Idle,
    }
}
