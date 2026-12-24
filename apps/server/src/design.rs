use std::sync::Arc;

use plumage_backend_app::{
    AcceptProposal, Accepting, ChatStore, Clock, CloseThread, DecideQuestion, DiscardDraft,
    DiscardProposal, DraftWork, EditDecision, FileThread, ItemStore, KeepReply, ListThreads,
    NewThread, OpenBigPicture, PresenceStore, RecordDecision, ReplyInThread, SayInThread,
    SendDrafts, StartThread, SwitchDesignAgent, TakeReply, ThreadStore, ThreadView,
};
use plumage_backend_domain::{DefaultChecks, Lease, Proposed};
use plumage_kernel::{
    AnswerText, CheckCommand, DecisionId, DesignerSeen, DraftItem, DraftLabels, IssueRef, ItemName,
    Line, Outcome, PlumeName, Proposal, ProposalId, ProposedRepo, ProposedThread, Prose,
    QuestionId, RepoName, Tag, Thread, ThreadFiling, ThreadId, ThreadKind, Title,
};
use plumage_protocol::design::v1 as pb;
use plumage_protocol::design::v1::design_service_server::DesignService;
use tonic::{Request, Response, Status};

use crate::status;
use crate::wire::{self, Reader, text, texts};

pub struct DesignHandler<S, C> {
    store: Arc<S>,
    clock: Arc<C>,
    default_checks: DefaultChecks,
    lease: Lease,
}

impl<S: ThreadStore, C> DesignHandler<S, C> {
    async fn file(&self, id: &ThreadId, filing: &ThreadFiling) -> Result<Thread, Status> {
        FileThread {
            store: &*self.store,
        }
        .run(id, filing)
        .await
        .map_err(|error| status::file_thread(&error))
    }
}

impl<S, C> DesignHandler<S, C> {
    pub fn new(store: Arc<S>, clock: Arc<C>, default_checks: DefaultChecks, lease: Lease) -> Self {
        Self {
            store,
            clock,
            default_checks,
            lease,
        }
    }
}

fn draft_item(draft: &DraftItem) -> pb::DraftItem {
    pb::DraftItem {
        name: draft.name.to_string(),
        title: draft.title.as_str().to_owned(),
        decision: draft.decision.to_string(),
        tags: texts(&draft.tags),
        outcome: draft.outcome.to_string(),
        why: text(draft.why.as_ref()),
        repo: text(draft.repo.as_ref()),
        checks: texts(&draft.checks),
        paths: texts(&draft.paths),
        out_of_scope: texts(&draft.out_of_scope),
        needs: texts(&draft.needs),
        reads: texts(&draft.reads),
        issues: texts(&draft.issues),
        priority: draft.priority,
    }
}

pub fn thread(thread: &Thread) -> pb::Thread {
    pb::Thread {
        id: thread.id.to_string(),
        title: thread.title.as_str().to_owned(),
        tags: texts(&thread.tags),
        repo: text(thread.repo.as_ref()),
        reads: texts(&thread.reads),
        issues: texts(&thread.issues),
        started_by: thread.started_by.to_string(),
        started_at_ms: thread.started_at.get(),
        messages: thread
            .messages
            .iter()
            .map(|message| pb::Message {
                by: message.by.to_string(),
                at_ms: message.at.get(),
                text: message.text.to_string(),
                designer: message.designer,
            })
            .collect(),
        decisions: thread.decisions.iter().map(wire::decision).collect(),
        drafts: thread.drafts.iter().map(draft_item).collect(),
        sent: thread
            .sent
            .iter()
            .map(|sent| pb::SentItem {
                draft: Some(draft_item(&sent.draft)),
                by: sent.by.to_string(),
                at_ms: sent.at.get(),
            })
            .collect(),
        closed: thread.closed.as_ref().map(|closing| pb::Closing {
            by: closing.by.to_string(),
            at_ms: closing.at.get(),
        }),
        design_agent: thread.design_agent,
        awaited: thread.awaited.as_ref().map(|awaited| {
            let hold = awaited.hold.as_ref();
            pb::Awaited {
                asked_at_ms: awaited.asked_at.get(),
                held_by: hold.map_or_else(Default::default, |hold| hold.by.to_string()),
                held_since_ms: hold.map_or_else(Default::default, |hold| hold.since.get()),
                held_until_ms: hold.map_or_else(Default::default, |hold| hold.until.get()),
            }
        }),
        proposals: thread.proposals.iter().map(proposal).collect(),
        untitled: thread.untitled,
        kind: match thread.kind {
            ThreadKind::Feature => pb::ThreadKind::Unspecified,
            ThreadKind::BigPicture => pb::ThreadKind::BigPicture,
        }
        .into(),
        follows: texts(&thread.follows),
        opened_for: thread
            .opened_for
            .as_ref()
            .map_or_else(Default::default, ToString::to_string),
    }
}

fn proposal(proposal: &Proposal) -> pb::Proposal {
    let handled = proposal.handled.as_ref();
    let refused = proposal.refused.as_ref();
    pb::Proposal {
        id: proposal.id.to_string(),
        by: proposal.by.to_string(),
        at_ms: proposal.at.get(),
        ruling: proposal.ruling.as_ref().map(wire::ruling),
        drafts: proposal.drafts.iter().map(draft_item).collect(),
        threads: proposal
            .threads
            .iter()
            .map(|split| pb::ProposedThread {
                title: split.title.as_str().to_owned(),
                about: split.about.to_string(),
                follows: texts(&split.follows),
            })
            .collect(),
        repos: proposal
            .repos
            .iter()
            .map(|repo| pb::ProposedRepo {
                name: repo.name.to_string(),
                remote: repo.remote.as_str().to_owned(),
            })
            .collect(),
        handled_by: handled.map_or_else(Default::default, |it| it.by.to_string()),
        handled_at_ms: handled.map_or_else(Default::default, |it| it.at.get()),
        accepted: handled.is_some_and(|it| it.accepted),
        refused_by: refused.map_or_else(Default::default, |it| it.by.to_string()),
        refused_at_ms: refused.map_or_else(Default::default, |it| it.at.get()),
        refusal: refused.map_or_else(Default::default, |it| it.reason.to_string()),
    }
}

fn draft_labels(reader: &mut Reader, raw: &pb::DraftLabels) -> Option<DraftLabels> {
    let name = reader.one("labels.name", ItemName::parse(&raw.name));
    let tags = reader.many("labels.tags", &raw.tags, Tag::parse);
    let repo = reader.optional("labels.repo", &raw.repo, RepoName::parse);
    let reads = reader.many("labels.reads", &raw.reads, RepoName::parse);
    Some(DraftLabels {
        name: name?,
        tags,
        repo,
        reads,
    })
}

fn designer(seen: &DesignerSeen) -> pb::Designer {
    pb::Designer {
        plume: seen.plume.to_string(),
        repo: seen.repo.to_string(),
        seen_ms: seen.at.get(),
    }
}

fn view(view: &ThreadView) -> pb::ThreadView {
    pb::ThreadView {
        thread: Some(thread(&view.thread)),
        questions: view.questions.iter().map(wire::asked).collect(),
    }
}

fn invalid(reader: &Reader) -> Status {
    status::invalid(&reader.violations)
}

fn new_thread(request: &pb::StartThreadRequest) -> Result<NewThread, Status> {
    let mut reader = Reader::default();
    let title = reader.optional("title", &request.title, Title::parse);
    let tags = reader.many("tags", &request.tags, Tag::parse);
    let repo = reader.optional("repo", &request.repo, RepoName::parse);
    let reads = reader.many("reads", &request.reads, RepoName::parse);
    let by = reader.one("by", PlumeName::parse(&request.by));
    let follows = reader.many("follows", &request.follows, DecisionId::parse);
    let first = if title.is_some() || !request.title.trim().is_empty() {
        reader.optional("text", &request.text, Prose::parse)
    } else {
        reader.one("text", Prose::parse(&request.text))
    };
    match by {
        Some(by) if reader.violations.is_empty() => Ok(NewThread {
            title,
            tags,
            repo,
            reads,
            by,
            first,
            follows,
        }),
        Some(_) | None => Err(invalid(&reader)),
    }
}

fn proposed_thread(reader: &mut Reader, raw: &pb::ProposedThread) -> Option<ProposedThread> {
    let title = reader.one("threads.title", Title::parse(&raw.title));
    let about = reader.one("threads.about", Prose::parse(&raw.about));
    let follows = reader.many("threads.follows", &raw.follows, DecisionId::parse);
    Some(ProposedThread {
        title: title?,
        about: about?,
        follows,
    })
}

fn proposed_repo(reader: &mut Reader, raw: &pb::ProposedRepo) -> Option<ProposedRepo> {
    let name = reader.one("repos.name", RepoName::parse(&raw.name));
    let remote = reader.one("repos.remote", Line::parse(&raw.remote));
    Some(ProposedRepo {
        name: name?,
        remote: remote?,
    })
}

fn thread_and_by(reader: &mut Reader, id: &str, by: &str) -> (Option<ThreadId>, Option<PlumeName>) {
    (
        reader.one("id", ThreadId::parse(id)),
        reader.one("by", PlumeName::parse(by)),
    )
}

fn draft(reader: &mut Reader, raw: Option<&pb::DraftItem>) -> Option<DraftItem> {
    proposed_draft(reader, raw, None)
}

fn proposed_draft(
    reader: &mut Reader,
    raw: Option<&pb::DraftItem>,
    carries_out: Option<&DecisionId>,
) -> Option<DraftItem> {
    let missing = pb::DraftItem::default();
    let raw = raw.unwrap_or(&missing);
    let name = reader.one("draft.name", ItemName::parse(&raw.name));
    let title = reader.one("draft.title", Title::parse(&raw.title));
    let decision = match carries_out {
        Some(decision) if raw.decision.is_empty() => Some(decision.clone()),
        Some(_) | None => reader.one("draft.decision", DecisionId::parse(&raw.decision)),
    };
    let tags = reader.many("draft.tags", &raw.tags, Tag::parse);
    let outcome = reader.one("draft.outcome", Outcome::parse(&raw.outcome));
    let why = reader.optional("draft.why", &raw.why, Prose::parse);
    let repo = reader.optional("draft.repo", &raw.repo, RepoName::parse);
    let checks = reader.many("draft.checks", &raw.checks, CheckCommand::parse);
    let paths = reader.many("draft.paths", &raw.paths, Line::parse);
    let out_of_scope = reader.many("draft.out_of_scope", &raw.out_of_scope, Line::parse);
    let needs = reader.many("draft.needs", &raw.needs, ItemName::parse);
    let reads = reader.many("draft.reads", &raw.reads, RepoName::parse);
    let issues = reader.many("draft.issues", &raw.issues, IssueRef::parse);
    Some(DraftItem {
        name: name?,
        title: title?,
        decision: decision?,
        tags,
        outcome: outcome?,
        why,
        repo,
        checks,
        paths,
        out_of_scope,
        reads,
        needs,
        issues,
        priority: raw.priority,
    })
}

#[tonic::async_trait]
impl<S, C> DesignService for DesignHandler<S, C>
where
    S: ItemStore + ThreadStore + ChatStore + PresenceStore + 'static,
    C: Clock + 'static,
{
    async fn list_threads(
        &self,
        _request: Request<pb::ListThreadsRequest>,
    ) -> Result<Response<pb::ListThreadsResponse>, Status> {
        let threads = ListThreads {
            store: &*self.store,
            clock: &*self.clock,
        }
        .run()
        .await
        .map_err(|error| status::list_threads(&error))?;
        Ok(Response::new(pb::ListThreadsResponse {
            now_ms: threads.now.get(),
            threads: threads.threads.iter().map(view).collect(),
            designers: threads.designers.iter().map(designer).collect(),
        }))
    }

    async fn open_big_picture(
        &self,
        request: Request<pb::OpenBigPictureRequest>,
    ) -> Result<Response<pb::OpenBigPictureResponse>, Status> {
        let mut reader = Reader::default();
        let Some(by) = reader.one("by", PlumeName::parse(&request.get_ref().by)) else {
            return Err(invalid(&reader));
        };
        let opened = OpenBigPicture {
            store: &*self.store,
            clock: &*self.clock,
        }
        .run(&by)
        .await
        .map_err(|error| status::open_big_picture(&error))?;
        Ok(Response::new(pb::OpenBigPictureResponse {
            thread: Some(thread(&opened)),
        }))
    }

    async fn start_thread(
        &self,
        request: Request<pb::StartThreadRequest>,
    ) -> Result<Response<pb::StartThreadResponse>, Status> {
        let new = new_thread(request.get_ref())?;
        let started = StartThread {
            store: &*self.store,
            clock: &*self.clock,
        }
        .run(new)
        .await
        .map_err(|error| status::start_thread(&error))?;
        Ok(Response::new(pb::StartThreadResponse {
            thread: Some(thread(&started)),
        }))
    }

    async fn say_in_thread(
        &self,
        request: Request<pb::SayInThreadRequest>,
    ) -> Result<Response<pb::SayInThreadResponse>, Status> {
        let request = request.get_ref();
        let mut reader = Reader::default();
        let (id, by) = thread_and_by(&mut reader, &request.id, &request.by);
        let said = reader.one("text", Prose::parse(&request.text));
        let (Some(id), Some(by), Some(said)) = (id, by, said) else {
            return Err(invalid(&reader));
        };
        let written = SayInThread {
            store: &*self.store,
            clock: &*self.clock,
        }
        .run(&id, &by, &said)
        .await
        .map_err(|error| status::say_in_thread(&error))?;
        Ok(Response::new(pb::SayInThreadResponse {
            thread: Some(thread(&written)),
        }))
    }

    async fn close_thread(
        &self,
        request: Request<pb::CloseThreadRequest>,
    ) -> Result<Response<pb::CloseThreadResponse>, Status> {
        let request = request.get_ref();
        let mut reader = Reader::default();
        let (Some(id), Some(by)) = thread_and_by(&mut reader, &request.id, &request.by) else {
            return Err(invalid(&reader));
        };
        let changed = CloseThread {
            store: &*self.store,
            clock: &*self.clock,
        }
        .run(&id, &by, !request.reopen)
        .await
        .map_err(|error| status::close_thread(&error))?;
        Ok(Response::new(pb::CloseThreadResponse {
            thread: Some(thread(&changed)),
        }))
    }

    async fn set_thread_reads(
        &self,
        request: Request<pb::SetThreadReadsRequest>,
    ) -> Result<Response<pb::SetThreadReadsResponse>, Status> {
        let request = request.get_ref();
        let mut reader = Reader::default();
        let id = reader.one("id", ThreadId::parse(&request.id));
        let reads = reader.many("reads", &request.reads, RepoName::parse);
        let Some(id) = id.filter(|_| reader.violations.is_empty()) else {
            return Err(invalid(&reader));
        };
        let filing = ThreadFiling {
            reads: Some(reads),
            ..ThreadFiling::default()
        };
        let changed = self.file(&id, &filing).await?;
        Ok(Response::new(pb::SetThreadReadsResponse {
            thread: Some(thread(&changed)),
        }))
    }

    async fn file_thread(
        &self,
        request: Request<pb::FileThreadRequest>,
    ) -> Result<Response<pb::FileThreadResponse>, Status> {
        let request = request.get_ref();
        let mut reader = Reader::default();
        let id = reader.one("id", ThreadId::parse(&request.id));
        let filing = ThreadFiling {
            title: reader.optional("title", &request.title, Title::parse),
            tags: request
                .tags
                .as_ref()
                .map(|tags| reader.many("tags", &tags.names, Tag::parse)),
            repo: request
                .repo
                .as_ref()
                .map(|repo| reader.optional("repo", repo, RepoName::parse)),
            reads: request
                .reads
                .as_ref()
                .map(|reads| reader.many("reads", &reads.names, RepoName::parse)),
            issues: request
                .issues
                .as_ref()
                .map(|issues| reader.many("issues", &issues.names, IssueRef::parse)),
        };
        let Some(id) = id.filter(|_| reader.violations.is_empty()) else {
            return Err(invalid(&reader));
        };
        let changed = self.file(&id, &filing).await?;
        Ok(Response::new(pb::FileThreadResponse {
            thread: Some(thread(&changed)),
        }))
    }

    async fn record_decision(
        &self,
        request: Request<pb::RecordDecisionRequest>,
    ) -> Result<Response<pb::RecordDecisionResponse>, Status> {
        let request = request.get_ref();
        let mut reader = Reader::default();
        let (id, by) = thread_and_by(&mut reader, &request.id, &request.by);
        let ruling = reader.ruling(request.ruling.as_ref());
        let (Some(id), Some(by), Some(ruling)) = (id, by, ruling) else {
            return Err(invalid(&reader));
        };
        if !reader.violations.is_empty() {
            return Err(invalid(&reader));
        }
        let decision = RecordDecision {
            store: &*self.store,
            clock: &*self.clock,
        }
        .run(&id, &by, &ruling)
        .await
        .map_err(|error| status::record_decision(&error))?;
        Ok(Response::new(pb::RecordDecisionResponse {
            decision: Some(wire::decision(&decision)),
        }))
    }

    async fn edit_decision(
        &self,
        request: Request<pb::EditDecisionRequest>,
    ) -> Result<Response<pb::EditDecisionResponse>, Status> {
        let request = request.get_ref();
        let mut reader = Reader::default();
        let id = reader.one("id", DecisionId::parse(&request.id));
        let by = reader.one("by", PlumeName::parse(&request.by));
        let ruling = reader.ruling(request.ruling.as_ref());
        let (Some(id), Some(by), Some(ruling)) = (id, by, ruling) else {
            return Err(invalid(&reader));
        };
        if !reader.violations.is_empty() {
            return Err(invalid(&reader));
        }
        let decision = EditDecision {
            store: &*self.store,
            clock: &*self.clock,
        }
        .run(&id, &by, &ruling)
        .await
        .map_err(|error| status::edit_decision(&error))?;
        Ok(Response::new(pb::EditDecisionResponse {
            decision: Some(wire::decision(&decision)),
        }))
    }

    async fn draft_work(
        &self,
        request: Request<pb::DraftWorkRequest>,
    ) -> Result<Response<pb::DraftWorkResponse>, Status> {
        let request = request.get_ref();
        let mut reader = Reader::default();
        let id = reader.one("id", ThreadId::parse(&request.id));
        let drafted = draft(&mut reader, request.draft.as_ref());
        let (Some(id), Some(drafted)) = (id, drafted) else {
            return Err(invalid(&reader));
        };
        if !reader.violations.is_empty() {
            return Err(invalid(&reader));
        }
        let written = DraftWork {
            store: &*self.store,
        }
        .run(&id, &drafted)
        .await
        .map_err(|error| status::draft_work(&error))?;
        Ok(Response::new(pb::DraftWorkResponse {
            thread: Some(thread(&written)),
        }))
    }

    async fn discard_draft(
        &self,
        request: Request<pb::DiscardDraftRequest>,
    ) -> Result<Response<pb::DiscardDraftResponse>, Status> {
        let request = request.get_ref();
        let mut reader = Reader::default();
        let id = reader.one("id", ThreadId::parse(&request.id));
        let name = reader.one("name", ItemName::parse(&request.name));
        let (Some(id), Some(name)) = (id, name) else {
            return Err(invalid(&reader));
        };
        let written = DiscardDraft {
            store: &*self.store,
        }
        .run(&id, &name)
        .await
        .map_err(|error| status::discard_draft(&error))?;
        Ok(Response::new(pb::DiscardDraftResponse {
            thread: Some(thread(&written)),
        }))
    }

    async fn send_drafts(
        &self,
        request: Request<pb::SendDraftsRequest>,
    ) -> Result<Response<pb::SendDraftsResponse>, Status> {
        let request = request.get_ref();
        let mut reader = Reader::default();
        let (Some(id), Some(by)) = thread_and_by(&mut reader, &request.id, &request.by) else {
            return Err(invalid(&reader));
        };
        let sent = SendDrafts {
            store: &*self.store,
            clock: &*self.clock,
            default_checks: &self.default_checks,
        }
        .run(&id, &by)
        .await
        .map_err(|error| status::send_drafts(&error))?;
        Ok(Response::new(pb::SendDraftsResponse {
            thread: Some(thread(&sent.thread)),
            items: texts(&sent.items),
        }))
    }

    async fn decide_question(
        &self,
        request: Request<pb::DecideQuestionRequest>,
    ) -> Result<Response<pb::DecideQuestionResponse>, Status> {
        let request = request.get_ref();
        let mut reader = Reader::default();
        let question = reader.one("question", QuestionId::parse(&request.question));
        let by = reader.one("by", PlumeName::parse(&request.by));
        let answer = reader.one("answer", AnswerText::parse(&request.answer));
        let ruling = reader.ruling(request.ruling.as_ref());
        let (Some(question), Some(by), Some(answer), Some(ruling)) = (question, by, answer, ruling)
        else {
            return Err(invalid(&reader));
        };
        if !reader.violations.is_empty() {
            return Err(invalid(&reader));
        }
        let decided = DecideQuestion {
            store: &*self.store,
            clock: &*self.clock,
        }
        .run(&question, &by, &answer, &ruling)
        .await
        .map_err(|error| status::decide_question(&error))?;
        Ok(Response::new(pb::DecideQuestionResponse {
            question: Some(wire::question(&decided.question)),
            thread: decided.thread.to_string(),
            decision: Some(wire::decision(&decided.decision)),
        }))
    }

    async fn switch_design_agent(
        &self,
        request: Request<pb::SwitchDesignAgentRequest>,
    ) -> Result<Response<pb::SwitchDesignAgentResponse>, Status> {
        let request = request.get_ref();
        let mut reader = Reader::default();
        let Some(id) = reader.one("id", ThreadId::parse(&request.id)) else {
            return Err(invalid(&reader));
        };
        let switched = SwitchDesignAgent {
            store: &*self.store,
        }
        .run(&id, request.on)
        .await
        .map_err(|error| status::switch_design_agent(&error))?;
        Ok(Response::new(pb::SwitchDesignAgentResponse {
            thread: Some(thread(&switched)),
        }))
    }

    async fn take_reply(
        &self,
        request: Request<pb::TakeReplyRequest>,
    ) -> Result<Response<pb::TakeReplyResponse>, Status> {
        let request = request.get_ref();
        let mut reader = Reader::default();
        let plume = reader.one("plume", PlumeName::parse(&request.plume));
        let repos = reader.repos(&request.repo, &request.repos);
        let tags = reader.many("tags", &request.tags, Tag::parse);
        let craft = reader.craft(request.craft.as_ref());
        let Some(plume) = plume.filter(|_| reader.violations.is_empty()) else {
            return Err(invalid(&reader));
        };
        if !reader.violations.is_empty() {
            return Err(invalid(&reader));
        }
        let taken = TakeReply {
            store: &*self.store,
            clock: &*self.clock,
            lease: &self.lease,
        }
        .run(&plume, &repos, &tags, craft.as_ref())
        .await
        .map_err(|error| status::take_reply(&error))?;
        Ok(Response::new(pb::TakeReplyResponse {
            thread: taken.as_ref().map(thread),
        }))
    }

    async fn keep_reply(
        &self,
        request: Request<pb::KeepReplyRequest>,
    ) -> Result<Response<pb::KeepReplyResponse>, Status> {
        let request = request.get_ref();
        let mut reader = Reader::default();
        let id = reader.one("id", ThreadId::parse(&request.id));
        let plume = reader.one("plume", PlumeName::parse(&request.plume));
        let (Some(id), Some(plume)) = (id, plume) else {
            return Err(invalid(&reader));
        };
        let kept = KeepReply {
            store: &*self.store,
            clock: &*self.clock,
            lease: &self.lease,
        }
        .run(&id, &plume, request.let_go)
        .await
        .map_err(|error| status::keep_reply(&error))?;
        Ok(Response::new(pb::KeepReplyResponse {
            thread: Some(thread(&kept)),
        }))
    }

    async fn reply(
        &self,
        request: Request<pb::ReplyRequest>,
    ) -> Result<Response<pb::ReplyResponse>, Status> {
        let request = request.get_ref();
        let mut reader = Reader::default();
        let id = reader.one("id", ThreadId::parse(&request.id));
        let plume = reader.one("plume", PlumeName::parse(&request.plume));
        let text = reader.one("text", Prose::parse(&request.text));
        let ruling = request
            .ruling
            .as_ref()
            .and_then(|ruling| reader.ruling(Some(ruling)));
        let proposed_decision = id.as_ref().map(|id| DecisionId::of(id, 0));
        let carries_out = proposed_decision.as_ref().filter(|_| ruling.is_some());
        let drafts: Vec<Option<DraftItem>> = request
            .drafts
            .iter()
            .map(|raw| proposed_draft(&mut reader, Some(raw), carries_out))
            .collect();
        let threads: Vec<Option<ProposedThread>> = request
            .threads
            .iter()
            .map(|raw| proposed_thread(&mut reader, raw))
            .collect();
        let repos: Vec<Option<ProposedRepo>> = request
            .repos
            .iter()
            .map(|raw| proposed_repo(&mut reader, raw))
            .collect();
        let (Some(id), Some(plume), Some(text)) = (id, plume, text) else {
            return Err(invalid(&reader));
        };
        let Some(drafts) = drafts.into_iter().collect::<Option<Vec<_>>>() else {
            return Err(invalid(&reader));
        };
        let Some(threads) = threads.into_iter().collect::<Option<Vec<_>>>() else {
            return Err(invalid(&reader));
        };
        let Some(repos) = repos.into_iter().collect::<Option<Vec<_>>>() else {
            return Err(invalid(&reader));
        };
        if !reader.violations.is_empty() {
            return Err(invalid(&reader));
        }
        let proposed = Proposed {
            ruling,
            drafts,
            threads,
            repos,
        };
        let replied = ReplyInThread {
            store: &*self.store,
            clock: &*self.clock,
        }
        .run(&id, &plume, &text, Some(&proposed))
        .await
        .map_err(|error| status::reply(&error))?;
        Ok(Response::new(pb::ReplyResponse {
            thread: Some(thread(&replied)),
        }))
    }

    async fn accept_proposal(
        &self,
        request: Request<pb::AcceptProposalRequest>,
    ) -> Result<Response<pb::AcceptProposalResponse>, Status> {
        let request = request.get_ref();
        let mut reader = Reader::default();
        let id = reader.one("id", ProposalId::parse(&request.id));
        let by = reader.one("by", PlumeName::parse(&request.by));
        let edited = request
            .ruling
            .as_ref()
            .and_then(|ruling| reader.ruling(Some(ruling)));
        let labels: Vec<Option<DraftLabels>> = request
            .labels
            .iter()
            .map(|raw| draft_labels(&mut reader, raw))
            .collect();
        let (Some(id), Some(by)) = (id, by) else {
            return Err(invalid(&reader));
        };
        let Some(labels) = labels.into_iter().collect::<Option<Vec<_>>>() else {
            return Err(invalid(&reader));
        };
        if !reader.violations.is_empty() {
            return Err(invalid(&reader));
        }
        let accepting = Accepting {
            by: &by,
            edited: edited.as_ref(),
            replaces: request.replace,
            labels: &labels,
        };
        let accepted = AcceptProposal {
            store: &*self.store,
            clock: &*self.clock,
            default_checks: &self.default_checks,
        }
        .run(&id, &accepting)
        .await
        .map_err(|error| status::accept_proposal(&error))?;
        Ok(Response::new(pb::AcceptProposalResponse {
            thread: Some(thread(&accepted.thread)),
            items: texts(&accepted.items),
        }))
    }

    async fn discard_proposal(
        &self,
        request: Request<pb::DiscardProposalRequest>,
    ) -> Result<Response<pb::DiscardProposalResponse>, Status> {
        let request = request.get_ref();
        let mut reader = Reader::default();
        let id = reader.one("id", ProposalId::parse(&request.id));
        let by = reader.one("by", PlumeName::parse(&request.by));
        let (Some(id), Some(by)) = (id, by) else {
            return Err(invalid(&reader));
        };
        let discarded = DiscardProposal {
            store: &*self.store,
            clock: &*self.clock,
        }
        .run(&id, &by)
        .await
        .map_err(|error| status::discard_proposal(&error))?;
        Ok(Response::new(pb::DiscardProposalResponse {
            thread: Some(thread(&discarded)),
        }))
    }
}
