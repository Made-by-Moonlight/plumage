/// Where a plume says it is in its work on an item.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Reading,
    Building,
    Checking,
    Stuck,
    Finishing,
}

impl Phase {
    pub const ALL: [Phase; 5] = [
        Phase::Reading,
        Phase::Building,
        Phase::Checking,
        Phase::Stuck,
        Phase::Finishing,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Phase::Reading => "reading",
            Phase::Building => "building",
            Phase::Checking => "checking",
            Phase::Stuck => "stuck",
            Phase::Finishing => "finishing",
        }
    }

    pub fn named(name: &str) -> Option<Phase> {
        Phase::ALL.into_iter().find(|phase| phase.name() == name)
    }
}

/// Who a status line comes from: the plume that holds the item, or the roost watching it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatusSource {
    Reported,
    Observed,
}

#[cfg(test)]
mod tests {
    use super::Phase;

    #[test]
    fn every_phase_is_found_by_its_name() {
        for phase in Phase::ALL {
            assert_eq!(Phase::named(phase.name()), Some(phase));
        }
        assert_eq!(Phase::named("dozing"), None);
    }
}
