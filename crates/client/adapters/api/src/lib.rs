mod brain;
mod project;
mod status;
mod wire;

use std::collections::BTreeMap;
use std::net::IpAddr;
use std::time::Duration;

use plumage_client_app::{
    Asking, Assigned, Assignee, BoardApi, BoardApiError, BoardChanges, CheckReport, ClaimAction,
    Draft, Edited, ItemChanges, Judgement, ModelPrice, PriceChange, ProgressNote, ProjectApi,
    ProjectApiError, Questions, RunReport, Snapshot, SplitMade, Splitting, StatusSaid, Submission,
};
use plumage_client_domain::{Card, CheckRun, ItemDetail};
use plumage_kernel::{
    AnswerText, CommitId, DesignVersion, DesignWait, Fault, ItemCost, ItemName, KeptDesign, Line,
    MergeWait, PlumeName, PlumePresence, Prose, Question, QuestionId, Remark, ReworkReason,
    UnixMillis, VerifyAgainReason, WorkId, awaiting_sign_off,
};
use plumage_protocol::board::v1 as pb;
use plumage_protocol::board::v1::board_service_client::BoardServiceClient;
use plumage_protocol::brain::v1::brain_service_client::BrainServiceClient;
use plumage_protocol::project::v1::project_service_client::ProjectServiceClient;
use tonic::Streaming;
use tonic::codegen::http::Uri;
use tonic::transport::{Channel, Endpoint};

pub use status::{
    into_api_error as status_to_api_error, into_brain_error as status_to_brain_error,
    into_project_error as status_to_project_error,
};
pub use wire::WireError;

const TO_CONNECT: Duration = Duration::from_secs(5);
const TO_ANSWER: Duration = Duration::from_secs(10);
const MAX_MESSAGE_BYTES: usize = 128 * 1024 * 1024;
const BEFORE_RECONNECTING: Duration = Duration::from_secs(1);

#[derive(Debug, thiserror::Error)]
#[error("{url:?} is not a server address")]
pub struct BadServerUrl {
    url: String,
    #[source]
    source: tonic::transport::Error,
}

pub fn is_on_this_machine(server: &str) -> bool {
    let Ok(url) = server.parse::<Uri>() else {
        return false;
    };
    let host = url.host().unwrap_or_default();
    let address = host.trim_matches(['[', ']']).parse::<IpAddr>();
    host.eq_ignore_ascii_case("localhost") || address.is_ok_and(|address| address.is_loopback())
}

#[derive(Debug, Clone)]
pub struct GrpcBoardApi {
    client: BoardServiceClient<Channel>,
    brain: BrainServiceClient<Channel>,
    project: ProjectServiceClient<Channel>,
}

impl GrpcBoardApi {
    pub fn new(server: &str) -> Result<Self, BadServerUrl> {
        let endpoint = Endpoint::from_shared(server.to_owned())
            .map_err(|source| BadServerUrl {
                url: server.to_owned(),
                source,
            })?
            .connect_timeout(TO_CONNECT)
            .timeout(TO_ANSWER);
        let channel = endpoint.connect_lazy();
        Ok(Self {
            client: BoardServiceClient::new(channel.clone()),
            brain: BrainServiceClient::new(channel.clone()),
            project: ProjectServiceClient::new(channel)
                .max_decoding_message_size(MAX_MESSAGE_BYTES),
        })
    }
}

fn card(item: Option<pb::Item>) -> Result<Card, BoardApiError> {
    item.ok_or(WireError::MissingItem)
        .and_then(wire::card)
        .map_err(|error| BoardApiError::BadResponse(Fault::new(error)))
}

fn unreadable(error: WireError) -> BoardApiError {
    BoardApiError::BadResponse(Fault::new(error))
}

fn hold(name: &ItemName, plume: &PlumeName) -> (String, String) {
    (name.to_string(), plume.to_string())
}

#[derive(Debug, thiserror::Error)]
#[error("the server closed the stream of board changes")]
struct StreamEnded;

pub struct GrpcBoardChanges {
    client: BoardServiceClient<Channel>,
    stream: Option<Streaming<pb::WatchBoardResponse>>,
    has_failed: bool,
}

impl GrpcBoardChanges {
    async fn open(&mut self) -> Result<Streaming<pb::WatchBoardResponse>, BoardApiError> {
        self.client
            .watch_board(pb::WatchBoardRequest {})
            .await
            .map(tonic::Response::into_inner)
            .map_err(status::into_api_error)
    }

    async fn heard(&mut self) -> Result<(), BoardApiError> {
        let mut stream = match self.stream.take() {
            Some(stream) => stream,
            None => self.open().await?,
        };
        match stream.message().await {
            Ok(Some(_)) => {
                self.stream = Some(stream);
                Ok(())
            }
            Ok(None) => Err(BoardApiError::Unreachable(Fault::new(StreamEnded))),
            Err(error) => Err(status::into_api_error(error)),
        }
    }
}

impl BoardChanges for GrpcBoardChanges {
    async fn next(&mut self) -> Result<(), BoardApiError> {
        if self.has_failed {
            tokio::time::sleep(BEFORE_RECONNECTING).await;
        }
        let heard = self.heard().await;
        self.has_failed = heard.is_err();
        heard
    }
}

fn design_unread(error: ProjectApiError) -> BoardApiError {
    match error {
        ProjectApiError::InvalidFields(fields) => BoardApiError::InvalidFields(fields),
        ProjectApiError::BoardUnavailable => BoardApiError::BoardUnavailable,
        ProjectApiError::Unreachable(fault) => BoardApiError::Unreachable(fault),
        ProjectApiError::BadResponse(fault) => BoardApiError::BadResponse(fault),
        ProjectApiError::UnknownProject
        | ProjectApiError::UnknownWork
        | ProjectApiError::ProposalNotFound
        | ProjectApiError::ProposalHandled { .. }
        | ProjectApiError::ProposalRefused(_)
        | ProjectApiError::AerieTurnedOff { .. }
        | ProjectApiError::WorkWaitLoop(_)
        | ProjectApiError::NotSettled(_)
        | ProjectApiError::NotAPerson { .. }
        | ProjectApiError::Contended
        | ProjectApiError::NotHeld { .. }
        | ProjectApiError::BrainRefused
        | ProjectApiError::Unimplemented => BoardApiError::BadResponse(Fault::new(error)),
    }
}

impl BoardApi for GrpcBoardApi {
    type Changes = GrpcBoardChanges;

    fn watch(&self) -> GrpcBoardChanges {
        GrpcBoardChanges {
            client: self.client.clone(),
            stream: None,
            has_failed: false,
        }
    }

    async fn snapshot(&self) -> Result<Snapshot, BoardApiError> {
        let response = self
            .client
            .clone()
            .list_items(pb::ListItemsRequest {})
            .await
            .map_err(status::into_api_error)?
            .into_inner();
        let cards = response
            .items
            .into_iter()
            .map(wire::card)
            .collect::<Result<Vec<_>, _>>()
            .map_err(|error| BoardApiError::BadResponse(Fault::new(error)))?;
        let removed_after_closed_pull = response
            .removed_after_closed_pull
            .iter()
            .map(|raw| wire::name("removed_after_closed_pull", raw))
            .collect::<Result<Vec<_>, _>>()
            .map_err(|error| BoardApiError::BadResponse(Fault::new(error)))?;
        Ok(Snapshot {
            now: UnixMillis::new(response.now_ms),
            cards,
            removed_after_closed_pull,
        })
    }

    async fn signed_design(&self, wait: &DesignWait) -> Result<Option<KeptDesign>, BoardApiError> {
        let signed = self
            .list_sign_offs(&wait.project)
            .await
            .map_err(design_unread)?;
        let Some(sign_off) = signed
            .into_iter()
            .find(|sign_off| sign_off.name == wait.name)
        else {
            return Ok(None);
        };
        self.read_design(&wait.project, &wait.name, sign_off.version)
            .await
            .map(Some)
            .map_err(design_unread)
    }

    async fn unsigned_design(
        &self,
        wait: &DesignWait,
    ) -> Result<Option<DesignVersion>, BoardApiError> {
        let signed = self
            .list_sign_offs(&wait.project)
            .await
            .map_err(design_unread)?;
        let versions = self
            .list_designs(&wait.project)
            .await
            .map_err(design_unread)?;
        Ok(awaiting_sign_off(&versions, &signed)
            .into_iter()
            .find(|newest| newest.name == wait.name))
    }

    async fn detail(&self, name: &ItemName) -> Result<ItemDetail, BoardApiError> {
        let response = self
            .client
            .clone()
            .get_item(pb::GetItemRequest {
                name: name.to_string(),
            })
            .await
            .map_err(status::into_api_error)?;
        wire::detail(response.into_inner())
            .map_err(|error| BoardApiError::BadResponse(Fault::new(error)))
    }

    async fn add(&self, draft: &Draft) -> Result<Card, BoardApiError> {
        let response = self
            .client
            .clone()
            .add_item(wire::add_item_request(draft))
            .await
            .map_err(status::into_api_error)?;
        card(response.into_inner().item)
    }

    async fn suggest(&self, draft: &Draft) -> Result<Card, BoardApiError> {
        let response = self
            .client
            .clone()
            .suggest_item(pb::SuggestItemRequest {
                item: Some(wire::add_item_request(draft)),
            })
            .await
            .map_err(status::into_api_error)?;
        card(response.into_inner().item)
    }

    async fn split(
        &self,
        name: &ItemName,
        plume: &PlumeName,
        splitting: &Splitting,
    ) -> Result<SplitMade, BoardApiError> {
        let response = self
            .client
            .clone()
            .split_item(wire::split_item_request(name, plume, splitting))
            .await
            .map_err(status::into_api_error)?
            .into_inner();
        let parts = response
            .parts
            .into_iter()
            .map(|part| card(Some(part)))
            .collect::<Result<_, _>>()?;
        Ok(SplitMade {
            parent: card(response.parent)?,
            parts,
        })
    }

    async fn claim(&self, name: &ItemName, plume: &PlumeName) -> Result<Card, BoardApiError> {
        let (name, plume) = hold(name, plume);
        let response = self
            .client
            .clone()
            .claim_item(pb::ClaimItemRequest { name, plume })
            .await
            .map_err(status::into_api_error)?;
        card(response.into_inner().item)
    }

    async fn assign_item(&self, assignee: &Assignee) -> Result<Option<Assigned>, BoardApiError> {
        let response = self
            .client
            .clone()
            .assign_item(wire::assign_request(assignee))
            .await
            .map_err(status::into_api_error)?
            .into_inner();
        let Some(item) = response.item else {
            return Ok(None);
        };
        let card = wire::card(item).map_err(unreadable)?;
        let issues = response
            .linked_issues
            .into_iter()
            .map(wire::linked_issue)
            .collect::<Result<_, _>>()
            .map_err(unreadable)?;
        Ok(Some(Assigned { card, issues }))
    }

    async fn act(
        &self,
        name: &ItemName,
        plume: &PlumeName,
        action: ClaimAction,
    ) -> Result<Card, BoardApiError> {
        let (name, plume) = hold(name, plume);
        let mut client = self.client.clone();
        let item = match action {
            ClaimAction::Renew => client
                .renew_claim(pb::RenewClaimRequest { name, plume })
                .await
                .map(|response| response.into_inner().item),
            ClaimAction::Pause | ClaimAction::AwaitChecks => client
                .pause_claim(pb::PauseClaimRequest {
                    name,
                    plume,
                    awaits_checks: action == ClaimAction::AwaitChecks,
                })
                .await
                .map(|response| response.into_inner().item),
            ClaimAction::Release(reason) => client
                .release_claim(pb::ReleaseClaimRequest {
                    name,
                    plume,
                    reason: wire::release_reason(reason).into(),
                })
                .await
                .map(|response| response.into_inner().item),
        }
        .map_err(status::into_api_error)?;
        card(item)
    }

    async fn save_progress(
        &self,
        name: &ItemName,
        plume: &PlumeName,
        note: &ProgressNote,
    ) -> Result<(), BoardApiError> {
        self.client
            .clone()
            .save_progress(wire::save_progress_request(name, plume, note))
            .await
            .map(|_saved| ())
            .map_err(status::into_api_error)
    }

    async fn report_status(
        &self,
        name: &ItemName,
        plume: &PlumeName,
        said: &StatusSaid,
    ) -> Result<(), BoardApiError> {
        self.client
            .clone()
            .report_status(wire::report_status_request(name, plume, said))
            .await
            .map(|_reported| ())
            .map_err(status::into_api_error)
    }

    async fn submit(
        &self,
        name: &ItemName,
        plume: &PlumeName,
        submission: &Submission,
    ) -> Result<(), BoardApiError> {
        let (name, plume) = hold(name, plume);
        self.client
            .clone()
            .submit_item(pb::SubmitItemRequest {
                name,
                plume,
                summary: submission.summary.to_string(),
                final_commit: wire::sent(submission.final_commit.as_ref()),
                verdict: pb::Verdict::Unspecified.into(),
                results: None,
            })
            .await
            .map(|_recorded| ())
            .map_err(status::into_api_error)
    }

    async fn judge(
        &self,
        name: &ItemName,
        plume: &PlumeName,
        judgement: &Judgement,
    ) -> Result<Option<ItemName>, BoardApiError> {
        let (name, plume) = hold(name, plume);
        let response = self
            .client
            .clone()
            .submit_item(pb::SubmitItemRequest {
                name,
                plume,
                summary: judgement.reasons.to_string(),
                final_commit: wire::sent(judgement.commit.as_ref()),
                verdict: wire::verdict_request(judgement.verdict).into(),
                results: judgement.results.as_ref().map(wire::results_request),
            })
            .await
            .map_err(status::into_api_error)?;
        wire::maybe_name("rework", &response.into_inner().rework).map_err(unreadable)
    }

    async fn open_rework(
        &self,
        work: &ItemName,
        commit: &CommitId,
        reason: ReworkReason,
        why: &Prose,
        by: &PlumeName,
    ) -> Result<ItemName, BoardApiError> {
        let response = self
            .client
            .clone()
            .open_rework(pb::OpenReworkRequest {
                work: work.to_string(),
                commit: commit.to_string(),
                reason: wire::rework_reason(reason).into(),
                why: why.to_string(),
                by: by.to_string(),
            })
            .await
            .map_err(status::into_api_error)?;
        wire::name("rework", &response.into_inner().rework).map_err(unreadable)
    }

    async fn verify_again(
        &self,
        work: &ItemName,
        commit: &CommitId,
        reason: VerifyAgainReason,
        by: &PlumeName,
    ) -> Result<ItemName, BoardApiError> {
        let response = self
            .client
            .clone()
            .verify_again(pb::VerifyAgainRequest {
                work: work.to_string(),
                commit: commit.to_string(),
                reason: wire::verify_again_reason(reason).into(),
                by: by.to_string(),
            })
            .await
            .map_err(status::into_api_error)?;
        wire::name("verification", &response.into_inner().verification).map_err(unreadable)
    }

    async fn report_merge(
        &self,
        work: &ItemName,
        wait: Option<&MergeWait>,
        pictures: &[Line],
    ) -> Result<(), BoardApiError> {
        self.client
            .clone()
            .report_merge(pb::ReportMergeRequest {
                item: work.to_string(),
                wait: wait.map(wire::merge_wait),
                pictures: pictures.iter().map(ToString::to_string).collect(),
            })
            .await
            .map_err(status::into_api_error)?;
        Ok(())
    }

    async fn report_checks(
        &self,
        name: &ItemName,
        plume: &PlumeName,
        commit: Option<&CommitId>,
        runs: &[CheckRun],
        merged_commit: Option<&CommitId>,
    ) -> Result<CheckReport, BoardApiError> {
        let (name, plume) = hold(name, plume);
        let response = self
            .client
            .clone()
            .report_checks(pb::ReportChecksRequest {
                name,
                plume,
                commit: wire::sent(commit),
                checks: runs.iter().map(wire::check_run_request).collect(),
                merged_commit: wire::sent(merged_commit),
            })
            .await
            .map_err(status::into_api_error)?;
        wire::check_report(&response.into_inner()).map_err(unreadable)
    }

    async fn ask(
        &self,
        name: &ItemName,
        plume: &PlumeName,
        asking: &Asking,
    ) -> Result<Question, BoardApiError> {
        let response = self
            .client
            .clone()
            .ask_question(wire::ask_request(name, plume, asking))
            .await
            .map_err(status::into_api_error)?;
        wire::required_question(response.into_inner().question.as_ref()).map_err(unreadable)
    }

    async fn answer(
        &self,
        id: &QuestionId,
        by: &PlumeName,
        answer: &AnswerText,
    ) -> Result<Question, BoardApiError> {
        let response = self
            .client
            .clone()
            .answer_question(pb::AnswerQuestionRequest {
                id: id.to_string(),
                answer: answer.to_string(),
                by: by.to_string(),
            })
            .await
            .map_err(status::into_api_error)?;
        wire::required_question(response.into_inner().question.as_ref()).map_err(unreadable)
    }

    async fn request_context(
        &self,
        id: &QuestionId,
        by: &PlumeName,
        missing: Option<&Remark>,
    ) -> Result<Question, BoardApiError> {
        let response = self
            .client
            .clone()
            .request_context(pb::RequestContextRequest {
                id: id.to_string(),
                by: by.to_string(),
                missing: wire::sent(missing),
            })
            .await
            .map_err(status::into_api_error)?;
        wire::required_question(response.into_inner().question.as_ref()).map_err(unreadable)
    }

    async fn withdraw_question(
        &self,
        id: &QuestionId,
        plume: &PlumeName,
        reason: &Remark,
    ) -> Result<Question, BoardApiError> {
        let response = self
            .client
            .clone()
            .withdraw_question(pb::WithdrawQuestionRequest {
                id: id.to_string(),
                plume: plume.to_string(),
                reason: reason.to_string(),
            })
            .await
            .map_err(status::into_api_error)?;
        wire::required_question(response.into_inner().question.as_ref()).map_err(unreadable)
    }

    async fn questions(&self) -> Result<Questions, BoardApiError> {
        let response = self
            .client
            .clone()
            .list_questions(pb::ListQuestionsRequest {})
            .await
            .map_err(status::into_api_error)?;
        wire::questions(&response.into_inner()).map_err(unreadable)
    }

    async fn allow(&self, name: &ItemName) -> Result<Card, BoardApiError> {
        let response = self
            .client
            .clone()
            .allow_item(pb::AllowItemRequest {
                name: name.to_string(),
            })
            .await
            .map_err(status::into_api_error)?;
        card(response.into_inner().item)
    }

    async fn withdraw(
        &self,
        name: &ItemName,
        by: &PlumeName,
        reason: &Remark,
    ) -> Result<Card, BoardApiError> {
        let response = self
            .client
            .clone()
            .withdraw_item(pb::WithdrawItemRequest {
                name: name.to_string(),
                by: by.to_string(),
                reason: reason.to_string(),
            })
            .await
            .map_err(status::into_api_error)?;
        card(response.into_inner().item)
    }

    async fn edit(
        &self,
        name: &ItemName,
        by: &PlumeName,
        changes: &ItemChanges,
    ) -> Result<Edited, BoardApiError> {
        let response = self
            .client
            .clone()
            .edit_item(wire::edit_request(name, by, changes))
            .await
            .map_err(status::into_api_error)?
            .into_inner();
        Ok(Edited {
            card: card(response.item)?,
            edit: response
                .edit
                .as_ref()
                .map(wire::edit)
                .transpose()
                .map_err(unreadable)?,
        })
    }

    async fn delete(&self, names: &[ItemName]) -> Result<(), BoardApiError> {
        self.client
            .clone()
            .delete_items(pb::DeleteItemsRequest {
                names: names.iter().map(ToString::to_string).collect(),
            })
            .await
            .map_err(status::into_api_error)?;
        Ok(())
    }

    async fn plumes(&self) -> Result<Vec<PlumePresence>, BoardApiError> {
        let response = self
            .client
            .clone()
            .list_plumes(pb::ListPlumesRequest {})
            .await
            .map_err(status::into_api_error)?
            .into_inner();
        response
            .plumes
            .iter()
            .map(wire::presence)
            .collect::<Result<Vec<_>, _>>()
            .map_err(unreadable)
    }

    async fn plume_costs(
        &self,
        since: UnixMillis,
    ) -> Result<BTreeMap<PlumeName, ItemCost>, BoardApiError> {
        let response = self
            .client
            .clone()
            .list_plume_costs(pb::ListPlumeCostsRequest {
                since_ms: Some(since.get()),
            })
            .await
            .map_err(status::into_api_error)?
            .into_inner();
        response
            .plumes
            .iter()
            .map(wire::plume_cost)
            .collect::<Result<_, _>>()
            .map_err(unreadable)
    }

    async fn offer_again(&self, plume: &PlumeName) -> Result<Vec<ItemName>, BoardApiError> {
        let response = self
            .client
            .clone()
            .offer_again(pb::OfferAgainRequest {
                plume: plume.to_string(),
            })
            .await
            .map_err(status::into_api_error)?
            .into_inner();
        response
            .items
            .iter()
            .map(|raw| wire::name("items", raw))
            .collect::<Result<Vec<_>, _>>()
            .map_err(unreadable)
    }

    async fn prices(&self) -> Result<Vec<ModelPrice>, BoardApiError> {
        let response = self
            .client
            .clone()
            .list_prices(pb::ListPricesRequest {})
            .await
            .map_err(status::into_api_error)?
            .into_inner();
        Ok(response.prices.iter().map(wire::model_price).collect())
    }

    async fn set_price(&self, change: &PriceChange) -> Result<ModelPrice, BoardApiError> {
        let response = self
            .client
            .clone()
            .set_price(wire::set_price_request(change))
            .await
            .map_err(status::into_api_error)?
            .into_inner();
        response
            .price
            .as_ref()
            .map(wire::model_price)
            .ok_or_else(|| unreadable(wire::WireError::MissingModelPrice))
    }

    async fn report_usage(
        &self,
        item: &ItemName,
        plume: &PlumeName,
        run: &RunReport,
    ) -> Result<(), BoardApiError> {
        self.client
            .clone()
            .report_usage(wire::usage_request(item, plume, run))
            .await
            .map_err(status::into_api_error)?;
        Ok(())
    }

    async fn report_design_usage(
        &self,
        work: &WorkId,
        plume: &PlumeName,
        run: &RunReport,
    ) -> Result<(), BoardApiError> {
        self.client
            .clone()
            .report_design_usage(wire::design_usage_request(work, plume, run))
            .await
            .map_err(status::into_api_error)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use plumage_client_app::{BoardApi, BoardApiError};
    use tokio::net::TcpListener;

    use super::{GrpcBoardApi, is_on_this_machine};

    #[test]
    fn only_a_loopback_address_is_this_machine() {
        for here in [
            "http://127.0.0.1:7457",
            "http://127.1.2.3:1/",
            "http://LocalHost:7457",
            "http://[::1]:7457",
        ] {
            assert!(is_on_this_machine(here), "{here}");
        }
        for elsewhere in [
            "http://10.0.0.7:7457",
            "http://127.0.0.1.example.com:7457",
            "http://localhost@board.example.com:7457",
            "https://board.example.com",
            "http://[2001:db8::1]:7457",
            "not a server",
            "",
        ] {
            assert!(!is_on_this_machine(elsewhere), "{elsewhere}");
        }
    }

    #[tokio::test]
    async fn a_server_that_never_answers_is_given_up_on() {
        let silent = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", silent.local_addr().unwrap());
        let before = Instant::now();
        let answer = GrpcBoardApi::new(&url).unwrap().snapshot().await;
        assert!(
            matches!(answer, Err(BoardApiError::Unreachable(_))),
            "{answer:?}"
        );
        assert!(before.elapsed() < Duration::from_secs(20));
    }
}
