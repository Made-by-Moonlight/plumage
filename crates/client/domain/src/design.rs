use std::time::Duration;

use plumage_kernel::{DesignerSeen, PlumeName, Stage, Thread, UnixMillis};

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
    pub designers: Vec<DesignerSeen>,
}

pub const DESIGNER_AROUND: Duration = Duration::from_secs(90);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Designing {
    Off,
    Ready,
    Writing { by: PlumeName },
    Waiting,
    NobodyAround,
}

impl DesignView {
    pub fn thread(&self, id: &str) -> Option<&ThreadView> {
        self.threads
            .iter()
            .find(|view| view.thread.id.as_str() == id)
    }

    pub fn designing(&self, view: &ThreadView) -> Designing {
        let thread = &view.thread;
        if !thread.design_agent || thread.closed.is_some() {
            return Designing::Off;
        }
        let around = self.designers.iter().any(|seen| {
            thread.repo.as_ref().is_none_or(|repo| repo == &seen.repo)
                && self.now.since(seen.at) <= DESIGNER_AROUND
        });
        let hold = thread
            .awaited
            .as_ref()
            .map(|awaited| awaited.hold.as_ref().filter(|hold| hold.until > self.now));
        match hold {
            None if around => Designing::Ready,
            Some(Some(hold)) => Designing::Writing {
                by: hold.by.clone(),
            },
            Some(None) if around => Designing::Waiting,
            None | Some(None) => Designing::NobodyAround,
        }
    }

    pub fn waiting_questions(&self) -> usize {
        self.threads
            .iter()
            .map(|view| view.open_questions().count())
            .sum()
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use plumage_kernel::{
        Awaited, DesignerSeen, PlumeName, ReplyHold, RepoName, Thread, ThreadId, Title, UnixMillis,
    };

    use super::{DesignView, Designing, ThreadView};

    fn thread(on: bool, awaited: Option<Awaited>) -> ThreadView {
        ThreadView {
            thread: Thread {
                id: ThreadId::parse("tokens").unwrap(),
                title: Title::parse("Tokens").unwrap(),
                tags: BTreeSet::new(),
                repo: Some(RepoName::parse("plumage").unwrap()),
                reads: BTreeSet::default(),
                started_by: PlumeName::parse("ethan").unwrap(),
                started_at: UnixMillis::new(0),
                messages: Vec::new(),
                decisions: Vec::new(),
                drafts: Vec::new(),
                sent: Vec::new(),
                closed: None,
                design_agent: on,
                awaited,
                proposals: Vec::new(),
                untitled: false,
                kind: plumage_kernel::ThreadKind::Feature,
                follows: std::collections::BTreeSet::new(),
            },
            questions: Vec::new(),
        }
    }

    #[test]
    fn says_whether_a_designer_will_answer() {
        let barn = PlumeName::parse("barn").unwrap();
        let seen = |at: i64| DesignerSeen {
            plume: barn.clone(),
            repo: RepoName::parse("plumage").unwrap(),
            at: UnixMillis::new(at),
        };
        let view = |designers: Vec<DesignerSeen>| DesignView {
            now: UnixMillis::new(100_000),
            threads: Vec::new(),
            designers,
        };
        let asked = |hold: Option<ReplyHold>| {
            Some(Awaited {
                asked_at: UnixMillis::new(1),
                hold,
            })
        };
        let writing = asked(Some(ReplyHold {
            by: barn.clone(),
            since: UnixMillis::new(2),
            until: UnixMillis::new(150_000),
        }));
        for (designers, thread, designing) in [
            (vec![seen(99_000)], thread(false, None), Designing::Off),
            (vec![seen(99_000)], thread(true, None), Designing::Ready),
            (
                vec![seen(99_000)],
                thread(true, asked(None)),
                Designing::Waiting,
            ),
            (
                vec![seen(1)],
                thread(true, asked(None)),
                Designing::NobodyAround,
            ),
            (Vec::new(), thread(true, None), Designing::NobodyAround),
            (
                Vec::new(),
                thread(true, writing.clone()),
                Designing::Writing { by: barn.clone() },
            ),
        ] {
            assert_eq!(view(designers).designing(&thread), designing);
        }
    }
}
