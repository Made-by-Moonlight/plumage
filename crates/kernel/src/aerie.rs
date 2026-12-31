use std::time::Duration;

use crate::{Line, UnixMillis};

/// The sessions Aerie is woken for in a day in a project that never set its own limit.
pub const DEFAULT_WAKES_A_DAY: u32 = 10;

/// Who the message that wakes Aerie is from, so that nobody takes it for a person's and a session
/// knows it was woken by a rule.
pub const AERIE_WAKER: &str = "aerie";

/// How long a day of Aerie's sessions counts back.
pub const WAKE_DAY: Duration = Duration::from_hours(24);

/// The most acts of Aerie a read gives: the newest ones.
pub const MOST_AERIE_ACTS: usize = 50;

/// A kind of thing Aerie may do by itself, which a person can turn off for a project.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum AerieKind {
    /// Answer a plume's question from the spec, the decisions and the verdict.
    AnswerQuestions,
    /// Get work that is stuck going again.
    GetStuckWorkGoing,
    /// Put a fix on the board.
    PutFixesOnBoard,
}

impl AerieKind {
    /// Every kind, in the order a person is shown them.
    pub const ALL: [Self; 3] = [
        Self::AnswerQuestions,
        Self::GetStuckWorkGoing,
        Self::PutFixesOnBoard,
    ];

    /// What a person reads.
    pub fn title(self) -> &'static str {
        match self {
            Self::AnswerQuestions => "Answer questions",
            Self::GetStuckWorkGoing => "Get stuck work going",
            Self::PutFixesOnBoard => "Put fixes on the board",
        }
    }

    /// The short word a command takes and a store keeps.
    pub fn slug(self) -> &'static str {
        match self {
            Self::AnswerQuestions => "answer-questions",
            Self::GetStuckWorkGoing => "get-stuck-work-going",
            Self::PutFixesOnBoard => "put-fixes-on-board",
        }
    }

    /// The kind with this slug.
    pub fn from_slug(slug: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.slug() == slug)
    }
}

/// What Aerie did by itself, kept as three lines: what woke it, what it did and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AerieAct {
    pub kind: AerieKind,
    pub at: UnixMillis,
    pub woken_by: Line,
    pub did: Line,
    pub why: Line,
}

/// Something that needed Aerie's attention, and was either settled by a rule or handed to a
/// session of Aerie. Its key names the event, so the same event never wakes Aerie twice.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AerieWake {
    pub key: String,
    pub at: UnixMillis,
    /// Whether it woke a session of Aerie, which counts against the day's limit, and not only
    /// something a rule settled.
    pub session: bool,
}

/// The kinds of thing a person turned off for a project. A project that never turned one off
/// lets Aerie do all of them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AerieSwitches {
    off: Vec<AerieKind>,
}

impl AerieSwitches {
    /// Switches with exactly these kinds turned off.
    pub fn turned_off(kinds: impl IntoIterator<Item = AerieKind>) -> Self {
        let mut off: Vec<AerieKind> = kinds.into_iter().collect();
        off.sort();
        off.dedup();
        Self { off }
    }

    /// Whether Aerie may do this kind by itself.
    pub fn allows(&self, kind: AerieKind) -> bool {
        !self.off.contains(&kind)
    }

    /// The kinds turned off, in the order of `AerieKind::ALL`.
    pub fn off(&self) -> &[AerieKind] {
        &self.off
    }

    /// These switches with one kind allowed or turned off.
    #[must_use]
    pub fn with(&self, kind: AerieKind, allowed: bool) -> Self {
        let others = self.off.iter().copied().filter(|kept| *kept != kind);
        if allowed {
            Self::turned_off(others)
        } else {
            Self::turned_off(others.chain([kind]))
        }
    }
}

/// The screen a kept picture shows: its path below the `pictures` folder, without the extension.
/// A file outside a `pictures` folder shows none.
pub fn screen_of(path: &str) -> Option<String> {
    let mut below = None;
    let mut rest = path;
    while let Some((folder, tail)) = rest.split_once('/') {
        if folder == "pictures" {
            below = Some(tail);
        }
        rest = tail;
    }
    let below = below?;
    let screen = match below.rsplit_once('.') {
        Some((stem, _)) if !stem.is_empty() => stem,
        Some(_) | None => below,
    };
    (!screen.is_empty()).then(|| screen.to_owned())
}

#[cfg(test)]
mod tests {
    use super::{AerieKind, AerieSwitches};

    #[test]
    fn a_project_starts_with_every_kind_allowed() {
        let switches = AerieSwitches::default();
        assert!(AerieKind::ALL.into_iter().all(|kind| switches.allows(kind)));
    }

    #[test]
    fn turning_one_kind_off_leaves_the_others_and_allowing_it_brings_it_back() {
        let off = AerieSwitches::default().with(AerieKind::GetStuckWorkGoing, false);
        assert!(!off.allows(AerieKind::GetStuckWorkGoing));
        assert!(off.allows(AerieKind::AnswerQuestions));
        assert_eq!(off.with(AerieKind::GetStuckWorkGoing, false), off);
        assert_eq!(
            off.with(AerieKind::GetStuckWorkGoing, true),
            AerieSwitches::default()
        );
    }

    #[test]
    fn kinds_are_found_by_their_slugs() {
        for kind in AerieKind::ALL {
            assert_eq!(AerieKind::from_slug(kind.slug()), Some(kind));
        }
        assert_eq!(AerieKind::from_slug("everything"), None);
    }

    #[test]
    fn a_kept_picture_shows_the_screen_below_its_pictures_folder() {
        assert_eq!(
            super::screen_of("apps/gui/test/pictures/under_way.png").as_deref(),
            Some("under_way")
        );
        assert_eq!(
            super::screen_of("pictures/work/top_bar.png").as_deref(),
            Some("work/top_bar")
        );
        assert_eq!(super::screen_of("apps/gui/lib/under_way.dart"), None);
        assert_eq!(super::screen_of("pictures"), None);
        assert_eq!(super::screen_of("pictures/"), None);
    }
}
