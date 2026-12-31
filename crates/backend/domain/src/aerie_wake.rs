use std::collections::{BTreeMap, BTreeSet};

use plumage_kernel::{
    AERIE_WAKER, AerieKind, AerieWake, ItemName, PlumeName, ProjectId, QuestionId, UnixMillis,
    Verdict, WAKE_DAY,
};

use crate::{Backlog, Item, ItemState, Stage, Task};

pub const SCREEN_PIECE_TAG: &str = "screen-differences";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Cause {
    Asked { question: QuestionId },
    BehindWithdrawn { withdrawn: Vec<ItemName> },
    Faulted { latest: UnixMillis },
    ScreensChecked { check: ItemName },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Event {
    pub item: ItemName,
    pub project: ProjectId,
    pub cause: Cause,
}

impl Event {
    pub fn kind(&self) -> AerieKind {
        match &self.cause {
            Cause::Asked { .. } => AerieKind::AnswerQuestions,
            Cause::BehindWithdrawn { .. } | Cause::Faulted { .. } => AerieKind::GetStuckWorkGoing,
            Cause::ScreensChecked { .. } => AerieKind::PutFixesOnBoard,
        }
    }

    pub fn key(&self) -> String {
        match &self.cause {
            Cause::Asked { question } => format!("asked:{question}"),
            Cause::BehindWithdrawn { withdrawn } => {
                let names: Vec<&str> = withdrawn.iter().map(ItemName::as_str).collect();
                format!("behind:{}:{}", self.item, names.join(","))
            }
            Cause::Faulted { latest } => format!("fault:{}:{}", self.item, latest.get()),
            Cause::ScreensChecked { check } => format!("screens:{check}"),
        }
    }

    pub fn retry_key(&self) -> Option<String> {
        match &self.cause {
            Cause::Faulted { .. } => Some(format!("retry:{}", self.item)),
            Cause::Asked { .. } | Cause::BehindWithdrawn { .. } | Cause::ScreensChecked { .. } => {
                None
            }
        }
    }

    pub fn says(&self) -> String {
        match &self.cause {
            Cause::Asked { question } => format!("{} asked a person {question}", self.item),
            Cause::BehindWithdrawn { withdrawn } => {
                let names: Vec<&str> = withdrawn.iter().map(ItemName::as_str).collect();
                format!(
                    "{} waits on withdrawn work: {}",
                    self.item,
                    names.join(", ")
                )
            }
            Cause::Faulted { .. } => format!("plumes gave {} up again and again", self.item),
            Cause::ScreensChecked { .. } => format!("{} passed its check", self.item),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Settling {
    AllowAgain,
    Wake,
}

pub fn settling(event: &Event, known: &BTreeSet<String>) -> Settling {
    match event.retry_key() {
        Some(retry) if !known.contains(&retry) => Settling::AllowAgain,
        Some(_) | None => Settling::Wake,
    }
}

fn by_aerie(name: &PlumeName) -> bool {
    name.is_acting_for() || name.as_str() == AERIE_WAKER
}

pub fn events<'a>(
    items: impl IntoIterator<Item = &'a Item> + Clone,
    now: UnixMillis,
) -> Vec<Event> {
    let all: Vec<&Item> = items.clone().into_iter().collect();
    let backlog = Backlog::new(items.clone(), now);
    let mut found: BTreeMap<&ItemName, Vec<Event>> = BTreeMap::new();
    for item in items {
        let Some(project) = item.links.project.clone() else {
            continue;
        };
        if item.withdrawn.is_some()
            || item.suspended.is_some()
            || matches!(item.state, ItemState::Done(_))
        {
            continue;
        }
        let mut raised = |cause| {
            found.entry(&item.name).or_default().push(Event {
                item: item.name.clone(),
                project: project.clone(),
                cause,
            });
        };
        if let ItemState::Waiting(question) = &item.state
            && question.stage() == Stage::AwaitsPerson
            && !by_aerie(question.asked_by())
        {
            raised(Cause::Asked {
                question: question.id.clone(),
            });
        }
        let withdrawn: BTreeSet<&ItemName> = item
            .links
            .needs
            .iter()
            .flat_map(|need| backlog.withdrawn_behind(need))
            .filter(|name| backlog.withdrawn_by(name).is_some_and(|by| !by_aerie(by)))
            .collect();
        if !withdrawn.is_empty() {
            raised(Cause::BehindWithdrawn {
                withdrawn: withdrawn.into_iter().cloned().collect(),
            });
        }
        if matches!(item.state, ItemState::Open)
            && item.needs_person
            && let Some(latest) = item.given_up_by.values().max()
        {
            raised(Cause::Faulted { latest: *latest });
        }
    }
    let mut events: Vec<Event> = found.into_values().flatten().collect();
    events.extend(screens_checked(&all, now));
    events
}

fn screens_checked(items: &[&Item], now: UnixMillis) -> Vec<Event> {
    let since = now.get() - i64::try_from(WAKE_DAY.as_millis()).unwrap_or(i64::MAX);
    let mut latest: BTreeMap<&ItemName, (UnixMillis, &ItemName)> = BTreeMap::new();
    for check in items {
        let Task::Verify(work) = &check.task else {
            continue;
        };
        let ItemState::Done(done) = &check.state else {
            continue;
        };
        if done.verdict != Some(Verdict::Pass) || done.at.get() <= since {
            continue;
        }
        let newer = latest.get(work).is_none_or(|(at, _)| done.at > *at);
        if newer {
            latest.insert(work, (done.at, &check.name));
        }
    }
    let mut events = Vec::new();
    for (work, (_, check)) in latest {
        let Some(item) = items.iter().find(|one| &one.name == work) else {
            continue;
        };
        let Some(project) = item.links.project.clone() else {
            continue;
        };
        let is_piece = item.tags.iter().any(|tag| tag.as_str() == SCREEN_PIECE_TAG);
        if !matches!(item.task, Task::Work)
            || item.brief.reads.is_empty()
            || is_piece
            || item.withdrawn.is_some()
            || item.suspended.is_some()
        {
            continue;
        }
        events.push(Event {
            item: item.name.clone(),
            project,
            cause: Cause::ScreensChecked {
                check: check.clone(),
            },
        });
    }
    events
}

pub fn has_room(kept: &[AerieWake], now: UnixMillis, limit: u32) -> bool {
    let since = now.get() - i64::try_from(WAKE_DAY.as_millis()).unwrap_or(i64::MAX);
    let today = kept
        .iter()
        .filter(|wake| wake.session && wake.at.get() > since)
        .count();
    u32::try_from(today).is_ok_and(|today| today < limit)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use plumage_kernel::{AerieKind, AerieWake, ItemName, ProjectId, QuestionId, UnixMillis};

    use super::{Cause, Event, Settling, has_room, settling};

    fn event(cause: Cause) -> Event {
        Event {
            item: ItemName::parse("rotate").unwrap(),
            project: ProjectId::parse("plumage").unwrap(),
            cause,
        }
    }

    fn woke(at: i64, session: bool) -> AerieWake {
        AerieWake {
            key: format!("k{at}"),
            at: UnixMillis::new(at),
            session,
        }
    }

    #[test]
    fn each_cause_has_its_own_key_and_kind() {
        let asked = event(Cause::Asked {
            question: QuestionId::of(&ItemName::parse("rotate").unwrap(), 1),
        });
        let behind = event(Cause::BehindWithdrawn {
            withdrawn: vec![ItemName::parse("base").unwrap()],
        });
        let first = event(Cause::Faulted {
            latest: UnixMillis::new(5),
        });
        let later = event(Cause::Faulted {
            latest: UnixMillis::new(6),
        });
        let screens = event(Cause::ScreensChecked {
            check: ItemName::parse("rotate-check").unwrap(),
        });
        assert_eq!(screens.kind(), AerieKind::PutFixesOnBoard);
        assert_eq!(screens.key(), "screens:rotate-check");
        assert_eq!(screens.retry_key(), None);
        assert!(screens.says().contains("passed its check"));
        assert_eq!(asked.kind(), AerieKind::AnswerQuestions);
        assert_eq!(behind.kind(), AerieKind::GetStuckWorkGoing);
        assert_eq!(first.kind(), AerieKind::GetStuckWorkGoing);
        assert_ne!(first.key(), later.key(), "a new fault is a new event");
        assert_eq!(first.retry_key(), later.retry_key());
        assert_eq!(asked.retry_key(), None);
        assert_eq!(behind.retry_key(), None);
        for one in [&asked, &behind, &first] {
            assert!(one.says().contains("rotate"));
        }
    }

    #[test]
    fn a_fault_is_let_go_on_once_and_everything_else_wakes_aerie() {
        let fault = event(Cause::Faulted {
            latest: UnixMillis::new(5),
        });
        let mut known = BTreeSet::new();
        assert_eq!(settling(&fault, &known), Settling::AllowAgain);
        known.insert(fault.retry_key().unwrap());
        assert_eq!(settling(&fault, &known), Settling::Wake);
        let behind = event(Cause::BehindWithdrawn {
            withdrawn: Vec::new(),
        });
        assert_eq!(settling(&behind, &BTreeSet::new()), Settling::Wake);
    }

    #[test]
    fn only_sessions_of_the_last_day_count_against_the_limit() {
        let day = 24 * 60 * 60 * 1000;
        let now = UnixMillis::new(10 * day);
        let kept = [
            woke(10 * day - 5, true),
            woke(10 * day - 6, false),
            woke(9 * day - 1, true),
        ];
        assert!(has_room(&kept, now, 2));
        assert!(!has_room(&kept, now, 1));
        assert!(!has_room(&[], now, 0));
        assert!(has_room(&[], now, 1));
    }
}
