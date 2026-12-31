use std::collections::BTreeSet;
use std::sync::Arc;

use plumage_backend_app::{
    ActOnClaim, AddItem, AllowItem, AnswerQuestion, AskQuestion, AssignItem, ChatStore,
    ClaimAction, ClaimItem, Clock, DeleteItems, EditItem, GetItem, IdeaStore, ItemStore, ListBoard,
    ListPlumeCosts, ListPlumes, ListPrices, ListQuestions, NewItem, OfferAgain, OpenRework,
    PresenceStore, ReadLinkedIssues, ReportChecks, ReportDesignUsage, ReportMerge, ReportStatus,
    ReportUsage, RequestContext, SaveProgress, SetPrice, SplitItem, Submission, SubmitItem,
    SuggestItem, Tracker, UsageStore, VerifyAgain, WithdrawItem, WithdrawQuestion,
};
use plumage_backend_domain::{
    Asking, Assignee, CheckRuns, ClaimLimits, DefaultChecks, Item, ProgressNote, Task,
};
use plumage_kernel::{
    AnswerText, BranchName, CommitId, ItemName, Line, Phase, PlumeName, Prose, QuestionId, Remark,
    StatusSource, Tag, Title, UnixMillis,
};
use plumage_protocol::board::v1 as pb;
use plumage_protocol::board::v1::board_service_server::BoardService;
use tonic::{Request, Response, Status};

use crate::changes::{Changes, Watching};
use crate::wire::Reader;
use crate::{status, wire};

pub struct BoardHandler<S, C, T> {
    store: Arc<S>,
    clock: Arc<C>,
    tracker: Arc<T>,
    limits: ClaimLimits,
    default_checks: DefaultChecks,
    changes: Changes,
}

impl<S, C, T> BoardHandler<S, C, T> {
    pub fn new(
        store: Arc<S>,
        clock: Arc<C>,
        tracker: Arc<T>,
        limits: ClaimLimits,
        default_checks: DefaultChecks,
        changes: Changes,
    ) -> Self {
        Self {
            store,
            clock,
            tracker,
            limits,
            default_checks,
            changes,
        }
    }
}

fn holder(
    name: &str,
    plume: &str,
) -> Result<(plumage_kernel::ItemName, plumage_kernel::PlumeName), Status> {
    match (wire::name("name", name), wire::plume("plume", plume)) {
        (Ok(name), Ok(plume)) => Ok((name, plume)),
        (name, plume) => Err(status::invalid(
            &[name.err(), plume.err()]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>(),
        )),
    }
}

fn new_item(request: &pb::AddItemRequest) -> Result<NewItem, Status> {
    let mut reader = Reader::default();
    let name = reader.one("name", ItemName::parse(&request.name));
    let title = reader.one("title", Title::parse(&request.title));
    let task = reader
        .optional("verifies", &request.verifies, ItemName::parse)
        .map_or(Task::Work, Task::Verify);
    let level = reader
        .one("level", wire::level(request.level))
        .unwrap_or_default();
    let tags = reader.many("tags", &request.tags, Tag::parse);
    let brief = reader.brief(request.brief.as_ref());
    let links = reader.links(request.links.as_ref());
    match (name, title) {
        (Some(name), Some(title)) if reader.violations.is_empty() => Ok(NewItem {
            name,
            title,
            task,
            level,
            tags,
            brief,
            links,
        }),
        _ => Err(status::invalid(&reader.violations)),
    }
}

fn assignee(request: &pb::AssignItemRequest) -> Result<Assignee, Status> {
    let mut reader = Reader::default();
    let plume = reader.one("plume", PlumeName::parse(&request.plume));
    let repos = reader.repos(&request.repo, &request.repos);
    let tags = reader.many("tags", &request.tags, Tag::parse);
    let craft = reader.craft(request.craft.as_ref());
    match plume {
        Some(plume) if reader.violations.is_empty() => Ok(Assignee {
            craft,
            plume,
            repos,
            tags,
            explains_questions: request.explains_questions,
        }),
        _ => Err(status::invalid(&reader.violations)),
    }
}

struct Progress {
    item: ItemName,
    plume: PlumeName,
    note: ProgressNote,
}

fn note(
    reader: &mut Reader,
    done: &str,
    learned: &str,
    left: &str,
    branch: &str,
    commit: &str,
) -> Option<ProgressNote> {
    let done = reader.one("done", Prose::parse(done));
    let learned = reader.optional("learned", learned, Prose::parse);
    let left = reader.optional("left", left, Prose::parse);
    let branch = reader.optional("branch", branch, BranchName::parse);
    let commit = reader.optional("commit", commit, CommitId::parse);
    done.map(|done| ProgressNote {
        done,
        learned,
        left,
        branch,
        commit,
    })
}

fn progress(request: &pb::SaveProgressRequest) -> Result<Progress, Status> {
    let mut reader = Reader::default();
    let item = reader.one("name", ItemName::parse(&request.name));
    let plume = reader.one("plume", PlumeName::parse(&request.plume));
    let note = note(
        &mut reader,
        &request.done,
        &request.learned,
        &request.left,
        &request.branch,
        &request.commit,
    );
    match (item, plume, note) {
        (Some(item), Some(plume), Some(note)) if reader.violations.is_empty() => {
            Ok(Progress { item, plume, note })
        }
        _ => Err(status::invalid(&reader.violations)),
    }
}

struct Splitting {
    item: ItemName,
    plume: PlumeName,
    parts: Vec<NewItem>,
    note: ProgressNote,
}

fn splitting(request: &pb::SplitItemRequest) -> Result<Splitting, Status> {
    let mut reader = Reader::default();
    let item = reader.one("name", ItemName::parse(&request.name));
    let plume = reader.one("plume", PlumeName::parse(&request.plume));
    let note = note(
        &mut reader,
        &request.done,
        &request.learned,
        &request.left,
        &request.branch,
        &request.commit,
    );
    let parts = request
        .parts
        .iter()
        .map(new_item)
        .collect::<Result<Vec<_>, _>>()?;
    match (item, plume, note) {
        (Some(item), Some(plume), Some(note)) if reader.violations.is_empty() => Ok(Splitting {
            item,
            plume,
            parts,
            note,
        }),
        _ => Err(status::invalid(&reader.violations)),
    }
}

struct Reported {
    item: ItemName,
    plume: PlumeName,
    source: StatusSource,
    phase: Phase,
    line: Line,
    issue: Option<Line>,
}

fn reported(request: &pb::ReportStatusRequest) -> Result<Reported, Status> {
    let mut reader = Reader::default();
    let item = reader.one("name", ItemName::parse(&request.name));
    let plume = reader.one("plume", PlumeName::parse(&request.plume));
    let line = reader.one("line", Line::parse(&request.line));
    let issue = reader.optional("issue", &request.issue, Line::parse);
    let phase = reader.one("phase", wire::phase(request.phase));
    let source = reader.one("source", wire::status_source(request.source));
    match (item, plume, line, phase, source) {
        (Some(item), Some(plume), Some(line), Some(phase), Some(source))
            if reader.violations.is_empty() =>
        {
            Ok(Reported {
                item,
                plume,
                source,
                phase,
                line,
                issue,
            })
        }
        _ => Err(status::invalid(&reader.violations)),
    }
}

struct Asked {
    item: ItemName,
    plume: PlumeName,
    asking: Asking,
    explains: Option<QuestionId>,
}

fn asked(request: &pb::AskQuestionRequest) -> Result<Asked, Status> {
    let mut reader = Reader::default();
    let item = reader.one("name", ItemName::parse(&request.name));
    let plume = reader.one("plume", PlumeName::parse(&request.plume));
    let statement = reader.statement(request.statement.as_ref());
    let explains = reader.optional("explains", &request.explains, QuestionId::parse);
    let so_far = reader.optional("done", &request.done, Prose::parse);
    let branch = reader.optional("branch", &request.branch, BranchName::parse);
    let commit = reader.optional("commit", &request.commit, CommitId::parse);
    match (item, plume, statement) {
        (Some(item), Some(plume), Some(statement)) if reader.violations.is_empty() => Ok(Asked {
            item,
            plume,
            asking: Asking {
                statement,
                so_far,
                branch,
                commit,
            },
            explains,
        }),
        _ => Err(status::invalid(&reader.violations)),
    }
}

struct Unclear {
    id: QuestionId,
    by: PlumeName,
    missing: Option<Remark>,
}

fn unclear(request: &pb::RequestContextRequest) -> Result<Unclear, Status> {
    let mut reader = Reader::default();
    let id = reader.one("id", QuestionId::parse(&request.id));
    let by = reader.one("by", PlumeName::parse(&request.by));
    let missing = reader.optional("missing", &request.missing, Remark::parse);
    match (id, by) {
        (Some(id), Some(by)) if reader.violations.is_empty() => Ok(Unclear { id, by, missing }),
        _ => Err(status::invalid(&reader.violations)),
    }
}

struct Withdrawn {
    id: QuestionId,
    plume: PlumeName,
    reason: Remark,
}

fn withdrawn(request: &pb::WithdrawQuestionRequest) -> Result<Withdrawn, Status> {
    let mut reader = Reader::default();
    let id = reader.one("id", QuestionId::parse(&request.id));
    let plume = reader.one("plume", PlumeName::parse(&request.plume));
    let reason = reader.one("reason", Remark::parse(&request.reason));
    match (id, plume, reason) {
        (Some(id), Some(plume), Some(reason)) => Ok(Withdrawn { id, plume, reason }),
        _ => Err(status::invalid(&reader.violations)),
    }
}

struct Answered {
    id: QuestionId,
    by: PlumeName,
    text: AnswerText,
}

fn answered(request: &pb::AnswerQuestionRequest) -> Result<Answered, Status> {
    let mut reader = Reader::default();
    let id = reader.one("id", QuestionId::parse(&request.id));
    let by = reader.one("by", PlumeName::parse(&request.by));
    let text = reader.one("answer", AnswerText::parse(&request.answer));
    match (id, by, text) {
        (Some(id), Some(by), Some(text)) => Ok(Answered { id, by, text }),
        _ => Err(status::invalid(&reader.violations)),
    }
}

struct HandedIn {
    item: ItemName,
    plume: PlumeName,
    submission: Submission,
}

fn handed_in(request: &pb::SubmitItemRequest) -> Result<HandedIn, Status> {
    let mut reader = Reader::default();
    let item = reader.one("name", ItemName::parse(&request.name));
    let plume = reader.one("plume", PlumeName::parse(&request.plume));
    let summary = reader.one("summary", Prose::parse(&request.summary));
    let final_commit = reader.optional("final_commit", &request.final_commit, CommitId::parse);
    let verdict = reader.one("verdict", wire::verdict(request.verdict));
    let results = reader.one("results", wire::results(request.results.as_ref()));
    match (item, plume, summary, verdict, results) {
        (Some(item), Some(plume), Some(summary), Some(verdict), Some(results))
            if reader.violations.is_empty() =>
        {
            Ok(HandedIn {
                item,
                plume,
                submission: Submission {
                    summary,
                    final_commit,
                    verdict,
                    results,
                },
            })
        }
        _ => Err(status::invalid(&reader.violations)),
    }
}

struct Tested {
    item: ItemName,
    plume: PlumeName,
    commit: Option<CommitId>,
    runs: CheckRuns,
    merged_commit: Option<CommitId>,
}

fn tested(request: &pb::ReportChecksRequest) -> Result<Tested, Status> {
    let mut reader = Reader::default();
    let item = reader.one("name", ItemName::parse(&request.name));
    let plume = reader.one("plume", PlumeName::parse(&request.plume));
    let commit = reader.optional("commit", &request.commit, CommitId::parse);
    let runs = reader.check_runs(&request.checks);
    let merged_commit = reader.optional("merged_commit", &request.merged_commit, CommitId::parse);
    match (item, plume, runs) {
        (Some(item), Some(plume), Some(runs)) if reader.violations.is_empty() => Ok(Tested {
            item,
            plume,
            commit,
            runs,
            merged_commit,
        }),
        _ => Err(status::invalid(&reader.violations)),
    }
}

impl<S, C, T> BoardHandler<S, C, T>
where
    S: ItemStore + ChatStore + IdeaStore + PresenceStore + UsageStore + 'static,
    C: Clock + 'static,
    T: Tracker + 'static,
{
    async fn linked_issues(&self, item: &Item) -> Result<Vec<pb::LinkedIssue>, Status> {
        let read = ReadLinkedIssues {
            store: &*self.store,
            tracker: &*self.tracker,
        }
        .run(item)
        .await
        .map_err(|error| status::read_linked_issues(&error))?;
        Ok(read.iter().map(wire::linked_issue).collect())
    }

    async fn act(&self, name: &str, plume: &str, action: ClaimAction) -> Result<Item, Status> {
        let (name, plume) = holder(name, plume)?;
        ActOnClaim {
            store: &*self.store,
            clock: &*self.clock,
            lease: self.limits.lease,
            pause_limit: self.limits.pause,
        }
        .run(&name, &plume, action)
        .await
        .map_err(|error| status::act(&error))
    }
}

#[tonic::async_trait]
impl<S, C, T> BoardService for BoardHandler<S, C, T>
where
    S: ItemStore + ChatStore + IdeaStore + PresenceStore + UsageStore + 'static,
    C: Clock + 'static,
    T: Tracker + 'static,
{
    async fn list_items(
        &self,
        _request: Request<pb::ListItemsRequest>,
    ) -> Result<Response<pb::ListItemsResponse>, Status> {
        let board = ListBoard {
            store: &*self.store,
            clock: &*self.clock,
        }
        .run()
        .await
        .map_err(|error| status::list(&error))?;
        Ok(Response::new(pb::ListItemsResponse {
            now_ms: board.now.get(),
            items: board
                .items
                .iter()
                .map(|item| {
                    wire::behind_suspended(
                        wire::waiting(
                            item,
                            board.waits_on_withdrawn.get(&item.name),
                            board.verified.contains(&item.name),
                            board.repo_gaps.get(&item.name),
                            &board.in_progress,
                            board.awaiting_design.contains(&item.name),
                        ),
                        board.waits_on_suspended.get(&item.name),
                    )
                })
                .collect(),
            removed_after_closed_pull: board
                .removed_after_closed_pull
                .iter()
                .map(ToString::to_string)
                .collect(),
        }))
    }

    type WatchBoardStream = Watching;

    async fn watch_board(
        &self,
        _request: Request<pb::WatchBoardRequest>,
    ) -> Result<Response<Self::WatchBoardStream>, Status> {
        Ok(Response::new(self.changes.watch()))
    }

    async fn get_item(
        &self,
        request: Request<pb::GetItemRequest>,
    ) -> Result<Response<pb::GetItemResponse>, Status> {
        let name = wire::name("name", &request.get_ref().name)
            .map_err(|violation| status::invalid(&[violation]))?;
        let view = GetItem {
            store: &*self.store,
            clock: &*self.clock,
        }
        .run(&name)
        .await
        .map_err(|error| status::get(&error))?;
        Ok(Response::new(wire::item_view(&view)))
    }

    async fn add_item(
        &self,
        request: Request<pb::AddItemRequest>,
    ) -> Result<Response<pb::AddItemResponse>, Status> {
        let new = new_item(request.get_ref())?;
        let item = AddItem {
            store: &*self.store,
            clock: &*self.clock,
            default_checks: &self.default_checks,
        }
        .run(new)
        .await
        .map_err(|error| status::add(&error))?;
        Ok(Response::new(pb::AddItemResponse {
            item: Some(wire::item(&item)),
        }))
    }

    async fn suggest_item(
        &self,
        request: Request<pb::SuggestItemRequest>,
    ) -> Result<Response<pb::SuggestItemResponse>, Status> {
        let new = new_item(&request.into_inner().item.unwrap_or_default())?;
        let item = SuggestItem {
            store: &*self.store,
            clock: &*self.clock,
            default_checks: &self.default_checks,
        }
        .run(new)
        .await
        .map_err(|error| status::add(&error))?;
        Ok(Response::new(pb::SuggestItemResponse {
            item: Some(wire::item(&item)),
        }))
    }

    async fn split_item(
        &self,
        request: Request<pb::SplitItemRequest>,
    ) -> Result<Response<pb::SplitItemResponse>, Status> {
        let Splitting {
            item,
            plume,
            parts,
            note,
        } = splitting(request.get_ref())?;
        let split = SplitItem {
            store: &*self.store,
            clock: &*self.clock,
            default_checks: &self.default_checks,
        }
        .run(&item, &plume, parts, &note)
        .await
        .map_err(|error| status::split(&error))?;
        Ok(Response::new(pb::SplitItemResponse {
            parent: Some(wire::item(&split.parent)),
            parts: split.parts.iter().map(wire::item).collect(),
        }))
    }

    async fn claim_item(
        &self,
        request: Request<pb::ClaimItemRequest>,
    ) -> Result<Response<pb::ClaimItemResponse>, Status> {
        let request = request.into_inner();
        let (name, plume) = holder(&request.name, &request.plume)?;
        let item = ClaimItem {
            store: &*self.store,
            clock: &*self.clock,
            lease: self.limits.lease,
        }
        .run(&name, &plume)
        .await
        .map_err(|error| status::claim(&error))?;
        Ok(Response::new(pb::ClaimItemResponse {
            item: Some(wire::item(&item)),
            linked_issues: self.linked_issues(&item).await?,
        }))
    }

    async fn assign_item(
        &self,
        request: Request<pb::AssignItemRequest>,
    ) -> Result<Response<pb::AssignItemResponse>, Status> {
        let assignee = assignee(request.get_ref())?;
        let item = AssignItem {
            store: &*self.store,
            clock: &*self.clock,
            lease: self.limits.lease,
        }
        .run(&assignee)
        .await
        .map_err(|error| status::assign_item(&error))?;
        let linked_issues = match &item {
            Some(item) => self.linked_issues(item).await?,
            None => Vec::new(),
        };
        Ok(Response::new(pb::AssignItemResponse {
            item: item.as_ref().map(wire::item),
            linked_issues,
        }))
    }

    async fn list_plumes(
        &self,
        _request: Request<pb::ListPlumesRequest>,
    ) -> Result<Response<pb::ListPlumesResponse>, Status> {
        let plumes = ListPlumes {
            store: &*self.store,
        }
        .run()
        .await
        .map_err(|error| status::list_plumes(&error))?;
        Ok(Response::new(pb::ListPlumesResponse {
            plumes: plumes.iter().map(wire::presence).collect(),
        }))
    }

    async fn list_plume_costs(
        &self,
        request: Request<pb::ListPlumeCostsRequest>,
    ) -> Result<Response<pb::ListPlumeCostsResponse>, Status> {
        let since = request.into_inner().since_ms.map(UnixMillis::new);
        let costs = ListPlumeCosts {
            store: &*self.store,
            clock: &*self.clock,
        }
        .run(since)
        .await
        .map_err(|error| status::list_plume_costs(&error))?;
        Ok(Response::new(pb::ListPlumeCostsResponse {
            plumes: costs.iter().map(wire::plume_cost).collect(),
        }))
    }

    async fn renew_claim(
        &self,
        request: Request<pb::RenewClaimRequest>,
    ) -> Result<Response<pb::RenewClaimResponse>, Status> {
        let request = request.into_inner();
        let item = self
            .act(&request.name, &request.plume, ClaimAction::Renew)
            .await?;
        Ok(Response::new(pb::RenewClaimResponse {
            item: Some(wire::item(&item)),
        }))
    }

    async fn pause_claim(
        &self,
        request: Request<pb::PauseClaimRequest>,
    ) -> Result<Response<pb::PauseClaimResponse>, Status> {
        let pb::PauseClaimRequest {
            name,
            plume,
            awaits_checks,
        } = request.get_ref();
        let action = if *awaits_checks {
            ClaimAction::AwaitChecks
        } else {
            ClaimAction::Pause
        };
        let item = self.act(name, plume, action).await?;
        Ok(Response::new(pb::PauseClaimResponse {
            item: Some(wire::item(&item)),
        }))
    }

    async fn release_claim(
        &self,
        request: Request<pb::ReleaseClaimRequest>,
    ) -> Result<Response<pb::ReleaseClaimResponse>, Status> {
        let request = request.into_inner();
        let reason = wire::release_reason("reason", request.reason)
            .map_err(|violation| status::invalid(&[violation]))?;
        let item = self
            .act(&request.name, &request.plume, ClaimAction::Release(reason))
            .await?;
        Ok(Response::new(pb::ReleaseClaimResponse {
            item: Some(wire::item(&item)),
        }))
    }

    async fn save_progress(
        &self,
        request: Request<pb::SaveProgressRequest>,
    ) -> Result<Response<pb::SaveProgressResponse>, Status> {
        let Progress { item, plume, note } = progress(request.get_ref())?;
        SaveProgress {
            store: &*self.store,
            clock: &*self.clock,
        }
        .run(&item, &plume, &note)
        .await
        .map_err(|error| status::save_progress(&error))?;
        Ok(Response::new(pb::SaveProgressResponse {}))
    }

    async fn report_status(
        &self,
        request: Request<pb::ReportStatusRequest>,
    ) -> Result<Response<pb::ReportStatusResponse>, Status> {
        let Reported {
            item,
            plume,
            source,
            phase,
            line,
            issue,
        } = reported(request.get_ref())?;
        ReportStatus {
            store: &*self.store,
            clock: &*self.clock,
        }
        .run(&item, &plume, source, phase, &line, issue.as_ref())
        .await
        .map_err(|error| status::report_status(&error))?;
        Ok(Response::new(pb::ReportStatusResponse {}))
    }

    async fn submit_item(
        &self,
        request: Request<pb::SubmitItemRequest>,
    ) -> Result<Response<pb::SubmitItemResponse>, Status> {
        let HandedIn {
            item,
            plume,
            submission,
        } = handed_in(request.get_ref())?;
        let rework = SubmitItem {
            store: &*self.store,
            clock: &*self.clock,
        }
        .run(&item, &plume, &submission)
        .await
        .map_err(|error| status::submit_item(&error))?;
        Ok(Response::new(pb::SubmitItemResponse {
            rework: wire::text(rework.as_ref()),
        }))
    }

    async fn report_checks(
        &self,
        request: Request<pb::ReportChecksRequest>,
    ) -> Result<Response<pb::ReportChecksResponse>, Status> {
        let Tested {
            item,
            plume,
            commit,
            runs,
            merged_commit,
        } = tested(request.get_ref())?;
        let report = ReportChecks {
            store: &*self.store,
            clock: &*self.clock,
        }
        .run(
            &item,
            &plume,
            commit.as_ref(),
            &runs,
            merged_commit.as_ref(),
        )
        .await
        .map_err(|error| status::report_checks(&error))?;
        Ok(Response::new(pb::ReportChecksResponse {
            passed: report.passed,
            failed_tries: report.failed_tries,
            verification: wire::text(report.verification.as_ref()),
        }))
    }

    async fn ask_question(
        &self,
        request: Request<pb::AskQuestionRequest>,
    ) -> Result<Response<pb::AskQuestionResponse>, Status> {
        let Asked {
            item,
            plume,
            asking,
            explains,
        } = asked(request.get_ref())?;
        let question = AskQuestion {
            store: &*self.store,
            clock: &*self.clock,
        }
        .run(&item, &plume, &asking, explains.as_ref())
        .await
        .map_err(|error| status::ask(&error))?;
        Ok(Response::new(pb::AskQuestionResponse {
            question: Some(wire::question(&question)),
        }))
    }

    async fn answer_question(
        &self,
        request: Request<pb::AnswerQuestionRequest>,
    ) -> Result<Response<pb::AnswerQuestionResponse>, Status> {
        let Answered { id, by, text } = answered(request.get_ref())?;
        let question = AnswerQuestion {
            store: &*self.store,
            clock: &*self.clock,
        }
        .run(&id, &by, &text)
        .await
        .map_err(|error| status::answer(&error))?;
        Ok(Response::new(pb::AnswerQuestionResponse {
            question: Some(wire::question(&question)),
        }))
    }

    async fn request_context(
        &self,
        request: Request<pb::RequestContextRequest>,
    ) -> Result<Response<pb::RequestContextResponse>, Status> {
        let Unclear { id, by, missing } = unclear(request.get_ref())?;
        let question = RequestContext {
            store: &*self.store,
            clock: &*self.clock,
        }
        .run(&id, &by, missing.as_ref())
        .await
        .map_err(|error| status::request_context(&error))?;
        Ok(Response::new(pb::RequestContextResponse {
            question: Some(wire::question(&question)),
        }))
    }

    async fn withdraw_question(
        &self,
        request: Request<pb::WithdrawQuestionRequest>,
    ) -> Result<Response<pb::WithdrawQuestionResponse>, Status> {
        let Withdrawn { id, plume, reason } = withdrawn(request.get_ref())?;
        let question = WithdrawQuestion {
            store: &*self.store,
            clock: &*self.clock,
        }
        .run(&id, &plume, &reason)
        .await
        .map_err(|error| status::withdraw(&error))?;
        Ok(Response::new(pb::WithdrawQuestionResponse {
            question: Some(wire::question(&question)),
        }))
    }

    async fn list_questions(
        &self,
        _request: Request<pb::ListQuestionsRequest>,
    ) -> Result<Response<pb::ListQuestionsResponse>, Status> {
        let questions = ListQuestions {
            store: &*self.store,
            clock: &*self.clock,
        }
        .run()
        .await
        .map_err(|error| status::questions(&error))?;
        Ok(Response::new(wire::questions(&questions)))
    }

    async fn allow_item(
        &self,
        request: Request<pb::AllowItemRequest>,
    ) -> Result<Response<pb::AllowItemResponse>, Status> {
        let name = wire::name("name", &request.get_ref().name)
            .map_err(|violation| status::invalid(&[violation]))?;
        let item = AllowItem {
            store: &*self.store,
            clock: &*self.clock,
        }
        .run(&name)
        .await
        .map_err(|error| status::allow(&error))?;
        Ok(Response::new(pb::AllowItemResponse {
            item: Some(wire::item(&item)),
        }))
    }

    async fn offer_again(
        &self,
        request: Request<pb::OfferAgainRequest>,
    ) -> Result<Response<pb::OfferAgainResponse>, Status> {
        let plume = wire::plume("plume", &request.get_ref().plume)
            .map_err(|violation| status::invalid(&[violation]))?;
        let items = OfferAgain {
            store: &*self.store,
        }
        .run(&plume)
        .await
        .map_err(|error| status::offer_again(&error))?;
        Ok(Response::new(pb::OfferAgainResponse {
            items: wire::texts(&items),
        }))
    }

    async fn open_rework(
        &self,
        request: Request<pb::OpenReworkRequest>,
    ) -> Result<Response<pb::OpenReworkResponse>, Status> {
        let request = request.get_ref();
        let mut reader = Reader::default();
        let work = reader.one("work", ItemName::parse(&request.work));
        let commit = reader.one("commit", CommitId::parse(&request.commit));
        let reason = reader.one("reason", wire::rework_reason(request.reason));
        let why = reader.one("why", Prose::parse(&request.why));
        let by = reader.one("by", PlumeName::parse(&request.by));
        let (Some(work), Some(commit), Some(reason), Some(why), Some(by)) =
            (work, commit, reason, why, by)
        else {
            return Err(status::invalid(&reader.violations));
        };
        let rework = OpenRework {
            store: &*self.store,
            clock: &*self.clock,
        }
        .run(&work, &commit, reason, &why, &by)
        .await
        .map_err(|error| status::open_rework(&error))?;
        Ok(Response::new(pb::OpenReworkResponse {
            rework: rework.to_string(),
        }))
    }

    async fn verify_again(
        &self,
        request: Request<pb::VerifyAgainRequest>,
    ) -> Result<Response<pb::VerifyAgainResponse>, Status> {
        let request = request.get_ref();
        let mut reader = Reader::default();
        let work = reader.one("work", ItemName::parse(&request.work));
        let commit = reader.one("commit", CommitId::parse(&request.commit));
        let reason = reader.one("reason", wire::verify_again_reason(request.reason));
        let by = reader.one("by", PlumeName::parse(&request.by));
        let (Some(work), Some(commit), Some(reason), Some(by)) = (work, commit, reason, by) else {
            return Err(status::invalid(&reader.violations));
        };
        let verification = VerifyAgain {
            store: &*self.store,
            clock: &*self.clock,
        }
        .run(&work, &commit, reason, &by)
        .await
        .map_err(|error| status::verify_again(&error))?;
        Ok(Response::new(pb::VerifyAgainResponse {
            verification: verification.to_string(),
        }))
    }

    async fn report_merge(
        &self,
        request: Request<pb::ReportMergeRequest>,
    ) -> Result<Response<pb::ReportMergeResponse>, Status> {
        let request = request.get_ref();
        let mut reader = Reader::default();
        let item = reader.one("item", ItemName::parse(&request.item));
        let wait = reader.merge_wait(request.wait.as_ref());
        let pictures: Vec<Line> = request
            .pictures
            .iter()
            .filter_map(|path| reader.one("pictures", Line::parse(path)))
            .collect();
        let Some(item) = item else {
            return Err(status::invalid(&reader.violations));
        };
        if !reader.violations.is_empty() {
            return Err(status::invalid(&reader.violations));
        }
        let reporting = ReportMerge {
            store: &*self.store,
            clock: &*self.clock,
        };
        let reported = if wait.is_none() && !pictures.is_empty() {
            reporting.landed(&item, &pictures).await
        } else {
            reporting.run(&item, wait).await
        };
        reported.map_err(|error| status::report_merge(&error))?;
        Ok(Response::new(pb::ReportMergeResponse {}))
    }

    async fn report_usage(
        &self,
        request: Request<pb::ReportUsageRequest>,
    ) -> Result<Response<pb::ReportUsageResponse>, Status> {
        let usage = wire::session_usage(request.get_ref())?;
        ReportUsage {
            store: &*self.store,
        }
        .run(&usage)
        .await
        .map_err(|error| status::report_usage(&error))?;
        Ok(Response::new(pb::ReportUsageResponse {}))
    }

    async fn list_prices(
        &self,
        _request: Request<pb::ListPricesRequest>,
    ) -> Result<Response<pb::ListPricesResponse>, Status> {
        let prices = ListPrices {
            store: &*self.store,
        }
        .run()
        .await
        .map_err(|error| status::list_prices(&error))?;
        Ok(Response::new(pb::ListPricesResponse {
            prices: prices.iter().map(wire::model_price).collect(),
        }))
    }

    async fn set_price(
        &self,
        request: Request<pb::SetPriceRequest>,
    ) -> Result<Response<pb::SetPriceResponse>, Status> {
        let price = SetPrice {
            store: &*self.store,
            clock: &*self.clock,
        }
        .run(wire::new_price(request.get_ref()))
        .await
        .map_err(|error| status::set_price(&error))?;
        Ok(Response::new(pb::SetPriceResponse {
            price: Some(wire::model_price(&price)),
        }))
    }

    async fn report_design_usage(
        &self,
        request: Request<pb::ReportDesignUsageRequest>,
    ) -> Result<Response<pb::ReportDesignUsageResponse>, Status> {
        let usage = wire::design_usage(request.get_ref())?;
        ReportDesignUsage {
            store: &*self.store,
        }
        .run(&usage)
        .await
        .map_err(|error| status::report_design_usage(&error))?;
        Ok(Response::new(pb::ReportDesignUsageResponse {}))
    }

    async fn withdraw_item(
        &self,
        request: Request<pb::WithdrawItemRequest>,
    ) -> Result<Response<pb::WithdrawItemResponse>, Status> {
        let request = request.get_ref();
        let mut reader = Reader::default();
        let name = reader.one("name", ItemName::parse(&request.name));
        let by = reader.one("by", PlumeName::parse(&request.by));
        let reason = reader.one("reason", Remark::parse(&request.reason));
        let (Some(name), Some(by), Some(reason)) = (name, by, reason) else {
            return Err(status::invalid(&reader.violations));
        };
        let item = WithdrawItem {
            store: &*self.store,
            clock: &*self.clock,
        }
        .run(&name, &by, &reason)
        .await
        .map_err(|error| status::withdraw_item(&error))?;
        Ok(Response::new(pb::WithdrawItemResponse {
            item: Some(wire::item(&item)),
        }))
    }

    async fn edit_item(
        &self,
        request: Request<pb::EditItemRequest>,
    ) -> Result<Response<pb::EditItemResponse>, Status> {
        let request = request.get_ref();
        let mut reader = Reader::default();
        let name = reader.one("name", ItemName::parse(&request.name));
        let by = reader.one("by", PlumeName::parse(&request.by));
        let changes = reader.changes(request);
        let (Some(name), Some(by)) = (name, by) else {
            return Err(status::invalid(&reader.violations));
        };
        if !reader.violations.is_empty() {
            return Err(status::invalid(&reader.violations));
        }
        let (item, edit) = EditItem {
            store: &*self.store,
            clock: &*self.clock,
        }
        .run(&name, &by, &changes)
        .await
        .map_err(|error| status::edit_item(&error))?;
        Ok(Response::new(pb::EditItemResponse {
            item: Some(wire::item(&item)),
            edit: edit.as_ref().map(wire::edit),
        }))
    }

    async fn delete_items(
        &self,
        request: Request<pb::DeleteItemsRequest>,
    ) -> Result<Response<pb::DeleteItemsResponse>, Status> {
        let mut reader = Reader::default();
        let names: BTreeSet<ItemName> =
            reader.many("names", &request.get_ref().names, ItemName::parse);
        if !reader.violations.is_empty() {
            return Err(status::invalid(&reader.violations));
        }
        DeleteItems {
            store: &*self.store,
        }
        .run(&names)
        .await
        .map_err(|error| status::delete_items(&error))?;
        Ok(Response::new(pb::DeleteItemsResponse {}))
    }
}
