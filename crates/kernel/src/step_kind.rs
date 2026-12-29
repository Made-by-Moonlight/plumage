/// What a piece of work was going through during one step of its life.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum StepKind {
    /// A designer worked the piece out in the chat that led to it.
    WorkedOut,
    /// Open, with nobody holding it yet.
    Waiting,
    /// A plume built it.
    Built,
    /// A plume checked built work.
    Checked,
    /// A plume put work right after a check failed or the merge could not land.
    Fixed,
    /// Nothing moves until a person answers, allows, signs off or merges.
    WaitingForPerson,
    /// Its pull request was merged or closed.
    Merged,
}

impl StepKind {
    pub const ALL: [StepKind; 7] = [
        StepKind::WorkedOut,
        StepKind::Waiting,
        StepKind::Built,
        StepKind::Checked,
        StepKind::Fixed,
        StepKind::WaitingForPerson,
        StepKind::Merged,
    ];

    pub fn name(self) -> &'static str {
        match self {
            StepKind::WorkedOut => "worked out",
            StepKind::Waiting => "waiting",
            StepKind::Built => "built",
            StepKind::Checked => "checked",
            StepKind::Fixed => "fixed",
            StepKind::WaitingForPerson => "waiting for the person",
            StepKind::Merged => "merged",
        }
    }

    pub fn named(name: &str) -> Option<StepKind> {
        StepKind::ALL.into_iter().find(|kind| kind.name() == name)
    }
}

#[cfg(test)]
mod tests {
    use super::StepKind;

    #[test]
    fn every_kind_is_found_by_its_name() {
        for kind in StepKind::ALL {
            assert_eq!(StepKind::named(kind.name()), Some(kind));
        }
        assert_eq!(StepKind::named("dozing"), None);
    }
}
