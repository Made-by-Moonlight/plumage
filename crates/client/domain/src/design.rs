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

    pub fn longest_waiting(&self) -> Option<&ThreadView> {
        self.threads
            .iter()
            .filter_map(|view| {
                let first = view.open_questions().map(|asked| asked.question.opening.at);
                first.min().map(|at| (at, view))
            })
            .min_by_key(|(at, _)| *at)
            .map(|(_, view)| view)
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
        Awaited, Choices, DesignerSeen, ItemName, Opening, PlumeName, Question, QuestionId,
        ReplyHold, RepoName, Statement, Step, Thread, ThreadId, Title, UnixMillis,
    };

    use super::{DesignView, Designing, ThreadView};
    use crate::AskedQuestion;

    fn thread(on: bool, awaited: Option<Awaited>) -> ThreadView {
        ThreadView {
            thread: Thread {
                opened_for: None,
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
                issues: std::collections::BTreeSet::new(),
            },
            questions: Vec::new(),
        }
    }

    fn asked(item: &str, at: i64, later: Vec<plumage_kernel::Turn>) -> AskedQuestion {
        let item = ItemName::parse(item).unwrap();
        AskedQuestion {
            question: Question {
                id: QuestionId::of(&item, 1),
                item,
                opening: Opening {
                    by: PlumeName::parse("finch").unwrap(),
                    at: UnixMillis::new(at),
                    statement: Statement {
                        question: "Keep it?".parse().unwrap(),
                        why_it_matters: "It matters.".parse().unwrap(),
                        facts: "It is there.".parse().unwrap(),
                        choices: Choices::default(),
                    },
                },
                later,
            },
            title: Title::parse("Work").unwrap(),
            outcome: None,
            explainer: None,
        }
    }

    #[test]
    fn finds_the_thread_whose_question_waited_longest() {
        let named = |id: &str, questions: Vec<AskedQuestion>| ThreadView {
            thread: Thread {
                id: ThreadId::parse(id).unwrap(),
                ..thread(true, None).thread
            },
            questions,
        };
        let answered = plumage_kernel::Turn {
            by: PlumeName::parse("ana").unwrap(),
            at: UnixMillis::new(9),
            step: Step::Answered("Yes.".parse().unwrap()),
        };
        let view = DesignView {
            now: UnixMillis::new(100),
            threads: vec![
                named("quiet", Vec::new()),
                named("later", vec![asked("two", 20, Vec::new())]),
                named("settled", vec![asked("one", 1, vec![answered])]),
                named(
                    "sooner",
                    vec![
                        asked("three", 30, Vec::new()),
                        asked("four", 10, Vec::new()),
                    ],
                ),
            ],
            designers: Vec::new(),
        };
        let found = view.longest_waiting().map(|view| view.thread.id.as_str());
        assert_eq!(found, Some("sooner"));
        assert_eq!(view.waiting_questions(), 3);
        let none = DesignView {
            threads: vec![named("quiet", Vec::new())],
            ..view
        };
        assert!(none.longest_waiting().is_none());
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
