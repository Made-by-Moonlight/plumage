use plumage_kernel::{Awaited, ChatFiling, Work, WorkId, WorkState};

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum FilingError {
    #[error("only a message written without naming work is filed by the designer")]
    AlreadyFiled,
    #[error("the project has no open work {0} to file the message under")]
    NotOpen(WorkId),
}

pub fn filed_under(
    work: &[Work],
    unfiled: &Work,
    filing: &ChatFiling,
) -> Result<Work, FilingError> {
    if !unfiled.id.is_unfiled() {
        return Err(FilingError::AlreadyFiled);
    }
    match filing {
        ChatFiling::Into(id) => {
            let target = work
                .iter()
                .find(|found| {
                    &found.id == id
                        && !found.id.is_unfiled()
                        && !found.archived
                        && found.state == WorkState::Open
                })
                .ok_or_else(|| FilingError::NotOpen(id.clone()))?;
            Ok(Work {
                awaited: still_awaited(target.awaited.as_ref(), unfiled.awaited.as_ref()),
                ..target.clone()
            })
        }
        ChatFiling::New(label) => {
            let id = (1..=u32::MAX)
                .map(|number| WorkId::from_title(label.as_str(), number))
                .find(|id| work.iter().all(|found| &found.id != id))
                .unwrap_or_else(|| unfiled.id.clone());
            Ok(Work {
                id,
                project: unfiled.project.clone(),
                label: label.clone(),
                state: WorkState::Open,
                waiting: None,
                archived: false,
                awaited: unfiled.awaited.clone(),
            })
        }
    }
}

fn still_awaited(target: Option<&Awaited>, moved: Option<&Awaited>) -> Option<Awaited> {
    match (target, moved) {
        (None, None) => None,
        (Some(only), None) | (None, Some(only)) => Some(only.clone()),
        (Some(target), Some(moved)) => Some(Awaited {
            asked_at: target.asked_at.max(moved.asked_at),
            hold: moved.hold.clone(),
        }),
    }
}

#[cfg(test)]
mod tests {
    use plumage_kernel::{
        Awaited, ChatFiling, PlumeName, ProjectId, ReplyHold, Title, UnixMillis, Work, WorkId,
        WorkState,
    };

    use super::{FilingError, filed_under};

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

    fn held(asked: i64) -> Awaited {
        Awaited {
            asked_at: UnixMillis::new(asked),
            hold: Some(ReplyHold {
                by: PlumeName::parse("wren").unwrap(),
                since: UnixMillis::new(20),
                until: UnixMillis::new(90),
            }),
        }
    }

    fn into(raw: &str) -> ChatFiling {
        ChatFiling::Into(WorkId::parse(raw).unwrap())
    }

    #[test]
    fn new_work_is_named_from_its_label_and_waits_as_the_message_did() {
        let unfiled = work("unfiled-10", Some(held(10)));
        let all = [work("chat-store", None), unfiled.clone()];
        let label = Title::parse("Chat store").unwrap();
        let filed = filed_under(&all, &unfiled, &ChatFiling::New(label.clone())).unwrap();
        assert_eq!(filed.id.as_str(), "chat-store-2");
        assert_eq!(filed.label, label);
        assert_eq!(filed.awaited, Some(held(10)));
    }

    #[test]
    fn open_work_takes_the_message_with_the_designer_hold_and_the_later_ask() {
        let unfiled = work("unfiled-10", Some(held(10)));
        let later = Awaited {
            asked_at: UnixMillis::new(30),
            hold: None,
        };
        let all = [work("store", Some(later)), unfiled.clone()];
        let filed = filed_under(&all, &unfiled, &into("store")).unwrap();
        assert_eq!(filed.id.as_str(), "store");
        assert_eq!(filed.awaited, Some(held(30)));
        let all = [work("store", None), unfiled.clone()];
        let filed = filed_under(&all, &unfiled, &into("store")).unwrap();
        assert_eq!(filed.awaited, Some(held(10)));
    }

    #[test]
    fn only_unfiled_messages_go_only_to_open_work() {
        let unfiled = work("unfiled-10", Some(held(10)));
        let mut done = work("done", None);
        done.state = WorkState::Done;
        let mut away = work("away", None);
        away.archived = true;
        let other = work("unfiled-11", None);
        let all = [done, away, other, unfiled.clone()];
        for target in ["done", "away", "unfiled-11", "missing"] {
            assert_eq!(
                filed_under(&all, &unfiled, &into(target)),
                Err(FilingError::NotOpen(WorkId::parse(target).unwrap()))
            );
        }
        let filed = work("store", Some(held(10)));
        assert_eq!(
            filed_under(&all, &filed, &into("done")),
            Err(FilingError::AlreadyFiled)
        );
    }
}
