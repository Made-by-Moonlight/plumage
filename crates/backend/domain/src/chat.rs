use plumage_kernel::{ChatMessage, Project, ProjectId, Work, WorkId, WorkState};

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ChatError {
    #[error("this chat has no work named {0}")]
    UnknownWork(WorkId),
    #[error("this chat has work named {0} already")]
    WorkExists(WorkId),
    #[error("{work} belongs to project {project}, not to this chat")]
    OtherProject { work: WorkId, project: ProjectId },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Removed {
    pub work: Vec<Work>,
    pub messages: Vec<ChatMessage>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chat {
    project: Project,
    work: Vec<Work>,
    messages: Vec<ChatMessage>,
}

impl Chat {
    pub fn new(project: Project) -> Self {
        Self {
            project,
            work: Vec::new(),
            messages: Vec::new(),
        }
    }

    pub fn project(&self) -> &Project {
        &self.project
    }

    pub fn add_work(&mut self, work: Work) -> Result<(), ChatError> {
        if work.project != self.project.id {
            return Err(ChatError::OtherProject {
                work: work.id,
                project: work.project,
            });
        }
        if self.find(&work.id).is_some() {
            return Err(ChatError::WorkExists(work.id));
        }
        self.work.push(work);
        Ok(())
    }

    pub fn finish(&mut self, id: &WorkId) -> Result<(), ChatError> {
        let work = self
            .work
            .iter_mut()
            .find(|work| &work.id == id)
            .ok_or_else(|| ChatError::UnknownWork(id.clone()))?;
        work.state = WorkState::Done;
        work.waiting = None;
        work.awaited = None;
        Ok(())
    }

    pub fn file(&mut self, message: ChatMessage) -> Result<(), ChatError> {
        if self.find(&message.work).is_none() {
            return Err(ChatError::UnknownWork(message.work));
        }
        self.messages.push(message);
        Ok(())
    }

    pub fn open_work(&self) -> Vec<&Work> {
        self.work
            .iter()
            .filter(|work| work.state == WorkState::Open && !work.archived)
            .collect()
    }

    pub fn messages(&self, only: Option<&WorkId>) -> Vec<&ChatMessage> {
        self.messages
            .iter()
            .filter(|message| match only {
                Some(work) => &message.work == work,
                None => self
                    .work
                    .iter()
                    .all(|work| work.id != message.work || !work.archived),
            })
            .collect()
    }

    pub fn remove_work(&mut self, id: &WorkId) -> Result<Removed, ChatError> {
        let at = self
            .work
            .iter()
            .position(|work| &work.id == id)
            .ok_or_else(|| ChatError::UnknownWork(id.clone()))?;
        let work = self.work.remove(at);
        let (gone, kept) = std::mem::take(&mut self.messages)
            .into_iter()
            .partition(|message| &message.work == id);
        self.messages = kept;
        Ok(Removed {
            work: vec![work],
            messages: gone,
        })
    }

    pub fn remove_project(self) -> Removed {
        Removed {
            work: self.work,
            messages: self.messages,
        }
    }

    fn find(&self, id: &WorkId) -> Option<&Work> {
        self.work.iter().find(|work| &work.id == id)
    }
}

#[cfg(test)]
mod tests {
    use plumage_kernel::{
        ChatMessage, PlumeName, Project, ProjectId, Prose, QuestionId, Title, UnixMillis, Work,
        WorkId, WorkState,
    };

    use super::{Chat, ChatError};

    fn work_id(raw: &str) -> WorkId {
        WorkId::parse(raw).unwrap()
    }

    fn project(raw: &str) -> Project {
        Project {
            id: ProjectId::parse(raw).unwrap(),
            title: Title::parse(raw).unwrap(),
            created_at: UnixMillis::new(0),
            suspended: None,
        }
    }

    fn work(raw: &str) -> Work {
        Work {
            id: work_id(raw),
            project: ProjectId::parse("plumage").unwrap(),
            label: Title::parse(raw).unwrap(),
            state: WorkState::Open,
            waiting: None,
            archived: false,
            awaited: None,
        }
    }

    fn said(raw: &str, text: &str) -> ChatMessage {
        ChatMessage {
            work: work_id(raw),
            by: PlumeName::parse("heron").unwrap(),
            at: UnixMillis::new(1),
            text: Prose::parse(text).unwrap(),
            images: Vec::new(),
            told: None,
        }
    }

    fn chat() -> Chat {
        let mut chat = Chat::new(project("plumage"));
        chat.add_work(work("store")).unwrap();
        chat.add_work(work("tui")).unwrap();
        chat.file(said("store", "one")).unwrap();
        chat.file(said("tui", "two")).unwrap();
        chat.file(said("store", "three")).unwrap();
        chat
    }

    #[test]
    fn a_message_is_filed_under_known_work_only() {
        let mut chat = chat();
        assert_eq!(
            chat.file(said("gui", "x")),
            Err(ChatError::UnknownWork(work_id("gui")))
        );
        assert_eq!(chat.messages(None).len(), 3);
    }

    #[test]
    fn work_is_added_once_and_only_to_its_own_project() {
        let mut chat = chat();
        assert_eq!(
            chat.add_work(work("store")),
            Err(ChatError::WorkExists(work_id("store")))
        );
        let mut elsewhere = work("gui");
        elsewhere.project = ProjectId::parse("other").unwrap();
        assert_eq!(
            chat.add_work(elsewhere),
            Err(ChatError::OtherProject {
                work: work_id("gui"),
                project: ProjectId::parse("other").unwrap(),
            })
        );
    }

    #[test]
    fn open_work_lists_what_is_not_done_with_its_waiting_question() {
        let mut chat = Chat::new(project("plumage"));
        let mut asking = work("store");
        asking.waiting = Some(QuestionId::parse("store-q1").unwrap());
        chat.add_work(asking).unwrap();
        chat.add_work(work("tui")).unwrap();
        chat.finish(&work_id("tui")).unwrap();
        let open = chat.open_work();
        assert_eq!(open.len(), 1);
        assert_eq!(open[0].id, work_id("store"));
        assert_eq!(open[0].waiting, QuestionId::parse("store-q1").ok());
        assert_eq!(
            chat.finish(&work_id("gui")),
            Err(ChatError::UnknownWork(work_id("gui")))
        );
    }

    #[test]
    fn finishing_work_drops_its_waiting_question() {
        let mut chat = Chat::new(project("plumage"));
        let mut asking = work("store");
        asking.waiting = Some(QuestionId::parse("store-q1").unwrap());
        chat.add_work(asking).unwrap();
        chat.finish(&work_id("store")).unwrap();
        assert_eq!(chat.open_work().len(), 0);
        assert_eq!(
            chat.remove_work(&work_id("store")).unwrap().work[0].waiting,
            None
        );
    }

    #[test]
    fn the_chat_reads_whole_or_filtered_by_work() {
        let chat = chat();
        assert_eq!(chat.messages(None).len(), 3);
        let store = chat.messages(Some(&work_id("store")));
        assert_eq!(store.len(), 2);
        assert_eq!(store[1].text.as_str(), "three");
        assert_eq!(chat.messages(Some(&work_id("gui"))).len(), 0);
    }

    #[test]
    fn removing_work_takes_its_messages_and_leaves_the_rest() {
        let mut chat = chat();
        let removed = chat.remove_work(&work_id("store")).unwrap();
        assert_eq!(removed.work[0].id, work_id("store"));
        assert_eq!(removed.messages.len(), 2);
        assert_eq!(chat.messages(None).len(), 1);
        assert_eq!(chat.open_work().len(), 1);
        assert_eq!(
            chat.remove_work(&work_id("store")),
            Err(ChatError::UnknownWork(work_id("store")))
        );
    }

    #[test]
    fn removing_a_project_takes_all_its_work_and_messages() {
        let removed = chat().remove_project();
        assert_eq!(removed.work.len(), 2);
        assert_eq!(removed.messages.len(), 3);
    }
}
