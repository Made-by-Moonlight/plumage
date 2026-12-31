use std::collections::BTreeMap;

use plumage_client_domain::{BoardView, Card, CheckRun, ItemDetail, QuestionsView};
use plumage_kernel::{
    AnswerText, CheckCommand, CheckOutput, CommitId, Fault, ItemCost, ItemName, Line, MergeWait,
    PlumeName, PlumePresence, ProjectId, Prose, Question, QuestionId, Remark, ReworkReason,
    UnixMillis, VerifyAgainReason,
};

use crate::{
    Asking, Assigned, Assignee, BoardApi, BoardApiError, CheckReport, ClaimAction, Draft, Edited,
    ItemChanges, Judgement, ModelPrice, PriceChange, ProgressNote, Snapshot, SplitMade, Splitting,
    StatusSaid, Submission,
};

/// Loading the board failed.
#[derive(Debug, thiserror::Error)]
pub enum LoadBoardError {
    #[error("could not reach the server")]
    ServerUnreachable(#[source] Fault),
    #[error("the server cannot reach its board")]
    BoardUnavailable,
    /// The server gave an answer that makes no sense for this request; `None` when it was a
    /// well-formed error meant for some other request.
    #[error("the server answered in a way this client does not understand")]
    ServerMisbehaved(#[source] Option<Fault>),
}

/// Reading one item in full failed.
#[derive(Debug, thiserror::Error)]
pub enum ShowItemError {
    #[error("there is no item with this name")]
    NotFound,
    #[error("the server rejected {}", .0.join(", "))]
    InvalidFields(Vec<String>),
    #[error("could not reach the server")]
    ServerUnreachable(#[source] Fault),
    #[error("the server cannot reach its board")]
    BoardUnavailable,
    #[error("the server answered in a way this client does not understand")]
    ServerMisbehaved(#[source] Option<Fault>),
}

#[derive(Debug, thiserror::Error)]
pub enum AddItemError {
    #[error("a work item needs an outcome: one sentence saying what is true once it is done")]
    MissingOutcome,
    #[error("there is no item named {0} to link to")]
    UnknownLinkedItem(ItemName),
    #[error("there is no project with this id")]
    UnknownProject,
    #[error("this is bound to {item}, which belongs to {project}, so it belongs there too")]
    BoundElsewhere { item: ItemName, project: ProjectId },
    #[error("an item with this name exists")]
    AlreadyExists,
    #[error("the item to verify does not exist")]
    UnknownVerifiedItem,
    #[error("a verification can only verify work")]
    VerifiesAVerification,
    #[error("the server rejected {}", .0.join(", "))]
    InvalidFields(Vec<String>),
    #[error("could not reach the server")]
    ServerUnreachable(#[source] Fault),
    #[error("the server cannot reach its board")]
    BoardUnavailable,
    #[error("the server answered in a way this client does not understand")]
    ServerMisbehaved(#[source] Option<Fault>),
}

#[derive(Debug, thiserror::Error)]
pub enum ClaimItemError {
    #[error("there is no item with this name")]
    NotFound,
    #[error("{by} holds this item")]
    ClaimedByOther { by: PlumeName },
    #[error("this item is done")]
    AlreadyDone,
    #[error("this item waits for a person to allow it")]
    NeedsPerson,
    #[error("this item waits for a person to answer {question}")]
    AwaitsAnswer { question: QuestionId },
    #[error("{by} withdrew this item")]
    Withdrawn { by: PlumeName },
    #[error("its project was suspended by {by}")]
    Suspended { by: PlumeName },
    #[error("other plumes kept changing this item; try again")]
    Contended,
    #[error("the server rejected {}", .0.join(", "))]
    InvalidFields(Vec<String>),
    #[error("could not reach the server")]
    ServerUnreachable(#[source] Fault),
    #[error("the server cannot reach its board")]
    BoardUnavailable,
    #[error("the server answered in a way this client does not understand")]
    ServerMisbehaved(#[source] Option<Fault>),
}

/// Assigning a plume an item failed. Having nothing for it to do is not a failure.
#[derive(Debug, thiserror::Error)]
pub enum AssignItemError {
    #[error("other plumes kept taking the items this one could have; try again")]
    Contended,
    #[error("the server rejected {}", .0.join(", "))]
    InvalidFields(Vec<String>),
    #[error("could not reach the server")]
    ServerUnreachable(#[source] Fault),
    #[error("the server cannot reach its board")]
    BoardUnavailable,
    #[error("the server answered in a way this client does not understand")]
    ServerMisbehaved(#[source] Option<Fault>),
}

#[derive(Debug, thiserror::Error)]
pub enum ActOnClaimError {
    #[error("there is no item with this name")]
    NotFound,
    #[error("nobody holds this item")]
    NotClaimed,
    #[error("{by} holds this item")]
    ClaimedByOther { by: PlumeName },
    #[error("the claim lapsed before it was renewed; claim it again")]
    LeaseExpired,
    #[error("this item is done")]
    AlreadyDone,
    #[error("other plumes kept changing this item; try again")]
    Contended,
    #[error("the server rejected {}", .0.join(", "))]
    InvalidFields(Vec<String>),
    #[error("could not reach the server")]
    ServerUnreachable(#[source] Fault),
    #[error("the server cannot reach its board")]
    BoardUnavailable,
    #[error("the server answered in a way this client does not understand")]
    ServerMisbehaved(#[source] Option<Fault>),
}

/// Adding a note to an item failed.
#[derive(Debug, thiserror::Error)]
pub enum SaveProgressError {
    #[error("there is no item with this name")]
    NotFound,
    #[error("nobody holds this item")]
    NotClaimed,
    #[error("{by} holds this item")]
    ClaimedByOther { by: PlumeName },
    #[error("the claim lapsed")]
    LeaseExpired,
    #[error("this item is done")]
    AlreadyDone,
    #[error("other plumes kept changing this item; try again")]
    Contended,
    #[error("the server rejected {}", .0.join(", "))]
    InvalidFields(Vec<String>),
    #[error("could not reach the server")]
    ServerUnreachable(#[source] Fault),
    #[error("the server cannot reach its board")]
    BoardUnavailable,
    #[error("the server answered in a way this client does not understand")]
    ServerMisbehaved(#[source] Option<Fault>),
}

/// Saying how the work goes failed.
#[derive(Debug, thiserror::Error)]
pub enum ReportStatusError {
    #[error("there is no item with this name")]
    NotFound,
    #[error("nobody holds this item")]
    NotClaimed,
    #[error("{by} holds this item")]
    ClaimedByOther { by: PlumeName },
    #[error("the claim lapsed")]
    LeaseExpired,
    #[error("this item is done")]
    AlreadyDone,
    #[error("other plumes kept changing this item; try again")]
    Contended,
    #[error("the server rejected {}", .0.join(", "))]
    InvalidFields(Vec<String>),
    #[error("could not reach the server")]
    ServerUnreachable(#[source] Fault),
    #[error("the server cannot reach its board")]
    BoardUnavailable,
    #[error("the server answered in a way this client does not understand")]
    ServerMisbehaved(#[source] Option<Fault>),
}

/// Splitting an item failed, and nothing changed: the plume still holds the item, if it did.
#[derive(Debug, thiserror::Error)]
pub enum SplitItemError {
    #[error("there is no item with this name")]
    NotFound,
    #[error("nobody holds this item")]
    NotClaimed,
    #[error("{by} holds this item")]
    ClaimedByOther { by: PlumeName },
    #[error("the claim lapsed")]
    LeaseExpired,
    #[error("this item is done")]
    AlreadyDone,
    /// The server's words say which part is wrong and how.
    #[error("{0}")]
    Refused(String),
    #[error("an item with the name of one of the parts exists")]
    NameTaken,
    #[error("there is no item named {0} to link to")]
    UnknownLinkedItem(ItemName),
    #[error("other plumes kept changing this item; try again")]
    Contended,
    #[error("the server rejected {}", .0.join(", "))]
    InvalidFields(Vec<String>),
    #[error("could not reach the server")]
    ServerUnreachable(#[source] Fault),
    #[error("the server cannot reach its board")]
    BoardUnavailable,
    #[error("the server answered in a way this client does not understand")]
    ServerMisbehaved(#[source] Option<Fault>),
}

/// Recording a submission failed.
#[derive(Debug, thiserror::Error)]
pub enum SubmitItemError {
    #[error("there is no item with this name")]
    NotFound,
    #[error("nobody holds this item")]
    NotClaimed,
    #[error("{by} holds this item")]
    ClaimedByOther { by: PlumeName },
    #[error("the claim lapsed")]
    LeaseExpired,
    #[error("this item is done")]
    AlreadyDone,
    #[error("a verification is submitted with a verdict: pass or fail")]
    MissingVerdict,
    #[error("work in a repo is submitted with the commit to check")]
    MissingCommit,
    #[error("{question} is still open")]
    QuestionOpen { question: QuestionId },
    #[error("other plumes kept changing this item; try again")]
    Contended,
    #[error("the server rejected {}", .0.join(", "))]
    InvalidFields(Vec<String>),
    #[error("could not reach the server")]
    ServerUnreachable(#[source] Fault),
    #[error("the server cannot reach its board")]
    BoardUnavailable,
    #[error("the server answered in a way this client does not understand")]
    ServerMisbehaved(#[source] Option<Fault>),
}

/// Giving a verdict failed.
#[derive(Debug, thiserror::Error)]
pub enum JudgeItemError {
    #[error("there is no item with this name")]
    NotFound,
    #[error("nobody holds this item")]
    NotClaimed,
    #[error("{by} holds this item")]
    ClaimedByOther { by: PlumeName },
    #[error("the claim lapsed")]
    LeaseExpired,
    #[error("this item is done")]
    AlreadyDone,
    #[error("only a verification has a verdict")]
    VerdictOnWork,
    #[error("the work to verify is not built yet")]
    WorkNotBuilt,
    #[error("that is not the commit in question")]
    OtherCommit,
    /// The message is the server's.
    #[error("{0}")]
    ResultsRefused(String),
    #[error("{question} is still open")]
    QuestionOpen { question: QuestionId },
    #[error("other plumes kept changing this item; try again")]
    Contended,
    #[error("the server rejected {}", .0.join(", "))]
    InvalidFields(Vec<String>),
    #[error("could not reach the server")]
    ServerUnreachable(#[source] Fault),
    #[error("the server cannot reach its board")]
    BoardUnavailable,
    #[error("the server answered in a way this client does not understand")]
    ServerMisbehaved(#[source] Option<Fault>),
}

/// Reporting how the checks of an item went failed.
#[derive(Debug, thiserror::Error)]
pub enum ReportChecksError {
    #[error("there is no item with this name")]
    NotFound,
    #[error("nobody holds this item")]
    NotClaimed,
    #[error("{by} holds this item")]
    ClaimedByOther { by: PlumeName },
    #[error("the claim lapsed")]
    LeaseExpired,
    #[error("this item is done")]
    AlreadyDone,
    #[error("a verification is finished by its verdict and has no checks")]
    ChecksOnVerification,
    #[error("the plume has not submitted this item")]
    NotSubmitted,
    #[error("that is not the commit in question")]
    OtherCommit,
    #[error("the results are not for exactly the checks this item names")]
    ChecksDiffer,
    #[error("other plumes kept changing this item; try again")]
    Contended,
    #[error("the server rejected {}", .0.join(", "))]
    InvalidFields(Vec<String>),
    #[error("could not reach the server")]
    ServerUnreachable(#[source] Fault),
    #[error("the server cannot reach its board")]
    BoardUnavailable,
    #[error("the server answered in a way this client does not understand")]
    ServerMisbehaved(#[source] Option<Fault>),
}

/// Opening another verification of verified work failed.
#[derive(Debug, thiserror::Error)]
pub enum VerifyAgainError {
    #[error("there is no item with this name")]
    NotFound,
    #[error("this is not work that was verified and left as it was")]
    NotVerified,
    /// The work was verified as often as it may be, so a person looks at it instead.
    #[error("this work was verified again as often as it may be")]
    TooOften,
    #[error("other plumes kept changing this item; try again")]
    Contended,
    #[error("the server rejected {}", .0.join(", "))]
    InvalidFields(Vec<String>),
    #[error("could not reach the server")]
    ServerUnreachable(#[source] Fault),
    #[error("the server cannot reach its board")]
    BoardUnavailable,
    #[error("the server answered in a way this client does not understand")]
    ServerMisbehaved(#[source] Option<Fault>),
}

/// Opening a rework on verified work that cannot land failed.
#[derive(Debug, thiserror::Error)]
pub enum OpenReworkError {
    #[error("there is no item with this name")]
    NotFound,
    #[error("this is not work that was verified and left as it was")]
    NotVerified,
    /// The work was reworked as often as it may be, so a person looks at it instead.
    #[error("this work was reworked as often as it may be")]
    TooOften,
    #[error("other plumes kept changing the board; try again")]
    Contended,
    #[error("the server rejected {}", .0.join(", "))]
    InvalidFields(Vec<String>),
    #[error("could not reach the server")]
    ServerUnreachable(#[source] Fault),
    #[error("the server cannot reach its board")]
    BoardUnavailable,
    #[error("the server answered in a way this client does not understand")]
    ServerMisbehaved(#[source] Option<Fault>),
}

/// Saying whether work waits for a person to merge it failed.
#[derive(Debug, thiserror::Error)]
pub enum ReportMergeError {
    #[error("there is no item with this name")]
    NotFound,
    #[error("only work that is done can wait to be merged")]
    NotDoneWork,
    #[error("other plumes kept changing this item; try again")]
    Contended,
    #[error("the server rejected {}", .0.join(", "))]
    InvalidFields(Vec<String>),
    #[error("could not reach the server")]
    ServerUnreachable(#[source] Fault),
    #[error("the server cannot reach its board")]
    BoardUnavailable,
    #[error("the server answered in a way this client does not understand")]
    ServerMisbehaved(#[source] Option<Fault>),
}

/// Allowing plumes to take an item failed.
#[derive(Debug, thiserror::Error)]
pub enum AllowItemError {
    #[error("there is no item with this name")]
    NotFound,
    #[error("this item waits for a person to answer {question}")]
    AwaitsAnswer { question: QuestionId },
    #[error("other plumes kept changing this item; try again")]
    Contended,
    #[error("the server rejected {}", .0.join(", "))]
    InvalidFields(Vec<String>),
    #[error("could not reach the server")]
    ServerUnreachable(#[source] Fault),
    #[error("the server cannot reach its board")]
    BoardUnavailable,
    #[error("the server answered in a way this client does not understand")]
    ServerMisbehaved(#[source] Option<Fault>),
}

/// Withdrawing an item failed. It is on the board as it was.
#[derive(Debug, thiserror::Error)]
pub enum WithdrawItemError {
    #[error("there is no item with this name")]
    NotFound,
    #[error("{by} holds this item; it can be withdrawn once they give it back")]
    HeldBy { by: PlumeName },
    #[error("this item waits for a person to answer {question}; answer it first")]
    AwaitsAnswer { question: QuestionId },
    #[error("this item is done and merged")]
    AlreadyDone,
    #[error("other plumes kept changing this item; try again")]
    Contended,
    #[error("the server rejected {}", .0.join(", "))]
    InvalidFields(Vec<String>),
    #[error("could not reach the server")]
    ServerUnreachable(#[source] Fault),
    #[error("the server cannot reach its board")]
    BoardUnavailable,
    #[error("the server answered in a way this client does not understand")]
    ServerMisbehaved(#[source] Option<Fault>),
}

/// Editing an item failed. It is on the board as it was.
#[derive(Debug, thiserror::Error)]
pub enum EditItemError {
    #[error("there is no item with this name")]
    NotFound,
    #[error("{by} holds this item; it can be edited once they give it back, or by giving it back")]
    HeldBy { by: PlumeName },
    #[error("this item waits for a person to answer {question}; answer it first")]
    AwaitsAnswer { question: QuestionId },
    #[error("this item is done")]
    AlreadyDone,
    #[error("{by} withdrew this item, so it is not edited")]
    Withdrawn { by: PlumeName },
    #[error("an item cannot need itself")]
    NeedsItself,
    #[error("there is no item named {0} to need")]
    UnknownNeed(ItemName),
    #[error("there is no project with this id")]
    UnknownProject,
    #[error("a verification is finished by its verdict and has no checks")]
    ChecksOnVerification,
    #[error("a verification's outcome comes from the work it verifies")]
    OutcomeOnVerification,
    #[error("other plumes kept changing this item; try again")]
    Contended,
    #[error("the server rejected {}", .0.join(", "))]
    InvalidFields(Vec<String>),
    #[error("could not reach the server")]
    ServerUnreachable(#[source] Fault),
    #[error("the server cannot reach its board")]
    BoardUnavailable,
    #[error("the server answered in a way this client does not understand")]
    ServerMisbehaved(#[source] Option<Fault>),
}

/// Deleting items failed. None of them was deleted.
#[derive(Debug, thiserror::Error)]
pub enum DeleteItemsError {
    #[error("there is no item with one of these names")]
    NotFound,
    #[error("a plume has claimed {item}, so it can only be withdrawn")]
    HasHistory { item: ItemName },
    #[error("{} {item}; delete them together, or withdraw it", needing(.by))]
    NeededBy { item: ItemName, by: Vec<ItemName> },
    #[error("other plumes kept changing this item; try again")]
    Contended,
    #[error("the server rejected {}", .0.join(", "))]
    InvalidFields(Vec<String>),
    #[error("could not reach the server")]
    ServerUnreachable(#[source] Fault),
    #[error("the server cannot reach its board")]
    BoardUnavailable,
    #[error("the server answered in a way this client does not understand")]
    ServerMisbehaved(#[source] Option<Fault>),
}

fn needing(items: &[ItemName]) -> String {
    let named: Vec<&str> = items.iter().map(ItemName::as_str).collect();
    let verb = if named.len() == 1 { "needs" } else { "need" };
    format!("{} {verb}", named.join(", "))
}

/// Putting a question to a person failed. The plume still holds the item, if it did.
#[derive(Debug, thiserror::Error)]
pub enum AskQuestionError {
    #[error("there is no item with this name")]
    NotFound,
    #[error("this item has no question with this id")]
    UnknownQuestion,
    #[error("{by} already answered this question")]
    AlreadyAnswered { by: PlumeName },
    #[error("{by} withdrew this question")]
    Withdrawn { by: PlumeName },
    #[error("nobody holds this item")]
    NotClaimed,
    #[error("{by} holds this item")]
    ClaimedByOther { by: PlumeName },
    #[error("the claim lapsed")]
    LeaseExpired,
    #[error("this item is done")]
    AlreadyDone,
    /// A person reads the question and why it matters at a glance; detail waits until they want
    /// more context.
    #[error(
        "the question and why it matters are over {max} characters together; say it shorter, \
         and give the detail if the person asks for more context"
    )]
    TooLong { max: usize },
    #[error("other plumes kept changing this item; try again")]
    Contended,
    #[error("the server rejected {}", .0.join(", "))]
    InvalidFields(Vec<String>),
    #[error("could not reach the server")]
    ServerUnreachable(#[source] Fault),
    #[error("the server cannot reach its board")]
    BoardUnavailable,
    #[error("the server answered in a way this client does not understand")]
    ServerMisbehaved(#[source] Option<Fault>),
}

/// Answering a question failed.
#[derive(Debug, thiserror::Error)]
pub enum AnswerQuestionError {
    #[error("there is no question with this id")]
    NotFound,
    #[error("{by} already answered this question")]
    AlreadyAnswered { by: PlumeName },
    #[error("{by} withdrew this question")]
    Withdrawn { by: PlumeName },
    #[error("plumes kept changing the item this question is about; try again")]
    Contended,
    #[error("the server rejected {}", .0.join(", "))]
    InvalidFields(Vec<String>),
    #[error("could not reach the server")]
    ServerUnreachable(#[source] Fault),
    #[error("the server cannot reach its board")]
    BoardUnavailable,
    #[error("the server answered in a way this client does not understand")]
    ServerMisbehaved(#[source] Option<Fault>),
}

/// Asking for more context failed.
#[derive(Debug, thiserror::Error)]
pub enum RequestContextError {
    #[error("there is no question with this id")]
    NotFound,
    #[error("{by} already answered this question")]
    AlreadyAnswered { by: PlumeName },
    #[error("{by} withdrew this question")]
    Withdrawn { by: PlumeName },
    #[error("{by} already asked for more context, and no plume has explained it yet")]
    AlreadyWanted { by: PlumeName },
    #[error("plumes kept changing the item this question is about; try again")]
    Contended,
    #[error("the server rejected {}", .0.join(", "))]
    InvalidFields(Vec<String>),
    #[error("could not reach the server")]
    ServerUnreachable(#[source] Fault),
    #[error("the server cannot reach its board")]
    BoardUnavailable,
    #[error("the server answered in a way this client does not understand")]
    ServerMisbehaved(#[source] Option<Fault>),
}

/// Taking a question back failed.
#[derive(Debug, thiserror::Error)]
pub enum WithdrawQuestionError {
    #[error("there is no question with this id")]
    NotFound,
    #[error("{by} already answered this question")]
    AlreadyAnswered { by: PlumeName },
    #[error("{by} withdrew this question")]
    Withdrawn { by: PlumeName },
    #[error("nobody holds the item this question is about")]
    NotClaimed,
    #[error("{by} holds the item this question is about")]
    ClaimedByOther { by: PlumeName },
    #[error("the claim lapsed")]
    LeaseExpired,
    #[error("plumes kept changing the item this question is about; try again")]
    Contended,
    #[error("the server rejected {}", .0.join(", "))]
    InvalidFields(Vec<String>),
    #[error("could not reach the server")]
    ServerUnreachable(#[source] Fault),
    #[error("the server cannot reach its board")]
    BoardUnavailable,
    #[error("the server answered in a way this client does not understand")]
    ServerMisbehaved(#[source] Option<Fault>),
}

/// Reading the questions failed.
#[derive(Debug, thiserror::Error)]
pub enum ListQuestionsError {
    #[error("could not reach the server")]
    ServerUnreachable(#[source] Fault),
    #[error("the server cannot reach its board")]
    BoardUnavailable,
    #[error("the server answered in a way this client does not understand")]
    ServerMisbehaved(#[source] Option<Fault>),
}

/// Reading the plumes, or what they spent today, failed.
#[derive(Debug, thiserror::Error)]
pub enum ListPlumesError {
    #[error("could not reach the server")]
    ServerUnreachable(#[source] Fault),
    #[error("the server cannot reach its board")]
    BoardUnavailable,
    #[error("the server answered in a way this client does not understand")]
    ServerMisbehaved(#[source] Option<Fault>),
}

/// The items a plume gave back were not offered to it again.
#[derive(Debug, thiserror::Error)]
pub enum OfferAgainError {
    #[error("other plumes kept changing those items; try again")]
    Contended,
    #[error("the server rejected {}", .0.join(", "))]
    InvalidFields(Vec<String>),
    #[error("could not reach the server")]
    ServerUnreachable(#[source] Fault),
    #[error("the server cannot reach its board")]
    BoardUnavailable,
    #[error("the server answered in a way this client does not understand")]
    ServerMisbehaved(#[source] Option<Fault>),
}

/// The model prices could not be read.
#[derive(Debug, thiserror::Error)]
pub enum ListPricesError {
    #[error("the server rejected {}", .0.join(", "))]
    InvalidFields(Vec<String>),
    #[error("could not reach the server")]
    ServerUnreachable(#[source] Fault),
    #[error("the server cannot reach its board")]
    BoardUnavailable,
    #[error("the server answered in a way this client does not understand")]
    ServerMisbehaved(#[source] Option<Fault>),
}

/// A model's price was not set.
#[derive(Debug, thiserror::Error)]
pub enum SetPriceError {
    #[error("the server rejected {}", .0.join(", "))]
    InvalidFields(Vec<String>),
    #[error("could not reach the server")]
    ServerUnreachable(#[source] Fault),
    #[error("the server cannot reach its board")]
    BoardUnavailable,
    #[error("the server answered in a way this client does not understand")]
    ServerMisbehaved(#[source] Option<Fault>),
}

/// The board with every card on it, and the removed work a reopened pull request would bring back.
#[derive(Debug, Clone)]
pub struct Loaded {
    pub view: BoardView,
    pub cards: Vec<Card>,
    pub removed_after_closed_pull: Vec<ItemName>,
}

/// Everything the client can do with the board.
pub struct BoardActions<'a, A> {
    pub api: &'a A,
}

impl<A: BoardApi> BoardActions<'_, A> {
    pub async fn load(&self) -> Result<BoardView, LoadBoardError> {
        let snapshot = self.snapshot().await?;
        Ok(BoardView::arrange(snapshot.now, snapshot.cards))
    }

    /// The board as people see it, and every card on it, including finished work it no longer
    /// shows.
    pub async fn load_with_cards(&self) -> Result<(BoardView, Vec<Card>), LoadBoardError> {
        let snapshot = self.snapshot().await?;
        let view = BoardView::arrange(snapshot.now, snapshot.cards.clone());
        Ok((view, snapshot.cards))
    }

    /// What `load_with_cards` gives, with the work a person took off the board after its pull
    /// request was closed. A reopened pull request puts that work back.
    pub async fn load_with_removed(&self) -> Result<Loaded, LoadBoardError> {
        let snapshot = self.snapshot().await?;
        Ok(Loaded {
            view: BoardView::arrange(snapshot.now, snapshot.cards.clone()),
            cards: snapshot.cards,
            removed_after_closed_pull: snapshot.removed_after_closed_pull,
        })
    }

    /// Every card on the board, including finished work the board no longer shows.
    pub async fn cards(&self) -> Result<Vec<Card>, LoadBoardError> {
        Ok(self.snapshot().await?.cards)
    }

    async fn snapshot(&self) -> Result<Snapshot, LoadBoardError> {
        let snapshot = self.api.snapshot().await.map_err(|error| match error {
            BoardApiError::Unreachable(fault) => LoadBoardError::ServerUnreachable(fault),
            BoardApiError::BoardUnavailable => LoadBoardError::BoardUnavailable,
            BoardApiError::BadResponse(fault) => LoadBoardError::ServerMisbehaved(Some(fault)),
            BoardApiError::NotFound
            | BoardApiError::AlreadyExists
            | BoardApiError::UnknownVerifiedItem
            | BoardApiError::VerifiesAVerification
            | BoardApiError::MissingOutcome
            | BoardApiError::UnknownLinkedItem(_)
            | BoardApiError::ClaimedByOther { .. }
            | BoardApiError::ItemDone
            | BoardApiError::NotClaimed
            | BoardApiError::LeaseExpired
            | BoardApiError::Contended
            | BoardApiError::InvalidFields(_)
            | BoardApiError::NeedsPerson
            | BoardApiError::MissingVerdict
            | BoardApiError::VerdictOnWork
            | BoardApiError::MissingCommit
            | BoardApiError::WorkNotBuilt
            | BoardApiError::OtherCommit
            | BoardApiError::ResultsRefused(_)
            | BoardApiError::ChecksOnVerification
            | BoardApiError::NotSubmitted
            | BoardApiError::SplitRefused(_)
            | BoardApiError::ChecksDiffer
            | BoardApiError::NotVerified
            | BoardApiError::VerifiedTooOften
            | BoardApiError::AwaitsAnswer { .. }
            | BoardApiError::QuestionNotFound
            | BoardApiError::AlreadyAnswered { .. }
            | BoardApiError::QuestionWithdrawn { .. }
            | BoardApiError::ContextAlreadyWanted { .. }
            | BoardApiError::Withdrawn { .. }
            | BoardApiError::Suspended { .. }
            | BoardApiError::NeedsItself
            | BoardApiError::UnknownProject
            | BoardApiError::BoundElsewhere { .. }
            | BoardApiError::OutcomeOnVerification
            | BoardApiError::HasHistory { .. }
            | BoardApiError::NeededBy { .. }
            | BoardApiError::TooLong { .. }
            | BoardApiError::QuestionOpen { .. } => LoadBoardError::ServerMisbehaved(None),
        })?;
        Ok(snapshot)
    }

    pub async fn show(&self, name: &ItemName) -> Result<ItemDetail, ShowItemError> {
        self.api.detail(name).await.map_err(|error| match error {
            BoardApiError::NotFound => ShowItemError::NotFound,
            BoardApiError::InvalidFields(fields) => ShowItemError::InvalidFields(fields),
            BoardApiError::Unreachable(fault) => ShowItemError::ServerUnreachable(fault),
            BoardApiError::BoardUnavailable => ShowItemError::BoardUnavailable,
            BoardApiError::BadResponse(fault) => ShowItemError::ServerMisbehaved(Some(fault)),
            BoardApiError::AlreadyExists
            | BoardApiError::UnknownVerifiedItem
            | BoardApiError::VerifiesAVerification
            | BoardApiError::MissingOutcome
            | BoardApiError::UnknownLinkedItem(_)
            | BoardApiError::ClaimedByOther { .. }
            | BoardApiError::ItemDone
            | BoardApiError::NotClaimed
            | BoardApiError::LeaseExpired
            | BoardApiError::Contended
            | BoardApiError::NeedsPerson
            | BoardApiError::MissingVerdict
            | BoardApiError::VerdictOnWork
            | BoardApiError::MissingCommit
            | BoardApiError::WorkNotBuilt
            | BoardApiError::OtherCommit
            | BoardApiError::ResultsRefused(_)
            | BoardApiError::ChecksOnVerification
            | BoardApiError::NotSubmitted
            | BoardApiError::SplitRefused(_)
            | BoardApiError::ChecksDiffer
            | BoardApiError::NotVerified
            | BoardApiError::VerifiedTooOften
            | BoardApiError::AwaitsAnswer { .. }
            | BoardApiError::QuestionNotFound
            | BoardApiError::AlreadyAnswered { .. }
            | BoardApiError::QuestionWithdrawn { .. }
            | BoardApiError::ContextAlreadyWanted { .. }
            | BoardApiError::Withdrawn { .. }
            | BoardApiError::Suspended { .. }
            | BoardApiError::NeedsItself
            | BoardApiError::UnknownProject
            | BoardApiError::BoundElsewhere { .. }
            | BoardApiError::OutcomeOnVerification
            | BoardApiError::HasHistory { .. }
            | BoardApiError::NeededBy { .. }
            | BoardApiError::TooLong { .. }
            | BoardApiError::QuestionOpen { .. } => ShowItemError::ServerMisbehaved(None),
        })
    }

    pub async fn add(&self, draft: &Draft) -> Result<Card, AddItemError> {
        self.api.add(draft).await.map_err(item_not_added)
    }

    /// Like `add`, but no plume takes the item until a person allows it.
    pub async fn suggest(&self, draft: &Draft) -> Result<Card, AddItemError> {
        self.api.suggest(draft).await.map_err(item_not_added)
    }

    pub async fn split(
        &self,
        name: &ItemName,
        plume: &PlumeName,
        splitting: &Splitting,
    ) -> Result<SplitMade, SplitItemError> {
        self.api
            .split(name, plume, splitting)
            .await
            .map_err(item_not_split)
    }

    pub async fn claim(&self, name: &ItemName, plume: &PlumeName) -> Result<Card, ClaimItemError> {
        self.api
            .claim(name, plume)
            .await
            .map_err(|error| match error {
                BoardApiError::NotFound => ClaimItemError::NotFound,
                BoardApiError::ClaimedByOther { by } => ClaimItemError::ClaimedByOther { by },
                BoardApiError::ItemDone => ClaimItemError::AlreadyDone,
                BoardApiError::NeedsPerson => ClaimItemError::NeedsPerson,
                BoardApiError::AwaitsAnswer { question } => {
                    ClaimItemError::AwaitsAnswer { question }
                }
                BoardApiError::Withdrawn { by } => ClaimItemError::Withdrawn { by },
                BoardApiError::Suspended { by } => ClaimItemError::Suspended { by },
                BoardApiError::Contended => ClaimItemError::Contended,
                BoardApiError::InvalidFields(fields) => ClaimItemError::InvalidFields(fields),
                BoardApiError::Unreachable(fault) => ClaimItemError::ServerUnreachable(fault),
                BoardApiError::BoardUnavailable => ClaimItemError::BoardUnavailable,
                BoardApiError::BadResponse(fault) => ClaimItemError::ServerMisbehaved(Some(fault)),
                BoardApiError::AlreadyExists
                | BoardApiError::UnknownVerifiedItem
                | BoardApiError::VerifiesAVerification
                | BoardApiError::MissingOutcome
                | BoardApiError::UnknownLinkedItem(_)
                | BoardApiError::NotClaimed
                | BoardApiError::LeaseExpired
                | BoardApiError::MissingVerdict
                | BoardApiError::VerdictOnWork
                | BoardApiError::MissingCommit
                | BoardApiError::WorkNotBuilt
                | BoardApiError::OtherCommit
                | BoardApiError::ResultsRefused(_)
                | BoardApiError::ChecksOnVerification
                | BoardApiError::NotSubmitted
                | BoardApiError::SplitRefused(_)
                | BoardApiError::ChecksDiffer
                | BoardApiError::NotVerified
                | BoardApiError::VerifiedTooOften
                | BoardApiError::QuestionNotFound
                | BoardApiError::AlreadyAnswered { .. }
                | BoardApiError::QuestionWithdrawn { .. }
                | BoardApiError::ContextAlreadyWanted { .. }
                | BoardApiError::NeedsItself
                | BoardApiError::UnknownProject
                | BoardApiError::BoundElsewhere { .. }
                | BoardApiError::OutcomeOnVerification
                | BoardApiError::HasHistory { .. }
                | BoardApiError::NeededBy { .. }
                | BoardApiError::TooLong { .. }
                | BoardApiError::QuestionOpen { .. } => ClaimItemError::ServerMisbehaved(None),
            })
    }

    pub async fn assign_item(
        &self,
        assignee: &Assignee,
    ) -> Result<Option<Assigned>, AssignItemError> {
        self.api
            .assign_item(assignee)
            .await
            .map_err(|error| match error {
                BoardApiError::Contended => AssignItemError::Contended,
                BoardApiError::InvalidFields(fields) => AssignItemError::InvalidFields(fields),
                BoardApiError::Unreachable(fault) => AssignItemError::ServerUnreachable(fault),
                BoardApiError::BoardUnavailable => AssignItemError::BoardUnavailable,
                BoardApiError::BadResponse(fault) => AssignItemError::ServerMisbehaved(Some(fault)),
                BoardApiError::NotFound
                | BoardApiError::AlreadyExists
                | BoardApiError::UnknownVerifiedItem
                | BoardApiError::VerifiesAVerification
                | BoardApiError::MissingOutcome
                | BoardApiError::UnknownLinkedItem(_)
                | BoardApiError::ClaimedByOther { .. }
                | BoardApiError::ItemDone
                | BoardApiError::NotClaimed
                | BoardApiError::LeaseExpired
                | BoardApiError::NeedsPerson
                | BoardApiError::MissingVerdict
                | BoardApiError::VerdictOnWork
                | BoardApiError::MissingCommit
                | BoardApiError::WorkNotBuilt
                | BoardApiError::OtherCommit
                | BoardApiError::ResultsRefused(_)
                | BoardApiError::ChecksOnVerification
                | BoardApiError::NotSubmitted
                | BoardApiError::SplitRefused(_)
                | BoardApiError::ChecksDiffer
                | BoardApiError::NotVerified
                | BoardApiError::VerifiedTooOften
                | BoardApiError::AwaitsAnswer { .. }
                | BoardApiError::QuestionNotFound
                | BoardApiError::AlreadyAnswered { .. }
                | BoardApiError::QuestionWithdrawn { .. }
                | BoardApiError::ContextAlreadyWanted { .. }
                | BoardApiError::Withdrawn { .. }
                | BoardApiError::Suspended { .. }
                | BoardApiError::NeedsItself
                | BoardApiError::UnknownProject
                | BoardApiError::BoundElsewhere { .. }
                | BoardApiError::OutcomeOnVerification
                | BoardApiError::HasHistory { .. }
                | BoardApiError::NeededBy { .. }
                | BoardApiError::TooLong { .. }
                | BoardApiError::QuestionOpen { .. } => AssignItemError::ServerMisbehaved(None),
            })
    }

    pub async fn act(
        &self,
        name: &ItemName,
        plume: &PlumeName,
        action: ClaimAction,
    ) -> Result<Card, ActOnClaimError> {
        self.api
            .act(name, plume, action)
            .await
            .map_err(|error| match error {
                BoardApiError::NotFound => ActOnClaimError::NotFound,
                BoardApiError::NotClaimed => ActOnClaimError::NotClaimed,
                BoardApiError::ClaimedByOther { by } => ActOnClaimError::ClaimedByOther { by },
                BoardApiError::LeaseExpired => ActOnClaimError::LeaseExpired,
                BoardApiError::ItemDone => ActOnClaimError::AlreadyDone,
                BoardApiError::Contended => ActOnClaimError::Contended,
                BoardApiError::InvalidFields(fields) => ActOnClaimError::InvalidFields(fields),
                BoardApiError::Unreachable(fault) => ActOnClaimError::ServerUnreachable(fault),
                BoardApiError::BoardUnavailable => ActOnClaimError::BoardUnavailable,
                BoardApiError::BadResponse(fault) => ActOnClaimError::ServerMisbehaved(Some(fault)),
                BoardApiError::AlreadyExists
                | BoardApiError::UnknownVerifiedItem
                | BoardApiError::VerifiesAVerification
                | BoardApiError::MissingOutcome
                | BoardApiError::UnknownLinkedItem(_)
                | BoardApiError::NeedsPerson
                | BoardApiError::MissingVerdict
                | BoardApiError::VerdictOnWork
                | BoardApiError::MissingCommit
                | BoardApiError::WorkNotBuilt
                | BoardApiError::OtherCommit
                | BoardApiError::ResultsRefused(_)
                | BoardApiError::ChecksOnVerification
                | BoardApiError::NotSubmitted
                | BoardApiError::SplitRefused(_)
                | BoardApiError::ChecksDiffer
                | BoardApiError::NotVerified
                | BoardApiError::VerifiedTooOften
                | BoardApiError::AwaitsAnswer { .. }
                | BoardApiError::QuestionNotFound
                | BoardApiError::AlreadyAnswered { .. }
                | BoardApiError::QuestionWithdrawn { .. }
                | BoardApiError::ContextAlreadyWanted { .. }
                | BoardApiError::Withdrawn { .. }
                | BoardApiError::Suspended { .. }
                | BoardApiError::NeedsItself
                | BoardApiError::UnknownProject
                | BoardApiError::BoundElsewhere { .. }
                | BoardApiError::OutcomeOnVerification
                | BoardApiError::HasHistory { .. }
                | BoardApiError::NeededBy { .. }
                | BoardApiError::TooLong { .. }
                | BoardApiError::QuestionOpen { .. } => ActOnClaimError::ServerMisbehaved(None),
            })
    }

    pub async fn save_progress(
        &self,
        name: &ItemName,
        plume: &PlumeName,
        note: &ProgressNote,
    ) -> Result<(), SaveProgressError> {
        self.api
            .save_progress(name, plume, note)
            .await
            .map_err(|error| match error {
                BoardApiError::NotFound => SaveProgressError::NotFound,
                BoardApiError::NotClaimed => SaveProgressError::NotClaimed,
                BoardApiError::ClaimedByOther { by } => SaveProgressError::ClaimedByOther { by },
                BoardApiError::LeaseExpired => SaveProgressError::LeaseExpired,
                BoardApiError::ItemDone => SaveProgressError::AlreadyDone,
                BoardApiError::Contended => SaveProgressError::Contended,
                BoardApiError::InvalidFields(fields) => SaveProgressError::InvalidFields(fields),
                BoardApiError::Unreachable(fault) => SaveProgressError::ServerUnreachable(fault),
                BoardApiError::BoardUnavailable => SaveProgressError::BoardUnavailable,
                BoardApiError::BadResponse(fault) => {
                    SaveProgressError::ServerMisbehaved(Some(fault))
                }
                BoardApiError::AlreadyExists
                | BoardApiError::UnknownVerifiedItem
                | BoardApiError::VerifiesAVerification
                | BoardApiError::MissingOutcome
                | BoardApiError::UnknownLinkedItem(_)
                | BoardApiError::NeedsPerson
                | BoardApiError::MissingVerdict
                | BoardApiError::VerdictOnWork
                | BoardApiError::MissingCommit
                | BoardApiError::WorkNotBuilt
                | BoardApiError::OtherCommit
                | BoardApiError::ResultsRefused(_)
                | BoardApiError::ChecksOnVerification
                | BoardApiError::NotSubmitted
                | BoardApiError::SplitRefused(_)
                | BoardApiError::ChecksDiffer
                | BoardApiError::NotVerified
                | BoardApiError::VerifiedTooOften
                | BoardApiError::AwaitsAnswer { .. }
                | BoardApiError::QuestionNotFound
                | BoardApiError::AlreadyAnswered { .. }
                | BoardApiError::QuestionWithdrawn { .. }
                | BoardApiError::ContextAlreadyWanted { .. }
                | BoardApiError::Withdrawn { .. }
                | BoardApiError::Suspended { .. }
                | BoardApiError::NeedsItself
                | BoardApiError::UnknownProject
                | BoardApiError::BoundElsewhere { .. }
                | BoardApiError::OutcomeOnVerification
                | BoardApiError::HasHistory { .. }
                | BoardApiError::NeededBy { .. }
                | BoardApiError::TooLong { .. }
                | BoardApiError::QuestionOpen { .. } => SaveProgressError::ServerMisbehaved(None),
            })
    }

    pub async fn report_status(
        &self,
        name: &ItemName,
        plume: &PlumeName,
        said: &StatusSaid,
    ) -> Result<(), ReportStatusError> {
        self.api
            .report_status(name, plume, said)
            .await
            .map_err(|error| match error {
                BoardApiError::NotFound => ReportStatusError::NotFound,
                BoardApiError::NotClaimed => ReportStatusError::NotClaimed,
                BoardApiError::ClaimedByOther { by } => ReportStatusError::ClaimedByOther { by },
                BoardApiError::LeaseExpired => ReportStatusError::LeaseExpired,
                BoardApiError::ItemDone => ReportStatusError::AlreadyDone,
                BoardApiError::Contended => ReportStatusError::Contended,
                BoardApiError::InvalidFields(fields) => ReportStatusError::InvalidFields(fields),
                BoardApiError::Unreachable(fault) => ReportStatusError::ServerUnreachable(fault),
                BoardApiError::BoardUnavailable => ReportStatusError::BoardUnavailable,
                BoardApiError::BadResponse(fault) => {
                    ReportStatusError::ServerMisbehaved(Some(fault))
                }
                BoardApiError::AlreadyExists
                | BoardApiError::UnknownVerifiedItem
                | BoardApiError::VerifiesAVerification
                | BoardApiError::MissingOutcome
                | BoardApiError::UnknownLinkedItem(_)
                | BoardApiError::NeedsPerson
                | BoardApiError::MissingVerdict
                | BoardApiError::VerdictOnWork
                | BoardApiError::MissingCommit
                | BoardApiError::WorkNotBuilt
                | BoardApiError::OtherCommit
                | BoardApiError::ResultsRefused(_)
                | BoardApiError::ChecksOnVerification
                | BoardApiError::NotSubmitted
                | BoardApiError::ChecksDiffer
                | BoardApiError::NotVerified
                | BoardApiError::VerifiedTooOften
                | BoardApiError::AwaitsAnswer { .. }
                | BoardApiError::QuestionNotFound
                | BoardApiError::AlreadyAnswered { .. }
                | BoardApiError::QuestionWithdrawn { .. }
                | BoardApiError::ContextAlreadyWanted { .. }
                | BoardApiError::Withdrawn { .. }
                | BoardApiError::Suspended { .. }
                | BoardApiError::NeedsItself
                | BoardApiError::UnknownProject
                | BoardApiError::BoundElsewhere { .. }
                | BoardApiError::OutcomeOnVerification
                | BoardApiError::HasHistory { .. }
                | BoardApiError::NeededBy { .. }
                | BoardApiError::SplitRefused(_)
                | BoardApiError::TooLong { .. }
                | BoardApiError::QuestionOpen { .. } => ReportStatusError::ServerMisbehaved(None),
            })
    }

    pub async fn submit(
        &self,
        name: &ItemName,
        plume: &PlumeName,
        submission: &Submission,
    ) -> Result<(), SubmitItemError> {
        self.api
            .submit(name, plume, submission)
            .await
            .map_err(|error| match error {
                BoardApiError::NotFound => SubmitItemError::NotFound,
                BoardApiError::NotClaimed => SubmitItemError::NotClaimed,
                BoardApiError::ClaimedByOther { by } => SubmitItemError::ClaimedByOther { by },
                BoardApiError::LeaseExpired => SubmitItemError::LeaseExpired,
                BoardApiError::ItemDone => SubmitItemError::AlreadyDone,
                BoardApiError::MissingVerdict => SubmitItemError::MissingVerdict,
                BoardApiError::MissingCommit => SubmitItemError::MissingCommit,
                BoardApiError::QuestionOpen { question } => {
                    SubmitItemError::QuestionOpen { question }
                }
                BoardApiError::Contended => SubmitItemError::Contended,
                BoardApiError::InvalidFields(fields) => SubmitItemError::InvalidFields(fields),
                BoardApiError::Unreachable(fault) => SubmitItemError::ServerUnreachable(fault),
                BoardApiError::BoardUnavailable => SubmitItemError::BoardUnavailable,
                BoardApiError::BadResponse(fault) => SubmitItemError::ServerMisbehaved(Some(fault)),
                BoardApiError::AlreadyExists
                | BoardApiError::UnknownVerifiedItem
                | BoardApiError::VerifiesAVerification
                | BoardApiError::MissingOutcome
                | BoardApiError::UnknownLinkedItem(_)
                | BoardApiError::NeedsPerson
                | BoardApiError::VerdictOnWork
                | BoardApiError::WorkNotBuilt
                | BoardApiError::OtherCommit
                | BoardApiError::ResultsRefused(_)
                | BoardApiError::ChecksOnVerification
                | BoardApiError::NotSubmitted
                | BoardApiError::SplitRefused(_)
                | BoardApiError::ChecksDiffer
                | BoardApiError::NotVerified
                | BoardApiError::VerifiedTooOften
                | BoardApiError::AwaitsAnswer { .. }
                | BoardApiError::QuestionNotFound
                | BoardApiError::AlreadyAnswered { .. }
                | BoardApiError::QuestionWithdrawn { .. }
                | BoardApiError::Withdrawn { .. }
                | BoardApiError::Suspended { .. }
                | BoardApiError::NeedsItself
                | BoardApiError::UnknownProject
                | BoardApiError::BoundElsewhere { .. }
                | BoardApiError::OutcomeOnVerification
                | BoardApiError::HasHistory { .. }
                | BoardApiError::NeededBy { .. }
                | BoardApiError::TooLong { .. }
                | BoardApiError::ContextAlreadyWanted { .. } => {
                    SubmitItemError::ServerMisbehaved(None)
                }
            })
    }

    pub async fn judge(
        &self,
        name: &ItemName,
        plume: &PlumeName,
        judgement: &Judgement,
    ) -> Result<Option<ItemName>, JudgeItemError> {
        self.api
            .judge(name, plume, judgement)
            .await
            .map_err(|error| match error {
                BoardApiError::NotFound => JudgeItemError::NotFound,
                BoardApiError::NotClaimed => JudgeItemError::NotClaimed,
                BoardApiError::ClaimedByOther { by } => JudgeItemError::ClaimedByOther { by },
                BoardApiError::LeaseExpired => JudgeItemError::LeaseExpired,
                BoardApiError::ItemDone => JudgeItemError::AlreadyDone,
                BoardApiError::VerdictOnWork => JudgeItemError::VerdictOnWork,
                BoardApiError::WorkNotBuilt => JudgeItemError::WorkNotBuilt,
                BoardApiError::OtherCommit => JudgeItemError::OtherCommit,
                BoardApiError::ResultsRefused(message) => JudgeItemError::ResultsRefused(message),
                BoardApiError::QuestionOpen { question } => {
                    JudgeItemError::QuestionOpen { question }
                }
                BoardApiError::Contended => JudgeItemError::Contended,
                BoardApiError::InvalidFields(fields) => JudgeItemError::InvalidFields(fields),
                BoardApiError::Unreachable(fault) => JudgeItemError::ServerUnreachable(fault),
                BoardApiError::BoardUnavailable => JudgeItemError::BoardUnavailable,
                BoardApiError::BadResponse(fault) => JudgeItemError::ServerMisbehaved(Some(fault)),
                BoardApiError::AlreadyExists
                | BoardApiError::UnknownVerifiedItem
                | BoardApiError::VerifiesAVerification
                | BoardApiError::MissingOutcome
                | BoardApiError::UnknownLinkedItem(_)
                | BoardApiError::NeedsPerson
                | BoardApiError::MissingVerdict
                | BoardApiError::MissingCommit
                | BoardApiError::ChecksOnVerification
                | BoardApiError::NotSubmitted
                | BoardApiError::SplitRefused(_)
                | BoardApiError::ChecksDiffer
                | BoardApiError::NotVerified
                | BoardApiError::VerifiedTooOften
                | BoardApiError::AwaitsAnswer { .. }
                | BoardApiError::QuestionNotFound
                | BoardApiError::AlreadyAnswered { .. }
                | BoardApiError::QuestionWithdrawn { .. }
                | BoardApiError::Withdrawn { .. }
                | BoardApiError::Suspended { .. }
                | BoardApiError::NeedsItself
                | BoardApiError::UnknownProject
                | BoardApiError::BoundElsewhere { .. }
                | BoardApiError::OutcomeOnVerification
                | BoardApiError::HasHistory { .. }
                | BoardApiError::NeededBy { .. }
                | BoardApiError::TooLong { .. }
                | BoardApiError::ContextAlreadyWanted { .. } => {
                    JudgeItemError::ServerMisbehaved(None)
                }
            })
    }

    pub async fn verify_again(
        &self,
        work: &ItemName,
        commit: &CommitId,
        reason: VerifyAgainReason,
        by: &PlumeName,
    ) -> Result<ItemName, VerifyAgainError> {
        self.api
            .verify_again(work, commit, reason, by)
            .await
            .map_err(not_verified_again)
    }

    pub async fn open_rework(
        &self,
        work: &ItemName,
        commit: &CommitId,
        reason: ReworkReason,
        why: &Prose,
        by: &PlumeName,
    ) -> Result<ItemName, OpenReworkError> {
        self.api
            .open_rework(work, commit, reason, why, by)
            .await
            .map_err(not_reworked)
    }

    /// Says that verified work waits for a person to merge it, or, with `None`, that its pull
    /// request is merged or closed. Saying the same again is safe.
    pub async fn report_merge(
        &self,
        work: &ItemName,
        wait: Option<&MergeWait>,
    ) -> Result<(), ReportMergeError> {
        self.api
            .report_merge(work, wait, &[])
            .await
            .map_err(merge_not_reported)
    }

    /// Says that work reached the default branch, and which kept pictures it changed. Saying the
    /// same again is safe.
    pub async fn report_landed(
        &self,
        work: &ItemName,
        pictures: &[Line],
    ) -> Result<(), ReportMergeError> {
        self.api
            .report_merge(work, None, pictures)
            .await
            .map_err(merge_not_reported)
    }

    pub async fn report_checks(
        &self,
        name: &ItemName,
        plume: &PlumeName,
        commit: Option<&CommitId>,
        runs: &[CheckRun],
        merged_commit: Option<&CommitId>,
    ) -> Result<CheckReport, ReportChecksError> {
        let reported = self
            .api
            .report_checks(name, plume, commit, runs, merged_commit)
            .await;
        reported.map_err(checks_not_reported)
    }

    /// Reports on the latest submission for somebody who ran its checks by hand: all passed but
    /// the ones named. The results say that a person reported them.
    pub async fn report_checks_by_hand(
        &self,
        name: &ItemName,
        plume: &PlumeName,
        failed: &[CheckCommand],
    ) -> Result<CheckReport, ReportChecksError> {
        let item = self.api.detail(name).await.map_err(checks_not_reported)?;
        let commit = item.result.and_then(|result| result.final_commit);
        let unknown = failed
            .iter()
            .filter(|check| !item.brief.checks.contains(check));
        let runs: Vec<CheckRun> = item
            .brief
            .checks
            .iter()
            .chain(unknown)
            .map(|command| CheckRun {
                command: command.clone(),
                passed: !failed.contains(command),
                output: Some(CheckOutput::by_hand()),
            })
            .collect();
        self.report_checks(name, plume, commit.as_ref(), &runs, None)
            .await
    }

    pub async fn ask(
        &self,
        name: &ItemName,
        plume: &PlumeName,
        asking: &Asking,
    ) -> Result<Question, AskQuestionError> {
        self.api
            .ask(name, plume, asking)
            .await
            .map_err(|error| match error {
                BoardApiError::NotFound => AskQuestionError::NotFound,
                BoardApiError::NotClaimed => AskQuestionError::NotClaimed,
                BoardApiError::ClaimedByOther { by } => AskQuestionError::ClaimedByOther { by },
                BoardApiError::LeaseExpired => AskQuestionError::LeaseExpired,
                BoardApiError::ItemDone => AskQuestionError::AlreadyDone,
                BoardApiError::TooLong { max } => AskQuestionError::TooLong { max },
                BoardApiError::QuestionNotFound => AskQuestionError::UnknownQuestion,
                BoardApiError::AlreadyAnswered { by } => AskQuestionError::AlreadyAnswered { by },
                BoardApiError::QuestionWithdrawn { by } => AskQuestionError::Withdrawn { by },
                BoardApiError::Contended => AskQuestionError::Contended,
                BoardApiError::InvalidFields(fields) => AskQuestionError::InvalidFields(fields),
                BoardApiError::Unreachable(fault) => AskQuestionError::ServerUnreachable(fault),
                BoardApiError::BoardUnavailable => AskQuestionError::BoardUnavailable,
                BoardApiError::BadResponse(fault) => {
                    AskQuestionError::ServerMisbehaved(Some(fault))
                }
                BoardApiError::AlreadyExists
                | BoardApiError::UnknownVerifiedItem
                | BoardApiError::VerifiesAVerification
                | BoardApiError::MissingOutcome
                | BoardApiError::UnknownLinkedItem(_)
                | BoardApiError::NeedsPerson
                | BoardApiError::AwaitsAnswer { .. }
                | BoardApiError::ContextAlreadyWanted { .. }
                | BoardApiError::QuestionOpen { .. }
                | BoardApiError::MissingVerdict
                | BoardApiError::VerdictOnWork
                | BoardApiError::MissingCommit
                | BoardApiError::WorkNotBuilt
                | BoardApiError::OtherCommit
                | BoardApiError::ResultsRefused(_)
                | BoardApiError::ChecksOnVerification
                | BoardApiError::NotSubmitted
                | BoardApiError::Withdrawn { .. }
                | BoardApiError::Suspended { .. }
                | BoardApiError::NeedsItself
                | BoardApiError::UnknownProject
                | BoardApiError::BoundElsewhere { .. }
                | BoardApiError::OutcomeOnVerification
                | BoardApiError::HasHistory { .. }
                | BoardApiError::NeededBy { .. }
                | BoardApiError::SplitRefused(_)
                | BoardApiError::ChecksDiffer
                | BoardApiError::NotVerified
                | BoardApiError::VerifiedTooOften => AskQuestionError::ServerMisbehaved(None),
            })
    }

    /// Records what a person decided, under the name they go by.
    pub async fn answer(
        &self,
        id: &QuestionId,
        by: &PlumeName,
        answer: &AnswerText,
    ) -> Result<Question, AnswerQuestionError> {
        self.api
            .answer(id, by, answer)
            .await
            .map_err(|error| match error {
                BoardApiError::QuestionNotFound => AnswerQuestionError::NotFound,
                BoardApiError::AlreadyAnswered { by } => {
                    AnswerQuestionError::AlreadyAnswered { by }
                }
                BoardApiError::QuestionWithdrawn { by } => AnswerQuestionError::Withdrawn { by },
                BoardApiError::Contended => AnswerQuestionError::Contended,
                BoardApiError::InvalidFields(fields) => AnswerQuestionError::InvalidFields(fields),
                BoardApiError::Unreachable(fault) => AnswerQuestionError::ServerUnreachable(fault),
                BoardApiError::BoardUnavailable => AnswerQuestionError::BoardUnavailable,
                BoardApiError::BadResponse(fault) => {
                    AnswerQuestionError::ServerMisbehaved(Some(fault))
                }
                BoardApiError::NotFound
                | BoardApiError::AlreadyExists
                | BoardApiError::UnknownVerifiedItem
                | BoardApiError::VerifiesAVerification
                | BoardApiError::MissingOutcome
                | BoardApiError::UnknownLinkedItem(_)
                | BoardApiError::ClaimedByOther { .. }
                | BoardApiError::ItemDone
                | BoardApiError::NeedsPerson
                | BoardApiError::AwaitsAnswer { .. }
                | BoardApiError::ContextAlreadyWanted { .. }
                | BoardApiError::QuestionOpen { .. }
                | BoardApiError::MissingVerdict
                | BoardApiError::VerdictOnWork
                | BoardApiError::MissingCommit
                | BoardApiError::WorkNotBuilt
                | BoardApiError::OtherCommit
                | BoardApiError::ResultsRefused(_)
                | BoardApiError::ChecksOnVerification
                | BoardApiError::NotSubmitted
                | BoardApiError::SplitRefused(_)
                | BoardApiError::ChecksDiffer
                | BoardApiError::NotVerified
                | BoardApiError::VerifiedTooOften
                | BoardApiError::NotClaimed
                | BoardApiError::Withdrawn { .. }
                | BoardApiError::Suspended { .. }
                | BoardApiError::NeedsItself
                | BoardApiError::UnknownProject
                | BoardApiError::BoundElsewhere { .. }
                | BoardApiError::OutcomeOnVerification
                | BoardApiError::HasHistory { .. }
                | BoardApiError::NeededBy { .. }
                | BoardApiError::TooLong { .. }
                | BoardApiError::LeaseExpired => AnswerQuestionError::ServerMisbehaved(None),
            })
    }

    /// Gives the question back to the plumes, so that one explains it.
    pub async fn request_context(
        &self,
        id: &QuestionId,
        by: &PlumeName,
        missing: Option<&Remark>,
    ) -> Result<Question, RequestContextError> {
        self.api
            .request_context(id, by, missing)
            .await
            .map_err(|error| match error {
                BoardApiError::QuestionNotFound => RequestContextError::NotFound,
                BoardApiError::AlreadyAnswered { by } => {
                    RequestContextError::AlreadyAnswered { by }
                }
                BoardApiError::QuestionWithdrawn { by } => RequestContextError::Withdrawn { by },
                BoardApiError::ContextAlreadyWanted { by } => {
                    RequestContextError::AlreadyWanted { by }
                }
                BoardApiError::Contended => RequestContextError::Contended,
                BoardApiError::InvalidFields(fields) => RequestContextError::InvalidFields(fields),
                BoardApiError::Unreachable(fault) => RequestContextError::ServerUnreachable(fault),
                BoardApiError::BoardUnavailable => RequestContextError::BoardUnavailable,
                BoardApiError::BadResponse(fault) => {
                    RequestContextError::ServerMisbehaved(Some(fault))
                }
                BoardApiError::NotFound
                | BoardApiError::AlreadyExists
                | BoardApiError::UnknownVerifiedItem
                | BoardApiError::VerifiesAVerification
                | BoardApiError::MissingOutcome
                | BoardApiError::UnknownLinkedItem(_)
                | BoardApiError::ClaimedByOther { .. }
                | BoardApiError::ItemDone
                | BoardApiError::NeedsPerson
                | BoardApiError::AwaitsAnswer { .. }
                | BoardApiError::QuestionOpen { .. }
                | BoardApiError::MissingVerdict
                | BoardApiError::VerdictOnWork
                | BoardApiError::MissingCommit
                | BoardApiError::WorkNotBuilt
                | BoardApiError::OtherCommit
                | BoardApiError::ResultsRefused(_)
                | BoardApiError::ChecksOnVerification
                | BoardApiError::NotSubmitted
                | BoardApiError::SplitRefused(_)
                | BoardApiError::ChecksDiffer
                | BoardApiError::NotVerified
                | BoardApiError::VerifiedTooOften
                | BoardApiError::NotClaimed
                | BoardApiError::Withdrawn { .. }
                | BoardApiError::Suspended { .. }
                | BoardApiError::NeedsItself
                | BoardApiError::UnknownProject
                | BoardApiError::BoundElsewhere { .. }
                | BoardApiError::OutcomeOnVerification
                | BoardApiError::HasHistory { .. }
                | BoardApiError::NeededBy { .. }
                | BoardApiError::TooLong { .. }
                | BoardApiError::LeaseExpired => RequestContextError::ServerMisbehaved(None),
            })
    }

    /// Takes back a question the plume was to explain, and keeps the item.
    pub async fn withdraw_question(
        &self,
        id: &QuestionId,
        plume: &PlumeName,
        reason: &Remark,
    ) -> Result<Question, WithdrawQuestionError> {
        self.api
            .withdraw_question(id, plume, reason)
            .await
            .map_err(|error| match error {
                BoardApiError::QuestionNotFound => WithdrawQuestionError::NotFound,
                BoardApiError::AlreadyAnswered { by } => {
                    WithdrawQuestionError::AlreadyAnswered { by }
                }
                BoardApiError::QuestionWithdrawn { by } => WithdrawQuestionError::Withdrawn { by },
                BoardApiError::NotClaimed => WithdrawQuestionError::NotClaimed,
                BoardApiError::ClaimedByOther { by } => {
                    WithdrawQuestionError::ClaimedByOther { by }
                }
                BoardApiError::LeaseExpired => WithdrawQuestionError::LeaseExpired,
                BoardApiError::Contended => WithdrawQuestionError::Contended,
                BoardApiError::InvalidFields(fields) => {
                    WithdrawQuestionError::InvalidFields(fields)
                }
                BoardApiError::Unreachable(fault) => {
                    WithdrawQuestionError::ServerUnreachable(fault)
                }
                BoardApiError::BoardUnavailable => WithdrawQuestionError::BoardUnavailable,
                BoardApiError::BadResponse(fault) => {
                    WithdrawQuestionError::ServerMisbehaved(Some(fault))
                }
                BoardApiError::NotFound
                | BoardApiError::AlreadyExists
                | BoardApiError::UnknownVerifiedItem
                | BoardApiError::VerifiesAVerification
                | BoardApiError::MissingOutcome
                | BoardApiError::UnknownLinkedItem(_)
                | BoardApiError::ItemDone
                | BoardApiError::NeedsPerson
                | BoardApiError::AwaitsAnswer { .. }
                | BoardApiError::ContextAlreadyWanted { .. }
                | BoardApiError::QuestionOpen { .. }
                | BoardApiError::MissingVerdict
                | BoardApiError::VerdictOnWork
                | BoardApiError::MissingCommit
                | BoardApiError::WorkNotBuilt
                | BoardApiError::OtherCommit
                | BoardApiError::ResultsRefused(_)
                | BoardApiError::ChecksOnVerification
                | BoardApiError::NotSubmitted
                | BoardApiError::Withdrawn { .. }
                | BoardApiError::Suspended { .. }
                | BoardApiError::NeedsItself
                | BoardApiError::UnknownProject
                | BoardApiError::BoundElsewhere { .. }
                | BoardApiError::OutcomeOnVerification
                | BoardApiError::HasHistory { .. }
                | BoardApiError::NeededBy { .. }
                | BoardApiError::TooLong { .. }
                | BoardApiError::SplitRefused(_)
                | BoardApiError::ChecksDiffer
                | BoardApiError::NotVerified
                | BoardApiError::VerifiedTooOften => WithdrawQuestionError::ServerMisbehaved(None),
            })
    }

    pub async fn questions(&self) -> Result<QuestionsView, ListQuestionsError> {
        let questions = self.api.questions().await.map_err(|error| match error {
            BoardApiError::Unreachable(fault) => ListQuestionsError::ServerUnreachable(fault),
            BoardApiError::BoardUnavailable => ListQuestionsError::BoardUnavailable,
            BoardApiError::BadResponse(fault) => ListQuestionsError::ServerMisbehaved(Some(fault)),
            BoardApiError::NotFound
            | BoardApiError::AlreadyExists
            | BoardApiError::UnknownVerifiedItem
            | BoardApiError::VerifiesAVerification
            | BoardApiError::MissingOutcome
            | BoardApiError::UnknownLinkedItem(_)
            | BoardApiError::ClaimedByOther { .. }
            | BoardApiError::ItemDone
            | BoardApiError::NeedsPerson
            | BoardApiError::AwaitsAnswer { .. }
            | BoardApiError::QuestionNotFound
            | BoardApiError::AlreadyAnswered { .. }
            | BoardApiError::QuestionWithdrawn { .. }
            | BoardApiError::ContextAlreadyWanted { .. }
            | BoardApiError::QuestionOpen { .. }
            | BoardApiError::MissingVerdict
            | BoardApiError::VerdictOnWork
            | BoardApiError::MissingCommit
            | BoardApiError::WorkNotBuilt
            | BoardApiError::OtherCommit
            | BoardApiError::ResultsRefused(_)
            | BoardApiError::ChecksOnVerification
            | BoardApiError::NotSubmitted
            | BoardApiError::SplitRefused(_)
            | BoardApiError::ChecksDiffer
            | BoardApiError::NotVerified
            | BoardApiError::VerifiedTooOften
            | BoardApiError::NotClaimed
            | BoardApiError::LeaseExpired
            | BoardApiError::Contended
            | BoardApiError::Withdrawn { .. }
            | BoardApiError::Suspended { .. }
            | BoardApiError::NeedsItself
            | BoardApiError::UnknownProject
            | BoardApiError::BoundElsewhere { .. }
            | BoardApiError::OutcomeOnVerification
            | BoardApiError::HasHistory { .. }
            | BoardApiError::NeededBy { .. }
            | BoardApiError::TooLong { .. }
            | BoardApiError::InvalidFields(_) => ListQuestionsError::ServerMisbehaved(None),
        })?;
        Ok(QuestionsView::arrange(questions.now, questions.asked))
    }

    /// A person takes an item no plume holds off the work. It stays on the board, and nothing that
    /// needs it is offered either.
    pub async fn withdraw(
        &self,
        name: &ItemName,
        by: &PlumeName,
        reason: &Remark,
    ) -> Result<Card, WithdrawItemError> {
        self.api
            .withdraw(name, by, reason)
            .await
            .map_err(not_withdrawn)
    }

    /// A person changes what an item no plume holds asks for.
    pub async fn edit(
        &self,
        name: &ItemName,
        by: &PlumeName,
        changes: &ItemChanges,
    ) -> Result<Edited, EditItemError> {
        self.api.edit(name, by, changes).await.map_err(not_edited)
    }

    /// A person deletes items no plume ever claimed, with any that need them, all or none.
    pub async fn delete(&self, names: &[ItemName]) -> Result<(), DeleteItemsError> {
        self.api.delete(names).await.map_err(not_deleted)
    }

    /// Every plume that asked for work, builders and designers alike, ordered by name.
    pub async fn plumes(&self) -> Result<Vec<PlumePresence>, ListPlumesError> {
        self.api.plumes().await.map_err(plumes_not_listed)
    }

    /// What each plume spent since `since` (typically local midnight on the person's machine),
    /// from the runs of its sessions that started at or after it. A plume with no run since then
    /// is not in it.
    pub async fn plume_costs(
        &self,
        since: UnixMillis,
    ) -> Result<BTreeMap<PlumeName, ItemCost>, ListPlumesError> {
        self.api.plume_costs(since).await.map_err(plumes_not_listed)
    }

    /// A person has every item the plume gave back offered to it again, and learns which.
    pub async fn offer_again(&self, plume: &PlumeName) -> Result<Vec<ItemName>, OfferAgainError> {
        self.api.offer_again(plume).await.map_err(not_offered_again)
    }

    /// What every model's tokens are priced at, ordered by model.
    pub async fn prices(&self) -> Result<Vec<ModelPrice>, ListPricesError> {
        self.api.prices().await.map_err(prices_not_listed)
    }

    /// A person sets the price of a model, or adds a model. Every item's cost follows it.
    pub async fn set_price(&self, change: &PriceChange) -> Result<ModelPrice, SetPriceError> {
        self.api.set_price(change).await.map_err(price_not_set)
    }

    pub async fn allow(&self, name: &ItemName) -> Result<Card, AllowItemError> {
        self.api.allow(name).await.map_err(|error| match error {
            BoardApiError::NotFound => AllowItemError::NotFound,
            BoardApiError::AwaitsAnswer { question } => AllowItemError::AwaitsAnswer { question },
            BoardApiError::Contended => AllowItemError::Contended,
            BoardApiError::InvalidFields(fields) => AllowItemError::InvalidFields(fields),
            BoardApiError::Unreachable(fault) => AllowItemError::ServerUnreachable(fault),
            BoardApiError::BoardUnavailable => AllowItemError::BoardUnavailable,
            BoardApiError::BadResponse(fault) => AllowItemError::ServerMisbehaved(Some(fault)),
            BoardApiError::AlreadyExists
            | BoardApiError::UnknownVerifiedItem
            | BoardApiError::VerifiesAVerification
            | BoardApiError::MissingOutcome
            | BoardApiError::UnknownLinkedItem(_)
            | BoardApiError::ClaimedByOther { .. }
            | BoardApiError::ItemDone
            | BoardApiError::NeedsPerson
            | BoardApiError::MissingVerdict
            | BoardApiError::VerdictOnWork
            | BoardApiError::MissingCommit
            | BoardApiError::WorkNotBuilt
            | BoardApiError::OtherCommit
            | BoardApiError::ResultsRefused(_)
            | BoardApiError::ChecksOnVerification
            | BoardApiError::NotSubmitted
            | BoardApiError::SplitRefused(_)
            | BoardApiError::ChecksDiffer
            | BoardApiError::NotVerified
            | BoardApiError::VerifiedTooOften
            | BoardApiError::NotClaimed
            | BoardApiError::LeaseExpired
            | BoardApiError::QuestionNotFound
            | BoardApiError::AlreadyAnswered { .. }
            | BoardApiError::QuestionWithdrawn { .. }
            | BoardApiError::ContextAlreadyWanted { .. }
            | BoardApiError::Withdrawn { .. }
            | BoardApiError::Suspended { .. }
            | BoardApiError::NeedsItself
            | BoardApiError::UnknownProject
            | BoardApiError::BoundElsewhere { .. }
            | BoardApiError::OutcomeOnVerification
            | BoardApiError::HasHistory { .. }
            | BoardApiError::NeededBy { .. }
            | BoardApiError::TooLong { .. }
            | BoardApiError::QuestionOpen { .. } => AllowItemError::ServerMisbehaved(None),
        })
    }
}

fn not_withdrawn(error: BoardApiError) -> WithdrawItemError {
    match error {
        BoardApiError::NotFound => WithdrawItemError::NotFound,
        BoardApiError::ClaimedByOther { by } => WithdrawItemError::HeldBy { by },
        BoardApiError::AwaitsAnswer { question } => WithdrawItemError::AwaitsAnswer { question },
        BoardApiError::ItemDone => WithdrawItemError::AlreadyDone,
        BoardApiError::Contended => WithdrawItemError::Contended,
        BoardApiError::InvalidFields(fields) => WithdrawItemError::InvalidFields(fields),
        BoardApiError::Unreachable(fault) => WithdrawItemError::ServerUnreachable(fault),
        BoardApiError::BoardUnavailable => WithdrawItemError::BoardUnavailable,
        BoardApiError::BadResponse(fault) => WithdrawItemError::ServerMisbehaved(Some(fault)),
        BoardApiError::AlreadyExists
        | BoardApiError::UnknownVerifiedItem
        | BoardApiError::VerifiesAVerification
        | BoardApiError::MissingOutcome
        | BoardApiError::UnknownLinkedItem(_)
        | BoardApiError::NeedsPerson
        | BoardApiError::MissingVerdict
        | BoardApiError::VerdictOnWork
        | BoardApiError::MissingCommit
        | BoardApiError::WorkNotBuilt
        | BoardApiError::OtherCommit
        | BoardApiError::ResultsRefused(_)
        | BoardApiError::ChecksOnVerification
        | BoardApiError::NotSubmitted
        | BoardApiError::SplitRefused(_)
        | BoardApiError::ChecksDiffer
        | BoardApiError::NotVerified
        | BoardApiError::VerifiedTooOften
        | BoardApiError::NotClaimed
        | BoardApiError::LeaseExpired
        | BoardApiError::QuestionNotFound
        | BoardApiError::AlreadyAnswered { .. }
        | BoardApiError::QuestionWithdrawn { .. }
        | BoardApiError::ContextAlreadyWanted { .. }
        | BoardApiError::QuestionOpen { .. }
        | BoardApiError::Withdrawn { .. }
        | BoardApiError::Suspended { .. }
        | BoardApiError::NeedsItself
        | BoardApiError::UnknownProject
        | BoardApiError::BoundElsewhere { .. }
        | BoardApiError::OutcomeOnVerification
        | BoardApiError::HasHistory { .. }
        | BoardApiError::NeededBy { .. }
        | BoardApiError::TooLong { .. } => WithdrawItemError::ServerMisbehaved(None),
    }
}

fn not_edited(error: BoardApiError) -> EditItemError {
    match error {
        BoardApiError::NotFound => EditItemError::NotFound,
        BoardApiError::ClaimedByOther { by } => EditItemError::HeldBy { by },
        BoardApiError::AwaitsAnswer { question } => EditItemError::AwaitsAnswer { question },
        BoardApiError::ItemDone => EditItemError::AlreadyDone,
        BoardApiError::Withdrawn { by } => EditItemError::Withdrawn { by },
        BoardApiError::NeedsItself => EditItemError::NeedsItself,
        BoardApiError::UnknownLinkedItem(item) => EditItemError::UnknownNeed(item),
        BoardApiError::UnknownProject => EditItemError::UnknownProject,
        BoardApiError::ChecksOnVerification => EditItemError::ChecksOnVerification,
        BoardApiError::OutcomeOnVerification => EditItemError::OutcomeOnVerification,
        BoardApiError::Contended => EditItemError::Contended,
        BoardApiError::InvalidFields(fields) => EditItemError::InvalidFields(fields),
        BoardApiError::Unreachable(fault) => EditItemError::ServerUnreachable(fault),
        BoardApiError::BoardUnavailable => EditItemError::BoardUnavailable,
        BoardApiError::BadResponse(fault) => EditItemError::ServerMisbehaved(Some(fault)),
        BoardApiError::AlreadyExists
        | BoardApiError::UnknownVerifiedItem
        | BoardApiError::VerifiesAVerification
        | BoardApiError::MissingOutcome
        | BoardApiError::NeedsPerson
        | BoardApiError::MissingVerdict
        | BoardApiError::VerdictOnWork
        | BoardApiError::MissingCommit
        | BoardApiError::WorkNotBuilt
        | BoardApiError::OtherCommit
        | BoardApiError::ResultsRefused(_)
        | BoardApiError::NotSubmitted
        | BoardApiError::SplitRefused(_)
        | BoardApiError::ChecksDiffer
        | BoardApiError::NotVerified
        | BoardApiError::VerifiedTooOften
        | BoardApiError::NotClaimed
        | BoardApiError::LeaseExpired
        | BoardApiError::QuestionNotFound
        | BoardApiError::AlreadyAnswered { .. }
        | BoardApiError::QuestionWithdrawn { .. }
        | BoardApiError::ContextAlreadyWanted { .. }
        | BoardApiError::Suspended { .. }
        | BoardApiError::BoundElsewhere { .. }
        | BoardApiError::QuestionOpen { .. }
        | BoardApiError::HasHistory { .. }
        | BoardApiError::NeededBy { .. }
        | BoardApiError::TooLong { .. } => EditItemError::ServerMisbehaved(None),
    }
}

fn not_deleted(error: BoardApiError) -> DeleteItemsError {
    match error {
        BoardApiError::NotFound => DeleteItemsError::NotFound,
        BoardApiError::HasHistory { item } => DeleteItemsError::HasHistory { item },
        BoardApiError::NeededBy { item, by } => DeleteItemsError::NeededBy { item, by },
        BoardApiError::Contended => DeleteItemsError::Contended,
        BoardApiError::InvalidFields(fields) => DeleteItemsError::InvalidFields(fields),
        BoardApiError::Unreachable(fault) => DeleteItemsError::ServerUnreachable(fault),
        BoardApiError::BoardUnavailable => DeleteItemsError::BoardUnavailable,
        BoardApiError::BadResponse(fault) => DeleteItemsError::ServerMisbehaved(Some(fault)),
        BoardApiError::AlreadyExists
        | BoardApiError::TooLong { .. }
        | BoardApiError::UnknownVerifiedItem
        | BoardApiError::VerifiesAVerification
        | BoardApiError::MissingOutcome
        | BoardApiError::UnknownLinkedItem(_)
        | BoardApiError::NeedsPerson
        | BoardApiError::MissingVerdict
        | BoardApiError::VerdictOnWork
        | BoardApiError::MissingCommit
        | BoardApiError::WorkNotBuilt
        | BoardApiError::OtherCommit
        | BoardApiError::ResultsRefused(_)
        | BoardApiError::ChecksOnVerification
        | BoardApiError::NotSubmitted
        | BoardApiError::SplitRefused(_)
        | BoardApiError::ChecksDiffer
        | BoardApiError::NotVerified
        | BoardApiError::VerifiedTooOften
        | BoardApiError::NotClaimed
        | BoardApiError::LeaseExpired
        | BoardApiError::QuestionNotFound
        | BoardApiError::AlreadyAnswered { .. }
        | BoardApiError::QuestionWithdrawn { .. }
        | BoardApiError::ContextAlreadyWanted { .. }
        | BoardApiError::QuestionOpen { .. }
        | BoardApiError::Withdrawn { .. }
        | BoardApiError::Suspended { .. }
        | BoardApiError::NeedsItself
        | BoardApiError::UnknownProject
        | BoardApiError::BoundElsewhere { .. }
        | BoardApiError::OutcomeOnVerification
        | BoardApiError::ClaimedByOther { .. }
        | BoardApiError::ItemDone
        | BoardApiError::AwaitsAnswer { .. } => DeleteItemsError::ServerMisbehaved(None),
    }
}

fn plumes_not_listed(error: BoardApiError) -> ListPlumesError {
    match error {
        BoardApiError::Unreachable(fault) => ListPlumesError::ServerUnreachable(fault),
        BoardApiError::BoardUnavailable => ListPlumesError::BoardUnavailable,
        BoardApiError::BadResponse(fault) => ListPlumesError::ServerMisbehaved(Some(fault)),
        BoardApiError::NotFound
        | BoardApiError::AlreadyExists
        | BoardApiError::UnknownVerifiedItem
        | BoardApiError::VerifiesAVerification
        | BoardApiError::MissingOutcome
        | BoardApiError::UnknownLinkedItem(_)
        | BoardApiError::ClaimedByOther { .. }
        | BoardApiError::ItemDone
        | BoardApiError::NeedsPerson
        | BoardApiError::AwaitsAnswer { .. }
        | BoardApiError::QuestionNotFound
        | BoardApiError::AlreadyAnswered { .. }
        | BoardApiError::QuestionWithdrawn { .. }
        | BoardApiError::ContextAlreadyWanted { .. }
        | BoardApiError::QuestionOpen { .. }
        | BoardApiError::MissingVerdict
        | BoardApiError::VerdictOnWork
        | BoardApiError::MissingCommit
        | BoardApiError::WorkNotBuilt
        | BoardApiError::OtherCommit
        | BoardApiError::ResultsRefused(_)
        | BoardApiError::ChecksOnVerification
        | BoardApiError::NotSubmitted
        | BoardApiError::SplitRefused(_)
        | BoardApiError::ChecksDiffer
        | BoardApiError::NotVerified
        | BoardApiError::VerifiedTooOften
        | BoardApiError::NotClaimed
        | BoardApiError::LeaseExpired
        | BoardApiError::Contended
        | BoardApiError::Withdrawn { .. }
        | BoardApiError::Suspended { .. }
        | BoardApiError::NeedsItself
        | BoardApiError::UnknownProject
        | BoardApiError::BoundElsewhere { .. }
        | BoardApiError::OutcomeOnVerification
        | BoardApiError::HasHistory { .. }
        | BoardApiError::NeededBy { .. }
        | BoardApiError::TooLong { .. }
        | BoardApiError::InvalidFields(_) => ListPlumesError::ServerMisbehaved(None),
    }
}

fn not_offered_again(error: BoardApiError) -> OfferAgainError {
    match error {
        BoardApiError::Contended => OfferAgainError::Contended,
        BoardApiError::InvalidFields(fields) => OfferAgainError::InvalidFields(fields),
        BoardApiError::Unreachable(fault) => OfferAgainError::ServerUnreachable(fault),
        BoardApiError::BoardUnavailable => OfferAgainError::BoardUnavailable,
        BoardApiError::BadResponse(fault) => OfferAgainError::ServerMisbehaved(Some(fault)),
        BoardApiError::NotFound
        | BoardApiError::AlreadyExists
        | BoardApiError::UnknownVerifiedItem
        | BoardApiError::VerifiesAVerification
        | BoardApiError::MissingOutcome
        | BoardApiError::UnknownLinkedItem(_)
        | BoardApiError::ClaimedByOther { .. }
        | BoardApiError::ItemDone
        | BoardApiError::NeedsPerson
        | BoardApiError::AwaitsAnswer { .. }
        | BoardApiError::QuestionNotFound
        | BoardApiError::AlreadyAnswered { .. }
        | BoardApiError::QuestionWithdrawn { .. }
        | BoardApiError::ContextAlreadyWanted { .. }
        | BoardApiError::QuestionOpen { .. }
        | BoardApiError::MissingVerdict
        | BoardApiError::VerdictOnWork
        | BoardApiError::MissingCommit
        | BoardApiError::WorkNotBuilt
        | BoardApiError::OtherCommit
        | BoardApiError::ResultsRefused(_)
        | BoardApiError::ChecksOnVerification
        | BoardApiError::NotSubmitted
        | BoardApiError::SplitRefused(_)
        | BoardApiError::ChecksDiffer
        | BoardApiError::NotVerified
        | BoardApiError::VerifiedTooOften
        | BoardApiError::NotClaimed
        | BoardApiError::LeaseExpired
        | BoardApiError::Withdrawn { .. }
        | BoardApiError::Suspended { .. }
        | BoardApiError::NeedsItself
        | BoardApiError::UnknownProject
        | BoardApiError::BoundElsewhere { .. }
        | BoardApiError::OutcomeOnVerification
        | BoardApiError::HasHistory { .. }
        | BoardApiError::NeededBy { .. }
        | BoardApiError::TooLong { .. } => OfferAgainError::ServerMisbehaved(None),
    }
}

fn prices_not_listed(error: BoardApiError) -> ListPricesError {
    match error {
        BoardApiError::InvalidFields(fields) => ListPricesError::InvalidFields(fields),
        BoardApiError::Unreachable(fault) => ListPricesError::ServerUnreachable(fault),
        BoardApiError::BoardUnavailable => ListPricesError::BoardUnavailable,
        BoardApiError::BadResponse(fault) => ListPricesError::ServerMisbehaved(Some(fault)),
        BoardApiError::Contended
        | BoardApiError::NotFound
        | BoardApiError::AlreadyExists
        | BoardApiError::UnknownVerifiedItem
        | BoardApiError::VerifiesAVerification
        | BoardApiError::MissingOutcome
        | BoardApiError::UnknownLinkedItem(_)
        | BoardApiError::ClaimedByOther { .. }
        | BoardApiError::ItemDone
        | BoardApiError::NeedsPerson
        | BoardApiError::AwaitsAnswer { .. }
        | BoardApiError::QuestionNotFound
        | BoardApiError::AlreadyAnswered { .. }
        | BoardApiError::QuestionWithdrawn { .. }
        | BoardApiError::ContextAlreadyWanted { .. }
        | BoardApiError::QuestionOpen { .. }
        | BoardApiError::MissingVerdict
        | BoardApiError::VerdictOnWork
        | BoardApiError::MissingCommit
        | BoardApiError::WorkNotBuilt
        | BoardApiError::OtherCommit
        | BoardApiError::ResultsRefused(_)
        | BoardApiError::ChecksOnVerification
        | BoardApiError::NotSubmitted
        | BoardApiError::SplitRefused(_)
        | BoardApiError::ChecksDiffer
        | BoardApiError::NotVerified
        | BoardApiError::VerifiedTooOften
        | BoardApiError::NotClaimed
        | BoardApiError::LeaseExpired
        | BoardApiError::Withdrawn { .. }
        | BoardApiError::Suspended { .. }
        | BoardApiError::NeedsItself
        | BoardApiError::UnknownProject
        | BoardApiError::BoundElsewhere { .. }
        | BoardApiError::OutcomeOnVerification
        | BoardApiError::HasHistory { .. }
        | BoardApiError::NeededBy { .. }
        | BoardApiError::TooLong { .. } => ListPricesError::ServerMisbehaved(None),
    }
}

fn price_not_set(error: BoardApiError) -> SetPriceError {
    match error {
        BoardApiError::InvalidFields(fields) => SetPriceError::InvalidFields(fields),
        BoardApiError::Unreachable(fault) => SetPriceError::ServerUnreachable(fault),
        BoardApiError::BoardUnavailable => SetPriceError::BoardUnavailable,
        BoardApiError::BadResponse(fault) => SetPriceError::ServerMisbehaved(Some(fault)),
        BoardApiError::Contended
        | BoardApiError::NotFound
        | BoardApiError::AlreadyExists
        | BoardApiError::UnknownVerifiedItem
        | BoardApiError::VerifiesAVerification
        | BoardApiError::MissingOutcome
        | BoardApiError::UnknownLinkedItem(_)
        | BoardApiError::ClaimedByOther { .. }
        | BoardApiError::ItemDone
        | BoardApiError::NeedsPerson
        | BoardApiError::AwaitsAnswer { .. }
        | BoardApiError::QuestionNotFound
        | BoardApiError::AlreadyAnswered { .. }
        | BoardApiError::QuestionWithdrawn { .. }
        | BoardApiError::ContextAlreadyWanted { .. }
        | BoardApiError::QuestionOpen { .. }
        | BoardApiError::MissingVerdict
        | BoardApiError::VerdictOnWork
        | BoardApiError::MissingCommit
        | BoardApiError::WorkNotBuilt
        | BoardApiError::OtherCommit
        | BoardApiError::ResultsRefused(_)
        | BoardApiError::ChecksOnVerification
        | BoardApiError::NotSubmitted
        | BoardApiError::SplitRefused(_)
        | BoardApiError::ChecksDiffer
        | BoardApiError::NotVerified
        | BoardApiError::VerifiedTooOften
        | BoardApiError::NotClaimed
        | BoardApiError::LeaseExpired
        | BoardApiError::Withdrawn { .. }
        | BoardApiError::Suspended { .. }
        | BoardApiError::NeedsItself
        | BoardApiError::UnknownProject
        | BoardApiError::BoundElsewhere { .. }
        | BoardApiError::OutcomeOnVerification
        | BoardApiError::HasHistory { .. }
        | BoardApiError::NeededBy { .. }
        | BoardApiError::TooLong { .. } => SetPriceError::ServerMisbehaved(None),
    }
}

fn item_not_added(error: BoardApiError) -> AddItemError {
    match error {
        BoardApiError::AlreadyExists => AddItemError::AlreadyExists,
        BoardApiError::UnknownVerifiedItem => AddItemError::UnknownVerifiedItem,
        BoardApiError::MissingOutcome => AddItemError::MissingOutcome,
        BoardApiError::UnknownLinkedItem(item) => AddItemError::UnknownLinkedItem(item),
        BoardApiError::UnknownProject => AddItemError::UnknownProject,
        BoardApiError::BoundElsewhere { item, project } => {
            AddItemError::BoundElsewhere { item, project }
        }
        BoardApiError::VerifiesAVerification => AddItemError::VerifiesAVerification,
        BoardApiError::InvalidFields(fields) => AddItemError::InvalidFields(fields),
        BoardApiError::Unreachable(fault) => AddItemError::ServerUnreachable(fault),
        BoardApiError::BoardUnavailable => AddItemError::BoardUnavailable,
        BoardApiError::BadResponse(fault) => AddItemError::ServerMisbehaved(Some(fault)),
        BoardApiError::NotFound
        | BoardApiError::ClaimedByOther { .. }
        | BoardApiError::ItemDone
        | BoardApiError::NotClaimed
        | BoardApiError::LeaseExpired
        | BoardApiError::Contended
        | BoardApiError::NeedsPerson
        | BoardApiError::MissingVerdict
        | BoardApiError::VerdictOnWork
        | BoardApiError::MissingCommit
        | BoardApiError::WorkNotBuilt
        | BoardApiError::OtherCommit
        | BoardApiError::ResultsRefused(_)
        | BoardApiError::ChecksOnVerification
        | BoardApiError::NotSubmitted
        | BoardApiError::SplitRefused(_)
        | BoardApiError::ChecksDiffer
        | BoardApiError::NotVerified
        | BoardApiError::VerifiedTooOften
        | BoardApiError::AwaitsAnswer { .. }
        | BoardApiError::QuestionNotFound
        | BoardApiError::AlreadyAnswered { .. }
        | BoardApiError::QuestionWithdrawn { .. }
        | BoardApiError::ContextAlreadyWanted { .. }
        | BoardApiError::Withdrawn { .. }
        | BoardApiError::Suspended { .. }
        | BoardApiError::NeedsItself
        | BoardApiError::OutcomeOnVerification
        | BoardApiError::HasHistory { .. }
        | BoardApiError::NeededBy { .. }
        | BoardApiError::TooLong { .. }
        | BoardApiError::QuestionOpen { .. } => AddItemError::ServerMisbehaved(None),
    }
}

fn item_not_split(error: BoardApiError) -> SplitItemError {
    match error {
        BoardApiError::NotFound => SplitItemError::NotFound,
        BoardApiError::NotClaimed => SplitItemError::NotClaimed,
        BoardApiError::ClaimedByOther { by } => SplitItemError::ClaimedByOther { by },
        BoardApiError::LeaseExpired => SplitItemError::LeaseExpired,
        BoardApiError::ItemDone => SplitItemError::AlreadyDone,
        BoardApiError::SplitRefused(problem) => SplitItemError::Refused(problem),
        BoardApiError::AlreadyExists => SplitItemError::NameTaken,
        BoardApiError::UnknownLinkedItem(item) => SplitItemError::UnknownLinkedItem(item),
        BoardApiError::Contended => SplitItemError::Contended,
        BoardApiError::InvalidFields(fields) => SplitItemError::InvalidFields(fields),
        BoardApiError::Unreachable(fault) => SplitItemError::ServerUnreachable(fault),
        BoardApiError::BoardUnavailable => SplitItemError::BoardUnavailable,
        BoardApiError::BadResponse(fault) => SplitItemError::ServerMisbehaved(Some(fault)),
        BoardApiError::UnknownVerifiedItem
        | BoardApiError::VerifiesAVerification
        | BoardApiError::MissingOutcome
        | BoardApiError::NeedsPerson
        | BoardApiError::MissingVerdict
        | BoardApiError::VerdictOnWork
        | BoardApiError::MissingCommit
        | BoardApiError::WorkNotBuilt
        | BoardApiError::OtherCommit
        | BoardApiError::ResultsRefused(_)
        | BoardApiError::ChecksOnVerification
        | BoardApiError::NotSubmitted
        | BoardApiError::ChecksDiffer
        | BoardApiError::NotVerified
        | BoardApiError::VerifiedTooOften
        | BoardApiError::AwaitsAnswer { .. }
        | BoardApiError::QuestionNotFound
        | BoardApiError::AlreadyAnswered { .. }
        | BoardApiError::QuestionWithdrawn { .. }
        | BoardApiError::ContextAlreadyWanted { .. }
        | BoardApiError::Withdrawn { .. }
        | BoardApiError::Suspended { .. }
        | BoardApiError::NeedsItself
        | BoardApiError::UnknownProject
        | BoardApiError::BoundElsewhere { .. }
        | BoardApiError::OutcomeOnVerification
        | BoardApiError::HasHistory { .. }
        | BoardApiError::NeededBy { .. }
        | BoardApiError::TooLong { .. }
        | BoardApiError::QuestionOpen { .. } => SplitItemError::ServerMisbehaved(None),
    }
}

fn merge_not_reported(error: BoardApiError) -> ReportMergeError {
    match error {
        BoardApiError::NotFound => ReportMergeError::NotFound,
        BoardApiError::NotVerified => ReportMergeError::NotDoneWork,
        BoardApiError::Contended => ReportMergeError::Contended,
        BoardApiError::InvalidFields(fields) => ReportMergeError::InvalidFields(fields),
        BoardApiError::Unreachable(fault) => ReportMergeError::ServerUnreachable(fault),
        BoardApiError::BoardUnavailable => ReportMergeError::BoardUnavailable,
        BoardApiError::BadResponse(fault) => ReportMergeError::ServerMisbehaved(Some(fault)),
        BoardApiError::AlreadyExists
        | BoardApiError::VerifiedTooOften
        | BoardApiError::UnknownVerifiedItem
        | BoardApiError::VerifiesAVerification
        | BoardApiError::MissingOutcome
        | BoardApiError::UnknownLinkedItem(_)
        | BoardApiError::ClaimedByOther { .. }
        | BoardApiError::ItemDone
        | BoardApiError::NeedsPerson
        | BoardApiError::MissingVerdict
        | BoardApiError::VerdictOnWork
        | BoardApiError::MissingCommit
        | BoardApiError::WorkNotBuilt
        | BoardApiError::OtherCommit
        | BoardApiError::ResultsRefused(_)
        | BoardApiError::ChecksOnVerification
        | BoardApiError::NotSubmitted
        | BoardApiError::ChecksDiffer
        | BoardApiError::SplitRefused(_)
        | BoardApiError::NotClaimed
        | BoardApiError::LeaseExpired
        | BoardApiError::AwaitsAnswer { .. }
        | BoardApiError::QuestionNotFound
        | BoardApiError::AlreadyAnswered { .. }
        | BoardApiError::QuestionWithdrawn { .. }
        | BoardApiError::ContextAlreadyWanted { .. }
        | BoardApiError::Withdrawn { .. }
        | BoardApiError::Suspended { .. }
        | BoardApiError::NeedsItself
        | BoardApiError::UnknownProject
        | BoardApiError::BoundElsewhere { .. }
        | BoardApiError::OutcomeOnVerification
        | BoardApiError::HasHistory { .. }
        | BoardApiError::NeededBy { .. }
        | BoardApiError::TooLong { .. }
        | BoardApiError::QuestionOpen { .. } => ReportMergeError::ServerMisbehaved(None),
    }
}

fn not_verified_again(error: BoardApiError) -> VerifyAgainError {
    match error {
        BoardApiError::NotFound => VerifyAgainError::NotFound,
        BoardApiError::NotVerified => VerifyAgainError::NotVerified,
        BoardApiError::VerifiedTooOften => VerifyAgainError::TooOften,
        BoardApiError::Contended => VerifyAgainError::Contended,
        BoardApiError::InvalidFields(fields) => VerifyAgainError::InvalidFields(fields),
        BoardApiError::Unreachable(fault) => VerifyAgainError::ServerUnreachable(fault),
        BoardApiError::BoardUnavailable => VerifyAgainError::BoardUnavailable,
        BoardApiError::BadResponse(fault) => VerifyAgainError::ServerMisbehaved(Some(fault)),
        BoardApiError::AlreadyExists
        | BoardApiError::UnknownVerifiedItem
        | BoardApiError::VerifiesAVerification
        | BoardApiError::MissingOutcome
        | BoardApiError::UnknownLinkedItem(_)
        | BoardApiError::ClaimedByOther { .. }
        | BoardApiError::ItemDone
        | BoardApiError::NeedsPerson
        | BoardApiError::MissingVerdict
        | BoardApiError::VerdictOnWork
        | BoardApiError::MissingCommit
        | BoardApiError::WorkNotBuilt
        | BoardApiError::OtherCommit
        | BoardApiError::ResultsRefused(_)
        | BoardApiError::ChecksOnVerification
        | BoardApiError::NotSubmitted
        | BoardApiError::ChecksDiffer
        | BoardApiError::SplitRefused(_)
        | BoardApiError::NotClaimed
        | BoardApiError::LeaseExpired
        | BoardApiError::AwaitsAnswer { .. }
        | BoardApiError::QuestionNotFound
        | BoardApiError::AlreadyAnswered { .. }
        | BoardApiError::QuestionWithdrawn { .. }
        | BoardApiError::ContextAlreadyWanted { .. }
        | BoardApiError::Withdrawn { .. }
        | BoardApiError::Suspended { .. }
        | BoardApiError::NeedsItself
        | BoardApiError::UnknownProject
        | BoardApiError::BoundElsewhere { .. }
        | BoardApiError::OutcomeOnVerification
        | BoardApiError::HasHistory { .. }
        | BoardApiError::NeededBy { .. }
        | BoardApiError::TooLong { .. }
        | BoardApiError::QuestionOpen { .. } => VerifyAgainError::ServerMisbehaved(None),
    }
}

fn not_reworked(error: BoardApiError) -> OpenReworkError {
    match error {
        BoardApiError::NotFound => OpenReworkError::NotFound,
        BoardApiError::NotVerified => OpenReworkError::NotVerified,
        BoardApiError::VerifiedTooOften => OpenReworkError::TooOften,
        BoardApiError::Contended => OpenReworkError::Contended,
        BoardApiError::InvalidFields(fields) => OpenReworkError::InvalidFields(fields),
        BoardApiError::Unreachable(fault) => OpenReworkError::ServerUnreachable(fault),
        BoardApiError::BoardUnavailable => OpenReworkError::BoardUnavailable,
        BoardApiError::BadResponse(fault) => OpenReworkError::ServerMisbehaved(Some(fault)),
        BoardApiError::AlreadyExists
        | BoardApiError::UnknownVerifiedItem
        | BoardApiError::VerifiesAVerification
        | BoardApiError::MissingOutcome
        | BoardApiError::UnknownLinkedItem(_)
        | BoardApiError::ClaimedByOther { .. }
        | BoardApiError::ItemDone
        | BoardApiError::NeedsPerson
        | BoardApiError::MissingVerdict
        | BoardApiError::VerdictOnWork
        | BoardApiError::MissingCommit
        | BoardApiError::WorkNotBuilt
        | BoardApiError::OtherCommit
        | BoardApiError::ResultsRefused(_)
        | BoardApiError::ChecksOnVerification
        | BoardApiError::NotSubmitted
        | BoardApiError::ChecksDiffer
        | BoardApiError::SplitRefused(_)
        | BoardApiError::NotClaimed
        | BoardApiError::LeaseExpired
        | BoardApiError::AwaitsAnswer { .. }
        | BoardApiError::QuestionNotFound
        | BoardApiError::AlreadyAnswered { .. }
        | BoardApiError::QuestionWithdrawn { .. }
        | BoardApiError::ContextAlreadyWanted { .. }
        | BoardApiError::Withdrawn { .. }
        | BoardApiError::Suspended { .. }
        | BoardApiError::NeedsItself
        | BoardApiError::UnknownProject
        | BoardApiError::BoundElsewhere { .. }
        | BoardApiError::OutcomeOnVerification
        | BoardApiError::HasHistory { .. }
        | BoardApiError::NeededBy { .. }
        | BoardApiError::TooLong { .. }
        | BoardApiError::QuestionOpen { .. } => OpenReworkError::ServerMisbehaved(None),
    }
}

fn checks_not_reported(error: BoardApiError) -> ReportChecksError {
    match error {
        BoardApiError::NotFound => ReportChecksError::NotFound,
        BoardApiError::NotClaimed => ReportChecksError::NotClaimed,
        BoardApiError::ClaimedByOther { by } => ReportChecksError::ClaimedByOther { by },
        BoardApiError::LeaseExpired => ReportChecksError::LeaseExpired,
        BoardApiError::ItemDone => ReportChecksError::AlreadyDone,
        BoardApiError::ChecksOnVerification => ReportChecksError::ChecksOnVerification,
        BoardApiError::NotSubmitted => ReportChecksError::NotSubmitted,
        BoardApiError::OtherCommit => ReportChecksError::OtherCommit,
        BoardApiError::ChecksDiffer => ReportChecksError::ChecksDiffer,
        BoardApiError::Contended => ReportChecksError::Contended,
        BoardApiError::InvalidFields(fields) => ReportChecksError::InvalidFields(fields),
        BoardApiError::Unreachable(fault) => ReportChecksError::ServerUnreachable(fault),
        BoardApiError::BoardUnavailable => ReportChecksError::BoardUnavailable,
        BoardApiError::BadResponse(fault) => ReportChecksError::ServerMisbehaved(Some(fault)),
        BoardApiError::AlreadyExists
        | BoardApiError::NotVerified
        | BoardApiError::VerifiedTooOften
        | BoardApiError::UnknownVerifiedItem
        | BoardApiError::VerifiesAVerification
        | BoardApiError::MissingOutcome
        | BoardApiError::UnknownLinkedItem(_)
        | BoardApiError::NeedsPerson
        | BoardApiError::MissingVerdict
        | BoardApiError::ResultsRefused(_)
        | BoardApiError::VerdictOnWork
        | BoardApiError::MissingCommit
        | BoardApiError::WorkNotBuilt
        | BoardApiError::AwaitsAnswer { .. }
        | BoardApiError::QuestionNotFound
        | BoardApiError::AlreadyAnswered { .. }
        | BoardApiError::QuestionWithdrawn { .. }
        | BoardApiError::ContextAlreadyWanted { .. }
        | BoardApiError::Withdrawn { .. }
        | BoardApiError::Suspended { .. }
        | BoardApiError::NeedsItself
        | BoardApiError::UnknownProject
        | BoardApiError::BoundElsewhere { .. }
        | BoardApiError::OutcomeOnVerification
        | BoardApiError::HasHistory { .. }
        | BoardApiError::NeededBy { .. }
        | BoardApiError::SplitRefused(_)
        | BoardApiError::TooLong { .. }
        | BoardApiError::QuestionOpen { .. } => ReportChecksError::ServerMisbehaved(None),
    }
}
