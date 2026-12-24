use std::collections::{BTreeSet, VecDeque};
use std::future::Future;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use plumage_client_app::{
    AcceptedProposal, AskedQuestion, Clock as _, DecidedQuestion, DesignApi, DesignApiError,
    NewThread, ProposalAcceptance, ReplacedDraft, SentDrafts, ThreadView, Threads,
};
use plumage_kernel::{
    AnswerText, Awaited, Closing, Decision, DecisionId, DesignerSeen, DraftItem, Handled, ItemName,
    Message, PlumeName, Proposal, ProposalId, Prose, QuestionId, Recorded, Ruling, SentItem, Stage,
    Step, Thread, ThreadFiling, ThreadId, ThreadKind, Title, UnixMillis,
};

use crate::FakeClock;

#[derive(Debug, Default)]
struct State {
    clock: FakeClock,
    threads: Vec<ThreadView>,
    designers: Vec<DesignerSeen>,
    planned: VecDeque<DesignApiError>,
    calls: Vec<&'static str>,
}

impl State {
    fn called(&mut self, call: &'static str) -> Result<UnixMillis, DesignApiError> {
        self.calls.push(call);
        match self.planned.pop_front() {
            Some(error) => Err(error),
            None => Ok(self.clock.now()),
        }
    }

    fn view(&mut self, id: &ThreadId) -> Result<&mut ThreadView, DesignApiError> {
        self.threads
            .iter_mut()
            .find(|view| &view.thread.id == id)
            .ok_or(DesignApiError::ThreadNotFound)
    }

    fn open(&mut self, id: &ThreadId) -> Result<&mut Thread, DesignApiError> {
        let thread = &mut self.view(id)?.thread;
        match &thread.closed {
            Some(closing) => Err(DesignApiError::ThreadClosed {
                by: closing.by.clone(),
            }),
            None => Ok(thread),
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct FakeDesignApi(Arc<Mutex<State>>);

impl FakeDesignApi {
    pub fn new(clock: &FakeClock) -> Self {
        let state = State {
            clock: clock.clone(),
            ..State::default()
        };
        Self(Arc::new(Mutex::new(state)))
    }

    pub fn fail_next(&self, error: DesignApiError) {
        self.state().planned.push_back(error);
    }

    pub fn calls(&self) -> Vec<&'static str> {
        self.state().calls.clone()
    }

    pub fn asked_in(&self, id: &ThreadId, asked: AskedQuestion) {
        let mut state = self.state();
        if let Ok(view) = state.view(id) {
            view.questions.push(asked);
        }
    }

    pub fn thread(&self, id: &ThreadId) -> Option<Thread> {
        let state = self.state();
        state
            .threads
            .iter()
            .find(|view| &view.thread.id == id)
            .map(|view| view.thread.clone())
    }

    pub fn designer_seen(&self, seen: DesignerSeen) {
        let mut state = self.state();
        state.designers.retain(|known| known.plume != seen.plume);
        state.designers.push(seen);
        state.designers.sort_by(|a, b| a.plume.cmp(&b.plume));
    }

    pub fn proposed(
        &self,
        id: &ThreadId,
        by: &PlumeName,
        ruling: Option<Ruling>,
        drafts: Vec<DraftItem>,
    ) -> Result<ProposalId, DesignApiError> {
        let mut state = self.state();
        let at = state.clock.now();
        let thread = state.open(id)?;
        let proposal = thread.next_proposal();
        let carried = ruling.as_ref().map(|_| thread.next_decision());
        thread.proposals.push(Proposal {
            id: proposal.clone(),
            by: by.clone(),
            at,
            ruling,
            drafts: drafts
                .into_iter()
                .map(|draft| DraftItem {
                    decision: carried.clone().unwrap_or(draft.decision.clone()),
                    ..draft
                })
                .collect(),
            threads: Vec::new(),
            repos: Vec::new(),
            handled: None,
            refused: None,
        });
        Ok(proposal)
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[derive(Clone, Copy)]
enum Handling<'a> {
    Accept(&'a ProposalAcceptance),
    PutAside,
}

fn recorded(by: &PlumeName, at: UnixMillis, ruling: &Ruling) -> Recorded {
    Recorded {
        by: by.clone(),
        at,
        ruling: ruling.clone(),
    }
}

fn decided(
    thread: &mut Thread,
    by: &PlumeName,
    at: UnixMillis,
    ruling: &Ruling,
    answers: Option<QuestionId>,
) -> Decision {
    let decision = Decision {
        id: thread.next_decision(),
        answers,
        first: recorded(by, at, ruling),
        edits: Vec::new(),
    };
    thread.decisions.push(decision.clone());
    decision
}

impl FakeDesignApi {
    fn threads_now(&self) -> Result<Threads, DesignApiError> {
        let mut state = self.state();
        let now = state.called("threads")?;
        let mut threads = state.threads.clone();
        threads.sort_by_key(|view| {
            (
                view.thread.closed.is_some(),
                std::cmp::Reverse(view.thread.last_active()),
            )
        });
        let designers = state.designers.clone();
        Ok(Threads {
            now,
            threads,
            designers,
        })
    }

    fn start_thread_now(&self, new: &NewThread) -> Result<Thread, DesignApiError> {
        let mut state = self.state();
        let at = state.called("start_thread")?;
        let taken = |id: &ThreadId| state.threads.iter().any(|view| &view.thread.id == id);
        let title = new
            .title
            .clone()
            .unwrap_or_else(|| Title::from_words(new.first.as_ref().map_or("", Prose::as_str)));
        let id = (1..=u32::MAX)
            .map(|number| ThreadId::from_title(title.as_str(), number))
            .find(|id| !taken(id))
            .unwrap_or_else(|| ThreadId::from_title(title.as_str(), 1));
        let thread = Thread {
            opened_for: None,
            id,
            untitled: new.title.is_none(),
            title,
            tags: new.tags.iter().cloned().collect(),
            repo: new.repo.clone(),
            reads: new.reads.iter().cloned().collect(),
            started_by: new.by.clone(),
            started_at: at,
            messages: new
                .first
                .iter()
                .map(|text| Message {
                    by: new.by.clone(),
                    at,
                    text: text.clone(),
                    designer: false,
                })
                .collect(),
            decisions: Vec::new(),
            drafts: Vec::new(),
            sent: Vec::new(),
            closed: None,
            design_agent: true,
            awaited: new.first.is_some().then_some(Awaited {
                asked_at: at,
                hold: None,
            }),
            proposals: Vec::new(),
            kind: ThreadKind::Feature,
            follows: new.follows.iter().cloned().collect(),
            issues: BTreeSet::new(),
        };
        state.threads.push(ThreadView {
            thread: thread.clone(),
            questions: Vec::new(),
        });
        Ok(thread)
    }

    fn say_now(
        &self,
        id: &ThreadId,
        by: &PlumeName,
        text: &Prose,
    ) -> Result<Thread, DesignApiError> {
        let mut state = self.state();
        let at = state.called("say")?;
        let thread = state.open(id)?;
        thread.messages.push(Message {
            by: by.clone(),
            at,
            text: text.clone(),
            designer: false,
        });
        if thread.design_agent {
            thread.awaited = Some(Awaited {
                asked_at: at,
                hold: None,
            });
        }
        Ok(thread.clone())
    }

    fn close_now(
        &self,
        id: &ThreadId,
        by: &PlumeName,
        reopen: bool,
    ) -> Result<Thread, DesignApiError> {
        let mut state = self.state();
        let at = state.called("close")?;
        let thread = &mut state.view(id)?.thread;
        thread.closed = match (reopen, thread.closed.take()) {
            (true, _) => None,
            (false, Some(closing)) => Some(closing),
            (false, None) => Some(Closing { by: by.clone(), at }),
        };
        Ok(thread.clone())
    }

    fn file_now(&self, id: &ThreadId, filing: &ThreadFiling) -> Result<Thread, DesignApiError> {
        let mut state = self.state();
        state.called("file")?;
        let thread = state.open(id)?;
        *thread = filing.applied_to(thread);
        Ok(thread.clone())
    }

    fn record_decision_now(
        &self,
        id: &ThreadId,
        by: &PlumeName,
        ruling: &Ruling,
    ) -> Result<Decision, DesignApiError> {
        let mut state = self.state();
        let at = state.called("record_decision")?;
        Ok(decided(state.open(id)?, by, at, ruling, None))
    }

    fn edit_decision_now(
        &self,
        id: &DecisionId,
        by: &PlumeName,
        ruling: &Ruling,
    ) -> Result<Decision, DesignApiError> {
        let mut state = self.state();
        let at = state.called("edit_decision")?;
        let thread = &mut state
            .view(id.thread())
            .map_err(|_missing| DesignApiError::DecisionNotFound)?
            .thread;
        let decision = thread
            .decisions
            .iter_mut()
            .find(|decision| &decision.id == id)
            .ok_or(DesignApiError::DecisionNotFound)?;
        decision.edits.push(recorded(by, at, ruling));
        Ok(decision.clone())
    }

    fn draft_now(&self, id: &ThreadId, draft: &DraftItem) -> Result<Thread, DesignApiError> {
        let mut state = self.state();
        state.called("draft")?;
        let thread = state.open(id)?;
        if thread.kind == ThreadKind::BigPicture {
            return Err(DesignApiError::BigPicture);
        }
        if thread.decision(&draft.decision).is_none() {
            return Err(DesignApiError::UnknownDecision(draft.decision.clone()));
        }
        if thread.sent.iter().any(|sent| sent.draft.name == draft.name) {
            return Err(DesignApiError::DraftSent(draft.name.clone()));
        }
        thread.drafts.retain(|kept| kept.name != draft.name);
        thread.drafts.push(draft.clone());
        Ok(thread.clone())
    }

    fn discard_now(&self, id: &ThreadId, name: &ItemName) -> Result<Thread, DesignApiError> {
        let mut state = self.state();
        state.called("discard")?;
        let thread = state.open(id)?;
        if thread.sent.iter().any(|sent| &sent.draft.name == name) {
            return Err(DesignApiError::DraftSent(name.clone()));
        }
        let before = thread.drafts.len();
        thread.drafts.retain(|kept| &kept.name != name);
        if thread.drafts.len() == before {
            return Err(DesignApiError::DraftNotFound(name.clone()));
        }
        Ok(thread.clone())
    }

    fn send_now(&self, id: &ThreadId, by: &PlumeName) -> Result<SentDrafts, DesignApiError> {
        let mut state = self.state();
        let at = state.called("send")?;
        let thread = state.open(id)?;
        if thread.drafts.is_empty() && thread.sent.is_empty() {
            return Err(DesignApiError::NothingToSend);
        }
        let drafts = std::mem::take(&mut thread.drafts);
        let items = drafts.iter().map(|draft| draft.name.clone()).collect();
        thread.sent.extend(drafts.into_iter().map(|draft| SentItem {
            draft,
            by: by.clone(),
            at,
        }));
        Ok(SentDrafts {
            thread: thread.clone(),
            items,
        })
    }

    fn switch_now(&self, id: &ThreadId, on: bool) -> Result<Thread, DesignApiError> {
        let mut state = self.state();
        let at = state.called("switch_design_agent")?;
        let thread = state.open(id)?;
        thread.design_agent = on;
        thread.awaited = match thread.messages.last() {
            Some(last) if on && !last.designer => Some(Awaited {
                asked_at: at,
                hold: None,
            }),
            Some(_) | None => None,
        };
        Ok(thread.clone())
    }

    fn handle_now(
        &self,
        id: &ProposalId,
        by: &PlumeName,
        handling: Handling<'_>,
    ) -> Result<Thread, DesignApiError> {
        let mut state = self.state();
        let at = state.called(match handling {
            Handling::Accept(_) => "accept_proposal",
            Handling::PutAside => "discard_proposal",
        })?;
        let thread = state.open(id.thread())?;
        if thread.designers().contains(by) {
            return Err(DesignApiError::OnlyProposes { by: by.clone() });
        }
        let proposal = thread
            .proposal(id)
            .cloned()
            .ok_or(DesignApiError::ProposalNotFound)?;
        if let Some(handled) = &proposal.handled {
            return Err(DesignApiError::ProposalHandled {
                by: handled.by.clone(),
                accepted: handled.accepted,
            });
        }
        let mut splits = Vec::new();
        if let Handling::Accept(acceptance) = handling {
            let decision_of = |draft: &DraftItem| {
                proposal
                    .ruling
                    .as_ref()
                    .map_or_else(|| draft.decision.clone(), |_| thread.next_decision())
            };
            let replaced: Vec<ReplacedDraft> = thread
                .drafts
                .iter()
                .filter(|old| {
                    proposal
                        .drafts
                        .iter()
                        .any(|new| new.name == old.name && decision_of(new) != old.decision)
                })
                .map(|old| ReplacedDraft {
                    name: old.name.clone(),
                    decision: old.decision.clone(),
                })
                .collect();
            if !replaced.is_empty() && !acceptance.replace {
                return Err(DesignApiError::ReplacesOtherDecision(replaced));
            }
            let edited = acceptance.edited.as_ref();
            let carried = proposal
                .ruling
                .as_ref()
                .map(|ruling| decided(thread, by, at, edited.unwrap_or(ruling), None).id);
            for split in &proposal.threads {
                splits.push(NewThread {
                    title: Some(split.title.clone()),
                    tags: Vec::new(),
                    repo: None,
                    reads: Vec::new(),
                    by: by.clone(),
                    first: Some(split.about.clone()),
                    follows: split.follows.iter().chain(&carried).cloned().collect(),
                });
            }
            for draft in &proposal.drafts {
                let decision = carried.clone().unwrap_or(draft.decision.clone());
                let filed = acceptance
                    .labels
                    .iter()
                    .find_map(|labels| labels.on(draft))
                    .unwrap_or_else(|| draft.clone());
                thread.drafts.retain(|kept| kept.name != draft.name);
                thread.sent.push(SentItem {
                    draft: DraftItem { decision, ..filed },
                    by: by.clone(),
                    at,
                });
            }
        }
        if let Some(kept) = thread.proposals.iter_mut().find(|kept| &kept.id == id) {
            kept.handled = Some(Handled {
                by: by.clone(),
                at,
                accepted: matches!(handling, Handling::Accept(_)),
            });
        }
        let handled = thread.clone();
        drop(state);
        for split in &splits {
            self.start_thread_now(split)?;
        }
        Ok(handled)
    }

    fn open_big_picture_now(&self, by: &PlumeName) -> Result<Thread, DesignApiError> {
        let mut state = self.state();
        let at = state.called("open_big_picture")?;
        let standing = state
            .threads
            .iter()
            .find(|view| view.thread.kind == ThreadKind::BigPicture);
        if let Some(standing) = standing {
            return Ok(standing.thread.clone());
        }
        let thread = Thread {
            opened_for: None,
            id: ThreadId::from_title("big picture", 1),
            title: Title::from_words("The big picture"),
            tags: BTreeSet::new(),
            repo: None,
            reads: BTreeSet::new(),
            started_by: by.clone(),
            started_at: at,
            messages: Vec::new(),
            decisions: Vec::new(),
            drafts: Vec::new(),
            sent: Vec::new(),
            closed: None,
            design_agent: true,
            awaited: None,
            proposals: Vec::new(),
            untitled: false,
            kind: ThreadKind::BigPicture,
            follows: BTreeSet::new(),
            issues: BTreeSet::new(),
        };
        state.threads.push(ThreadView {
            thread: thread.clone(),
            questions: Vec::new(),
        });
        Ok(thread)
    }

    fn decide_question_now(
        &self,
        id: &QuestionId,
        by: &PlumeName,
        answer: &AnswerText,
        ruling: &Ruling,
    ) -> Result<DecidedQuestion, DesignApiError> {
        let mut state = self.state();
        let at = state.called("decide_question")?;
        let view = state
            .threads
            .iter_mut()
            .find(|view| view.questions.iter().any(|asked| &asked.question.id == id))
            .ok_or(DesignApiError::NotFromAThread)?;
        if let Some(closing) = &view.thread.closed {
            return Err(DesignApiError::ThreadClosed {
                by: closing.by.clone(),
            });
        }
        let asked = view
            .questions
            .iter_mut()
            .find(|asked| &asked.question.id == id)
            .ok_or(DesignApiError::QuestionNotFound)?;
        match asked.question.stage() {
            Stage::Settled(_) => {
                return Err(DesignApiError::AlreadyAnswered { by: by.clone() });
            }
            Stage::AwaitsPerson | Stage::AwaitsPlume { .. } => {}
        }
        asked.question = asked
            .question
            .followed_by(by, at, Step::Answered(answer.clone()));
        let question = asked.question.clone();
        let decision = decided(&mut view.thread, by, at, ruling, Some(id.clone()));
        Ok(DecidedQuestion {
            question,
            thread: view.thread.id.clone(),
            decision,
        })
    }
}

impl DesignApi for FakeDesignApi {
    fn switch_design_agent(
        &self,
        id: &ThreadId,
        on: bool,
    ) -> impl Future<Output = Result<Thread, DesignApiError>> + Send {
        std::future::ready(self.switch_now(id, on))
    }

    fn accept_proposal(
        &self,
        id: &ProposalId,
        acceptance: &ProposalAcceptance,
    ) -> impl Future<Output = Result<AcceptedProposal, DesignApiError>> + Send {
        let accepted = self
            .handle_now(id, &acceptance.by, Handling::Accept(acceptance))
            .map(|thread| AcceptedProposal {
                items: thread
                    .proposal(id)
                    .map_or_else(Default::default, |proposal| {
                        proposal.drafts.iter().map(|d| d.name.clone()).collect()
                    }),
                thread,
            });
        std::future::ready(accepted)
    }

    fn discard_proposal(
        &self,
        id: &ProposalId,
        by: &PlumeName,
    ) -> impl Future<Output = Result<Thread, DesignApiError>> + Send {
        std::future::ready(self.handle_now(id, by, Handling::PutAside))
    }

    fn threads(&self) -> impl Future<Output = Result<Threads, DesignApiError>> + Send {
        std::future::ready(self.threads_now())
    }

    fn open_big_picture(
        &self,
        by: &PlumeName,
    ) -> impl Future<Output = Result<Thread, DesignApiError>> + Send {
        std::future::ready(self.open_big_picture_now(by))
    }

    fn start_thread(
        &self,
        new: &NewThread,
    ) -> impl Future<Output = Result<Thread, DesignApiError>> + Send {
        std::future::ready(self.start_thread_now(new))
    }

    fn say(
        &self,
        id: &ThreadId,
        by: &PlumeName,
        text: &Prose,
    ) -> impl Future<Output = Result<Thread, DesignApiError>> + Send {
        std::future::ready(self.say_now(id, by, text))
    }

    fn close(
        &self,
        id: &ThreadId,
        by: &PlumeName,
        reopen: bool,
    ) -> impl Future<Output = Result<Thread, DesignApiError>> + Send {
        std::future::ready(self.close_now(id, by, reopen))
    }

    fn file(
        &self,
        id: &ThreadId,
        filing: &ThreadFiling,
    ) -> impl Future<Output = Result<Thread, DesignApiError>> + Send {
        std::future::ready(self.file_now(id, filing))
    }

    fn record_decision(
        &self,
        id: &ThreadId,
        by: &PlumeName,
        ruling: &Ruling,
    ) -> impl Future<Output = Result<Decision, DesignApiError>> + Send {
        std::future::ready(self.record_decision_now(id, by, ruling))
    }

    fn edit_decision(
        &self,
        id: &DecisionId,
        by: &PlumeName,
        ruling: &Ruling,
    ) -> impl Future<Output = Result<Decision, DesignApiError>> + Send {
        std::future::ready(self.edit_decision_now(id, by, ruling))
    }

    fn draft(
        &self,
        id: &ThreadId,
        draft: &DraftItem,
    ) -> impl Future<Output = Result<Thread, DesignApiError>> + Send {
        std::future::ready(self.draft_now(id, draft))
    }

    fn discard(
        &self,
        id: &ThreadId,
        name: &ItemName,
    ) -> impl Future<Output = Result<Thread, DesignApiError>> + Send {
        std::future::ready(self.discard_now(id, name))
    }

    fn send(
        &self,
        id: &ThreadId,
        by: &PlumeName,
    ) -> impl Future<Output = Result<SentDrafts, DesignApiError>> + Send {
        std::future::ready(self.send_now(id, by))
    }

    fn decide_question(
        &self,
        id: &QuestionId,
        by: &PlumeName,
        answer: &AnswerText,
        ruling: &Ruling,
    ) -> impl Future<Output = Result<DecidedQuestion, DesignApiError>> + Send {
        std::future::ready(self.decide_question_now(id, by, answer, ruling))
    }
}
