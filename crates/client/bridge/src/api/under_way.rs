use plumage_client_app::{
    AerieView, Attention, Feature, LoadUnderWayError, ProjectFeatures, UnderWay, UnderWayActions,
    age_label,
};
use plumage_kernel::{Approval, Gate, GateKind, MergeGates, StepKind, UnixMillis};

use super::{BoardClient, runtime};

pub enum UnderWayProblem {
    RuntimeUnavailable,
    ServerUnreachable,
    BoardUnavailable,
    ServerMisbehaved,
}

pub struct UnderWayFailure {
    pub problem: UnderWayProblem,
}

#[derive(Clone, Copy)]
pub enum StepKindDto {
    WorkedOut,
    Waiting,
    Built,
    Checked,
    Fixed,
    WaitingForPerson,
    Merged,
}

#[derive(Clone, Copy)]
pub enum AttentionDto {
    NeedsYou,
    Waiting,
    Moving,
}

pub struct StretchDto {
    pub kind: StepKindDto,
    pub from: u32,
    pub to: u32,
}

pub struct SignOffDto {
    pub project: String,
    pub name: String,
    pub version: u32,
}

pub struct GateDto {
    pub slug: String,
    pub title: String,
    pub detail: String,
    pub who: GateWho,
    pub can_move_earlier: bool,
    pub can_move_later: bool,
    pub can_remove: bool,
    pub switch: Option<GateSwitchDto>,
}

pub struct GateSwitchDto {
    pub gate: String,
    pub words: String,
}

#[derive(Clone, Copy)]
pub enum GateWho {
    Plumage,
    APlume,
    You,
}

pub struct GateAddDto {
    pub slug: String,
    pub title: String,
}

pub struct GateStopDto {
    pub place: u32,
    pub title: String,
    pub words: String,
    pub waits_for_you: bool,
}

pub struct FeatureDto {
    pub name: String,
    pub title: String,
    pub priority: bool,
    pub attention: AttentionDto,
    pub reason: Option<String>,
    pub waited: String,
    pub stretches: Vec<StretchDto>,
    pub spec_changes: Vec<u32>,
    pub sign_off: Option<SignOffDto>,
    pub gate: Option<GateStopDto>,
    pub pieces: u32,
    pub pieces_merged: u32,
    pub failed_tries: u32,
}

pub struct AerieRowDto {
    pub kind: String,
    pub title: String,
    pub when: String,
    pub woken_by: String,
    pub did: String,
    pub why: String,
}

pub struct AerieSwitchDto {
    pub kind: String,
    pub title: String,
    pub allowed: bool,
}

pub struct AerieDto {
    pub rows: Vec<AerieRowDto>,
    pub switches: Vec<AerieSwitchDto>,
}

pub struct ProjectFeaturesDto {
    pub id: Option<String>,
    pub title: Option<String>,
    pub features: Vec<FeatureDto>,
    pub gates: Vec<GateDto>,
    pub addable_gates: Vec<GateAddDto>,
    pub aerie: Option<AerieDto>,
    pub needing_you: u32,
    pub waiting: u32,
    pub activity: Vec<u32>,
    pub suspended_at: Option<i64>,
    pub planned: Option<u32>,
    pub last_finished: Option<i64>,
}

pub struct UnderWayDto {
    pub projects: Vec<ProjectFeaturesDto>,
    pub features: u32,
    pub needing_you: u32,
    pub working_now: u32,
}

fn failed(problem: UnderWayProblem) -> UnderWayFailure {
    UnderWayFailure { problem }
}

fn count(number: usize) -> u32 {
    u32::try_from(number).unwrap_or(u32::MAX)
}

pub(crate) fn kind_dto(kind: StepKind) -> StepKindDto {
    match kind {
        StepKind::WorkedOut => StepKindDto::WorkedOut,
        StepKind::Waiting => StepKindDto::Waiting,
        StepKind::Built => StepKindDto::Built,
        StepKind::Checked => StepKindDto::Checked,
        StepKind::Fixed => StepKindDto::Fixed,
        StepKind::WaitingForPerson => StepKindDto::WaitingForPerson,
        StepKind::Merged => StepKindDto::Merged,
    }
}

fn gate_detail(kind: GateKind) -> &'static str {
    match kind {
        GateKind::FitsOnMain => "No conflicts with what is there now",
        GateKind::ChecksAreGreen => "CI has passed on that exact commit",
        GateKind::MatchesItsSpec => {
            "Checked in a fresh session, and anything built differently was agreed"
        }
        GateKind::DesignSignOff => "Only if it adds or changes a screen",
        GateKind::YourApproval => Approval::ProtectedFiles.holds(),
        GateKind::RunCommand => "A command the project gives succeeds",
        GateKind::CostLimit => "It cost less than the set amount, or a person approves",
    }
}

fn gate_words(kind: GateKind) -> &'static str {
    match kind {
        GateKind::FitsOnMain => "fitting onto main",
        GateKind::ChecksAreGreen => "checks running",
        GateKind::MatchesItsSpec => "spec check",
        GateKind::DesignSignOff => "design sign-off",
        GateKind::YourApproval => "your approval",
        GateKind::RunCommand => "command running",
        GateKind::CostLimit => "cost check",
    }
}

fn gate_who(kind: GateKind) -> GateWho {
    match kind {
        GateKind::FitsOnMain
        | GateKind::ChecksAreGreen
        | GateKind::RunCommand
        | GateKind::CostLimit => GateWho::Plumage,
        GateKind::MatchesItsSpec => GateWho::APlume,
        GateKind::DesignSignOff | GateKind::YourApproval => GateWho::You,
    }
}

fn switch_dto(gate: &Gate) -> Option<GateSwitchDto> {
    let Gate::YourApproval(approval) = gate else {
        return None;
    };
    let other = approval.other();
    Some(GateSwitchDto {
        gate: Gate::YourApproval(other).text(),
        words: match other {
            Approval::Everything => "Hold everything".to_owned(),
            Approval::ProtectedFiles => "Hold only protected files".to_owned(),
        },
    })
}

fn gate_words_of(gate: &Gate) -> &'static str {
    match gate {
        Gate::YourApproval(approval) => approval.holds(),
        Gate::FitsOnMain
        | Gate::ChecksAreGreen
        | Gate::MatchesItsSpec
        | Gate::DesignSignOff
        | Gate::RunCommand(_)
        | Gate::CostLimit(_) => gate_detail(gate.kind()),
    }
}

fn gates_dto(gates: &MergeGates) -> Vec<GateDto> {
    let in_order = gates.in_order();
    gates
        .gates()
        .iter()
        .enumerate()
        .map(|(index, gate)| {
            let kind = gate.kind();
            GateDto {
                slug: kind.slug().to_owned(),
                title: gate.label(),
                detail: gate_words_of(gate).to_owned(),
                who: gate_who(kind),
                can_move_earlier: !kind.fixed()
                    && index > 0
                    && in_order
                        .get(index - 1)
                        .is_some_and(|before| !before.fixed()),
                can_move_later: !kind.fixed() && index + 1 < in_order.len(),
                can_remove: !kind.fixed(),
                switch: switch_dto(gate),
            }
        })
        .collect()
}

fn addable_dto(gates: &MergeGates) -> Vec<GateAddDto> {
    GateKind::ALL
        .into_iter()
        .filter(|kind| !gates.has(*kind))
        .map(|kind| GateAddDto {
            slug: kind.slug().to_owned(),
            title: kind.title().to_owned(),
        })
        .collect()
}

fn stop_dto(feature: &Feature, gates: Option<&MergeGates>) -> Option<GateStopDto> {
    let stop = feature.gate?;
    let gates = gates?;
    let place = gates
        .in_order()
        .iter()
        .position(|kind| *kind == stop.kind)?;
    Some(GateStopDto {
        place: count(place + 1),
        title: gates
            .gates()
            .get(place)
            .map_or_else(|| stop.kind.title().to_owned(), Gate::label),
        words: gate_words(stop.kind).to_owned(),
        waits_for_you: stop.waits_for_person,
    })
}

fn feature_dto(
    feature: &Feature,
    gates: Option<&MergeGates>,
    now: plumage_kernel::UnixMillis,
) -> FeatureDto {
    let (attention, reason) = match &feature.attention {
        Attention::NeedsYou(reason) => (AttentionDto::NeedsYou, Some(reason.clone())),
        Attention::Waiting => (AttentionDto::Waiting, None),
        Attention::Moving => (AttentionDto::Moving, None),
    };
    FeatureDto {
        name: feature.name.to_string(),
        title: feature.title.as_str().to_owned(),
        priority: feature.priority,
        attention,
        reason,
        waited: age_label(now, feature.since),
        stretches: feature
            .stretches
            .iter()
            .map(|stretch| StretchDto {
                kind: kind_dto(stretch.kind),
                from: stretch.from,
                to: stretch.to,
            })
            .collect(),
        spec_changes: feature.spec_changes.clone(),
        sign_off: feature.sign_off.as_ref().map(|sign_off| SignOffDto {
            project: sign_off.wait.project.to_string(),
            name: sign_off.wait.name.as_str().to_owned(),
            version: sign_off.version,
        }),
        gate: stop_dto(feature, gates),
        pieces: count(feature.pieces.total),
        pieces_merged: count(feature.pieces.merged),
        failed_tries: feature.failed_tries,
    }
}

fn aerie_dto(view: &AerieView) -> AerieDto {
    AerieDto {
        rows: view
            .rows
            .iter()
            .map(|row| AerieRowDto {
                kind: row.kind.slug().to_owned(),
                title: row.kind.title().to_owned(),
                when: row.when.clone(),
                woken_by: row.woken_by.clone(),
                did: row.did.clone(),
                why: row.why.clone(),
            })
            .collect(),
        switches: view
            .switches
            .iter()
            .map(|switch| AerieSwitchDto {
                kind: switch.kind.slug().to_owned(),
                title: switch.kind.title().to_owned(),
                allowed: switch.allowed,
            })
            .collect(),
    }
}

fn project_dto(project: &ProjectFeatures, now: plumage_kernel::UnixMillis) -> ProjectFeaturesDto {
    ProjectFeaturesDto {
        id: project.home.as_ref().map(|home| home.id.to_string()),
        title: project.home.as_ref().map(|home| home.title.clone()),
        features: project
            .features
            .iter()
            .map(|feature| feature_dto(feature, project.gates.as_ref(), now))
            .collect(),
        gates: project.gates.as_ref().map_or_else(Vec::new, gates_dto),
        addable_gates: project.gates.as_ref().map_or_else(Vec::new, addable_dto),
        aerie: project.aerie.as_ref().map(aerie_dto),
        needing_you: count(project.needing_you()),
        waiting: count(project.waiting()),
        activity: project.activity.iter().flatten().copied().collect(),
        suspended_at: project
            .home
            .as_ref()
            .and_then(|home| home.suspended_at)
            .map(UnixMillis::get),
        planned: project.planned.map(count),
        last_finished: project.last_finished.map(UnixMillis::get),
    }
}

pub(crate) fn under_way_dto(shown: &UnderWay) -> UnderWayDto {
    UnderWayDto {
        projects: shown
            .projects
            .iter()
            .map(|project| project_dto(project, shown.now))
            .collect(),
        features: count(shown.features()),
        needing_you: count(shown.needing_you()),
        working_now: count(shown.working_now),
    }
}

impl BoardClient {
    pub fn under_way(&self) -> Result<UnderWayDto, UnderWayFailure> {
        let runtime =
            runtime().map_err(|_unstartable| failed(UnderWayProblem::RuntimeUnavailable))?;
        let actions = UnderWayActions {
            board: &self.api,
            projects: &self.api,
        };
        let shown = runtime.block_on(actions.load()).map_err(|error| {
            failed(match error {
                LoadUnderWayError::ServerUnreachable(_) => UnderWayProblem::ServerUnreachable,
                LoadUnderWayError::BoardUnavailable => UnderWayProblem::BoardUnavailable,
                LoadUnderWayError::ServerMisbehaved(_) => UnderWayProblem::ServerMisbehaved,
            })
        })?;
        Ok(under_way_dto(&shown))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use plumage_kernel::{GateChange, UnixMillis};

    #[test]
    fn the_first_three_gates_cannot_be_moved_or_removed_and_the_others_can() {
        let shown = gates_dto(&MergeGates::standard());
        assert!(
            shown[..3]
                .iter()
                .all(|gate| !gate.can_remove && !gate.can_move_earlier && !gate.can_move_later)
        );
        assert!(!shown[3].can_move_earlier && shown[3].can_move_later && shown[3].can_remove);
        assert!(shown[4].can_move_earlier && !shown[4].can_move_later);
    }

    #[test]
    fn a_removed_gate_can_be_added_back() {
        let fewer = MergeGates::standard()
            .changed(GateChange::Remove(GateKind::YourApproval))
            .unwrap();
        let added = addable_dto(&fewer);
        assert_eq!(added.len(), 1);
        assert_eq!(added[0].slug, "your-approval");
        assert!(addable_dto(&MergeGates::standard()).is_empty());
    }

    #[test]
    fn an_empty_screen_has_nothing_under_way() {
        let shown = under_way_dto(&UnderWay {
            now: UnixMillis::new(0),
            projects: Vec::new(),
            working_now: 0,
        });
        assert_eq!(shown.features, 0);
        assert_eq!(shown.needing_you, 0);
    }

    #[test]
    fn a_suspended_project_says_since_when_and_counts_nothing_that_needs_you() {
        use plumage_client_app::{Attention, Feature, Home, Pieces, ProjectFeatures};
        let asking = Feature {
            name: "song".parse().unwrap(),
            title: plumage_kernel::Title::parse("Sing").unwrap(),
            priority: false,
            attention: Attention::NeedsYou("Waits for a person".to_owned()),
            since: UnixMillis::new(0),
            stretches: Vec::new(),
            spec_changes: Vec::new(),
            sign_off: None,
            gate: None,
            pieces: Pieces {
                total: 8,
                merged: 3,
            },
            failed_tries: 2,
        };
        let shown = project_dto(
            &ProjectFeatures {
                home: Some(Home {
                    id: "finch".parse().unwrap(),
                    title: "Finch".to_owned(),
                    suspended_at: Some(UnixMillis::new(42)),
                }),
                gates: None,
                aerie: None,
                features: vec![asking],
                activity: Vec::new(),
                planned: None,
                last_finished: None,
            },
            UnixMillis::new(100),
        );
        assert_eq!(shown.suspended_at, Some(42));
        assert_eq!(shown.features.len(), 1);
        assert_eq!(shown.needing_you, 0);
        assert_eq!(shown.features[0].pieces, 8);
        assert_eq!(shown.features[0].pieces_merged, 3);
        assert_eq!(shown.features[0].failed_tries, 2);
    }

    #[test]
    fn a_gate_is_named_in_the_words_a_row_uses() {
        assert_eq!(gate_words(GateKind::MatchesItsSpec), "spec check");
        assert_eq!(gate_words(GateKind::ChecksAreGreen), "checks running");
        assert_eq!(gate_words(GateKind::DesignSignOff), "design sign-off");
    }

    #[test]
    fn your_approval_says_what_it_holds_and_offers_the_other_setting() {
        let standard = gates_dto(&MergeGates::standard());
        assert_eq!(standard[4].title, "Your approval (protected files)");
        assert!(standard[4].detail.contains("nothing is held"));
        let switch = standard[4].switch.as_ref().unwrap();
        assert_eq!(switch.gate, "your-approval:everything");
        assert_eq!(switch.words, "Hold everything");
        assert!(standard[3].switch.is_none());
        let everything = MergeGates::standard()
            .changed(GateChange::Set(Gate::YourApproval(Approval::Everything)))
            .unwrap();
        let shown = gates_dto(&everything);
        assert_eq!(shown[4].title, "Your approval (everything)");
        assert_eq!(shown[4].slug, "your-approval");
        let switch = shown[4].switch.as_ref().unwrap();
        assert_eq!(switch.gate, "your-approval");
        assert_eq!(switch.words, "Hold only protected files");
    }
}
