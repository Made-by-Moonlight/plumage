use plumage_kernel::{Awaited, PlumeName, ReplyHold, UnixMillis, Work, WorkState};

use crate::Lease;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AnswerError {
    #[error("nobody waits for the designer in this work")]
    NotAwaited,
    #[error("the work is not held by anyone; take it first")]
    NotHeld,
    #[error("{by} answers in this work")]
    HeldByOther { by: PlumeName },
}

fn waiting(work: &Work) -> Option<&Awaited> {
    if work.archived || work.state == WorkState::Done {
        return None;
    }
    work.awaited.as_ref()
}

pub fn ask_designer(work: &Work, at: UnixMillis) -> Awaited {
    Awaited {
        asked_at: at,
        hold: work
            .awaited
            .as_ref()
            .and_then(|awaited| awaited.hold.clone()),
    }
}

pub fn take_work<'w>(
    work: &'w [Work],
    plume: &PlumeName,
    now: UnixMillis,
    lease: &Lease,
) -> Option<(&'w Work, Awaited)> {
    let kept = work.iter().find(|found| {
        waiting(found)
            .and_then(|awaited| awaited.hold.as_ref())
            .is_some_and(|hold| &hold.by == plume)
    });
    let free = || {
        work.iter()
            .filter_map(|found| Some((waiting(found)?, found)))
            .filter(|(awaited, _)| awaited.hold.as_ref().is_none_or(|hold| hold.until <= now))
            .min_by_key(|(awaited, found)| (awaited.asked_at, &found.project, &found.id))
            .map(|(_, found)| found)
    };
    let taken = kept.or_else(free)?;
    let awaited = waiting(taken)?;
    let since = match &awaited.hold {
        Some(hold) if &hold.by == plume => hold.since,
        Some(_) | None => now,
    };
    Some((
        taken,
        Awaited {
            asked_at: awaited.asked_at,
            hold: Some(ReplyHold {
                by: plume.clone(),
                since,
                until: now.plus(lease.ttl),
            }),
        },
    ))
}

pub fn own_hold<'w>(work: &'w Work, plume: &PlumeName) -> Result<&'w ReplyHold, AnswerError> {
    let awaited = waiting(work).ok_or(AnswerError::NotAwaited)?;
    match &awaited.hold {
        Some(hold) if &hold.by == plume => Ok(hold),
        Some(hold) => Err(AnswerError::HeldByOther {
            by: hold.by.clone(),
        }),
        None => Err(AnswerError::NotHeld),
    }
}

pub fn kept_wait(
    awaited: &Awaited,
    hold: &ReplyHold,
    now: UnixMillis,
    lease: &Lease,
    let_go: bool,
) -> Awaited {
    Awaited {
        asked_at: awaited.asked_at,
        hold: (!let_go).then(|| ReplyHold {
            until: now.plus(lease.ttl),
            ..hold.clone()
        }),
    }
}

pub fn writing_designer(work: &Work, now: UnixMillis) -> Option<&PlumeName> {
    let hold = waiting(work)?.hold.as_ref()?;
    (now < hold.until).then_some(&hold.by)
}

pub fn answered_wait(awaited: &Awaited, hold: &ReplyHold) -> Option<Awaited> {
    if awaited.asked_at <= hold.since {
        return None;
    }
    Some(Awaited {
        asked_at: awaited.asked_at,
        hold: None,
    })
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use plumage_kernel::{
        Awaited, PlumeName, ProjectId, ReplyHold, Title, UnixMillis, Work, WorkId, WorkState,
    };

    use super::{AnswerError, answered_wait, ask_designer, own_hold, take_work, writing_designer};
    use crate::Lease;

    const LEASE: Lease = Lease {
        ttl: Duration::from_millis(100),
    };

    fn plume(raw: &str) -> PlumeName {
        PlumeName::parse(raw).unwrap()
    }

    fn at(millis: i64) -> UnixMillis {
        UnixMillis::new(millis)
    }

    fn work(raw: &str, awaited: Option<Awaited>) -> Work {
        Work {
            id: WorkId::parse(raw).unwrap(),
            project: ProjectId::parse("plumage").unwrap(),
            label: Title::parse(raw).unwrap(),
            state: WorkState::Open,
            waiting: None,
            archived: false,
            awaited,
        }
    }

    fn asked(millis: i64) -> Awaited {
        Awaited {
            asked_at: at(millis),
            hold: None,
        }
    }

    fn held(millis: i64, by: &str, since: i64, until: i64) -> Awaited {
        Awaited {
            asked_at: at(millis),
            hold: Some(ReplyHold {
                by: plume(by),
                since: at(since),
                until: at(until),
            }),
        }
    }

    #[test]
    fn a_designer_is_writing_while_its_hold_lasts() {
        let all = work("a", Some(held(1, "kite", 10, 50)));
        assert_eq!(writing_designer(&all, at(49)), Some(&plume("kite")));
        assert_eq!(writing_designer(&all, at(50)), None);
    }

    #[test]
    fn no_designer_is_writing_without_a_hold_or_after_an_answer() {
        assert_eq!(writing_designer(&work("a", None), at(5)), None);
        assert_eq!(writing_designer(&work("a", Some(asked(1))), at(5)), None);
        let mut done = work("a", Some(held(1, "kite", 10, 50)));
        done.state = WorkState::Done;
        assert_eq!(writing_designer(&done, at(20)), None);
    }

    #[test]
    fn the_oldest_wait_is_taken_on_a_lease() {
        let all = [
            work("b", Some(asked(5))),
            work("a", Some(asked(9))),
            work("c", None),
        ];
        let (taken, awaited) = take_work(&all, &plume("wren"), at(20), &LEASE).unwrap();
        assert_eq!(taken.id.as_str(), "b");
        assert_eq!(awaited.asked_at, at(5));
        assert_eq!(
            awaited.hold,
            Some(ReplyHold {
                by: plume("wren"),
                since: at(20),
                until: at(120),
            })
        );
    }

    #[test]
    fn work_held_by_another_is_skipped_until_its_hold_lapses() {
        let all = [
            work("a", Some(held(1, "kite", 10, 50))),
            work("b", Some(asked(9))),
        ];
        let (taken, _) = take_work(&all, &plume("wren"), at(20), &LEASE).unwrap();
        assert_eq!(taken.id.as_str(), "b");
        let (taken, awaited) = take_work(&all, &plume("wren"), at(50), &LEASE).unwrap();
        assert_eq!(taken.id.as_str(), "a");
        assert_eq!(awaited.hold.unwrap().since, at(50));
    }

    #[test]
    fn work_a_plume_holds_is_taken_again_keeping_its_start() {
        let all = [
            work("a", Some(asked(1))),
            work("b", Some(held(8, "wren", 10, 30))),
        ];
        let (taken, awaited) = take_work(&all, &plume("wren"), at(20), &LEASE).unwrap();
        assert_eq!(taken.id.as_str(), "b");
        let hold = awaited.hold.unwrap();
        assert_eq!((hold.since, hold.until), (at(10), at(120)));
    }

    #[test]
    fn done_and_archived_work_is_not_taken() {
        let mut done = work("a", Some(asked(1)));
        done.state = WorkState::Done;
        let mut archived = work("b", Some(asked(2)));
        archived.archived = true;
        assert!(take_work(&[done, archived], &plume("wren"), at(20), &LEASE).is_none());
    }

    #[test]
    fn asking_again_moves_the_wait_on_and_keeps_the_hold() {
        let kept = ask_designer(&work("a", Some(held(1, "wren", 10, 30))), at(15));
        assert_eq!(kept.asked_at, at(15));
        assert_eq!(kept.hold.unwrap().by, plume("wren"));
        assert_eq!(ask_designer(&work("a", None), at(15)).hold, None);
    }

    #[test]
    fn only_the_holder_answers() {
        let mine = work("a", Some(held(1, "wren", 10, 30)));
        assert_eq!(own_hold(&mine, &plume("wren")).unwrap().since, at(10));
        assert_eq!(
            own_hold(&mine, &plume("kite")),
            Err(AnswerError::HeldByOther { by: plume("wren") })
        );
        assert_eq!(
            own_hold(&work("a", Some(asked(1))), &plume("wren")),
            Err(AnswerError::NotHeld)
        );
        assert_eq!(
            own_hold(&work("a", None), &plume("wren")),
            Err(AnswerError::NotAwaited)
        );
    }

    #[test]
    fn answering_clears_the_wait_unless_a_person_wrote_since_the_take() {
        let hold = ReplyHold {
            by: plume("wren"),
            since: at(10),
            until: at(30),
        };
        let before = Awaited {
            asked_at: at(5),
            hold: Some(hold.clone()),
        };
        assert_eq!(answered_wait(&before, &hold), None);
        let after = Awaited {
            asked_at: at(12),
            hold: Some(hold.clone()),
        };
        assert_eq!(
            answered_wait(&after, &hold),
            Some(Awaited {
                asked_at: at(12),
                hold: None,
            })
        );
    }
}
