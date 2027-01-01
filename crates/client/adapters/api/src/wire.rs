use std::collections::BTreeSet;
use std::fmt::Display;
use std::time::Duration;

use plumage_client_app::{
    Asking, Assignee, CheckReport, Draft, ItemChanges, ModelPrice, PriceChange, ProgressNote,
    Questions, RunReport, Splitting, StatusSaid,
};
use plumage_client_domain::{
    AfterMerge, AskedQuestion, AwaitedDesign, Brief, Card, CardState, CheckRun, Checked, GaveUp,
    HeldBack, IssueReading, IssueText, ItemDetail, ItemStep, LinkedIssue, Links, Pausing,
    ProgressEntry, RepoGap, RepoWanted, RunCost, SharedDesign, ShownStatus, Split, Taking,
    UnreadIssue, WorkResult,
};
use plumage_kernel::{
    AerieKind, AnswerText, BranchName, CheckCommand, CheckOutput, Choice, Choices, ChoicesError,
    CommitId, CommitIdError, Craft, Decision, DecisionId, DesignWait, EntryName, FieldChange,
    Finding, Gate, GateError, GateKind, Giver, ImageError, IssueRef, IssueRefError, ItemCost,
    ItemEdit, ItemField, ItemKind, ItemLevel, ItemName, Line, MergeWait, Micros, NameError,
    Opening, Outcome, Phase, PlumeName, PlumePresence, PlumeRole, ProjectId, Prose, Question,
    QuestionId, QuestionText, Recorded, ReleaseReason, Remark, RepoName, Results, ReworkReason,
    Ruling, SessionCost, Stage, Statement, StatusSource, Step, StepKind, Suspension, Tag,
    TextError, Title, TitleError, TokenUsage, Turn, UnixMillis, Verdict, VerifyAgainReason,
    VerifyWhen, Withdrawal, WorkId,
};
use plumage_protocol::board::v1 as pb;

#[derive(Debug, thiserror::Error)]
pub enum WireError {
    #[error("the response has no item")]
    MissingItem,
    #[error("the response does not say how the project is suspended")]
    MissingSuspension,
    #[error("`{field}` holds an invalid name on a tracker")]
    BadTrackerName {
        field: &'static str,
        #[source]
        source: plumage_kernel::TrackerNameError,
    },
    #[error("an idea has no level or one this client does not know: {0}")]
    UnknownIdeaLevel(i32),
    #[error(
        "an idea has no record of what the tracker was told or one this client does not know: {0}"
    )]
    UnknownIdeaTold(i32),
    #[error("item {item:?} has no state")]
    MissingState { item: String },
    #[error("`{field}` holds an invalid name")]
    BadName {
        field: &'static str,
        #[source]
        source: NameError,
    },
    #[error("an item has an invalid title")]
    BadTitle(#[source] TitleError),
    #[error("`{field}` holds invalid text")]
    BadText {
        field: &'static str,
        #[source]
        source: TextError,
    },
    #[error("a message holds an invalid picture")]
    Image(#[source] ImageError),
    #[error("`{field}` holds an invalid commit id")]
    BadCommit {
        field: &'static str,
        #[source]
        source: CommitIdError,
    },
    #[error("a session of the item has no price or word that it has none")]
    MissingPrice,
    #[error("a status has no phase")]
    MissingPhase,
    #[error("the response has no model price")]
    MissingModelPrice,
    #[error("`{field}` holds an invalid issue link")]
    BadIssue {
        field: &'static str,
        #[source]
        source: IssueRefError,
    },
    #[error("the response has no question")]
    MissingQuestion,
    #[error("question {question} has nobody asking it")]
    NothingAsked { question: String },
    #[error("a turn of a question says nothing")]
    MissingStep,
    #[error("a question has impossible choices")]
    BadChoices(#[source] ChoicesError),
    #[error("step kind {0} is not one this client knows")]
    UnknownStepKind(i32),
    #[error("verdict {0} is not one this client knows")]
    UnknownVerdict(i32),
    #[error("error reason {0:?} is not one this client knows")]
    UnknownReason(String),
    #[error("the error has no reason attached")]
    NoReason,
    #[error("error reason {0:?} does not belong to this request")]
    OtherReason(String),
    #[error("the response has no project")]
    MissingProject,
    #[error("the response has no brief")]
    MissingBrief,
    #[error("the response has no design")]
    MissingDesign,
    #[error("the response has no sign-off")]
    MissingSignOff,
    #[error("the response has no preview")]
    MissingPreview,
    #[error("the response has no spec line")]
    MissingSpecLine,
    #[error("`{0}` names no feature")]
    MissingWorkRef(&'static str),
    #[error("a spec line has no wording or no cause")]
    MissingSpecPart,
    #[error("the response has no note of what was built differently")]
    MissingBuiltDifferently,
    #[error("a spec link of {field} cannot be read")]
    BadSpecLink {
        field: &'static str,
        #[source]
        source: plumage_kernel::CauseParts,
    },
    #[error("the gates are not a valid list")]
    BadGates {
        #[source]
        source: GateError,
    },
    #[error("{field} names no kind of what Aerie does by itself: {raw:?}")]
    UnknownAerieKind { field: &'static str, raw: String },
    #[error("{field} names no merge gate: {raw:?}")]
    UnknownGate { field: &'static str, raw: String },
    #[error("a piece of work is missing")]
    MissingWork,
    #[error("the response has no message")]
    MissingMessage,
    #[error("work state {0} is not one this client knows")]
    UnknownWorkState(i32),
    #[error("the response has no decision")]
    MissingDecision,
    #[error("decision {decision:?} has no wording")]
    NoWording { decision: String },
    #[error("a draft is missing")]
    MissingDraft,
    #[error("the server is older than this client and cannot do this")]
    Unimplemented,
    #[error("field {0} of an edit is not one this client knows")]
    UnknownField(i32),
    #[error("item level {0} is not one this client knows")]
    UnknownLevel(i32),
    #[error("plume role {0} is not one this client knows")]
    UnknownPlumeRole(i32),
    #[error("`{field}` holds {raw:?}, which is not a count")]
    BadCount { field: &'static str, raw: String },
    #[error("the response has no brain entry")]
    MissingBrainEntry,
    #[error("entry kind {0} is not one this client knows")]
    UnknownEntryKind(i32),
    #[error("brain freshness {0} is not one this client knows")]
    UnknownFreshness(i32),
    #[error("brain field {0} is not one this client knows")]
    UnknownBrainField(i32),
    #[error("feature item state {0} is not one this client knows")]
    UnknownFeatureItemState(i32),
}

pub fn entry_name(field: &'static str, raw: &str) -> Result<EntryName, WireError> {
    EntryName::parse(raw).map_err(|source| WireError::BadName { field, source })
}

pub fn prose(field: &'static str, raw: &str) -> Result<Prose, WireError> {
    text(field, Prose::parse)(raw)
}

pub fn line(field: &'static str, raw: &str) -> Result<Line, WireError> {
    text(field, Line::parse)(raw)
}

pub fn tag(field: &'static str, raw: &str) -> Result<Tag, WireError> {
    Tag::parse(raw).map_err(|source| WireError::BadName { field, source })
}

pub fn commit_id(field: &'static str, raw: &str) -> Result<CommitId, WireError> {
    CommitId::parse(raw).map_err(|source| WireError::BadCommit { field, source })
}

pub fn merge_wait(wait: &MergeWait) -> pb::MergeWait {
    pb::MergeWait {
        why: wait.why.to_string(),
        pull_request: wait.pull_request.to_string(),
        gate: wait
            .gate
            .map_or_else(String::new, |gate| gate.slug().to_owned()),
    }
}

fn design_wait(wait: &pb::DesignWait) -> Result<DesignWait, WireError> {
    Ok(DesignWait {
        project: ProjectId::parse(&wait.project).map_err(|source| WireError::BadName {
            field: "design.project",
            source,
        })?,
        name: text("design.name", Line::parse)(&wait.name)?,
    })
}

fn awaited_design(wait: &pb::DesignWait) -> Result<AwaitedDesign, WireError> {
    Ok(AwaitedDesign {
        wait: design_wait(wait)?,
        signed_off: wait.signed_off,
    })
}

fn merge_wait_of(wait: &pb::MergeWait) -> Result<MergeWait, WireError> {
    Ok(MergeWait {
        why: text("merge_wait.why", Line::parse)(&wait.why)?,
        pull_request: text("merge_wait.pull_request", Line::parse)(&wait.pull_request)?,
        gate: gate_wait(&wait.gate)?,
    })
}

pub fn rework_reason(reason: ReworkReason) -> pb::ReworkReason {
    match reason {
        ReworkReason::Conflict => pb::ReworkReason::Conflict,
        ReworkReason::CiFailed => pb::ReworkReason::CiFailed,
    }
}

pub fn verify_again_reason(reason: VerifyAgainReason) -> pb::VerifyAgainReason {
    match reason {
        VerifyAgainReason::DiffChanged => pb::VerifyAgainReason::DiffChanged,
    }
}

pub fn name(field: &'static str, raw: &str) -> Result<ItemName, WireError> {
    ItemName::parse(raw).map_err(|source| WireError::BadName { field, source })
}

fn item_name(field: &'static str, raw: &str) -> Result<ItemName, WireError> {
    ItemName::parse(raw).map_err(|source| WireError::BadName { field, source })
}

pub fn work_id(field: &'static str, raw: &str) -> Result<WorkId, WireError> {
    WorkId::parse(raw).map_err(|source| WireError::BadName { field, source })
}

pub fn gate(field: &'static str, raw: &str) -> Result<GateKind, WireError> {
    GateKind::from_slug(raw).ok_or_else(|| WireError::UnknownGate {
        field,
        raw: raw.to_owned(),
    })
}

pub fn aerie_kind(field: &'static str, raw: &str) -> Result<AerieKind, WireError> {
    AerieKind::from_slug(raw).ok_or_else(|| WireError::UnknownAerieKind {
        field,
        raw: raw.to_owned(),
    })
}

pub fn gate_with_setting(field: &'static str, raw: &str) -> Result<Gate, WireError> {
    Gate::parse(raw).map_err(|_unreadable| WireError::UnknownGate {
        field,
        raw: raw.to_owned(),
    })
}

pub fn gate_wait(raw: &str) -> Result<Option<GateKind>, WireError> {
    if raw.is_empty() {
        return Ok(None);
    }
    gate("merge_wait.gate", raw).map(Some)
}

pub fn plume(field: &'static str, raw: &str) -> Result<PlumeName, WireError> {
    PlumeName::parse(raw).map_err(|source| WireError::BadName { field, source })
}

fn verdict(raw: i32) -> Result<Option<Verdict>, WireError> {
    match pb::Verdict::try_from(raw) {
        Ok(pb::Verdict::Unspecified) => Ok(None),
        Ok(pb::Verdict::Pass) => Ok(Some(Verdict::Pass)),
        Ok(pb::Verdict::Fail) => Ok(Some(Verdict::Fail)),
        Err(_unknown) => Err(WireError::UnknownVerdict(raw)),
    }
}

fn level(raw: i32) -> Result<ItemLevel, WireError> {
    match pb::ItemLevel::try_from(raw) {
        Ok(pb::ItemLevel::Unspecified | pb::ItemLevel::Standard) => Ok(ItemLevel::Standard),
        Ok(pb::ItemLevel::Light) => Ok(ItemLevel::Light),
        Ok(pb::ItemLevel::Deep) => Ok(ItemLevel::Deep),
        Err(_unknown) => Err(WireError::UnknownLevel(raw)),
    }
}

pub fn item_level(level: ItemLevel) -> pb::ItemLevel {
    match level {
        ItemLevel::Light => pb::ItemLevel::Light,
        ItemLevel::Standard => pb::ItemLevel::Standard,
        ItemLevel::Deep => pb::ItemLevel::Deep,
    }
}

fn repo_gap(item: &pb::Item) -> Result<Option<RepoGap>, WireError> {
    if item.names_no_repo {
        return Ok(Some(RepoGap::NamesNone));
    }
    let unserved = each(
        &item.unserved_repos,
        text("unserved_repos", RepoName::parse),
    )?;
    if !unserved.is_empty() {
        return Ok(Some(RepoGap::Unserved(unserved)));
    }
    Ok(item.repos_busy.then_some(RepoGap::Busy {
        paused: item.plumage_paused,
    }))
}

pub fn repo(field: &'static str, raw: &str) -> Result<RepoName, WireError> {
    text(field, RepoName::parse)(raw)
}

pub fn count(field: &'static str, raw: &str) -> Result<usize, WireError> {
    raw.parse()
        .map_err(|_bad: std::num::ParseIntError| WireError::BadCount {
            field,
            raw: raw.to_owned(),
        })
}

pub fn question_id(field: &'static str, raw: &str) -> Result<QuestionId, WireError> {
    QuestionId::parse(raw).map_err(|source| WireError::BadName { field, source })
}

pub(crate) fn statement(sent: &pb::Statement) -> Result<Statement, WireError> {
    let choices = sent.choices.iter().map(|choice| {
        Ok(Choice {
            text: text("choices.text", Line::parse)(&choice.text)?,
            leads_to: text("choices.leads_to", Line::parse)(&choice.leads_to)?,
        })
    });
    let choices = choices.collect::<Result<_, WireError>>()?;
    Ok(Statement {
        question: text("question", QuestionText::parse_stored)(&sent.question)?,
        why_it_matters: text("why_it_matters", Prose::parse)(&sent.why_it_matters)?,
        facts: text("facts", Prose::parse)(&sent.facts)?,
        choices: Choices::stored(choices).map_err(WireError::BadChoices)?,
    })
}

fn turn(sent: &pb::QuestionTurn) -> Result<Turn, WireError> {
    use pb::question_turn::Step as Sent;
    let step = match sent.step.as_ref().ok_or(WireError::MissingStep)? {
        Sent::Stated(stated) => Step::Stated(statement(stated)?),
        Sent::MoreWanted(wanted) => {
            Step::MoreWanted(given(&wanted.missing, text("missing", Remark::parse))?)
        }
        Sent::Answered(answer) => Step::Answered(text("answered", AnswerText::parse)(answer)?),
        Sent::Withdrawn(reason) => Step::Withdrawn(text("withdrawn", Remark::parse)(reason)?),
    };
    Ok(Turn {
        by: plume("by", &sent.by)?,
        at: UnixMillis::new(sent.at_ms),
        step,
    })
}

pub(crate) fn question(sent: &pb::Question) -> Result<Question, WireError> {
    let mut turns = sent.turns.iter().map(turn);
    let Some(Turn {
        by,
        at,
        step: Step::Stated(statement),
    }) = turns.next().transpose()?
    else {
        return Err(WireError::NothingAsked {
            question: sent.id.clone(),
        });
    };
    Ok(Question {
        id: question_id("id", &sent.id)?,
        item: name("item", &sent.item)?,
        opening: Opening { by, at, statement },
        later: turns.collect::<Result<_, _>>()?,
    })
}

pub fn required_question(sent: Option<&pb::Question>) -> Result<Question, WireError> {
    sent.ok_or(WireError::MissingQuestion).and_then(question)
}

pub fn questions(response: &pb::ListQuestionsResponse) -> Result<Questions, WireError> {
    Ok(Questions {
        now: UnixMillis::new(response.now_ms),
        asked: response
            .questions
            .iter()
            .map(asked)
            .collect::<Result<_, _>>()?,
    })
}

fn statement_request(statement: &Statement) -> pb::Statement {
    let choices = statement
        .choices
        .as_slice()
        .iter()
        .map(|choice| pb::Choice {
            text: choice.text.to_string(),
            leads_to: choice.leads_to.to_string(),
        });
    pb::Statement {
        question: statement.question.to_string(),
        why_it_matters: statement.why_it_matters.to_string(),
        facts: statement.facts.to_string(),
        choices: choices.collect(),
    }
}

pub fn ask_request(name: &ItemName, plume: &PlumeName, asking: &Asking) -> pb::AskQuestionRequest {
    pb::AskQuestionRequest {
        name: name.to_string(),
        plume: plume.to_string(),
        statement: Some(statement_request(&asking.statement)),
        explains: sent(asking.explains.as_ref()),
        done: sent(asking.so_far.as_ref()),
        branch: sent(asking.branch.as_ref()),
        commit: sent(asking.commit.as_ref()),
    }
}

fn craft_of(sent: &pb::Craft) -> Result<Craft, WireError> {
    fn optional(raw: &str) -> Option<&str> {
        (!raw.is_empty()).then_some(raw)
    }
    Craft::parse(&sent.harness, optional(&sent.model), optional(&sent.effort)).map_err(|source| {
        WireError::BadText {
            field: "craft",
            source,
        }
    })
}

pub(crate) fn craft_to_wire(craft: &Craft) -> pb::Craft {
    pb::Craft {
        harness: craft.harness.to_string(),
        model: craft
            .model
            .as_ref()
            .map_or_else(Default::default, ToString::to_string),
        effort: craft
            .effort
            .as_ref()
            .map_or_else(Default::default, ToString::to_string),
    }
}

pub fn linked_issue(linked: pb::LinkedIssue) -> Result<LinkedIssue, WireError> {
    let issue = IssueRef::parse(&linked.issue).map_err(|source| WireError::BadIssue {
        field: "linked_issues.issue",
        source,
    })?;
    let reading = match linked.reading {
        Some(pb::linked_issue::Reading::Found(found)) => IssueReading::Found(IssueText {
            title: found.title,
            state: found.state,
            body: found.body,
        }),
        Some(pb::linked_issue::Reading::Unread(note)) => IssueReading::Unread(
            match pb::IssueUnread::try_from(note.reason).unwrap_or(pb::IssueUnread::Unspecified) {
                pb::IssueUnread::NotFound => UnreadIssue::NotFound,
                pb::IssueUnread::NoAccess => UnreadIssue::NoAccess,
                pb::IssueUnread::Unavailable | pb::IssueUnread::Unspecified => {
                    UnreadIssue::Unavailable
                }
            },
        ),
        None => IssueReading::Unread(UnreadIssue::Unavailable),
    };
    Ok(LinkedIssue { issue, reading })
}

fn claimed_state(claim: &pb::Claimed) -> Result<CardState, WireError> {
    Ok(CardState::Claimed {
        plume: plume("plume", &claim.plume)?,
        renewed_at: UnixMillis::new(claim.renewed_at_ms),
        paused: claim.paused_at_ms.map(|since| Pausing {
            since: UnixMillis::new(since),
            until: UnixMillis::new(claim.expires_at_ms),
            for_checks: claim.awaits_checks,
        }),
        failed_tries: claim.failed_tries,
        craft: claim.craft.as_ref().map(craft_of).transpose()?,
    })
}

fn done_state(done: &pb::Done) -> Result<CardState, WireError> {
    Ok(CardState::Done {
        plume: plume("plume", &done.plume)?,
        at: UnixMillis::new(done.done_at_ms),
        verdict: verdict(done.verdict)?,
        craft: done.craft.as_ref().map(craft_of).transpose()?,
    })
}

pub fn suspension(sent: &pb::Suspension) -> Result<Suspension, WireError> {
    Ok(Suspension {
        by: plume("suspended.by", &sent.by)?,
        at: UnixMillis::new(sent.at_ms),
        ends_sessions: sent.ends_sessions,
    })
}

fn suspended_needs(sent: &[pb::SuspendedWork]) -> Result<Vec<(ItemName, ProjectId)>, WireError> {
    sent.iter()
        .map(|work| {
            Ok((
                name("waits_on_suspended.item", &work.item)?,
                project_id(&work.project)?,
            ))
        })
        .collect()
}

pub fn card(item: pb::Item) -> Result<Card, WireError> {
    let open_question = item.question.as_ref().map(question).transpose()?;
    let open_question = open_question.map(Box::new);
    let (awaited, to_explain) = match open_question {
        Some(question) if question.stage() == Stage::AwaitsPerson => (Some(question), None),
        question => (None, question),
    };
    let repo_gap = repo_gap(&item)?;
    let state = match item.state {
        None => return Err(WireError::MissingState { item: item.name }),
        Some(pb::item::State::Open(_)) => awaited.map_or(CardState::Open, CardState::Waiting),
        Some(pb::item::State::Claimed(claim)) => claimed_state(&claim)?,
        Some(pb::item::State::Done(done)) => done_state(&done)?,
    };
    let verifies = if item.verifies.is_empty() {
        None
    } else {
        Some(name("verifies", &item.verifies)?)
    };
    Ok(Card {
        name: name("name", &item.name)?,
        title: Title::parse(&item.title).map_err(WireError::BadTitle)?,
        kind: match verifies {
            Some(_) => ItemKind::Verification,
            None => ItemKind::Work,
        },
        level: level(item.level)?,
        priority: item.priority,
        verifies,
        tags: item
            .tags
            .iter()
            .map(|raw| {
                Tag::parse(raw).map_err(|source| WireError::BadName {
                    field: "tags",
                    source,
                })
            })
            .collect::<Result<_, _>>()?,
        added_at: UnixMillis::new(item.added_at_ms),
        state,
        needs_person: item.needs_person,
        to_explain,
        withdrawn: item.withdrawn.as_ref().map(withdrawal).transpose()?,
        waits_on_withdrawn: each(&item.waits_on_withdrawn, |raw| {
            name("waits_on_withdrawn", raw)
        })?,
        suspended: item
            .suspended
            .as_ref()
            .map(suspension)
            .transpose()?
            .map(Box::new),
        waits_on_suspended: suspended_needs(&item.waits_on_suspended)?,
        repo_gap,
        needs: each(&item.needs, |raw| name("needs", raw))?,
        reworks: given(&item.reworks, |raw| name("reworks", raw))?,
        decided_in: given(&item.decided_in, |raw| decision_id("decided_in", raw))?,
        project: given(&item.project, project_id)?,
        decision: given(&item.decision, text("decision", Line::parse))?,
        claimed_before: item.claimed_before,
        picked_up_at: item.picked_up_at_ms.map(UnixMillis::new),
        merge_wait: item.merge_wait.as_ref().map(merge_wait_of).transpose()?,
        design: item
            .waits_for_design
            .as_ref()
            .map(awaited_design)
            .transpose()?
            .map(Box::new),
        after_merge: given(
            &item.verify_after_merge,
            text("verify_after_merge", Line::parse),
        )?
        .map(|reason| AfterMerge {
            reason,
            verified: item.after_merge_verified,
        }),
        given_up: item
            .given_up
            .iter()
            .map(|gave_up| {
                Ok(GaveUp {
                    plume: plume("given_up.plume", &gave_up.plume)?,
                    until: UnixMillis::new(gave_up.until_ms),
                })
            })
            .collect::<Result<_, WireError>>()?,
        held_back: item
            .held_back
            .iter()
            .map(|held| {
                Ok(HeldBack {
                    plume: plume("held_back.plume", &held.plume)?,
                    until: UnixMillis::new(held.until_ms),
                    behind: each(&held.behind, |raw| name("held_back.behind", raw))?,
                })
            })
            .collect::<Result<_, WireError>>()?,
    })
}

fn withdrawal(sent: &pb::Withdrawal) -> Result<Withdrawal, WireError> {
    Ok(Withdrawal {
        by: plume("withdrawn.by", &sent.by)?,
        at: UnixMillis::new(sent.at_ms),
        reason: text("withdrawn.reason", Remark::parse)(&sent.reason)?,
    })
}

fn field(raw: i32) -> Result<ItemField, WireError> {
    match pb::ItemField::try_from(raw) {
        Ok(pb::ItemField::Outcome) => Ok(ItemField::Outcome),
        Ok(pb::ItemField::Checks) => Ok(ItemField::Checks),
        Ok(pb::ItemField::Needs) => Ok(ItemField::Needs),
        Ok(pb::ItemField::Paths) => Ok(ItemField::Paths),
        Ok(pb::ItemField::OutOfScope) => Ok(ItemField::OutOfScope),
        Ok(pb::ItemField::Tags) => Ok(ItemField::Tags),
        Ok(pb::ItemField::Reads) => Ok(ItemField::Reads),
        Ok(pb::ItemField::Repo) => Ok(ItemField::Repo),
        Ok(pb::ItemField::Level) => Ok(ItemField::Level),
        Ok(pb::ItemField::Priority) => Ok(ItemField::Priority),
        Ok(pb::ItemField::Project) => Ok(ItemField::Project),
        Ok(pb::ItemField::HoldForApproval) => Ok(ItemField::HoldForApproval),
        Ok(pb::ItemField::Unspecified) | Err(_) => Err(WireError::UnknownField(raw)),
    }
}

fn plume_role(raw: i32) -> Result<PlumeRole, WireError> {
    match pb::PlumeRole::try_from(raw) {
        Ok(pb::PlumeRole::Builder) => Ok(PlumeRole::Builder),
        Ok(pb::PlumeRole::Designer) => Ok(PlumeRole::Designer),
        Ok(pb::PlumeRole::Unspecified) | Err(_) => Err(WireError::UnknownPlumeRole(raw)),
    }
}

pub fn presence(sent: &pb::Plume) -> Result<PlumePresence, WireError> {
    Ok(PlumePresence {
        plume: plume("plume", &sent.plume)?,
        role: plume_role(sent.role)?,
        repos: each(&sent.repos, text("repos", RepoName::parse))?
            .into_iter()
            .collect(),
        tags: each(&sent.tags, |raw| {
            Tag::parse(raw).map_err(|source| WireError::BadName {
                field: "tags",
                source,
            })
        })?
        .into_iter()
        .collect(),
        asked_at: UnixMillis::new(sent.asked_ms),
        craft: sent.craft.as_ref().map(craft_of).transpose()?,
    })
}

pub fn edit(sent: &pb::ItemEdit) -> Result<ItemEdit, WireError> {
    Ok(ItemEdit {
        by: plume("edit.by", &sent.by)?,
        at: UnixMillis::new(sent.at_ms),
        changes: sent
            .changes
            .iter()
            .map(|change| {
                Ok(FieldChange {
                    field: field(change.field)?,
                    was: change.was.clone(),
                })
            })
            .collect::<Result<_, WireError>>()?,
    })
}

pub fn assign_request(assignee: &Assignee) -> pb::AssignItemRequest {
    pb::AssignItemRequest {
        plume: assignee.plume.to_string(),
        repo: assignee
            .repos
            .first()
            .map_or_else(Default::default, ToString::to_string),
        tags: assignee.tags.iter().map(ToString::to_string).collect(),
        explains_questions: true,
        repos: assignee.repos.iter().map(ToString::to_string).collect(),
        craft: assignee.craft.as_ref().map(craft_to_wire),
    }
}

pub fn edit_request(name: &ItemName, by: &PlumeName, changes: &ItemChanges) -> pb::EditItemRequest {
    let entries = |values: Vec<String>| pb::Entries { entries: values };
    pb::EditItemRequest {
        name: name.to_string(),
        by: by.to_string(),
        outcome: changes.outcome.as_ref().map(ToString::to_string),
        checks: changes.checks.as_deref().map(all_sent).map(entries),
        needs: changes.needs.as_deref().map(all_sent).map(entries),
        paths: changes.paths.as_deref().map(all_sent).map(entries),
        out_of_scope: changes.out_of_scope.as_deref().map(all_sent).map(entries),
        tags: changes.tags.as_deref().map(all_sent).map(entries),
        reads: changes.reads.as_deref().map(all_sent).map(entries),
        repo: changes.repo.as_ref().map(ToString::to_string),
        give_back: changes.give_back,
        priority: changes.priority,
        hold_for_approval: changes.hold_for_approval,
        project: changes.project.as_ref().map(ToString::to_string),
        level: changes
            .level
            .map_or(pb::ItemLevel::Unspecified, item_level)
            .into(),
    }
}

pub(crate) fn given<T>(
    raw: &str,
    parse: impl Fn(&str) -> Result<T, WireError>,
) -> Result<Option<T>, WireError> {
    if raw.is_empty() {
        Ok(None)
    } else {
        parse(raw).map(Some)
    }
}

pub(crate) fn each<T>(
    raw: &[String],
    parse: impl Fn(&str) -> Result<T, WireError>,
) -> Result<Vec<T>, WireError> {
    raw.iter().map(|one| parse(one)).collect()
}

pub(crate) fn text<T>(
    field: &'static str,
    parse: impl Fn(&str) -> Result<T, TextError>,
) -> impl Fn(&str) -> Result<T, WireError> {
    move |raw| parse(raw).map_err(|source| WireError::BadText { field, source })
}

fn commit(field: &'static str) -> impl Fn(&str) -> Result<CommitId, WireError> {
    move |raw| CommitId::parse(raw).map_err(|source| WireError::BadCommit { field, source })
}

fn brief(brief: &pb::Brief) -> Result<Brief, WireError> {
    Ok(Brief {
        outcome: given(&brief.outcome, text("outcome", Outcome::parse))?,
        why: given(&brief.why, text("why", Prose::parse))?,
        repo: given(&brief.repo, text("repo", RepoName::parse))?,
        base_commit: given(&brief.base_commit, commit("base_commit"))?,
        paths: each(&brief.paths, text("paths", Line::parse))?,
        out_of_scope: each(&brief.out_of_scope, text("out_of_scope", Line::parse))?,
        checks: each(&brief.checks, text("checks", CheckCommand::parse))?,
        judge: each(&brief.judge, text("judge", Line::parse))?,
        reads: each(&brief.reads, text("reads", RepoName::parse))?,
        verify: given(
            &brief.verify_after_merge,
            text("verify_after_merge", Line::parse),
        )?
        .map_or(VerifyWhen::BeforeMerge, |reason| VerifyWhen::AfterMerge {
            reason,
        }),
        hold_for_approval: brief.hold_for_approval,
    })
}

fn links(links: &pb::Links) -> Result<Links, WireError> {
    Ok(Links {
        parent: given(&links.parent, |raw| name("parent", raw))?,
        needs: each(&links.needs, |raw| name("needs", raw))?,
        reworks: given(&links.reworks, |raw| name("reworks", raw))?,
        decision: given(&links.decision, text("decision", Line::parse))?,
        decided_in: given(&links.decided_in, |raw| decision_id("decided_in", raw))?,
        project: given(&links.project, project_id)?,
        issues: issues("issues", &links.issues)?,
        design: links.design.as_ref().map(design_wait).transpose()?,
    })
}

fn progress(entry: &pb::ProgressEntry) -> Result<ProgressEntry, WireError> {
    Ok(ProgressEntry {
        plume: plume("plume", &entry.plume)?,
        at: UnixMillis::new(entry.at_ms),
        done: text("done", Prose::parse)(&entry.done)?,
        learned: given(&entry.learned, text("learned", Prose::parse))?,
        left: given(&entry.left, text("left", Prose::parse))?,
        branch: given(&entry.branch, text("branch", BranchName::parse_stored))?.flatten(),
        commit: given(&entry.commit, commit("commit"))?,
    })
}

fn check_run(run: &pb::CheckRun) -> Result<CheckRun, WireError> {
    Ok(CheckRun {
        command: text("command", CheckCommand::parse)(&run.command)?,
        passed: run.passed,
        output: given(&run.output, text("output", CheckOutput::parse))?,
    })
}

fn result(result: &pb::WorkResult) -> Result<WorkResult, WireError> {
    Ok(WorkResult {
        summary: text("summary", Prose::parse)(&result.summary)?,
        final_commit: given(&result.final_commit, commit("final_commit"))?,
        checked: match result.checked_at_ms {
            None => None,
            Some(at) => Some(Checked {
                at: UnixMillis::new(at),
                runs: result
                    .checks
                    .iter()
                    .map(check_run)
                    .collect::<Result<_, _>>()?,
            }),
        },
    })
}

pub fn detail(response: pb::GetItemResponse) -> Result<ItemDetail, WireError> {
    Ok(ItemDetail {
        now: UnixMillis::new(response.now_ms),
        card: card(response.item.ok_or(WireError::MissingItem)?)?,
        brief: brief(&response.brief.unwrap_or_default())?,
        links: links(&response.links.unwrap_or_default())?,
        progress: response
            .progress
            .iter()
            .map(progress)
            .collect::<Result<_, _>>()?,
        reported: response.status.as_ref().map(shown_status).transpose()?,
        observed: response.observed.as_ref().map(shown_status).transpose()?,
        result: response.result.as_ref().map(result).transpose()?,
        questions: response
            .questions
            .iter()
            .map(question)
            .collect::<Result<_, _>>()?,
        answered_by: response
            .answers
            .iter()
            .map(|sent| {
                Ok((
                    question_id("answers.question", &sent.question)?,
                    giver(sent)?,
                ))
            })
            .collect::<Result<_, WireError>>()?,
        decision: response.decision.as_ref().map(decision).transpose()?,
        edits: response.edits.iter().map(edit).collect::<Result<_, _>>()?,
        repos: response
            .repos
            .iter()
            .map(|wanted| {
                Ok(RepoWanted {
                    repo: text("repos.repo", RepoName::parse)(&wanted.repo)?,
                    asked_at: wanted.asked_at_ms.map(UnixMillis::new),
                })
            })
            .collect::<Result<_, WireError>>()?,
        sessions: response
            .sessions
            .iter()
            .map(run_cost)
            .collect::<Result<_, _>>()?,
        cost: response
            .cost
            .as_ref()
            .map_or_else(Default::default, item_cost),
        shared_design: response
            .shared_design
            .iter()
            .map(|shared| {
                Ok(SharedDesign {
                    work: work_id("shared_design.work", &shared.work)?,
                    items: shared.items,
                    cost: shared
                        .cost
                        .as_ref()
                        .map_or_else(Default::default, item_cost),
                })
            })
            .collect::<Result<_, WireError>>()?,
        steps: response
            .steps
            .iter()
            .map(item_step)
            .collect::<Result<_, _>>()?,
        taking: response.taking.as_ref().map(|sent| Taking {
            started_at: UnixMillis::new(sent.started_at_ms),
            total: span(sent.total_ms),
            split: sent.split.as_ref().map(|split| Split {
                building: span(split.building_ms),
                checking: span(split.checking_ms),
                waiting: span(split.waiting_ms),
            }),
        }),
    })
}

fn item_step(sent: &pb::WorkStep) -> Result<ItemStep, WireError> {
    let kind = match pb::StepKind::try_from(sent.kind) {
        Ok(pb::StepKind::WorkedOut) => StepKind::WorkedOut,
        Ok(pb::StepKind::Waiting) => StepKind::Waiting,
        Ok(pb::StepKind::Built) => StepKind::Built,
        Ok(pb::StepKind::Checked) => StepKind::Checked,
        Ok(pb::StepKind::Fixed) => StepKind::Fixed,
        Ok(pb::StepKind::WaitingForPerson) => StepKind::WaitingForPerson,
        Ok(pb::StepKind::Merged) => StepKind::Merged,
        Ok(pb::StepKind::Unspecified) | Err(_) => {
            return Err(WireError::UnknownStepKind(sent.kind));
        }
    };
    Ok(ItemStep {
        kind,
        started_at: UnixMillis::new(sent.started_at_ms),
        ended_at: sent.ended_at_ms.map(UnixMillis::new),
    })
}

fn span(millis: i64) -> Duration {
    Duration::from_millis(u64::try_from(millis).unwrap_or(0))
}

fn shown_status(sent: &pb::StatusReport) -> Result<ShownStatus, WireError> {
    let phase = match pb::Phase::try_from(sent.phase) {
        Ok(pb::Phase::Reading) => Phase::Reading,
        Ok(pb::Phase::Building) => Phase::Building,
        Ok(pb::Phase::Checking) => Phase::Checking,
        Ok(pb::Phase::Stuck) => Phase::Stuck,
        Ok(pb::Phase::Finishing) => Phase::Finishing,
        Ok(pb::Phase::Unspecified) | Err(_) => return Err(WireError::MissingPhase),
    };
    Ok(ShownStatus {
        plume: PlumeName::parse(&sent.plume).map_err(|source| WireError::BadName {
            field: "status.plume",
            source,
        })?,
        at: UnixMillis::new(sent.at_ms),
        phase,
        line: text("status.line", Line::parse)(&sent.line)?,
        issue: given(&sent.issue, text("status.issue", Line::parse))?,
    })
}

fn token_usage(sent: &pb::TokenUsage) -> TokenUsage {
    TokenUsage {
        input: sent.input,
        output: sent.output,
        cache_read: sent.cache_read,
        cache_write: sent.cache_write,
    }
}

fn run_cost(sent: &pb::SessionCost) -> Result<RunCost, WireError> {
    let cost = match sent.price.as_ref().ok_or(WireError::MissingPrice)? {
        pb::session_cost::Price::PricedMicros(micros) => SessionCost::Priced(Micros(*micros)),
        pb::session_cost::Price::Unpriced(_) => SessionCost::Unpriced,
        pb::session_cost::Price::NotReported(_) => SessionCost::NotReported,
    };
    Ok(RunCost {
        item: sent
            .item
            .as_deref()
            .map(|raw| item_name("sessions.item", raw))
            .transpose()?,
        work: sent
            .work
            .as_deref()
            .map(|raw| work_id("sessions.work", raw))
            .transpose()?,
        plume: plume("sessions.plume", &sent.plume)?,
        harness: sent.harness.clone(),
        model: sent.model.clone(),
        started_at: UnixMillis::new(sent.started_at_ms),
        tokens: sent.tokens.as_ref().map(token_usage),
        cost,
    })
}

pub fn plume_cost(sent: &pb::PlumeCost) -> Result<(PlumeName, ItemCost), WireError> {
    Ok((
        plume("plume", &sent.plume)?,
        sent.cost.as_ref().map_or_else(Default::default, item_cost),
    ))
}

fn item_cost(sent: &pb::ItemCost) -> ItemCost {
    ItemCost {
        priced: Micros(sent.priced_micros),
        unpriced: sent.unpriced,
        not_reported: sent.not_reported,
    }
}

pub fn usage_request(
    item: &ItemName,
    plume: &PlumeName,
    run: &RunReport,
) -> pb::ReportUsageRequest {
    pb::ReportUsageRequest {
        item: item.to_string(),
        plume: plume.to_string(),
        session: run.session.clone(),
        started_at_ms: run.started_at.get(),
        ended_at_ms: Some(run.ended_at.get()),
        harness: run.harness.clone(),
        model: run.model.clone(),
        tokens: run.tokens.map(token_request),
    }
}

pub fn design_usage_request(
    work: &WorkId,
    plume: &PlumeName,
    run: &RunReport,
) -> pb::ReportDesignUsageRequest {
    pb::ReportDesignUsageRequest {
        work: work.to_string(),
        plume: plume.to_string(),
        session: run.session.clone(),
        started_at_ms: run.started_at.get(),
        ended_at_ms: Some(run.ended_at.get()),
        harness: run.harness.clone(),
        model: run.model.clone(),
        tokens: run.tokens.map(token_request),
    }
}

fn token_request(used: TokenUsage) -> pb::TokenUsage {
    pb::TokenUsage {
        input: used.input,
        output: used.output,
        cache_read: used.cache_read,
        cache_write: used.cache_write,
    }
}

pub fn issues(field: &'static str, raw: &[String]) -> Result<BTreeSet<IssueRef>, WireError> {
    raw.iter()
        .map(|one| IssueRef::parse(one).map_err(|source| WireError::BadIssue { field, source }))
        .collect()
}

pub fn project_id(raw: &str) -> Result<ProjectId, WireError> {
    ProjectId::parse(raw).map_err(|source| WireError::BadName {
        field: "project",
        source,
    })
}

pub fn decision_id(field: &'static str, raw: &str) -> Result<DecisionId, WireError> {
    DecisionId::parse(raw).map_err(|source| WireError::BadName { field, source })
}

pub fn ruling(sent: Option<&pb::Ruling>) -> Result<Ruling, WireError> {
    let missing = pb::Ruling::default();
    let sent = sent.unwrap_or(&missing);
    Ok(Ruling {
        decided: text("ruling.decided", Line::parse)(&sent.decided)?,
        why: text("ruling.why", Prose::parse)(&sent.why)?,
        considered: each(&sent.considered, text("ruling.considered", Line::parse))?,
    })
}

pub fn ruling_request(ruling: &Ruling) -> pb::Ruling {
    pb::Ruling {
        decided: ruling.decided.to_string(),
        why: ruling.why.to_string(),
        considered: all_sent(&ruling.considered),
    }
}

pub fn decision(sent: &pb::Decision) -> Result<Decision, WireError> {
    let mut wordings = sent.wordings.iter().map(|wording| {
        Ok(Recorded {
            by: plume("by", &wording.by)?,
            at: UnixMillis::new(wording.at_ms),
            ruling: ruling(wording.ruling.as_ref())?,
        })
    });
    let first = wordings.next().transpose()?.ok_or(WireError::NoWording {
        decision: sent.id.clone(),
    })?;
    Ok(Decision {
        id: decision_id("id", &sent.id)?,
        answers: given(&sent.answers, |raw| question_id("answers", raw))?,
        first,
        edits: wordings.collect::<Result<_, _>>()?,
    })
}

fn giver(sent: &pb::Answerer) -> Result<Giver, WireError> {
    let by = plume("answered_by.by", &sent.by)?;
    if !sent.by_agent {
        return Ok(Giver::Person(by));
    }
    let for_person = (!sent.for_person.is_empty())
        .then(|| plume("answered_by.for_person", &sent.for_person))
        .transpose()?;
    Ok(Giver::Agent {
        plume: by,
        for_person,
    })
}

pub fn asked(asked: &pb::AskedQuestion) -> Result<AskedQuestion, WireError> {
    Ok(AskedQuestion {
        question: required_question(asked.question.as_ref())?,
        title: Title::parse(&asked.title).map_err(WireError::BadTitle)?,
        outcome: given(&asked.outcome, text("outcome", Outcome::parse))?,
        explainer: (!asked.explainer.is_empty())
            .then(|| plume("explainer", &asked.explainer))
            .transpose()?,
        answered_by: asked.answered_by.as_ref().map(giver).transpose()?,
    })
}

pub fn maybe_name(field: &'static str, raw: &str) -> Result<Option<ItemName>, WireError> {
    given(raw, |raw| name(field, raw))
}

pub fn check_report(response: &pb::ReportChecksResponse) -> Result<CheckReport, WireError> {
    Ok(CheckReport {
        passed: response.passed,
        failed_tries: response.failed_tries,
        verification: maybe_name("verification", &response.verification)?,
    })
}

pub fn verdict_request(verdict: Verdict) -> pb::Verdict {
    match verdict {
        Verdict::Pass => pb::Verdict::Pass,
        Verdict::Fail => pb::Verdict::Fail,
    }
}

pub fn results_request(results: &Results) -> pb::Results {
    pb::Results {
        points: results
            .points()
            .iter()
            .map(|result| {
                let (passed, wrong, to_do) = match &result.finding {
                    Finding::Passed => (true, String::new(), String::new()),
                    Finding::Failed { wrong, to_do } => {
                        (false, wrong.to_string(), to_do.to_string())
                    }
                };
                pb::PointResult {
                    point: i64::try_from(result.point).unwrap_or(i64::MAX),
                    passed,
                    wrong,
                    to_do,
                }
            })
            .collect(),
        other: sent(results.other()),
        small: results
            .small()
            .iter()
            .map(|difference| pb::SmallDifference {
                screen: difference.screen.to_string(),
                what: difference.what.to_string(),
            })
            .collect(),
    }
}

pub fn check_run_request(run: &CheckRun) -> pb::CheckRun {
    pb::CheckRun {
        command: run.command.to_string(),
        passed: run.passed,
        output: sent(run.output.as_ref()),
    }
}

pub fn sent<T: Display>(value: Option<&T>) -> String {
    value.map_or_else(Default::default, ToString::to_string)
}

pub(crate) fn all_sent<T: Display>(values: &[T]) -> Vec<String> {
    values.iter().map(ToString::to_string).collect()
}

pub fn release_reason(reason: ReleaseReason) -> pb::ReleaseReason {
    match reason {
        ReleaseReason::GaveUp => pb::ReleaseReason::GaveUp,
        ReleaseReason::WorkspaceFailed => pb::ReleaseReason::WorkspaceFailed,
        ReleaseReason::Split => pb::ReleaseReason::Split,
        ReleaseReason::AskedQuestion => pb::ReleaseReason::AskedQuestion,
        ReleaseReason::PausedTooLong => pb::ReleaseReason::PausedTooLong,
        ReleaseReason::PlumeRemoved => pb::ReleaseReason::PlumeRemoved,
        ReleaseReason::Overlapping => pb::ReleaseReason::Overlapping,
        ReleaseReason::ProjectSuspended => pb::ReleaseReason::ProjectSuspended,
        ReleaseReason::BaseMissing => pb::ReleaseReason::BaseMissing,
    }
}

pub fn add_item_request(draft: &Draft) -> pb::AddItemRequest {
    pb::AddItemRequest {
        name: draft.name.to_string(),
        title: draft.title.as_str().to_owned(),
        verifies: draft
            .verifies
            .as_ref()
            .map_or_else(Default::default, ToString::to_string),
        tags: draft.tags.iter().map(ToString::to_string).collect(),
        brief: Some(brief_request(&draft.brief)),
        links: Some(links_request(&draft.links)),
        level: item_level(draft.level).into(),
    }
}

pub fn split_item_request(
    name: &ItemName,
    plume: &PlumeName,
    splitting: &Splitting,
) -> pb::SplitItemRequest {
    let note = &splitting.note;
    pb::SplitItemRequest {
        name: name.to_string(),
        plume: plume.to_string(),
        parts: splitting.parts.iter().map(add_item_request).collect(),
        done: note.done.to_string(),
        learned: sent(note.learned.as_ref()),
        left: sent(note.left.as_ref()),
        branch: sent(note.branch.as_ref()),
        commit: sent(note.commit.as_ref()),
    }
}

pub fn save_progress_request(
    name: &ItemName,
    plume: &PlumeName,
    note: &ProgressNote,
) -> pb::SaveProgressRequest {
    pb::SaveProgressRequest {
        name: name.to_string(),
        plume: plume.to_string(),
        done: note.done.to_string(),
        learned: sent(note.learned.as_ref()),
        left: sent(note.left.as_ref()),
        branch: sent(note.branch.as_ref()),
        commit: sent(note.commit.as_ref()),
    }
}

pub fn report_status_request(
    name: &ItemName,
    plume: &PlumeName,
    said: &StatusSaid,
) -> pb::ReportStatusRequest {
    let phase = match said.phase {
        Phase::Reading => pb::Phase::Reading,
        Phase::Building => pb::Phase::Building,
        Phase::Checking => pb::Phase::Checking,
        Phase::Stuck => pb::Phase::Stuck,
        Phase::Finishing => pb::Phase::Finishing,
    };
    pb::ReportStatusRequest {
        name: name.to_string(),
        plume: plume.to_string(),
        phase: phase.into(),
        line: said.line.to_string(),
        issue: sent(said.issue.as_ref()),
        source: match said.source {
            StatusSource::Reported => pb::StatusSource::Reported,
            StatusSource::Observed => pb::StatusSource::Observed,
        }
        .into(),
    }
}

pub fn brief_request(brief: &Brief) -> pb::Brief {
    pb::Brief {
        outcome: sent(brief.outcome.as_ref()),
        why: sent(brief.why.as_ref()),
        repo: sent(brief.repo.as_ref()),
        base_commit: sent(brief.base_commit.as_ref()),
        paths: all_sent(&brief.paths),
        out_of_scope: all_sent(&brief.out_of_scope),
        checks: all_sent(&brief.checks),
        judge: all_sent(&brief.judge),
        reads: all_sent(&brief.reads),
        verify_after_merge: sent(brief.verify.reason()),
        hold_for_approval: brief.hold_for_approval,
    }
}

pub fn links_request(links: &Links) -> pb::Links {
    pb::Links {
        parent: sent(links.parent.as_ref()),
        needs: all_sent(&links.needs),
        reworks: sent(links.reworks.as_ref()),
        decision: sent(links.decision.as_ref()),
        decided_in: sent(links.decided_in.as_ref()),
        project: sent(links.project.as_ref()),
        issues: links.issues.iter().map(ToString::to_string).collect(),
        design: links.design.as_ref().map(|wait| pb::DesignWait {
            project: wait.project.to_string(),
            name: wait.name.to_string(),
            signed_off: false,
        }),
    }
}

pub fn model_price(sent: &pb::ModelPrice) -> ModelPrice {
    ModelPrice {
        model: sent.model.clone(),
        input: Micros(sent.input_micros),
        output: Micros(sent.output_micros),
        cache_read: sent.cache_read_micros.map(Micros),
        cache_write: sent.cache_write_micros.map(Micros),
        set_at: UnixMillis::new(sent.set_at_ms),
    }
}

pub fn set_price_request(change: &PriceChange) -> pb::SetPriceRequest {
    pb::SetPriceRequest {
        model: change.model.clone(),
        input_micros: change.input.0,
        output_micros: change.output.0,
        cache_read_micros: change.cache_read.map(|price| price.0),
        cache_write_micros: change.cache_write.map(|price| price.0),
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use plumage_client_domain::{Brief, CardState, ItemStep, Links, RepoGap, RepoWanted};
    use plumage_kernel::{
        Craft, ItemField, ItemKind, PlumePresence, PlumeRole, RepoName, StepKind, Tag, UnixMillis,
    };
    use plumage_protocol::board::v1 as pb;

    use plumage_client_app::Assignee;

    use super::{WireError, assign_request, card, craft_of, detail, presence};

    fn item(state: Option<pb::item::State>) -> pb::Item {
        pb::Item {
            name: "verify-x".to_owned(),
            title: "Check x".to_owned(),
            verifies: "x".to_owned(),
            tags: vec!["auth".to_owned()],
            added_at_ms: 5,
            state,
            needs_person: false,
            question: None,
            withdrawn: None,
            waits_on_withdrawn: Vec::new(),
            suspended: None,
            waits_on_suspended: Vec::new(),
            names_no_repo: false,
            unserved_repos: Vec::new(),
            repos_busy: false,
            plumage_paused: false,
            needs: Vec::new(),
            reworks: String::new(),
            decided_in: String::new(),
            project: String::new(),
            decision: String::new(),
            claimed_before: false,
            picked_up_at_ms: None,
            verify_after_merge: String::new(),
            after_merge_verified: false,
            given_up: Vec::new(),
            held_back: Vec::new(),
            level: pb::ItemLevel::Unspecified.into(),
            priority: false,
            merge_wait: None,
            waits_for_design: None,
        }
    }

    #[test]
    fn reads_the_design_an_item_waits_for() {
        let open = Some(pb::item::State::Open(pb::Open {}));
        let mut waiting = item(open);
        waiting.waits_for_design = Some(pb::DesignWait {
            project: "shop".to_owned(),
            name: "checkout".to_owned(),
            signed_off: false,
        });

        let read = card(waiting).unwrap();
        let design = read.design.as_ref().unwrap();

        assert_eq!(design.wait.name.as_str(), "checkout");
        assert!(!design.signed_off);
        assert_eq!(
            read.subtitle(),
            "Waits for a person to sign off the design checkout at the gate Design sign-off"
        );
    }

    #[test]
    fn reads_why_no_plume_can_take_an_open_item_for_want_of_a_repo() {
        let open = Some(pb::item::State::Open(pb::Open {}));
        let nameless = card(pb::Item {
            names_no_repo: true,
            ..item(open.clone())
        })
        .unwrap();
        assert_eq!(nameless.repo_gap, Some(RepoGap::NamesNone));
        let unserved = card(pb::Item {
            unserved_repos: vec!["docs".to_owned()],
            ..item(open.clone())
        })
        .unwrap();
        assert_eq!(
            unserved.repo_gap,
            Some(RepoGap::Unserved(vec![RepoName::parse("docs").unwrap()]))
        );
        let busy = card(pb::Item {
            repos_busy: true,
            ..item(open.clone())
        })
        .unwrap();
        assert_eq!(busy.repo_gap, Some(RepoGap::Busy { paused: false }));
        let paused = card(pb::Item {
            repos_busy: true,
            plumage_paused: true,
            ..item(open.clone())
        })
        .unwrap();
        assert_eq!(paused.repo_gap, Some(RepoGap::Busy { paused: true }));
        assert_eq!(card(item(open)).unwrap().repo_gap, None);
    }

    #[test]
    fn reads_who_withdrew_an_item_and_what_people_changed() {
        let sent = pb::GetItemResponse {
            item: Some(pb::Item {
                withdrawn: Some(pb::Withdrawal {
                    by: "kit".to_owned(),
                    at_ms: 4,
                    reason: "Its checks cannot run.".to_owned(),
                }),
                waits_on_withdrawn: vec!["first".to_owned()],
                needs: vec!["first".to_owned()],
                reworks: "first".to_owned(),
                decided_in: "plan-d1".to_owned(),
                project: "finch".to_owned(),
                decision: "Ship it".to_owned(),
                claimed_before: true,
                picked_up_at_ms: None,
                ..item(Some(pb::item::State::Open(pb::Open {})))
            }),
            edits: vec![pb::ItemEdit {
                by: "kit".to_owned(),
                at_ms: 5,
                changes: vec![pb::FieldChange {
                    field: pb::ItemField::Checks.into(),
                    was: vec!["just test".to_owned()],
                }],
            }],
            ..pb::GetItemResponse::default()
        };
        let read = detail(sent.clone()).unwrap();
        let withdrawal = read.card.withdrawn.unwrap();
        assert_eq!((withdrawal.by.as_str(), withdrawal.at.get()), ("kit", 4));
        assert_eq!(read.card.waits_on_withdrawn[0].as_str(), "first");
        assert_eq!(read.card.needs[0].as_str(), "first");
        assert_eq!(read.card.reworks.as_ref().unwrap().as_str(), "first");
        assert_eq!(read.card.project.as_ref().unwrap().to_string(), "finch");
        assert_eq!(
            read.card.decided_in.as_ref().unwrap().to_string(),
            "plan-d1"
        );
        assert_eq!(read.card.decision.as_ref().unwrap().as_str(), "Ship it");
        assert!(read.card.claimed_before);
        assert_eq!(read.edits[0].changes[0].field, ItemField::Checks);
        assert_eq!(read.edits[0].changes[0].was, ["just test"]);

        let mut unknown = sent;
        unknown.edits[0].changes[0].field = 99;
        assert!(matches!(detail(unknown), Err(WireError::UnknownField(99))));
    }

    fn sent_question(turns: Vec<pb::question_turn::Step>) -> pb::Question {
        let turns = turns.into_iter().map(|step| pb::QuestionTurn {
            by: "tawny".to_owned(),
            at_ms: 7,
            step: Some(step),
        });
        pb::Question {
            id: "x-q1".to_owned(),
            item: "x".to_owned(),
            turns: turns.collect(),
        }
    }

    #[test]
    fn reads_who_holds_an_item_back_and_for_which_work() {
        let read = card(pb::Item {
            held_back: vec![pb::HeldBack {
                plume: "wren".to_owned(),
                at_ms: 10,
                until_ms: 300_010,
                behind: vec!["other".to_owned()],
            }],
            ..item(Some(pb::item::State::Open(pb::Open {})))
        })
        .unwrap();
        assert_eq!(read.held_back.len(), 1);
        assert_eq!(read.held_back[0].plume.as_str(), "wren");
        assert_eq!(read.held_back[0].until, UnixMillis::new(300_010));
        assert_eq!(read.held_back[0].behind[0].as_str(), "other");

        let unnamed = pb::Item {
            held_back: vec![pb::HeldBack {
                plume: "Not A Plume".to_owned(),
                ..pb::HeldBack::default()
            }],
            ..item(Some(pb::item::State::Open(pb::Open {})))
        };
        assert!(card(unnamed).is_err());
    }

    #[test]
    fn a_question_says_who_its_item_waits_for() {
        use pb::question_turn::Step;
        let stated = Step::Stated(pb::Statement {
            question: "Daily or weekly?".to_owned(),
            why_it_matters: "It sets how long a token lives.".to_owned(),
            facts: "Both fit.".to_owned(),
            choices: Vec::new(),
        });
        let wanted = Step::MoreWanted(pb::MoreWanted::default());
        let read = |turns| {
            card(pb::Item {
                question: Some(sent_question(turns)),
                ..item(Some(pb::item::State::Open(pb::Open {})))
            })
        };
        let waiting = read(vec![stated.clone()]).unwrap();
        assert!(matches!(waiting.state, CardState::Waiting(_)));
        assert_eq!(waiting.to_explain, None);
        let unclear = read(vec![stated, wanted.clone()]).unwrap();
        assert_eq!(unclear.state, CardState::Open);
        assert!(unclear.to_explain.is_some());
        for turns in [Vec::new(), vec![wanted]] {
            assert!(matches!(
                read(turns),
                Err(WireError::NothingAsked { question }) if question == "x-q1"
            ));
        }
        let mut silent = sent_question(vec![Step::Answered("Daily.".to_owned())]);
        silent.turns[0].step = None;
        assert!(matches!(
            super::required_question(Some(&silent)),
            Err(WireError::MissingStep)
        ));
    }

    #[test]
    fn reads_items() {
        let parsed = card(item(Some(pb::item::State::Claimed(pb::Claimed {
            craft: None,
            plume: "tawny".to_owned(),
            claimed_at_ms: 1,
            renewed_at_ms: 2,
            expires_at_ms: 3,
            paused_at_ms: None,
            awaits_checks: false,
            failed_tries: 2,
        }))))
        .unwrap();

        assert_eq!(parsed.kind, ItemKind::Verification);
        assert_eq!(parsed.verifies.unwrap().as_str(), "x");
        assert!(
            matches!(parsed.state, CardState::Claimed { plume, .. } if plume.as_str() == "tawny")
        );
    }

    #[test]
    fn an_item_from_before_briefs_reads_as_empty() {
        let old = detail(pb::GetItemResponse {
            now_ms: 9,
            item: Some(item(Some(pb::item::State::Open(pb::Open {})))),
            brief: None,
            links: None,
            progress: Vec::new(),
            answers: Vec::new(),
            status: None,
            observed: None,
            result: None,
            questions: Vec::new(),
            decision: None,
            edits: Vec::new(),
            repos: Vec::new(),
            sessions: Vec::new(),
            cost: None,
            taking: None,
            steps: Vec::new(),
            shared_design: Vec::new(),
        })
        .unwrap();

        assert_eq!(old.brief, Brief::default());
        assert_eq!(old.links, Links::default());
        assert_eq!(old.repos, []);
    }

    #[test]
    fn a_server_from_before_many_repos_hears_the_first_repo() {
        let assignee = Assignee {
            craft: None,
            plume: "tawny".parse().unwrap(),
            repos: vec!["plumage".parse().unwrap(), "design".parse().unwrap()],
            tags: Vec::new(),
        };
        let request = assign_request(&assignee);
        assert_eq!(request.repo, "plumage");
        assert_eq!(request.repos, ["plumage", "design"]);
        let none = assign_request(&Assignee {
            repos: Vec::new(),
            ..assignee
        });
        assert_eq!((none.repo.as_str(), none.repos.len()), ("", 0));
    }

    #[test]
    fn the_craft_of_a_plume_goes_out_with_its_request_and_comes_back_on_its_claim() {
        let craft = Craft::parse("claude", Some("opus"), None).unwrap();
        let assignee = Assignee {
            craft: Some(craft.clone()),
            plume: "tawny".parse().unwrap(),
            repos: vec!["plumage".parse().unwrap()],
            tags: Vec::new(),
        };
        let sent = assign_request(&assignee).craft.unwrap();
        assert_eq!(
            (
                sent.harness.as_str(),
                sent.model.as_str(),
                sent.effort.as_str()
            ),
            ("claude", "opus", "")
        );
        let claimed = card(item(Some(pb::item::State::Claimed(pb::Claimed {
            plume: "tawny".to_owned(),
            claimed_at_ms: 1,
            renewed_at_ms: 2,
            expires_at_ms: 3,
            paused_at_ms: None,
            awaits_checks: false,
            failed_tries: 0,
            craft: Some(sent),
        }))))
        .unwrap();
        assert!(matches!(
            claimed.state,
            CardState::Claimed { craft: held, .. } if held == Some(craft)
        ));
        let unsaid = assign_request(&Assignee {
            craft: None,
            ..assignee
        });
        assert_eq!(unsaid.craft, None);
    }

    #[test]
    fn a_craft_with_no_harness_is_refused() {
        let sent = pb::Craft {
            harness: String::new(),
            model: "opus".to_owned(),
            effort: String::new(),
        };
        assert!(matches!(
            craft_of(&sent),
            Err(WireError::BadText { field: "craft", .. })
        ));
    }

    #[test]
    fn reads_the_repos_an_item_needs() {
        let read = detail(pb::GetItemResponse {
            item: Some(item(Some(pb::item::State::Open(pb::Open {})))),
            brief: Some(pb::Brief {
                repo: "plumage".to_owned(),
                reads: vec!["design".to_owned()],
                ..pb::Brief::default()
            }),
            repos: vec![
                pb::RepoWanted {
                    repo: "plumage".to_owned(),
                    asked_at_ms: Some(7),
                },
                pb::RepoWanted {
                    repo: "design".to_owned(),
                    asked_at_ms: None,
                },
            ],
            ..pb::GetItemResponse::default()
        })
        .unwrap();
        assert_eq!(read.brief.reads, [RepoName::parse("design").unwrap()]);
        assert_eq!(
            read.repos,
            [
                RepoWanted {
                    repo: RepoName::parse("plumage").unwrap(),
                    asked_at: Some(UnixMillis::new(7)),
                },
                RepoWanted {
                    repo: RepoName::parse("design").unwrap(),
                    asked_at: None,
                },
            ]
        );
    }

    #[test]
    fn a_branch_git_refuses_reads_as_none() {
        let read = detail(pb::GetItemResponse {
            item: Some(item(Some(pb::item::State::Open(pb::Open {})))),
            progress: vec![pb::ProgressEntry {
                plume: "tawny".to_owned(),
                done: "Started".to_owned(),
                branch: "-x".to_owned(),
                ..pb::ProgressEntry::default()
            }],
            ..pb::GetItemResponse::default()
        })
        .unwrap();
        assert_eq!(read.progress[0].branch, None);
    }

    #[test]
    fn steps_are_read_with_their_kind_and_times() {
        let read = detail(pb::GetItemResponse {
            item: Some(item(Some(pb::item::State::Open(pb::Open {})))),
            steps: vec![
                pb::WorkStep {
                    kind: pb::StepKind::Built as i32,
                    started_at_ms: 10,
                    ended_at_ms: Some(20),
                    ..pb::WorkStep::default()
                },
                pb::WorkStep {
                    kind: pb::StepKind::WaitingForPerson as i32,
                    started_at_ms: 20,
                    ..pb::WorkStep::default()
                },
            ],
            ..pb::GetItemResponse::default()
        })
        .unwrap();
        assert_eq!(
            read.steps,
            vec![
                ItemStep {
                    kind: StepKind::Built,
                    started_at: UnixMillis::new(10),
                    ended_at: Some(UnixMillis::new(20)),
                },
                ItemStep {
                    kind: StepKind::WaitingForPerson,
                    started_at: UnixMillis::new(20),
                    ended_at: None,
                },
            ]
        );
        let unknown = detail(pb::GetItemResponse {
            item: Some(item(Some(pb::item::State::Open(pb::Open {})))),
            steps: vec![pb::WorkStep::default()],
            ..pb::GetItemResponse::default()
        });
        assert!(matches!(unknown, Err(WireError::UnknownStepKind(0))));
    }

    #[test]
    fn rejects_details_it_cannot_read() {
        let full = || pb::GetItemResponse {
            now_ms: 9,
            status: None,
            observed: None,
            item: Some(item(Some(pb::item::State::Open(pb::Open {})))),
            brief: Some(pb::Brief::default()),
            links: Some(pb::Links::default()),
            progress: Vec::new(),
            answers: Vec::new(),
            result: None,
            questions: Vec::new(),
            decision: None,
            edits: Vec::new(),
            repos: Vec::new(),
            sessions: Vec::new(),
            cost: None,
            taking: None,
            steps: Vec::new(),
            shared_design: Vec::new(),
        };
        let mut bad = full();
        bad.repos = vec![pb::RepoWanted {
            repo: " ".to_owned(),
            asked_at_ms: None,
        }];
        assert!(matches!(
            detail(bad),
            Err(WireError::BadText {
                field: "repos.repo",
                ..
            })
        ));
        let mut bad = full();
        bad.decision = Some(plumage_protocol::board::v1::Decision {
            id: "tokens-d1".to_owned(),
            ..Default::default()
        });
        assert!(matches!(detail(bad), Err(WireError::NoWording { .. })));
        let mut bad = full();
        bad.links.as_mut().unwrap().decided_in = "tokens".to_owned();
        assert!(matches!(
            detail(bad),
            Err(WireError::BadName {
                field: "decided_in",
                ..
            })
        ));
        let mut bad = full();
        bad.item = None;
        assert!(matches!(detail(bad), Err(WireError::MissingItem)));
        let mut bad = full();
        bad.brief.as_mut().unwrap().base_commit = "main".to_owned();
        assert!(matches!(
            detail(bad),
            Err(WireError::BadCommit {
                field: "base_commit",
                ..
            })
        ));
        let mut bad = full();
        bad.result = Some(pb::WorkResult::default());
        assert!(matches!(
            detail(bad),
            Err(WireError::BadText {
                field: "summary",
                ..
            })
        ));
    }

    #[test]
    fn rejects_items_it_cannot_read() {
        assert!(matches!(
            card(item(None)),
            Err(WireError::MissingState { .. })
        ));
        let mut bad = item(Some(pb::item::State::Open(pb::Open {})));
        bad.name = "Bad Name".to_owned();
        assert!(matches!(
            card(bad),
            Err(WireError::BadName { field: "name", .. })
        ));
        let mut bad = item(Some(pb::item::State::Open(pb::Open {})));
        bad.title = " ".to_owned();
        assert!(matches!(card(bad), Err(WireError::BadTitle(_))));
        let from_the_future = item(Some(pb::item::State::Done(pb::Done {
            craft: None,
            plume: "tawny".to_owned(),
            done_at_ms: 1,
            verdict: 9,
        })));
        assert!(matches!(
            card(from_the_future),
            Err(WireError::UnknownVerdict(9))
        ));
    }

    #[test]
    fn reads_and_rejects_plume_presence() {
        let valid = pb::Plume {
            craft: None,
            plume: "wren".to_owned(),
            role: pb::PlumeRole::Builder.into(),
            repos: vec!["plumage".to_owned()],
            tags: vec!["auth".to_owned()],
            asked_ms: 42,
        };
        assert_eq!(
            presence(&valid).unwrap(),
            PlumePresence {
                craft: None,
                plume: "wren".parse().unwrap(),
                role: PlumeRole::Builder,
                repos: BTreeSet::from([RepoName::parse("plumage").unwrap()]),
                tags: BTreeSet::from([Tag::parse("auth").unwrap()]),
                asked_at: UnixMillis::new(42),
            }
        );

        let designer = pb::Plume {
            craft: None,
            plume: "kite".to_owned(),
            role: pb::PlumeRole::Designer.into(),
            repos: Vec::new(),
            tags: Vec::new(),
            asked_ms: 7,
        };
        assert_eq!(presence(&designer).unwrap().role, PlumeRole::Designer);

        for raw in [0, 99] {
            let mut bad = valid.clone();
            bad.role = raw;
            assert!(matches!(
                presence(&bad),
                Err(WireError::UnknownPlumeRole(found)) if found == raw
            ));
        }

        let mut bad = valid.clone();
        bad.plume = "Bad Name".to_owned();
        assert!(matches!(
            presence(&bad),
            Err(WireError::BadName { field: "plume", .. })
        ));

        let mut bad = valid.clone();
        bad.repos = vec![" ".to_owned()];
        assert!(matches!(
            presence(&bad),
            Err(WireError::BadText { field: "repos", .. })
        ));

        let mut bad = valid;
        bad.tags = vec!["Bad Tag".to_owned()];
        assert!(matches!(
            presence(&bad),
            Err(WireError::BadName { field: "tags", .. })
        ));
    }

    #[test]
    fn reads_each_item_level_and_defaults_unspecified_to_standard() {
        for (raw, expected) in [
            (
                pb::ItemLevel::Unspecified.into(),
                plumage_kernel::ItemLevel::Standard,
            ),
            (
                pb::ItemLevel::Light.into(),
                plumage_kernel::ItemLevel::Light,
            ),
            (
                pb::ItemLevel::Standard.into(),
                plumage_kernel::ItemLevel::Standard,
            ),
            (pb::ItemLevel::Deep.into(), plumage_kernel::ItemLevel::Deep),
        ] {
            let mut sent = item(Some(pb::item::State::Open(pb::Open {})));
            sent.level = raw;
            assert_eq!(card(sent).unwrap().level, expected);
        }
        let mut bad = item(Some(pb::item::State::Open(pb::Open {})));
        bad.level = 99;
        assert!(matches!(card(bad), Err(WireError::UnknownLevel(99))));
    }
}
