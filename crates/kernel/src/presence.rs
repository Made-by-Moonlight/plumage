use std::collections::BTreeSet;

use crate::{Craft, PlumeName, RepoName, Tag, UnixMillis};

/// What a plume does for its swarm.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PlumeRole {
    /// It works on items of the board.
    Builder,
    /// It answers in the chat of a piece of work.
    Designer,
}

impl PlumeRole {
    pub fn as_str(self) -> &'static str {
        match self {
            PlumeRole::Builder => "builder",
            PlumeRole::Designer => "designer",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "builder" => Some(PlumeRole::Builder),
            "designer" => Some(PlumeRole::Designer),
            _ => None,
        }
    }
}

/// A plume that asked for work, and when it last did. Each plume has one, whatever its role.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlumePresence {
    pub plume: PlumeName,
    pub role: PlumeRole,
    pub repos: BTreeSet<RepoName>,
    pub tags: BTreeSet<Tag>,
    pub asked_at: UnixMillis,
    /// What the plume worked with when it last asked, if it said.
    pub craft: Option<Craft>,
}
