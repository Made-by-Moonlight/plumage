use std::fmt::{self, Display, Formatter};
use std::future::Future;
use std::num::{NonZeroU32, NonZeroU64};

const MIB_IN_GIB: u64 = 1024;

/// What a machine has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MachineSize {
    pub cores: NonZeroU32,
    pub memory_mib: NonZeroU64,
}

/// How much of the machine every plume together, with everything they start, may use.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResourceLimit {
    pub cores: NonZeroU32,
    pub memory_mib: NonZeroU64,
}

impl ResourceLimit {
    /// Half of the cores and half of the memory, and never less than one core and one MiB.
    pub fn half_of(size: MachineSize) -> Self {
        let cores = NonZeroU32::new(size.cores.get() / 2).unwrap_or(NonZeroU32::MIN);
        let memory_mib = NonZeroU64::new(size.memory_mib.get() / 2).unwrap_or(NonZeroU64::MIN);
        Self { cores, memory_mib }
    }
}

impl Display for ResourceLimit {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> fmt::Result {
        let cores = self.cores.get();
        let cores = format!("{cores} {}", if cores == 1 { "core" } else { "cores" });
        let memory = self.memory_mib.get();
        if memory.is_multiple_of(MIB_IN_GIB) {
            write!(
                formatter,
                "{cores} and {} GiB of memory",
                memory / MIB_IN_GIB
            )
        } else {
            write!(formatter, "{cores} and {memory} MiB of memory")
        }
    }
}

/// What a person has said about how much of the machine plumes may use.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ResourceChoice {
    /// Nothing was said yet; the first start picks half of the machine.
    #[default]
    Unchosen,
    /// All plumes together stay within the limit.
    Limited(ResourceLimit),
    /// A person took the limit away, and it stays away across restarts.
    Unlimited,
}

impl ResourceChoice {
    /// The limit in force, if there is one.
    pub fn limit(self) -> Option<ResourceLimit> {
        match self {
            Self::Limited(limit) => Some(limit),
            Self::Unchosen | Self::Unlimited => None,
        }
    }
}

impl From<Option<ResourceLimit>> for ResourceChoice {
    fn from(limit: Option<ResourceLimit>) -> Self {
        limit.map_or(Self::Unlimited, Self::Limited)
    }
}

/// Whether the system keeps everything the roost starts within the limit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Enforcement {
    /// The system itself holds the roost and all it starts to the limit, and the control group
    /// shows it.
    Enforced,
    /// Nothing can hold them to a hard limit here, so they run at low priority with fewer build
    /// jobs, for this reason. They may still use more than the limit.
    Soft(String),
    /// There is no limit, and nothing holds the plumes back.
    Unlimited,
    /// Nothing holds them to it, for this reason.
    NotEnforced(String),
}

impl Enforcement {
    /// For a person, in one line.
    pub fn words(&self) -> String {
        match self {
            Self::Enforced => {
                "held to it by the system, with everything the plumes start".to_owned()
            }
            Self::Soft(why) => format!(
                "only a soft limit, not a hard one, because a hard one cannot be set here: {why}; \
                 plumes run at low priority with fewer build jobs but may use more"
            ),
            Self::Unlimited => "nothing holds the plumes back".to_owned(),
            Self::NotEnforced(why) => {
                format!("not held to it, because it cannot be done here: {why}")
            }
        }
    }
}

/// What keeps the roost, and everything it starts, within a limit of the machine.
pub trait ResourceGovernor: Send + Sync {
    /// What this machine has; `None` if it cannot be told.
    fn machine(&self) -> impl Future<Output = Option<MachineSize>> + Send;

    /// Holds the roost and everything it starts, now and until the roost ends, to the limit, or
    /// lets them use everything for `None`. It reports what the system shows, not what it
    /// accepted.
    fn hold_to(&self, limit: Option<ResourceLimit>) -> impl Future<Output = Enforcement> + Send;
}

#[cfg(test)]
mod tests {
    use std::num::{NonZeroU32, NonZeroU64};

    use super::{Enforcement, MachineSize, ResourceChoice, ResourceLimit};

    fn size(cores: u32, memory_mib: u64) -> MachineSize {
        MachineSize {
            cores: NonZeroU32::new(cores).unwrap(),
            memory_mib: NonZeroU64::new(memory_mib).unwrap(),
        }
    }

    #[test]
    fn starts_at_half_the_machine_but_never_at_nothing() {
        let half = ResourceLimit::half_of(size(16, 32768));
        assert_eq!(half.to_string(), "8 cores and 16 GiB of memory");
        let least = ResourceLimit::half_of(size(1, 1));
        assert_eq!(least.to_string(), "1 core and 1 MiB of memory");
    }

    #[test]
    fn says_when_nothing_holds_the_plumes_to_the_limit() {
        let words = Enforcement::NotEnforced("no cgroups".to_owned()).words();
        assert!(words.contains("not held to it"));
        assert!(words.contains("no cgroups"));
        assert!(Enforcement::Enforced.words().starts_with("held to it"));
        let soft = Enforcement::Soft("no cgroups".to_owned()).words();
        assert!(soft.contains("soft limit"), "{soft}");
        assert!(Enforcement::Unlimited.words().contains("nothing holds"));
    }

    #[test]
    fn a_choice_knows_its_limit() {
        let limit = ResourceLimit::half_of(size(4, 4096));
        assert_eq!(ResourceChoice::from(Some(limit)).limit(), Some(limit));
        assert_eq!(ResourceChoice::from(None), ResourceChoice::Unlimited);
        assert_eq!(ResourceChoice::Unchosen.limit(), None);
    }
}
