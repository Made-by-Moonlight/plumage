use plumage_kernel::{ChatFiling, Work, WorkId, WorkState};

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum FilingError {
    #[error("only a thread without a title is given one")]
    AlreadyFiled,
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

    #[test]
    fn a_thread_is_titled_from_its_label_and_waits_as_the_message_did() {
        let unfiled = work("unfiled-10", Some(held(10)));
        let all = [work("chat-store", None), unfiled.clone()];
        let label = Title::parse("Chat store").unwrap();
        let filed = filed_under(&all, &unfiled, &ChatFiling::New(label.clone())).unwrap();
        assert_eq!(filed.id.as_str(), "chat-store-2");
        assert_eq!(filed.label, label);
        assert_eq!(filed.awaited, Some(held(10)));
    }

    #[test]
    fn only_a_thread_without_a_title_is_titled() {
        let titled = work("store", Some(held(10)));
        let label = Title::parse("Elsewhere").unwrap();
        assert_eq!(
            filed_under(
                std::slice::from_ref(&titled),
                &titled,
                &ChatFiling::New(label)
            ),
            Err(FilingError::AlreadyFiled)
        );
    }
}
