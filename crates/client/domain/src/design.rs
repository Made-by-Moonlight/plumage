use plumage_kernel::{Stage, Thread, UnixMillis};

use crate::AskedQuestion;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThreadView {
    pub thread: Thread,
    pub questions: Vec<AskedQuestion>,
}

impl ThreadView {
    pub fn is_open(&self) -> bool {
        self.thread.closed.is_none()
    }

    pub fn open_questions(&self) -> impl Iterator<Item = &AskedQuestion> {
        self.questions
            .iter()
            .filter(|asked| matches!(asked.question.stage(), Stage::AwaitsPerson))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DesignView {
    pub now: UnixMillis,
    pub threads: Vec<ThreadView>,
}

impl DesignView {
    pub fn thread(&self, id: &str) -> Option<&ThreadView> {
        self.threads
            .iter()
            .find(|view| view.thread.id.as_str() == id)
    }

    pub fn waiting_questions(&self) -> usize {
        self.threads
            .iter()
            .map(|view| view.open_questions().count())
            .sum()
    }
}
