use std::collections::BTreeSet;

use plumage_client_app::{
    AcceptedProposal, Assignee, DecidedQuestion, DesignApi, DesignApiError, NewThread,
    ProposalAcceptance, Replies, Reply, SentDrafts, ThreadView, Threads,
};
use plumage_client_domain::AskedQuestion;
use plumage_kernel::{
    AnswerText, Awaited, CheckCommand, Closing, Decision, DecisionId, DesignerSeen, DraftItem,
    DraftLabels, Fault, Handled, ItemName, Line, Message, Outcome, PlumeName, Proposal, ProposalId,
    ProposedRepo, ProposedThread, Prose, QuestionId, Refusal, ReplyHold, RepoName, Ruling,
    SentItem, Stage, Tag, Thread, ThreadFiling, ThreadId, ThreadKind, Title, UnixMillis,
};
use plumage_protocol::design::v1 as pb;

use crate::GrpcBoardApi;
use crate::status::into_design_error;
use crate::wire::{
    self, WireError, all_sent, craft_to_wire, decision, decision_id, each, given, issues, name,
    plume, sent, text,
};

fn unreadable(error: WireError) -> DesignApiError {
    DesignApiError::BadResponse(Fault::new(error))
}

fn thread_id(field: &'static str, raw: &str) -> Result<ThreadId, WireError> {
    ThreadId::parse(raw).map_err(|source| WireError::BadName { field, source })
}

fn tag(field: &'static str) -> impl Fn(&str) -> Result<Tag, WireError> {
    move |raw| Tag::parse(raw).map_err(|source| WireError::BadName { field, source })
}

fn draft(sent: &pb::DraftItem) -> Result<DraftItem, WireError> {
    Ok(DraftItem {
        name: name("draft.name", &sent.name)?,
        title: Title::parse(&sent.title).map_err(WireError::BadTitle)?,
        decision: decision_id("draft.decision", &sent.decision)?,
        tags: each(&sent.tags, tag("draft.tags"))?.into_iter().collect(),
        outcome: text("draft.outcome", Outcome::parse)(&sent.outcome)?,
        why: given(&sent.why, text("draft.why", Prose::parse))?,
        repo: given(&sent.repo, text("draft.repo", RepoName::parse))?,
        checks: each(&sent.checks, text("draft.checks", CheckCommand::parse))?,
        paths: each(&sent.paths, text("draft.paths", Line::parse))?,
        out_of_scope: each(&sent.out_of_scope, text("draft.out_of_scope", Line::parse))?,
        reads: each(&sent.reads, text("draft.reads", RepoName::parse))?
            .into_iter()
            .collect(),
        needs: each(&sent.needs, |raw| name("draft.needs", raw))?
            .into_iter()
            .collect(),
        issues: issues("draft.issues", &sent.issues)?,
        priority: sent.priority,
    })
}

fn draft_request(draft: &DraftItem) -> pb::DraftItem {
    pb::DraftItem {
        name: draft.name.to_string(),
        title: draft.title.as_str().to_owned(),
        decision: draft.decision.to_string(),
        tags: draft.tags.iter().map(ToString::to_string).collect(),
        outcome: draft.outcome.to_string(),
        why: sent(draft.why.as_ref()),
        repo: sent(draft.repo.as_ref()),
        checks: all_sent(&draft.checks),
        paths: all_sent(&draft.paths),
        out_of_scope: all_sent(&draft.out_of_scope),
        needs: draft.needs.iter().map(ToString::to_string).collect(),
        reads: draft.reads.iter().map(ToString::to_string).collect(),
        issues: draft.issues.iter().map(ToString::to_string).collect(),
        priority: draft.priority,
    }
}

fn awaited(sent: &pb::Awaited) -> Result<Awaited, WireError> {
    let hold = if sent.held_by.is_empty() {
        None
    } else {
        Some(ReplyHold {
            by: plume("awaited.held_by", &sent.held_by)?,
            since: UnixMillis::new(sent.held_since_ms),
            until: UnixMillis::new(sent.held_until_ms),
        })
    };
    Ok(Awaited {
        asked_at: UnixMillis::new(sent.asked_at_ms),
        hold,
    })
}

fn proposal(sent: &pb::Proposal) -> Result<Proposal, WireError> {
    let handled = if sent.handled_by.is_empty() {
        None
    } else {
        Some(Handled {
            by: plume("proposal.handled_by", &sent.handled_by)?,
            at: UnixMillis::new(sent.handled_at_ms),
            accepted: sent.accepted,
        })
    };
    Ok(Proposal {
        id: ProposalId::parse(&sent.id).map_err(|source| WireError::BadName {
            field: "proposal.id",
            source,
        })?,
        by: plume("proposal.by", &sent.by)?,
        at: UnixMillis::new(sent.at_ms),
        ruling: sent
            .ruling
            .as_ref()
            .map(|ruling| wire::ruling(Some(ruling)))
            .transpose()?,
        drafts: sent.drafts.iter().map(draft).collect::<Result<_, _>>()?,
        threads: sent
            .threads
            .iter()
            .map(proposed_thread)
            .collect::<Result<_, _>>()?,
        repos: sent
            .repos
            .iter()
            .map(proposed_repo)
            .collect::<Result<_, _>>()?,
        handled,
        refused: refusal(sent)?,
    })
}

fn refusal(sent: &pb::Proposal) -> Result<Option<Refusal>, WireError> {
    if sent.refused_by.is_empty() {
        return Ok(None);
    }
    Ok(Some(Refusal {
        by: plume("proposal.refused_by", &sent.refused_by)?,
        at: UnixMillis::new(sent.refused_at_ms),
        reason: text("proposal.refusal", Prose::parse)(&sent.refusal)?,
    }))
}

fn labels(labels: &DraftLabels) -> pb::DraftLabels {
    pb::DraftLabels {
        name: labels.name.to_string(),
        tags: labels.tags.iter().map(ToString::to_string).collect(),
        repo: sent(labels.repo.as_ref()),
        reads: labels.reads.iter().map(ToString::to_string).collect(),
    }
}

fn follows(field: &'static str, sent: &[String]) -> Result<BTreeSet<DecisionId>, WireError> {
    sent.iter().map(|raw| decision_id(field, raw)).collect()
}

fn proposed_thread(sent: &pb::ProposedThread) -> Result<ProposedThread, WireError> {
    Ok(ProposedThread {
        title: Title::parse(&sent.title).map_err(WireError::BadTitle)?,
        about: text("threads.about", Prose::parse)(&sent.about)?,
        follows: follows("threads.follows", &sent.follows)?,
    })
}

fn proposed_repo(sent: &pb::ProposedRepo) -> Result<ProposedRepo, WireError> {
    Ok(ProposedRepo {
        name: text("repos.name", RepoName::parse)(&sent.name)?,
        remote: text("repos.remote", Line::parse)(&sent.remote)?,
    })
}

fn proposed_repo_request(repo: &ProposedRepo) -> pb::ProposedRepo {
    pb::ProposedRepo {
        name: repo.name.to_string(),
        remote: repo.remote.as_str().to_owned(),
    }
}

fn proposed_thread_request(split: &ProposedThread) -> pb::ProposedThread {
    pb::ProposedThread {
        title: split.title.as_str().to_owned(),
        about: split.about.to_string(),
        follows: split.follows.iter().map(ToString::to_string).collect(),
    }
}

fn designer(sent: &pb::Designer) -> Result<DesignerSeen, WireError> {
    Ok(DesignerSeen {
        plume: plume("designer.plume", &sent.plume)?,
        repo: text("designer.repo", RepoName::parse)(&sent.repo)?,
        at: UnixMillis::new(sent.seen_ms),
    })
}

fn reply_request(id: &ThreadId, plume: &PlumeName, reply: &Reply) -> pb::ReplyRequest {
    let proposes_decision = reply.ruling.is_some();
    pb::ReplyRequest {
        id: id.to_string(),
        plume: plume.to_string(),
        text: reply.text.to_string(),
        ruling: reply.ruling.as_ref().map(wire::ruling_request),
        drafts: reply
            .drafts
            .iter()
            .map(|drafted| {
                let mut request = draft_request(drafted);
                if proposes_decision {
                    request.decision = String::new();
                }
                request
            })
            .collect(),
        threads: reply.threads.iter().map(proposed_thread_request).collect(),
        repos: reply.repos.iter().map(proposed_repo_request).collect(),
    }
}

pub fn thread(sent: Option<&pb::Thread>) -> Result<Thread, WireError> {
    let sent = sent.ok_or(WireError::MissingThread)?;
    let messages = sent.messages.iter().map(|message| {
        Ok(Message {
            by: plume("by", &message.by)?,
            at: UnixMillis::new(message.at_ms),
            text: text("text", Prose::parse)(&message.text)?,
            designer: message.designer,
        })
    });
    let sent_items = sent.sent.iter().map(|item| {
        Ok(SentItem {
            draft: draft(item.draft.as_ref().ok_or(WireError::MissingDraft)?)?,
            by: plume("by", &item.by)?,
            at: UnixMillis::new(item.at_ms),
        })
    });
    Ok(Thread {
        id: thread_id("id", &sent.id)?,
        title: Title::parse(&sent.title).map_err(WireError::BadTitle)?,
        tags: each(&sent.tags, tag("tags"))?.into_iter().collect(),
        repo: given(&sent.repo, text("repo", RepoName::parse))?,
        reads: each(&sent.reads, text("reads", RepoName::parse))?
            .into_iter()
            .collect(),
        started_by: plume("started_by", &sent.started_by)?,
        started_at: UnixMillis::new(sent.started_at_ms),
        messages: messages.collect::<Result<_, WireError>>()?,
        decisions: sent
            .decisions
            .iter()
            .map(decision)
            .collect::<Result<_, _>>()?,
        drafts: sent.drafts.iter().map(draft).collect::<Result<_, _>>()?,
        sent: sent_items.collect::<Result<_, WireError>>()?,
        closed: sent
            .closed
            .as_ref()
            .map(|closing| {
                Ok::<_, WireError>(Closing {
                    by: plume("closed.by", &closing.by)?,
                    at: UnixMillis::new(closing.at_ms),
                })
            })
            .transpose()?,
        design_agent: sent.design_agent,
        awaited: sent.awaited.as_ref().map(awaited).transpose()?,
        proposals: sent
            .proposals
            .iter()
            .map(proposal)
            .collect::<Result<_, _>>()?,
        untitled: sent.untitled,
        kind: match pb::ThreadKind::try_from(sent.kind) {
            Ok(pb::ThreadKind::BigPicture) => ThreadKind::BigPicture,
            Ok(pb::ThreadKind::Unspecified) => ThreadKind::Feature,
            Err(_unknown) => return Err(WireError::UnknownThreadKind(sent.kind)),
        },
        follows: follows("follows", &sent.follows)?,
        opened_for: given(&sent.opened_for, |raw| name("opened_for", raw))?,
        issues: issues("issues", &sent.issues)?,
    })
}

fn names<T: ToString>(names: impl IntoIterator<Item = T>) -> pb::Names {
    pb::Names {
        names: names.into_iter().map(|name| name.to_string()).collect(),
    }
}

fn filing_request(id: &ThreadId, filing: &ThreadFiling) -> pb::FileThreadRequest {
    pb::FileThreadRequest {
        id: id.to_string(),
        title: filing
            .title
            .as_ref()
            .map(|title| title.as_str().to_owned())
            .unwrap_or_default(),
        tags: filing.tags.as_ref().map(names),
        repo: filing.repo.as_ref().map(|repo| sent(repo.as_ref())),
        reads: filing.reads.as_ref().map(names),
        issues: filing.issues.as_ref().map(names),
    }
}

impl GrpcBoardApi {
    async fn filed(&self, id: &ThreadId, filing: &ThreadFiling) -> Result<Thread, DesignApiError> {
        let response = self
            .design
            .clone()
            .file_thread(filing_request(id, filing))
            .await
            .map_err(into_design_error)?;
        thread(response.into_inner().thread.as_ref()).map_err(unreadable)
    }
}

fn required_decision(
    sent: Option<&plumage_protocol::board::v1::Decision>,
) -> Result<Decision, DesignApiError> {
    sent.ok_or(WireError::MissingDecision)
        .and_then(decision)
        .map_err(unreadable)
}

fn threads(response: &pb::ListThreadsResponse) -> Result<Threads, WireError> {
    let views = response.threads.iter().map(|view| {
        Ok(ThreadView {
            thread: thread(view.thread.as_ref())?,
            questions: view
                .questions
                .iter()
                .map(wire::asked)
                .collect::<Result<_, _>>()?,
        })
    });
    Ok(Threads {
        now: UnixMillis::new(response.now_ms),
        threads: views.collect::<Result<_, WireError>>()?,
        designers: response
            .designers
            .iter()
            .map(designer)
            .collect::<Result<_, _>>()?,
    })
}

impl Replies for GrpcBoardApi {
    async fn take_reply(&self, assignee: &Assignee) -> Result<Option<Thread>, DesignApiError> {
        let response = self
            .design
            .clone()
            .take_reply(pb::TakeReplyRequest {
                plume: assignee.plume.to_string(),
                repo: assignee
                    .repos
                    .first()
                    .map(ToString::to_string)
                    .unwrap_or_default(),
                repos: assignee.repos.iter().map(ToString::to_string).collect(),
                tags: assignee.tags.iter().map(ToString::to_string).collect(),
                craft: assignee.craft.as_ref().map(craft_to_wire),
            })
            .await
            .map_err(into_design_error)?;
        let taken = response.into_inner().thread;
        taken
            .as_ref()
            .map(|taken| thread(Some(taken)))
            .transpose()
            .map_err(unreadable)
    }

    async fn keep_reply(
        &self,
        id: &ThreadId,
        plume: &PlumeName,
        let_go: bool,
    ) -> Result<Thread, DesignApiError> {
        let response = self
            .design
            .clone()
            .keep_reply(pb::KeepReplyRequest {
                id: id.to_string(),
                plume: plume.to_string(),
                let_go,
            })
            .await
            .map_err(into_design_error)?;
        thread(response.into_inner().thread.as_ref()).map_err(unreadable)
    }

    async fn open_questions(&self, id: &ThreadId) -> Result<Vec<AskedQuestion>, DesignApiError> {
        let listed = DesignApi::threads(self).await?;
        let view = listed
            .threads
            .into_iter()
            .find(|view| &view.thread.id == id);
        let asked = view.map(|view| view.questions).unwrap_or_default();
        Ok(asked
            .into_iter()
            .filter(|asked| match asked.question.stage() {
                Stage::AwaitsPerson | Stage::AwaitsPlume { .. } => true,
                Stage::Settled(_) => false,
            })
            .collect())
    }

    async fn file_thread(
        &self,
        id: &ThreadId,
        filing: &ThreadFiling,
    ) -> Result<Thread, DesignApiError> {
        self.filed(id, filing).await
    }

    async fn reply(
        &self,
        id: &ThreadId,
        plume: &PlumeName,
        reply: &Reply,
    ) -> Result<Thread, DesignApiError> {
        let response = self
            .design
            .clone()
            .reply(reply_request(id, plume, reply))
            .await
            .map_err(into_design_error)?;
        thread(response.into_inner().thread.as_ref()).map_err(unreadable)
    }
}

impl DesignApi for GrpcBoardApi {
    async fn switch_design_agent(&self, id: &ThreadId, on: bool) -> Result<Thread, DesignApiError> {
        let response = self
            .design
            .clone()
            .switch_design_agent(pb::SwitchDesignAgentRequest {
                id: id.to_string(),
                on,
            })
            .await
            .map_err(into_design_error)?;
        thread(response.into_inner().thread.as_ref()).map_err(unreadable)
    }

    async fn accept_proposal(
        &self,
        id: &ProposalId,
        acceptance: &ProposalAcceptance,
    ) -> Result<AcceptedProposal, DesignApiError> {
        let response = self
            .design
            .clone()
            .accept_proposal(pb::AcceptProposalRequest {
                id: id.to_string(),
                by: acceptance.by.to_string(),
                ruling: acceptance.edited.as_ref().map(wire::ruling_request),
                replace: acceptance.replace,
                labels: acceptance.labels.iter().map(labels).collect(),
            })
            .await
            .map_err(into_design_error)?
            .into_inner();
        Ok(AcceptedProposal {
            thread: thread(response.thread.as_ref()).map_err(unreadable)?,
            items: each(&response.items, |raw| name("items", raw)).map_err(unreadable)?,
        })
    }

    async fn discard_proposal(
        &self,
        id: &ProposalId,
        by: &PlumeName,
    ) -> Result<Thread, DesignApiError> {
        let response = self
            .design
            .clone()
            .discard_proposal(pb::DiscardProposalRequest {
                id: id.to_string(),
                by: by.to_string(),
            })
            .await
            .map_err(into_design_error)?;
        thread(response.into_inner().thread.as_ref()).map_err(unreadable)
    }

    async fn threads(&self) -> Result<Threads, DesignApiError> {
        let response = self
            .design
            .clone()
            .list_threads(pb::ListThreadsRequest {})
            .await
            .map_err(into_design_error)?;
        threads(&response.into_inner()).map_err(unreadable)
    }

    async fn open_big_picture(&self, by: &PlumeName) -> Result<Thread, DesignApiError> {
        let response = self
            .design
            .clone()
            .open_big_picture(pb::OpenBigPictureRequest { by: by.to_string() })
            .await
            .map_err(into_design_error)?;
        thread(response.into_inner().thread.as_ref()).map_err(unreadable)
    }

    async fn start_thread(&self, new: &NewThread) -> Result<Thread, DesignApiError> {
        let response = self
            .design
            .clone()
            .start_thread(pb::StartThreadRequest {
                title: new
                    .title
                    .as_ref()
                    .map(|title| title.as_str().to_owned())
                    .unwrap_or_default(),
                tags: new.tags.iter().map(ToString::to_string).collect(),
                repo: sent(new.repo.as_ref()),
                by: new.by.to_string(),
                text: sent(new.first.as_ref()),
                design_agent: true,
                reads: new.reads.iter().map(ToString::to_string).collect(),
                follows: new.follows.iter().map(ToString::to_string).collect(),
            })
            .await
            .map_err(into_design_error)?;
        thread(response.into_inner().thread.as_ref()).map_err(unreadable)
    }

    async fn say(
        &self,
        id: &ThreadId,
        by: &PlumeName,
        said: &Prose,
    ) -> Result<Thread, DesignApiError> {
        let response = self
            .design
            .clone()
            .say_in_thread(pb::SayInThreadRequest {
                id: id.to_string(),
                by: by.to_string(),
                text: said.to_string(),
            })
            .await
            .map_err(into_design_error)?;
        thread(response.into_inner().thread.as_ref()).map_err(unreadable)
    }

    async fn close(
        &self,
        id: &ThreadId,
        by: &PlumeName,
        reopen: bool,
    ) -> Result<Thread, DesignApiError> {
        let response = self
            .design
            .clone()
            .close_thread(pb::CloseThreadRequest {
                id: id.to_string(),
                by: by.to_string(),
                reopen,
            })
            .await
            .map_err(into_design_error)?;
        thread(response.into_inner().thread.as_ref()).map_err(unreadable)
    }

    async fn file(&self, id: &ThreadId, filing: &ThreadFiling) -> Result<Thread, DesignApiError> {
        self.filed(id, filing).await
    }

    async fn record_decision(
        &self,
        id: &ThreadId,
        by: &PlumeName,
        ruling: &Ruling,
    ) -> Result<Decision, DesignApiError> {
        let response = self
            .design
            .clone()
            .record_decision(pb::RecordDecisionRequest {
                id: id.to_string(),
                by: by.to_string(),
                ruling: Some(wire::ruling_request(ruling)),
            })
            .await
            .map_err(into_design_error)?;
        required_decision(response.into_inner().decision.as_ref())
    }

    async fn edit_decision(
        &self,
        id: &DecisionId,
        by: &PlumeName,
        ruling: &Ruling,
    ) -> Result<Decision, DesignApiError> {
        let response = self
            .design
            .clone()
            .edit_decision(pb::EditDecisionRequest {
                id: id.to_string(),
                by: by.to_string(),
                ruling: Some(wire::ruling_request(ruling)),
            })
            .await
            .map_err(into_design_error)?;
        required_decision(response.into_inner().decision.as_ref())
    }

    async fn draft(&self, id: &ThreadId, drafted: &DraftItem) -> Result<Thread, DesignApiError> {
        let response = self
            .design
            .clone()
            .draft_work(pb::DraftWorkRequest {
                id: id.to_string(),
                draft: Some(draft_request(drafted)),
            })
            .await
            .map_err(into_design_error)?;
        thread(response.into_inner().thread.as_ref()).map_err(unreadable)
    }

    async fn discard(&self, id: &ThreadId, item: &ItemName) -> Result<Thread, DesignApiError> {
        let response = self
            .design
            .clone()
            .discard_draft(pb::DiscardDraftRequest {
                id: id.to_string(),
                name: item.to_string(),
            })
            .await
            .map_err(into_design_error)?;
        thread(response.into_inner().thread.as_ref()).map_err(unreadable)
    }

    async fn send(&self, id: &ThreadId, by: &PlumeName) -> Result<SentDrafts, DesignApiError> {
        let response = self
            .design
            .clone()
            .send_drafts(pb::SendDraftsRequest {
                id: id.to_string(),
                by: by.to_string(),
            })
            .await
            .map_err(into_design_error)?
            .into_inner();
        Ok(SentDrafts {
            thread: thread(response.thread.as_ref()).map_err(unreadable)?,
            items: each(&response.items, |raw| name("items", raw)).map_err(unreadable)?,
        })
    }

    async fn decide_question(
        &self,
        id: &QuestionId,
        by: &PlumeName,
        answer: &AnswerText,
        ruling: &Ruling,
    ) -> Result<DecidedQuestion, DesignApiError> {
        let response = self
            .design
            .clone()
            .decide_question(pb::DecideQuestionRequest {
                question: id.to_string(),
                by: by.to_string(),
                answer: answer.to_string(),
                ruling: Some(wire::ruling_request(ruling)),
            })
            .await
            .map_err(into_design_error)?
            .into_inner();
        Ok(DecidedQuestion {
            question: wire::required_question(response.question.as_ref()).map_err(unreadable)?,
            thread: thread_id("thread", &response.thread).map_err(unreadable)?,
            decision: required_decision(response.decision.as_ref())?,
        })
    }
}

#[cfg(test)]
mod tests {
    use plumage_protocol::design::v1 as pb;

    use super::thread;
    use crate::wire::WireError;

    #[test]
    fn a_thread_must_be_there_and_well_formed() {
        assert!(matches!(thread(None), Err(WireError::MissingThread)));
        let nameless = pb::Thread {
            id: "plume-identity".to_owned(),
            title: "Plume identity".to_owned(),
            ..pb::Thread::default()
        };
        assert!(matches!(
            thread(Some(&nameless)),
            Err(WireError::BadName {
                field: "started_by",
                ..
            })
        ));
        let sent_without_draft = pb::Thread {
            started_by: "ana".to_owned(),
            sent: vec![pb::SentItem::default()],
            ..nameless
        };
        assert!(matches!(
            thread(Some(&sent_without_draft)),
            Err(WireError::MissingDraft)
        ));
    }
}
