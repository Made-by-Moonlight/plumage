use std::collections::BTreeMap;

use plumage_client_domain::age_label;
use plumage_kernel::{ItemCost, PlumeName, PlumePresence, UnixMillis};

use crate::{
    BoardActions, BoardApi, Doing, ListPlumesError, PlumeStatus, RoostControl, RoostStatus,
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
    /// What this plume spent since local midnight, or `None` when costs could not be loaded.
    pub today: Option<ItemCost>,
}

/// Everything the Plumes screen shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlumesView {
    pub paused_since: Option<UnixMillis>,
    pub plumes: Vec<PlumeRow>,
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
        for seen in presence {
            rows.entry(seen.plume.clone())
                .or_insert_with(|| from_presence(seen, costs, now));
        }
        if let Some(by_plume) = costs {
            for (plume, cost) in by_plume {
                rows.entry(plume.clone()).or_insert_with(|| PlumeRow {
                    plume: plume.clone(),
                    activity: PlumeActivity::Idle,
                    doing: "not running".to_owned(),
                    running_on: None,
                    today: Some(*cost),
                });
            }
        }
        Self {
            paused_since: roost.and_then(|status| status.paused),
            plumes: rows.into_values().collect(),
            now,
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
        Ok(PlumesView::build(
            roost.as_ref(),
            &presence,
            Some(&costs),
            now,
        ))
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
        doing: status.doing.short_words(now),
        running_on: Some(status.harness.clone()),
        today: costs.map(|by_plume| by_plume.get(&status.plume).copied().unwrap_or_default()),
    }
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
        today: costs.map(|by_plume| by_plume.get(&seen.plume).copied().unwrap_or_default()),
    }
}

fn activity_of(doing: &Doing) -> PlumeActivity {
    match doing {
        Doing::ClearingUp
        | Doing::Starting { .. }
        | Doing::Working { .. }
        | Doing::AwaitingCheck { .. }
        | Doing::Checking { .. } => PlumeActivity::Working,
        Doing::Replying { .. } => PlumeActivity::Replying,
        Doing::Paused { .. }
        | Doing::Held { .. }
        | Doing::Faulty { .. }
        | Doing::Removing { waiting: Some(_) } => PlumeActivity::Attention,
        Doing::LookingForWork
        | Doing::Idle
        | Doing::Removing { waiting: None }
        | Doing::Stopped => PlumeActivity::Idle,
    }
}
