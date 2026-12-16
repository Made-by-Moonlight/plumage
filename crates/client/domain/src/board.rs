use std::time::Duration;

use plumage_kernel::{ItemKind, ItemName, PlumeName, Tag, Title, UnixMillis, Verdict};

use crate::age_label;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pausing {
    pub since: UnixMillis,
    pub until: UnixMillis,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CardState {
    Open,
    Claimed {
        plume: PlumeName,
        renewed_at: UnixMillis,
        paused: Option<Pausing>,
        failed_tries: u32,
    },
    Done {
        plume: PlumeName,
        at: UnixMillis,
        verdict: Option<Verdict>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Card {
    pub name: ItemName,
    pub title: Title,
    pub kind: ItemKind,
    pub verifies: Option<ItemName>,
    pub tags: Vec<Tag>,
    pub added_at: UnixMillis,
    pub state: CardState,
    pub needs_person: bool,
}

impl Card {
    pub fn holder(&self) -> Option<&PlumeName> {
        match &self.state {
            CardState::Open => None,
            CardState::Claimed { plume, .. } | CardState::Done { plume, .. } => Some(plume),
        }
    }

    pub fn subtitle(&self) -> String {
        match &self.verifies {
            Some(work) => format!("Checks {work}"),
            None => self.title.as_str().to_owned(),
        }
    }

    pub fn when(&self, now: UnixMillis) -> String {
        match &self.state {
            CardState::Open if self.needs_person => "waits for a person to allow it".to_owned(),
            CardState::Open => format!("added {} ago", age_label(now, self.added_at)),
            CardState::Claimed {
                paused: Some(Pausing { since, .. }),
                ..
            } => format!("paused {} ago", age_label(now, *since)),
            CardState::Claimed { renewed_at, .. } => {
                format!("renewed {} ago", age_label(now, *renewed_at))
            }
            CardState::Done { at, verdict, .. } => {
                let how = match verdict {
                    None => "done",
                    Some(Verdict::Pass) => "passed",
                    Some(Verdict::Fail) => "failed",
                };
                format!("{how} {} ago", age_label(now, *at))
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColumnKind {
    InProgress,
    Open,
    DoneRecently,
}

impl ColumnKind {
    pub fn heading(self) -> &'static str {
        match self {
            ColumnKind::InProgress => "In progress",
            ColumnKind::Open => "Open",
            ColumnKind::DoneRecently => "Done in the last day",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Column {
    pub kind: ColumnKind,
    pub cards: Vec<Card>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BoardView {
    pub now: UnixMillis,
    pub columns: [Column; 3],
}

const RECENT: Duration = Duration::from_hours(24);

impl BoardView {
    pub fn arrange(now: UnixMillis, cards: Vec<Card>) -> Self {
        let mut in_progress = Vec::new();
        let mut open = Vec::new();
        let mut done = Vec::new();
        for card in cards {
            match &card.state {
                CardState::Claimed { .. } => in_progress.push(card),
                CardState::Open => open.push(card),
                CardState::Done { at, .. } if now.since(*at) < RECENT => done.push(card),
                CardState::Done { .. } => {}
            }
        }
        in_progress.sort_by(|a, b| a.name.cmp(&b.name));
        open.sort_by(|a, b| {
            b.added_at
                .cmp(&a.added_at)
                .then_with(|| a.name.cmp(&b.name))
        });
        done.sort_by_key(|card| std::cmp::Reverse(done_at(card)));
        Self {
            now,
            columns: [
                Column {
                    kind: ColumnKind::InProgress,
                    cards: in_progress,
                },
                Column {
                    kind: ColumnKind::Open,
                    cards: open,
                },
                Column {
                    kind: ColumnKind::DoneRecently,
                    cards: done,
                },
            ],
        }
    }

    pub fn card_count(&self) -> usize {
        self.columns.iter().map(|column| column.cards.len()).sum()
    }
}

fn done_at(card: &Card) -> UnixMillis {
    match &card.state {
        CardState::Done { at, .. } => *at,
        CardState::Open | CardState::Claimed { .. } => UnixMillis::new(0),
    }
}

#[cfg(test)]
mod tests {
    use plumage_kernel::{ItemKind, ItemName, PlumeName, Title, UnixMillis, Verdict};

    use super::{BoardView, Card, CardState, ColumnKind};

    const HOUR: i64 = 3_600_000;

    fn card(name: &str, added_at: i64, state: CardState) -> Card {
        Card {
            name: ItemName::parse(name).unwrap(),
            title: Title::parse("Rotate plume tokens daily").unwrap(),
            kind: ItemKind::Work,
            verifies: None,
            tags: Vec::new(),
            added_at: UnixMillis::new(added_at),
            state,
            needs_person: false,
        }
    }

    fn tawny() -> PlumeName {
        PlumeName::parse("tawny").unwrap()
    }

    fn names(view: &BoardView, column: usize) -> Vec<&str> {
        view.columns[column]
            .cards
            .iter()
            .map(|card| card.name.as_str())
            .collect()
    }

    #[test]
    fn sorts_cards_into_columns() {
        let now = UnixMillis::new(48 * HOUR);
        let view = BoardView::arrange(
            now,
            vec![
                card("old-open", 0, CardState::Open),
                card("new-open", HOUR, CardState::Open),
                card(
                    "working",
                    0,
                    CardState::Claimed {
                        plume: tawny(),
                        renewed_at: now,
                        paused: None,
                        failed_tries: 0,
                    },
                ),
                card(
                    "done-early",
                    0,
                    CardState::Done {
                        plume: tawny(),
                        at: UnixMillis::new(40 * HOUR),
                        verdict: None,
                    },
                ),
                card(
                    "done-late",
                    0,
                    CardState::Done {
                        plume: tawny(),
                        at: UnixMillis::new(47 * HOUR),
                        verdict: None,
                    },
                ),
                card(
                    "done-long-ago",
                    0,
                    CardState::Done {
                        plume: tawny(),
                        at: UnixMillis::new(HOUR),
                        verdict: None,
                    },
                ),
            ],
        );

        assert_eq!(
            view.columns.clone().map(|c| c.kind),
            [
                ColumnKind::InProgress,
                ColumnKind::Open,
                ColumnKind::DoneRecently
            ]
        );
        assert_eq!(names(&view, 0), ["working"]);
        assert_eq!(names(&view, 1), ["new-open", "old-open"]);
        assert_eq!(names(&view, 2), ["done-late", "done-early"]);
        assert_eq!(view.card_count(), 5);
    }

    #[test]
    fn describes_each_card() {
        let now = UnixMillis::new(HOUR);
        let mut verification = card(
            "verify-x",
            0,
            CardState::Claimed {
                plume: tawny(),
                renewed_at: UnixMillis::new(HOUR - 20_000),
                paused: None,
                failed_tries: 0,
            },
        );
        verification.kind = ItemKind::Verification;
        verification.verifies = Some(ItemName::parse("x").unwrap());

        assert_eq!(verification.subtitle(), "Checks x");
        assert_eq!(verification.when(now), "renewed 20 s ago");
        assert_eq!(verification.holder(), Some(&tawny()));
        assert_eq!(
            card("x", 0, CardState::Open).subtitle(),
            "Rotate plume tokens daily"
        );
        assert_eq!(card("x", 0, CardState::Open).when(now), "added 1 h ago");
        assert_eq!(
            card(
                "x",
                0,
                CardState::Done {
                    plume: tawny(),
                    at: UnixMillis::new(0),
                    verdict: None,
                }
            )
            .when(now),
            "done 1 h ago"
        );
        assert_eq!(ColumnKind::InProgress.heading(), "In progress");
    }

    #[test]
    fn says_how_a_verification_went_and_what_waits_for_a_person() {
        let now = UnixMillis::new(HOUR);
        for (verdict, when) in [
            (Verdict::Pass, "passed 1 h ago"),
            (Verdict::Fail, "failed 1 h ago"),
        ] {
            let state = CardState::Done {
                plume: tawny(),
                at: UnixMillis::new(0),
                verdict: Some(verdict),
            };
            assert_eq!(card("verify-x", 0, state).when(now), when);
        }
        let mut waiting = card("x-rework-4", 0, CardState::Open);
        waiting.needs_person = true;
        assert_eq!(waiting.when(now), "waits for a person to allow it");
    }
}
