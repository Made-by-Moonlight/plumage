use crate::{Line, PlumeName, UnixMillis};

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
    /// The person approves; only for work that touches what the repo guards.
    YourApproval,
}

impl GateKind {
    /// Every kind, in the order a new project starts with them.
    pub const ALL: [Self; 5] = [
        Self::FitsOnMain,
        Self::ChecksAreGreen,
        Self::MatchesItsSpec,
        Self::DesignSignOff,
        Self::YourApproval,
    ];

    /// The name a person reads.
    pub fn title(self) -> &'static str {
        match self {
            Self::FitsOnMain => "Fits onto main",
            Self::ChecksAreGreen => "Checks are green",
            Self::MatchesItsSpec => "Matches its spec",
            Self::DesignSignOff => "Design sign-off",
            Self::YourApproval => "Your approval",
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
        }
    }

    /// The kind with this slug.
    pub fn from_slug(slug: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.slug() == slug)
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
        matches!(self, Self::DesignSignOff | Self::YourApproval)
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
}

/// A change a person makes to the gates of a project.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GateChange {
    /// Puts a gate at a place, counted from 1, or last without one.
    Add {
        gate: GateKind,
        place: Option<usize>,
    },
    Remove(GateKind),
    /// Moves a gate to a place, counted from 1.
    Move {
        gate: GateKind,
        place: usize,
    },
}

impl GateChange {
    /// What the change did, in words, as it is kept.
    pub fn describe(self) -> String {
        match self {
            Self::Add {
                gate,
                place: Some(place),
            } => format!("added {} at place {place}", gate.title()),
            Self::Add { gate, place: None } => format!("added {} last", gate.title()),
            Self::Remove(gate) => format!("removed {}", gate.title()),
            Self::Move { gate, place } => format!("moved {} to place {place}", gate.title()),
        }
    }
}

/// A project's ordered gates. The first three are always fits onto main, checks are green and
/// matches its spec; the others are the person's to add, remove and reorder, each at most once.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MergeGates {
    gates: Vec<GateKind>,
}

impl MergeGates {
    const FIXED: usize = 3;

    /// What a new project starts with: all five, in order.
    pub fn standard() -> Self {
        Self {
            gates: GateKind::ALL.to_vec(),
        }
    }

    /// The gates as kept, if they begin with the fixed three and none repeats.
    pub fn parse(gates: Vec<GateKind>) -> Result<Self, GateError> {
        let fixed: Vec<GateKind> = GateKind::ALL
            .into_iter()
            .filter(|kind| kind.fixed())
            .collect();
        for (place, kind) in fixed.iter().enumerate() {
            if gates.get(place) != Some(kind) {
                return Err(GateError::Fixed(*kind));
            }
        }
        let mut seen = Vec::new();
        for kind in &gates {
            if seen.contains(kind) {
                return Err(GateError::AlreadyThere(*kind));
            }
            seen.push(*kind);
        }
        Ok(Self { gates })
    }

    pub fn in_order(&self) -> &[GateKind] {
        &self.gates
    }

    pub fn has(&self, gate: GateKind) -> bool {
        self.gates.contains(&gate)
    }

    /// These gates once the change is made.
    pub fn changed(&self, change: GateChange) -> Result<Self, GateError> {
        let mut gates = self.gates.clone();
        match change {
            GateChange::Add { gate, place } => {
                if gates.contains(&gate) {
                    return Err(GateError::AlreadyThere(gate));
                }
                let at =
                    place.map_or(Ok(gates.len()), |place| Self::index(place, gates.len() + 1))?;
                gates.insert(at, gate);
            }
            GateChange::Remove(gate) => {
                if gate.fixed() {
                    return Err(GateError::Fixed(gate));
                }
                let at = gates
                    .iter()
                    .position(|kept| *kept == gate)
                    .ok_or(GateError::NotThere(gate))?;
                gates.remove(at);
            }
            GateChange::Move { gate, place } => {
                if gate.fixed() {
                    return Err(GateError::Fixed(gate));
                }
                let from = gates
                    .iter()
                    .position(|kept| *kept == gate)
                    .ok_or(GateError::NotThere(gate))?;
                let to = Self::index(place, gates.len())?;
                gates.remove(from);
                gates.insert(to, gate);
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
    pub fn of(change: GateChange, by: PlumeName, at: UnixMillis) -> Self {
        Self {
            by,
            at,
            what: Line::parse(&change.describe()).unwrap_or_else(|_unusable| Line::unknown()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{GateChange, GateError, GateKind, MergeGates};

    fn kinds(gates: &MergeGates) -> Vec<GateKind> {
        gates.in_order().to_vec()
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
                gate: GateKind::DesignSignOff,
                place: None,
            })
            .unwrap();
        assert_eq!(back.in_order().last(), Some(&GateKind::DesignSignOff));
        assert_eq!(
            back.changed(GateChange::Add {
                gate: GateKind::DesignSignOff,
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
            MergeGates::parse(vec![GateKind::ChecksAreGreen]),
            Err(GateError::Fixed(GateKind::FitsOnMain))
        );
        let mut repeated = GateKind::ALL.to_vec();
        repeated.push(GateKind::YourApproval);
        assert_eq!(
            MergeGates::parse(repeated),
            Err(GateError::AlreadyThere(GateKind::YourApproval))
        );
        assert!(MergeGates::parse(GateKind::ALL[..3].to_vec()).is_ok());
    }

    #[test]
    fn a_kind_is_found_from_its_slug() {
        for kind in GateKind::ALL {
            assert_eq!(GateKind::from_slug(kind.slug()), Some(kind));
        }
        assert_eq!(GateKind::from_slug("nothing"), None);
        assert!(GateKind::YourApproval.waits_for_a_person());
        assert!(!GateKind::ChecksAreGreen.waits_for_a_person());
    }

    #[test]
    fn a_change_is_described_in_words() {
        assert_eq!(
            GateChange::Remove(GateKind::DesignSignOff).describe(),
            "removed Design sign-off"
        );
    }
}
