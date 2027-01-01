use crate::{CheckCommand, Line, Micros, PlumeName, UnixMillis};

/// Something a piece of work must pass before it reaches the default branch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum GateKind {
    /// No conflicts with the default branch as it is now.
    FitsOnMain,
    /// The checks passed on that exact commit.
    ChecksAreGreen,
    /// A fresh session checked the work against its spec.
    MatchesItsSpec,
    /// The person signed off the design; only for work that adds or changes a screen.
    DesignSignOff,
    /// The person approves: all work, or only work that touches what the repo guards or deletes or
    /// converts stored data, as set.
    YourApproval,
    /// A command the project gives succeeds on the exact commit.
    RunCommand,
    /// It cost less than the set amount, or the person approves.
    CostLimit,
}

impl GateKind {
    /// The kinds a new project starts with, in order.
    pub const ALL: [Self; 5] = [
        Self::FitsOnMain,
        Self::ChecksAreGreen,
        Self::MatchesItsSpec,
        Self::DesignSignOff,
        Self::YourApproval,
    ];

    /// The kinds a project can add, which take a setting.
    pub const ADDED: [Self; 2] = [Self::RunCommand, Self::CostLimit];

    /// The name a person reads.
    pub fn title(self) -> &'static str {
        match self {
            Self::FitsOnMain => "Fits onto main",
            Self::ChecksAreGreen => "Checks are green",
            Self::MatchesItsSpec => "Matches its spec",
            Self::DesignSignOff => "Design sign-off",
            Self::YourApproval => "Your approval",
            Self::RunCommand => "Run a command",
            Self::CostLimit => "Cost limit",
        }
    }

    /// The short word a command takes and a store keeps.
    pub fn slug(self) -> &'static str {
        match self {
            Self::FitsOnMain => "fits-on-main",
            Self::ChecksAreGreen => "checks-are-green",
            Self::MatchesItsSpec => "matches-its-spec",
            Self::DesignSignOff => "design-sign-off",
            Self::YourApproval => "your-approval",
            Self::RunCommand => "run-command",
            Self::CostLimit => "cost-limit",
        }
    }

    /// Whether it needs a setting: the command to run, or the most it may cost.
    pub fn takes_setting(self) -> bool {
        Self::ADDED.contains(&self)
    }

    /// Whether it can be given a setting, though it has one without: which work needs approval.
    pub fn may_be_set(self) -> bool {
        self == Self::YourApproval
    }

    /// The kind with this slug.
    pub fn from_slug(slug: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .chain(Self::ADDED)
            .find(|kind| kind.slug() == slug)
    }

    /// Whether every project has it where it is: it cannot be removed or moved.
    pub fn fixed(self) -> bool {
        matches!(
            self,
            Self::FitsOnMain | Self::ChecksAreGreen | Self::MatchesItsSpec
        )
    }

    /// Whether a person decides it.
    pub fn waits_for_a_person(self) -> bool {
        matches!(
            self,
            Self::DesignSignOff | Self::YourApproval | Self::CostLimit
        )
    }
}

/// Why a change to a project's gates cannot be made.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum GateError {
    #[error("{} stays where it is: every project has the first three gates in order", .0.title())]
    Fixed(GateKind),
    #[error("the project has {} already", .0.title())]
    AlreadyThere(GateKind),
    #[error("the project does not have {}", .0.title())]
    NotThere(GateKind),
    #[error("there is no place {place}: the gates after the first three are places 4 to {last}")]
    NoSuchPlace { place: usize, last: usize },
    #[error("that is not the name of a merge gate")]
    UnknownGate,
    #[error("{} takes no setting", .0.title())]
    NoSetting(GateKind),
    #[error("{} needs {}", .0.title(), setting_needed(*.0))]
    BadSetting(GateKind),
}

fn setting_needed(kind: GateKind) -> &'static str {
    match kind {
        GateKind::RunCommand => "a command, such as run-command:just test",
        GateKind::CostLimit => "an amount in dollars, such as cost-limit:5.00",
        GateKind::YourApproval => {
            "everything or protected-files, as in your-approval:everything, or no setting for protected-files"
        }
        GateKind::FitsOnMain
        | GateKind::ChecksAreGreen
        | GateKind::MatchesItsSpec
        | GateKind::DesignSignOff => "no setting",
    }
}

/// Which work a project's Your approval gate holds for a person.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub enum Approval {
    /// Only work that changes what its repo protects or deletes or converts stored data. A repo
    /// that lists nothing it protects holds nothing.
    #[default]
    ProtectedFiles,
    /// Every piece of the project's work.
    Everything,
}

impl Approval {
    pub const ALL: [Self; 2] = [Self::ProtectedFiles, Self::Everything];

    /// The word a command takes after the colon and a store keeps.
    pub fn slug(self) -> &'static str {
        match self {
            Self::ProtectedFiles => "protected-files",
            Self::Everything => "everything",
        }
    }

    /// What a person reads.
    pub fn title(self) -> &'static str {
        match self {
            Self::ProtectedFiles => "protected files",
            Self::Everything => "everything",
        }
    }

    /// What the gate holds, in a sentence.
    pub fn holds(self) -> &'static str {
        match self {
            Self::ProtectedFiles => {
                "Holds work that changes protected files or deletes or converts stored data; \
                 where a repo lists no protected files, nothing is held"
            }
            Self::Everything => {
                "Holds every piece of work until a person approves its pull request"
            }
        }
    }

    /// The setting with this slug.
    pub fn from_slug(slug: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kept| kept.slug() == slug)
    }

    /// The setting a gate that is not this one would have.
    #[must_use]
    pub fn other(self) -> Self {
        match self {
            Self::ProtectedFiles => Self::Everything,
            Self::Everything => Self::ProtectedFiles,
        }
    }
}

/// One gate of a project, with the setting it was given.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Gate {
    FitsOnMain,
    ChecksAreGreen,
    MatchesItsSpec,
    DesignSignOff,
    /// Passed when a person approved the work, if the setting holds it.
    YourApproval(Approval),
    /// Passed when this command, run on the exact commit, succeeds.
    RunCommand(CheckCommand),
    /// Passed when the work cost no more than this, or the person approves.
    CostLimit(Micros),
}

impl Gate {
    pub fn kind(&self) -> GateKind {
        match self {
            Self::FitsOnMain => GateKind::FitsOnMain,
            Self::ChecksAreGreen => GateKind::ChecksAreGreen,
            Self::MatchesItsSpec => GateKind::MatchesItsSpec,
            Self::DesignSignOff => GateKind::DesignSignOff,
            Self::YourApproval(_) => GateKind::YourApproval,
            Self::RunCommand(_) => GateKind::RunCommand,
            Self::CostLimit(_) => GateKind::CostLimit,
        }
    }

    /// The gate of a kind that takes no setting.
    pub fn of(kind: GateKind) -> Result<Self, GateError> {
        match kind {
            GateKind::FitsOnMain => Ok(Self::FitsOnMain),
            GateKind::ChecksAreGreen => Ok(Self::ChecksAreGreen),
            GateKind::MatchesItsSpec => Ok(Self::MatchesItsSpec),
            GateKind::DesignSignOff => Ok(Self::DesignSignOff),
            GateKind::YourApproval => Ok(Self::YourApproval(Approval::ProtectedFiles)),
            GateKind::RunCommand | GateKind::CostLimit => Err(GateError::BadSetting(kind)),
        }
    }

    /// The gate as a command takes it and a store keeps it: the slug, and for a gate with a
    /// setting a colon and the setting, as in `run-command:just test` or `cost-limit:5.00`.
    pub fn text(&self) -> String {
        match self {
            Self::RunCommand(command) => format!("{}:{command}", self.kind().slug()),
            Self::CostLimit(limit) => format!("{}:{}", self.kind().slug(), dollars(*limit)),
            Self::YourApproval(Approval::Everything) => {
                format!("{}:{}", self.kind().slug(), Approval::Everything.slug())
            }
            Self::FitsOnMain
            | Self::ChecksAreGreen
            | Self::MatchesItsSpec
            | Self::DesignSignOff
            | Self::YourApproval(Approval::ProtectedFiles) => self.kind().slug().to_owned(),
        }
    }

    /// The gate from its text.
    pub fn parse(text: &str) -> Result<Self, GateError> {
        let (slug, setting) = match text.split_once(':') {
            Some((slug, setting)) => (slug, Some(setting)),
            None => (text, None),
        };
        let kind = GateKind::from_slug(slug.trim()).ok_or(GateError::UnknownGate)?;
        match (kind, setting) {
            (GateKind::RunCommand, Some(command)) => CheckCommand::parse(command)
                .map(Self::RunCommand)
                .map_err(|_unusable| GateError::BadSetting(kind)),
            (GateKind::CostLimit, Some(amount)) => parse_dollars(amount.trim())
                .map(|limit| Self::CostLimit(Micros(limit)))
                .ok_or(GateError::BadSetting(kind)),
            (GateKind::RunCommand | GateKind::CostLimit, None) => Err(GateError::BadSetting(kind)),
            (GateKind::YourApproval, Some(approval)) => Approval::from_slug(approval.trim())
                .map(Self::YourApproval)
                .ok_or(GateError::BadSetting(kind)),
            (_, Some(_)) => Err(GateError::NoSetting(kind)),
            (_, None) => Self::of(kind),
        }
    }

    /// What a person reads: the name, and the setting if it has one.
    pub fn label(&self) -> String {
        match self {
            Self::RunCommand(command) => format!("{} ({command})", self.kind().title()),
            Self::CostLimit(limit) => format!("{} (${})", self.kind().title(), dollars(*limit)),
            Self::YourApproval(approval) => {
                format!("{} ({})", self.kind().title(), approval.title())
            }
            Self::FitsOnMain
            | Self::ChecksAreGreen
            | Self::MatchesItsSpec
            | Self::DesignSignOff => self.kind().title().to_owned(),
        }
    }
}

const MICROS_A_DOLLAR: u64 = 1_000_000;

fn dollars(amount: Micros) -> String {
    let whole = amount.0 / MICROS_A_DOLLAR;
    let part = amount.0 % MICROS_A_DOLLAR;
    let cents = format!("{part:06}");
    let kept = cents.trim_end_matches('0');
    format!("{whole}.{kept:0<2}")
}

fn parse_dollars(text: &str) -> Option<u64> {
    let text = text.strip_prefix('$').unwrap_or(text);
    let (whole, part) = text.split_once('.').unwrap_or((text, ""));
    let digits = |text: &str| text.chars().all(|c| c.is_ascii_digit());
    if whole.is_empty() || !digits(whole) || !digits(part) || part.len() > 6 {
        return None;
    }
    let Ok(whole) = whole.parse::<u64>() else {
        return None;
    };
    let Ok(part) = format!("{part:0<6}").parse::<u64>() else {
        return None;
    };
    whole.checked_mul(MICROS_A_DOLLAR)?.checked_add(part)
}

/// A change a person makes to the gates of a project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GateChange {
    /// Puts a gate at a place, counted from 1, or last without one.
    Add {
        gate: Gate,
        place: Option<usize>,
    },
    Remove(GateKind),
    /// Moves a gate to a place, counted from 1.
    Move {
        gate: GateKind,
        place: usize,
    },
    /// Gives a gate the project has a new setting, where it is.
    Set(Gate),
}

impl GateChange {
    /// What the change did, in words, as it is kept.
    pub fn describe(&self) -> String {
        match self {
            Self::Add {
                gate,
                place: Some(place),
            } => format!("added {} at place {place}", gate.label()),
            Self::Add { gate, place: None } => format!("added {} last", gate.label()),
            Self::Remove(gate) => format!("removed {}", gate.title()),
            Self::Move { gate, place } => format!("moved {} to place {place}", gate.title()),
            Self::Set(gate) => format!("set {}", gate.label()),
        }
    }
}

/// A project's ordered gates. The first three are always fits onto main, checks are green and
/// matches its spec; the others are the person's to add, remove and reorder, each at most once.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MergeGates {
    gates: Vec<Gate>,
}

impl MergeGates {
    const FIXED: usize = 3;

    /// What a new project starts with: all five, in order.
    pub fn standard() -> Self {
        Self {
            gates: vec![
                Gate::FitsOnMain,
                Gate::ChecksAreGreen,
                Gate::MatchesItsSpec,
                Gate::DesignSignOff,
                Gate::YourApproval(Approval::ProtectedFiles),
            ],
        }
    }

    /// These gates with Your approval holding everything, put last if they had none.
    #[must_use]
    pub fn holding_everything(&self) -> Self {
        let mut gates = self.gates.clone();
        let approval = Gate::YourApproval(Approval::Everything);
        match gates
            .iter_mut()
            .find(|kept| kept.kind() == GateKind::YourApproval)
        {
            Some(kept) => *kept = approval,
            None => gates.push(approval),
        }
        Self { gates }
    }

    /// The gates as kept, if they begin with the fixed three and none repeats.
    pub fn parse(gates: Vec<Gate>) -> Result<Self, GateError> {
        let fixed: Vec<GateKind> = GateKind::ALL
            .into_iter()
            .filter(|kind| kind.fixed())
            .collect();
        for (place, kind) in fixed.iter().enumerate() {
            if gates.get(place).map(Gate::kind) != Some(*kind) {
                return Err(GateError::Fixed(*kind));
            }
        }
        let mut seen = Vec::new();
        for gate in &gates {
            if seen.contains(&gate.kind()) {
                return Err(GateError::AlreadyThere(gate.kind()));
            }
            seen.push(gate.kind());
        }
        Ok(Self { gates })
    }

    /// The kinds of the gates, in order.
    pub fn in_order(&self) -> Vec<GateKind> {
        self.gates.iter().map(Gate::kind).collect()
    }

    /// The gates with their settings, in order.
    pub fn gates(&self) -> &[Gate] {
        &self.gates
    }

    pub fn has(&self, gate: GateKind) -> bool {
        self.gates.iter().any(|kept| kept.kind() == gate)
    }

    fn position(&self, kind: GateKind) -> Option<usize> {
        self.gates.iter().position(|kept| kept.kind() == kind)
    }

    /// These gates once the change is made.
    pub fn changed(&self, change: GateChange) -> Result<Self, GateError> {
        let mut gates = self.gates.clone();
        match change {
            GateChange::Add { gate, place } => {
                if self.has(gate.kind()) {
                    return Err(GateError::AlreadyThere(gate.kind()));
                }
                let at =
                    place.map_or(Ok(gates.len()), |place| Self::index(place, gates.len() + 1))?;
                gates.insert(at, gate);
            }
            GateChange::Remove(gate) => {
                if gate.fixed() {
                    return Err(GateError::Fixed(gate));
                }
                let at = self.position(gate).ok_or(GateError::NotThere(gate))?;
                gates.remove(at);
            }
            GateChange::Move { gate, place } => {
                if gate.fixed() {
                    return Err(GateError::Fixed(gate));
                }
                let from = self.position(gate).ok_or(GateError::NotThere(gate))?;
                let to = Self::index(place, gates.len())?;
                let moved = gates.remove(from);
                gates.insert(to, moved);
            }
            GateChange::Set(gate) => {
                let slot = gates
                    .iter_mut()
                    .find(|kept| kept.kind() == gate.kind())
                    .ok_or(GateError::NotThere(gate.kind()))?;
                if *slot == gate {
                    return Err(GateError::AlreadyThere(gate.kind()));
                }
                *slot = gate;
            }
        }
        Ok(Self { gates })
    }

    fn index(place: usize, places: usize) -> Result<usize, GateError> {
        if place <= Self::FIXED || place > places {
            return Err(GateError::NoSuchPlace {
                place,
                last: places,
            });
        }
        Ok(place - 1)
    }
}

impl Default for MergeGates {
    fn default() -> Self {
        Self::standard()
    }
}

/// A change to a project's gates, kept with who made it and when.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GateRecord {
    pub by: PlumeName,
    pub at: UnixMillis,
    pub what: Line,
}

impl GateRecord {
    /// The record of `change` made by `by` at `at`.
    pub fn of(change: &GateChange, by: PlumeName, at: UnixMillis) -> Self {
        Self {
            by,
            at,
            what: Line::parse(&change.describe()).unwrap_or_else(|_unusable| Line::unknown()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Approval, Gate, GateChange, GateError, GateKind, MergeGates};
    use crate::{CheckCommand, Micros};

    fn kinds(gates: &MergeGates) -> Vec<GateKind> {
        gates.in_order()
    }

    fn command(text: &str) -> Gate {
        Gate::RunCommand(CheckCommand::parse(text).unwrap())
    }

    #[test]
    fn a_new_project_has_the_five_gates_in_order() {
        assert_eq!(kinds(&MergeGates::standard()), GateKind::ALL.to_vec());
    }

    #[test]
    fn the_first_three_gates_cannot_be_removed_or_moved() {
        let standard = MergeGates::standard();
        assert_eq!(
            standard.changed(GateChange::Remove(GateKind::FitsOnMain)),
            Err(GateError::Fixed(GateKind::FitsOnMain))
        );
        assert_eq!(
            standard.changed(GateChange::Move {
                gate: GateKind::MatchesItsSpec,
                place: 5
            }),
            Err(GateError::Fixed(GateKind::MatchesItsSpec))
        );
        assert_eq!(
            standard.changed(GateChange::Move {
                gate: GateKind::YourApproval,
                place: 1
            }),
            Err(GateError::NoSuchPlace { place: 1, last: 5 })
        );
    }

    #[test]
    fn the_others_are_removed_added_and_reordered() {
        let standard = MergeGates::standard();
        let without = standard
            .changed(GateChange::Remove(GateKind::DesignSignOff))
            .unwrap();
        assert!(!without.has(GateKind::DesignSignOff));
        assert_eq!(
            without.changed(GateChange::Remove(GateKind::DesignSignOff)),
            Err(GateError::NotThere(GateKind::DesignSignOff))
        );
        let back = without
            .changed(GateChange::Add {
                gate: Gate::DesignSignOff,
                place: None,
            })
            .unwrap();
        assert_eq!(back.in_order().last(), Some(&GateKind::DesignSignOff));
        assert_eq!(
            back.changed(GateChange::Add {
                gate: Gate::DesignSignOff,
                place: Some(4)
            }),
            Err(GateError::AlreadyThere(GateKind::DesignSignOff))
        );
        let swapped = standard
            .changed(GateChange::Move {
                gate: GateKind::YourApproval,
                place: 4,
            })
            .unwrap();
        assert_eq!(swapped.in_order()[3], GateKind::YourApproval);
    }

    #[test]
    fn gates_that_do_not_begin_with_the_fixed_three_or_repeat_are_refused() {
        assert_eq!(
            MergeGates::parse(vec![Gate::ChecksAreGreen]),
            Err(GateError::Fixed(GateKind::FitsOnMain))
        );
        let mut repeated = MergeGates::standard().gates().to_vec();
        repeated.push(Gate::YourApproval(Approval::Everything));
        assert_eq!(
            MergeGates::parse(repeated),
            Err(GateError::AlreadyThere(GateKind::YourApproval))
        );
        assert!(MergeGates::parse(MergeGates::standard().gates()[..3].to_vec()).is_ok());
    }

    #[test]
    fn a_kind_is_found_from_its_slug() {
        for kind in GateKind::ALL.into_iter().chain(GateKind::ADDED) {
            assert_eq!(GateKind::from_slug(kind.slug()), Some(kind));
        }
        assert_eq!(GateKind::from_slug("nothing"), None);
        assert!(GateKind::YourApproval.waits_for_a_person());
        assert!(GateKind::CostLimit.waits_for_a_person());
        assert!(!GateKind::ChecksAreGreen.waits_for_a_person());
        assert!(GateKind::RunCommand.takes_setting());
        assert!(!GateKind::YourApproval.takes_setting());
        assert!(GateKind::YourApproval.may_be_set());
        assert!(!GateKind::CostLimit.may_be_set());
    }

    #[test]
    fn a_change_is_described_in_words() {
        assert_eq!(
            GateChange::Remove(GateKind::DesignSignOff).describe(),
            "removed Design sign-off"
        );
        assert_eq!(
            GateChange::Add {
                gate: command("just test"),
                place: None
            }
            .describe(),
            "added Run a command (just test) last"
        );
        assert_eq!(
            GateChange::Set(Gate::CostLimit(Micros(2_500_000))).describe(),
            "set Cost limit ($2.50)"
        );
    }

    #[test]
    fn a_gate_with_a_setting_is_kept_as_text_and_read_back() {
        for gate in [
            command("just test --all"),
            Gate::CostLimit(Micros(5_000_000)),
            Gate::CostLimit(Micros(1)),
            Gate::YourApproval(Approval::ProtectedFiles),
            Gate::YourApproval(Approval::Everything),
        ] {
            assert_eq!(Gate::parse(&gate.text()), Ok(gate));
        }
        assert_eq!(command("a:b").text(), "run-command:a:b");
        assert_eq!(
            Gate::YourApproval(Approval::ProtectedFiles).text(),
            "your-approval"
        );
        assert_eq!(
            Gate::YourApproval(Approval::Everything).text(),
            "your-approval:everything"
        );
        assert_eq!(
            Gate::parse("your-approval:protected-files"),
            Ok(Gate::YourApproval(Approval::ProtectedFiles))
        );
        assert_eq!(Gate::parse("run-command:a:b"), Ok(command("a:b")));
        assert_eq!(
            Gate::parse("cost-limit:$5"),
            Ok(Gate::CostLimit(Micros(5_000_000)))
        );
    }

    #[test]
    fn a_gate_text_that_is_not_one_is_refused() {
        assert_eq!(Gate::parse("lunch"), Err(GateError::UnknownGate));
        assert_eq!(
            Gate::parse("run-command"),
            Err(GateError::BadSetting(GateKind::RunCommand))
        );
        assert_eq!(
            Gate::parse("run-command: "),
            Err(GateError::BadSetting(GateKind::RunCommand))
        );
        for amount in [
            "cost-limit:",
            "cost-limit:-1",
            "cost-limit:1.0000001",
            "cost-limit:x",
        ] {
            assert_eq!(
                Gate::parse(amount),
                Err(GateError::BadSetting(GateKind::CostLimit))
            );
        }
        assert_eq!(
            Gate::parse("your-approval:yes"),
            Err(GateError::BadSetting(GateKind::YourApproval))
        );
        assert_eq!(
            Gate::parse("checks-are-green:everything"),
            Err(GateError::NoSetting(GateKind::ChecksAreGreen))
        );
        assert_eq!(
            Gate::of(GateKind::CostLimit),
            Err(GateError::BadSetting(GateKind::CostLimit))
        );
        assert_eq!(
            Gate::of(GateKind::YourApproval),
            Ok(Gate::YourApproval(Approval::ProtectedFiles))
        );
    }

    #[test]
    fn a_setting_is_changed_where_the_gate_is() {
        let with = MergeGates::standard()
            .changed(GateChange::Add {
                gate: command("just test"),
                place: Some(4),
            })
            .unwrap();
        assert_eq!(with.in_order()[3], GateKind::RunCommand);
        let set = with
            .changed(GateChange::Set(command("just check")))
            .unwrap();
        assert_eq!(set.gates()[3], command("just check"));
        assert_eq!(set.in_order(), with.in_order());
        assert_eq!(
            set.changed(GateChange::Set(command("just check"))),
            Err(GateError::AlreadyThere(GateKind::RunCommand))
        );
        assert_eq!(
            MergeGates::standard().changed(GateChange::Set(Gate::CostLimit(Micros(1)))),
            Err(GateError::NotThere(GateKind::CostLimit))
        );
    }

    #[test]
    fn the_approval_setting_is_changed_where_the_gate_is_and_read_in_words() {
        let everything = Gate::YourApproval(Approval::Everything);
        let set = MergeGates::standard()
            .changed(GateChange::Set(everything.clone()))
            .unwrap();
        assert_eq!(set.gates()[4], everything);
        assert_eq!(
            set.changed(GateChange::Set(everything.clone())),
            Err(GateError::AlreadyThere(GateKind::YourApproval))
        );
        assert_eq!(everything.label(), "Your approval (everything)");
        assert_eq!(
            MergeGates::standard().gates()[4].label(),
            "Your approval (protected files)"
        );
        assert_eq!(Approval::default().other(), Approval::Everything);
        assert_eq!(Approval::Everything.other(), Approval::ProtectedFiles);
        assert!(
            Approval::ProtectedFiles
                .holds()
                .contains("where a repo lists no protected files, nothing is held")
        );
        assert!(Approval::Everything.holds().contains("every piece of work"));
    }

    #[test]
    fn one_piece_held_for_approval_holds_everything_even_where_its_project_has_no_such_gate() {
        let standard = MergeGates::standard();
        let held = standard.holding_everything();
        assert_eq!(held.gates()[4], Gate::YourApproval(Approval::Everything));
        assert_eq!(held.in_order(), standard.in_order());
        let removed = standard
            .changed(GateChange::Remove(GateKind::YourApproval))
            .unwrap();
        let held = removed.holding_everything();
        assert_eq!(
            held.gates().last(),
            Some(&Gate::YourApproval(Approval::Everything))
        );
        assert_eq!(held.gates().len(), removed.gates().len() + 1);
    }
}
