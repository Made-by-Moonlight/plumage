use std::collections::BTreeSet;
use std::fmt::Display;
use std::time::Duration;

use plumage_backend_app::{
    AskedQuestion, ItemView, LinkedIssue, NewPrice, PricedDesign, PricedSession, Questions,
    SharedDesign, TrackerError,
};
use plumage_backend_domain::{
    Brief, CheckRun, CheckRuns, DesignUsage, GIVING_UP_LASTS, HELD_BACK_LASTS, Item, ItemChanges,
    ItemState, Links, ModelPrice, Opening, ProgressEntry, Question, RepoGap, SessionUsage,
    Statement, StatusReport, Step, Taking, Task, Term, WorkResult, WorkStep,
};
use plumage_kernel::{
    CheckCommand, CheckOutput, Choice, Choices, CommitId, Craft, Decision, DesignWait, EffortLevel,
    Finding, Given, Giver, HarnessName, IssueRef, ItemCost, ItemLevel, ItemName, Line, Micros,
    ModelName, Outcome, Phase, PlumeName, PlumePresence, PlumeRole, PointResult, ProjectId, Prose,
    QuestionText, ReleaseReason, RepoName, Results, ResultsError, ReworkReason, Ruling,
    SessionCost, SmallDifference, StatusSource, StepKind, Suspension, Tag, TextError, TokenUsage,
    UnixMillis, Verdict, VerifyAgainReason, VerifyWhen, WorkId,
};
use plumage_kernel::{GateKind, ItemEdit, ItemField, MergeWait, Withdrawal};
use plumage_protocol::board::v1 as pb;

pub fn linked_issue(linked: &LinkedIssue) -> pb::LinkedIssue {
    let reading = match &linked.read {
        Ok(found) => pb::linked_issue::Reading::Found(pb::TrackedIssue {
            title: found.title.clone(),
            body: found.body.clone(),
            state: found.state.clone(),
        }),
        Err(error) => {
            let reason = match error {
                TrackerError::NotFound => pb::IssueUnread::NotFound,
                TrackerError::NoAccess => pb::IssueUnread::NoAccess,
                TrackerError::Unavailable => pb::IssueUnread::Unavailable,
            };
            pb::linked_issue::Reading::Unread(pb::IssueNote {
                reason: reason.into(),
            })
        }
    };
    pb::LinkedIssue {
        issue: linked.issue.to_string(),
        reading: Some(reading),
    }
}

pub fn item(item: &Item) -> pb::Item {
    let state = match &item.state {
        ItemState::Open | ItemState::Waiting(_) => pb::item::State::Open(pb::Open {}),
        ItemState::Claimed(claim) => pb::item::State::Claimed(pb::Claimed {
            plume: claim.plume.to_string(),
            claimed_at_ms: claim.claimed_at.get(),
            renewed_at_ms: claim.renewed_at.get(),
            expires_at_ms: claim.lapses_at().get(),
            paused_at_ms: match claim.term {
                Term::Leased { .. } => None,
                Term::Paused { since, .. } => Some(since.get()),
            },
            failed_tries: claim.failed_tries,
            craft: claim.craft.as_ref().map(craft),
            awaits_checks: !claim.keeps_from_other_work(),
        }),
        ItemState::Done(done) => pb::item::State::Done(pb::Done {
            plume: done.by.to_string(),
            done_at_ms: done.at.get(),
            verdict: match done.verdict {
                None => pb::Verdict::Unspecified,
                Some(Verdict::Pass) => pb::Verdict::Pass,
                Some(Verdict::Fail) => pb::Verdict::Fail,
            }
            .into(),
            craft: done.craft.as_ref().map(craft),
        }),
    };
    pb::Item {
        name: item.name.to_string(),
        title: item.title.as_str().to_owned(),
        verifies: match &item.task {
            Task::Work => String::new(),
            Task::Verify(work) => work.to_string(),
        },
        tags: item.tags.iter().map(Tag::to_string).collect(),
        added_at_ms: item.added_at.get(),
        state: Some(state),
        needs_person: item.needs_person || matches!(item.state, ItemState::Waiting(_)),
        question: item.open_question().map(question),
        withdrawn: item.withdrawn.as_ref().map(withdrawal),
        waits_on_withdrawn: Vec::new(),
        names_no_repo: false,
        unserved_repos: Vec::new(),
        repos_busy: false,
        plumage_paused: false,
        needs: texts(&item.links.needs),
        reworks: text(item.links.reworks.as_ref()),
        decided_in: text(item.links.decided_in.as_ref()),
        project: text(item.links.project.as_ref()),
        suspended: item.suspended.as_ref().map(suspension),
        waits_on_suspended: Vec::new(),
        decision: text(item.links.decision.as_ref()),
        claimed_before: item.claimed_before,
        picked_up_at_ms: item.picked_up_at().map(UnixMillis::get),
        verify_after_merge: text(item.brief.verify.reason()),
        after_merge_verified: false,
        given_up: item
            .given_up_by
            .iter()
            .map(|(plume, at)| pb::GaveUp {
                plume: plume.to_string(),
                at_ms: at.get(),
                until_ms: at.plus(GIVING_UP_LASTS).get(),
            })
            .collect(),
        level: item_level(item.level).into(),
        priority: item.priority,
        merge_wait: item.merge_wait.as_deref().map(merge_wait),
        waits_for_design: item
            .links
            .design
            .as_ref()
            .map(|wait| design_wait(wait, false)),
        held_back: item
            .held_back_by
            .iter()
            .map(|(plume, at)| pb::HeldBack {
                plume: plume.to_string(),
                at_ms: at.get(),
                until_ms: at.plus(HELD_BACK_LASTS).get(),
                behind: Vec::new(),
            })
            .collect(),
    }
}

pub fn suspension(suspension: &Suspension) -> pb::Suspension {
    pb::Suspension {
        by: suspension.by.to_string(),
        at_ms: suspension.at.get(),
        ends_sessions: suspension.ends_sessions,
    }
}

pub fn behind_suspended(shown: pb::Item, behind: Option<&Vec<(ItemName, ProjectId)>>) -> pb::Item {
    let waits_on_suspended = behind
        .into_iter()
        .flatten()
        .map(|(item, project)| pb::SuspendedWork {
            item: item.to_string(),
            project: project.to_string(),
        })
        .collect();
    pb::Item {
        waits_on_suspended,
        ..shown
    }
}

fn design_wait(wait: &DesignWait, signed_off: bool) -> pb::DesignWait {
    pb::DesignWait {
        project: wait.project.to_string(),
        name: wait.name.to_string(),
        signed_off,
    }
}

fn merge_wait(wait: &MergeWait) -> pb::MergeWait {
    pb::MergeWait {
        why: wait.why.as_str().to_owned(),
        pull_request: wait.pull_request.as_str().to_owned(),
        gate: wait
            .gate
            .map_or_else(String::new, |gate| gate.slug().to_owned()),
    }
}

fn item_level(level: ItemLevel) -> pb::ItemLevel {
    match level {
        ItemLevel::Light => pb::ItemLevel::Light,
        ItemLevel::Standard => pb::ItemLevel::Standard,
        ItemLevel::Deep => pb::ItemLevel::Deep,
    }
}

pub fn waiting(
    item: &Item,
    on: Option<&Vec<ItemName>>,
    verified: bool,
    gap: Option<&RepoGap>,
    in_progress: &[ItemName],
    awaiting_design: bool,
) -> pb::Item {
    let shown = self::item(item);
    let held_back = shown
        .held_back
        .iter()
        .map(|held| pb::HeldBack {
            behind: texts(in_progress)
                .into_iter()
                .filter(|work| *work != shown.name)
                .collect(),
            ..held.clone()
        })
        .collect();
    pb::Item {
        waits_on_withdrawn: on.map_or_else(Vec::new, texts),
        names_no_repo: matches!(gap, Some(RepoGap::NamesNone)),
        unserved_repos: match gap {
            Some(RepoGap::Unserved(repos)) => texts(repos),
            Some(RepoGap::NamesNone | RepoGap::Busy { .. }) | None => Vec::new(),
        },
        repos_busy: matches!(gap, Some(RepoGap::Busy { .. })),
        plumage_paused: matches!(gap, Some(RepoGap::Busy { paused: true })),
        after_merge_verified: verified,
        waits_for_design: item
            .links
            .design
            .as_ref()
            .map(|wait| design_wait(wait, !awaiting_design)),
        held_back,
        ..shown
    }
}

fn withdrawal(withdrawal: &Withdrawal) -> pb::Withdrawal {
    pb::Withdrawal {
        by: withdrawal.by.to_string(),
        at_ms: withdrawal.at.get(),
        reason: withdrawal.reason.to_string(),
    }
}

fn field(field: ItemField) -> pb::ItemField {
    match field {
        ItemField::Outcome => pb::ItemField::Outcome,
        ItemField::Checks => pb::ItemField::Checks,
        ItemField::Needs => pb::ItemField::Needs,
        ItemField::Paths => pb::ItemField::Paths,
        ItemField::OutOfScope => pb::ItemField::OutOfScope,
        ItemField::Tags => pb::ItemField::Tags,
        ItemField::Reads => pb::ItemField::Reads,
        ItemField::Repo => pb::ItemField::Repo,
        ItemField::Level => pb::ItemField::Level,
        ItemField::Priority => pb::ItemField::Priority,
        ItemField::Project => pb::ItemField::Project,
        ItemField::HoldForApproval => pb::ItemField::HoldForApproval,
    }
}

pub fn edit(edit: &ItemEdit) -> pb::ItemEdit {
    pb::ItemEdit {
        by: edit.by.to_string(),
        at_ms: edit.at.get(),
        changes: edit
            .changes
            .iter()
            .map(|change| pb::FieldChange {
                field: field(change.field).into(),
                was: change.was.clone(),
            })
            .collect(),
    }
}

fn statement(statement: &Statement) -> pb::question_turn::Step {
    let choices = statement
        .choices
        .as_slice()
        .iter()
        .map(|choice| pb::Choice {
            text: choice.text.to_string(),
            leads_to: choice.leads_to.to_string(),
        });
    pb::question_turn::Step::Stated(pb::Statement {
        question: statement.question.to_string(),
        why_it_matters: statement.why_it_matters.to_string(),
        facts: statement.facts.to_string(),
        choices: choices.collect(),
    })
}

pub fn question(question: &Question) -> pb::Question {
    let turn = |by: &PlumeName, at: UnixMillis, step| pb::QuestionTurn {
        by: by.to_string(),
        at_ms: at.get(),
        step: Some(step),
    };
    let Opening {
        by,
        at,
        statement: asked,
    } = &question.opening;
    let later = question.later.iter().map(|one| {
        let step = match &one.step {
            Step::Stated(explained) => statement(explained),
            Step::MoreWanted(missing) => pb::question_turn::Step::MoreWanted(pb::MoreWanted {
                missing: text(missing.as_ref()),
            }),
            Step::Answered(answer) => pb::question_turn::Step::Answered(answer.to_string()),
            Step::Withdrawn(reason) => pb::question_turn::Step::Withdrawn(reason.to_string()),
        };
        turn(&one.by, one.at, step)
    });
    pb::Question {
        id: question.id.to_string(),
        item: question.item.to_string(),
        turns: std::iter::once(turn(by, *at, statement(asked)))
            .chain(later)
            .collect(),
    }
}

pub fn questions(questions: &Questions) -> pb::ListQuestionsResponse {
    pb::ListQuestionsResponse {
        now_ms: questions.now.get(),
        questions: questions.asked.iter().map(asked).collect(),
    }
}

pub fn text<T: Display>(value: Option<&T>) -> String {
    value.map_or_else(Default::default, ToString::to_string)
}

pub fn texts<'a, T: Display + 'a>(values: impl IntoIterator<Item = &'a T>) -> Vec<String> {
    values.into_iter().map(ToString::to_string).collect()
}

fn brief(brief: &Brief) -> pb::Brief {
    pb::Brief {
        outcome: text(brief.outcome.as_ref()),
        why: text(brief.why.as_ref()),
        repo: text(brief.repo.as_ref()),
        base_commit: text(brief.base_commit.as_ref()),
        paths: texts(&brief.paths),
        out_of_scope: texts(&brief.out_of_scope),
        checks: texts(&brief.checks),
        judge: texts(&brief.judge),
        reads: texts(&brief.reads),
        verify_after_merge: text(brief.verify.reason()),
        hold_for_approval: brief.hold_for_approval,
    }
}

fn links(links: &Links, awaiting_design: bool) -> pb::Links {
    pb::Links {
        parent: text(links.parent.as_ref()),
        needs: texts(&links.needs),
        reworks: text(links.reworks.as_ref()),
        decision: text(links.decision.as_ref()),
        decided_in: text(links.decided_in.as_ref()),
        project: text(links.project.as_ref()),
        issues: texts(&links.issues),
        design: links
            .design
            .as_ref()
            .map(|wait| design_wait(wait, !awaiting_design)),
    }
}

pub fn presence(presence: &PlumePresence) -> pb::Plume {
    let role = match presence.role {
        PlumeRole::Builder => pb::PlumeRole::Builder,
        PlumeRole::Designer => pb::PlumeRole::Designer,
    };
    pb::Plume {
        plume: presence.plume.to_string(),
        role: role.into(),
        repos: presence.repos.iter().map(RepoName::to_string).collect(),
        tags: presence.tags.iter().map(Tag::to_string).collect(),
        asked_ms: presence.asked_at.get(),
        craft: presence.craft.as_ref().map(craft),
    }
}

pub fn craft(craft: &Craft) -> pb::Craft {
    pb::Craft {
        harness: craft.harness.to_string(),
        model: text(craft.model.as_ref()),
        effort: text(craft.effort.as_ref()),
    }
}

pub fn ruling(ruling: &Ruling) -> pb::Ruling {
    pb::Ruling {
        decided: ruling.decided.to_string(),
        why: ruling.why.to_string(),
        considered: texts(&ruling.considered),
    }
}

pub fn decision(decision: &Decision) -> pb::Decision {
    pb::Decision {
        id: decision.id.to_string(),
        answers: text(decision.answers.as_ref()),
        wordings: decision
            .wordings()
            .map(|wording| pb::DecisionWording {
                by: wording.by.to_string(),
                at_ms: wording.at.get(),
                ruling: Some(ruling(&wording.ruling)),
            })
            .collect(),
    }
}

pub fn asked(asked: &AskedQuestion) -> pb::AskedQuestion {
    pb::AskedQuestion {
        question: Some(question(&asked.question)),
        title: asked.title.as_str().to_owned(),
        outcome: text(asked.outcome.as_ref()),
        explainer: text(asked.explainer.as_ref()),
        answered_by: asked.given.as_ref().map(answerer),
    }
}

pub fn answerer(given: &Given) -> pb::Answerer {
    let (by, by_agent, for_person) = match &given.giver {
        Giver::Person(person) => (person.to_string(), false, String::new()),
        Giver::Agent { plume, for_person } => (plume.to_string(), true, text(for_person.as_ref())),
    };
    pb::Answerer {
        question: given.question.to_string(),
        by,
        by_agent,
        for_person,
    }
}

fn progress(entry: &ProgressEntry) -> pb::ProgressEntry {
    pb::ProgressEntry {
        plume: entry.by.to_string(),
        at_ms: entry.at.get(),
        done: entry.note.done.to_string(),
        learned: text(entry.note.learned.as_ref()),
        left: text(entry.note.left.as_ref()),
        branch: text(entry.note.branch.as_ref()),
        commit: text(entry.note.commit.as_ref()),
    }
}

fn check_run(run: &CheckRun) -> pb::CheckRun {
    pb::CheckRun {
        command: run.command.to_string(),
        passed: run.passed,
        output: text(run.output.as_ref()),
    }
}

fn result(result: &WorkResult) -> pb::WorkResult {
    pb::WorkResult {
        summary: result.summary.to_string(),
        final_commit: text(result.final_commit.as_ref()),
        checked_at_ms: result.checked.as_ref().map(|checked| checked.at.get()),
        checks: result
            .checked
            .iter()
            .flat_map(|checked| checked.runs.as_slice())
            .map(check_run)
            .collect(),
    }
}

pub fn item_view(view: &ItemView) -> pb::GetItemResponse {
    let detail = &view.detail;
    pb::GetItemResponse {
        now_ms: view.now.get(),
        item: Some(behind_suspended(
            waiting(
                &detail.item,
                Some(&view.waits_on_withdrawn),
                view.verified,
                view.repo_gap.as_ref(),
                &view.in_progress,
                view.awaiting_design,
            ),
            Some(&view.waits_on_suspended),
        )),
        brief: Some(brief(&detail.item.brief)),
        links: Some(links(&detail.item.links, view.awaiting_design)),
        progress: detail.progress.iter().map(progress).collect(),
        status: detail.status.as_ref().map(status),
        observed: detail.observed.as_ref().map(status),
        result: detail.result.as_ref().map(result),
        questions: detail.questions.iter().map(question).collect(),
        answers: view.answers.iter().map(answerer).collect(),
        decision: view.decision.as_ref().map(decision),
        edits: view.detail.edits.iter().map(edit).collect(),
        repos: view
            .repos
            .iter()
            .map(|wanted| pb::RepoWanted {
                repo: wanted.repo.to_string(),
                asked_at_ms: wanted.asked_at.map(UnixMillis::get),
            })
            .collect(),
        sessions: view
            .sessions
            .iter()
            .map(session_cost)
            .chain(view.design.iter().map(design_cost))
            .collect(),
        cost: Some(item_cost(&view.cost)),
        shared_design: view.shared_design.iter().map(shared_design).collect(),
        taking: view.taking.as_ref().map(taking),
        steps: view.steps.iter().map(step).collect(),
    }
}

fn step(step: &WorkStep) -> pb::WorkStep {
    pb::WorkStep {
        kind: step_kind(step.kind).into(),
        started_at_ms: step.started_at.get(),
        ended_at_ms: step.ended_at.map(UnixMillis::get),
        plume: step.by.as_ref().map(ToString::to_string),
        harness: step.harness.clone(),
        model: step.model.clone(),
        price: step.cost.map(|cost| match cost {
            SessionCost::Priced(cost) => pb::work_step::Price::PricedMicros(cost.0),
            SessionCost::Unpriced => pb::work_step::Price::Unpriced(pb::Unpriced {}),
            SessionCost::NotReported => pb::work_step::Price::NotReported(pb::NotReported {}),
        }),
    }
}

fn step_kind(kind: StepKind) -> pb::StepKind {
    match kind {
        StepKind::WorkedOut => pb::StepKind::WorkedOut,
        StepKind::Waiting => pb::StepKind::Waiting,
        StepKind::Built => pb::StepKind::Built,
        StepKind::Checked => pb::StepKind::Checked,
        StepKind::Fixed => pb::StepKind::Fixed,
        StepKind::WaitingForPerson => pb::StepKind::WaitingForPerson,
        StepKind::Merged => pb::StepKind::Merged,
    }
}

fn taking(taking: &Taking) -> pb::Taking {
    pb::Taking {
        started_at_ms: taking.started_at.get(),
        total_ms: millis(taking.total),
        split: taking.split.as_ref().map(|split| pb::TakingSplit {
            building_ms: millis(split.building),
            checking_ms: millis(split.checking),
            waiting_ms: millis(split.waiting),
        }),
    }
}

fn millis(duration: Duration) -> i64 {
    i64::try_from(duration.as_millis()).unwrap_or(i64::MAX)
}

fn tokens(usage: &TokenUsage) -> pb::TokenUsage {
    pb::TokenUsage {
        input: usage.input,
        output: usage.output,
        cache_read: usage.cache_read,
        cache_write: usage.cache_write,
    }
}

fn price(cost: SessionCost) -> pb::session_cost::Price {
    match cost {
        SessionCost::Priced(cost) => pb::session_cost::Price::PricedMicros(cost.0),
        SessionCost::Unpriced => pb::session_cost::Price::Unpriced(pb::Unpriced {}),
        SessionCost::NotReported => pb::session_cost::Price::NotReported(pb::NotReported {}),
    }
}

fn design_cost(session: &PricedDesign) -> pb::SessionCost {
    let usage = &session.usage;
    pb::SessionCost {
        plume: usage.plume.to_string(),
        harness: usage.harness.clone(),
        model: usage.model.clone(),
        started_at_ms: usage.started_at.get(),
        tokens: usage.usage.as_ref().map(tokens),
        price: Some(price(session.cost)),
        item: None,
        work: Some(usage.work.to_string()),
    }
}

fn shared_design(shared: &SharedDesign) -> pb::SharedDesign {
    pb::SharedDesign {
        work: shared.work.to_string(),
        items: shared.items,
        cost: Some(item_cost(&shared.cost)),
    }
}

fn session_cost(session: &PricedSession) -> pb::SessionCost {
    let usage = &session.usage;
    pb::SessionCost {
        plume: usage.plume.to_string(),
        harness: usage.harness.clone(),
        model: usage.model.clone(),
        started_at_ms: usage.started_at.get(),
        tokens: usage.usage.as_ref().map(tokens),
        price: Some(price(session.cost)),
        item: Some(usage.item.to_string()),
        work: None,
    }
}

pub fn plume_cost((plume, cost): &(PlumeName, ItemCost)) -> pb::PlumeCost {
    pb::PlumeCost {
        plume: plume.to_string(),
        cost: Some(item_cost(cost)),
    }
}

fn item_cost(cost: &ItemCost) -> pb::ItemCost {
    pb::ItemCost {
        priced_micros: cost.priced.0,
        unpriced: cost.unpriced,
        not_reported: cost.not_reported,
    }
}

pub fn session_usage(request: &pb::ReportUsageRequest) -> Result<SessionUsage, tonic::Status> {
    let mut reader = Reader::default();
    let item = reader.one("item", ItemName::parse(&request.item));
    let plume = reader.one("plume", PlumeName::parse(&request.plume));
    let (Some(item), Some(plume)) = (item, plume) else {
        return Err(crate::status::invalid(&reader.violations));
    };
    Ok(SessionUsage {
        item,
        plume,
        session: request.session.clone(),
        started_at: UnixMillis::new(request.started_at_ms),
        ended_at: request.ended_at_ms.map(UnixMillis::new),
        harness: request.harness.clone(),
        model: request.model.clone(),
        usage: request.tokens.as_ref().map(|used| TokenUsage {
            input: used.input,
            output: used.output,
            cache_read: used.cache_read,
            cache_write: used.cache_write,
        }),
    })
}

pub fn design_usage(request: &pb::ReportDesignUsageRequest) -> Result<DesignUsage, tonic::Status> {
    let mut reader = Reader::default();
    let work = reader.one("work", WorkId::parse(&request.work));
    let plume = reader.one("plume", PlumeName::parse(&request.plume));
    let (Some(work), Some(plume)) = (work, plume) else {
        return Err(crate::status::invalid(&reader.violations));
    };
    Ok(DesignUsage {
        work,
        plume,
        session: request.session.clone(),
        started_at: UnixMillis::new(request.started_at_ms),
        ended_at: request.ended_at_ms.map(UnixMillis::new),
        harness: request.harness.clone(),
        model: request.model.clone(),
        usage: request.tokens.as_ref().map(|used| TokenUsage {
            input: used.input,
            output: used.output,
            cache_read: used.cache_read,
            cache_write: used.cache_write,
        }),
    })
}

#[derive(Debug)]
pub struct FieldViolation {
    pub field: &'static str,
    pub problem: String,
}

fn violation(field: &'static str, error: &impl Display) -> FieldViolation {
    FieldViolation {
        field,
        problem: error.to_string(),
    }
}

pub fn name(field: &'static str, raw: &str) -> Result<ItemName, FieldViolation> {
    ItemName::parse(raw).map_err(|error| violation(field, &error))
}

pub fn plume(field: &'static str, raw: &str) -> Result<PlumeName, FieldViolation> {
    PlumeName::parse(raw).map_err(|error| violation(field, &error))
}

pub fn release_reason(field: &'static str, raw: i32) -> Result<ReleaseReason, FieldViolation> {
    pb::ReleaseReason::try_from(raw)
        .map(|reason| match reason {
            pb::ReleaseReason::Unspecified | pb::ReleaseReason::GaveUp => ReleaseReason::GaveUp,
            pb::ReleaseReason::WorkspaceFailed => ReleaseReason::WorkspaceFailed,
            pb::ReleaseReason::Split => ReleaseReason::Split,
            pb::ReleaseReason::AskedQuestion => ReleaseReason::AskedQuestion,
            pb::ReleaseReason::PausedTooLong => ReleaseReason::PausedTooLong,
            pb::ReleaseReason::PlumeRemoved => ReleaseReason::PlumeRemoved,
            pb::ReleaseReason::Overlapping => ReleaseReason::Overlapping,
            pb::ReleaseReason::ProjectSuspended => ReleaseReason::ProjectSuspended,
            pb::ReleaseReason::BaseMissing => ReleaseReason::BaseMissing,
        })
        .map_err(|error| violation(field, &error))
}

pub fn verdict(raw: i32) -> Result<Option<Verdict>, impl Display> {
    pb::Verdict::try_from(raw).map(|verdict| match verdict {
        pb::Verdict::Unspecified => None,
        pb::Verdict::Pass => Some(Verdict::Pass),
        pb::Verdict::Fail => Some(Verdict::Fail),
    })
}

pub fn results(given: Option<&pb::Results>) -> Result<Option<Results>, ResultsReadError> {
    let Some(given) = given else {
        return Ok(None);
    };
    let points = given
        .points
        .iter()
        .map(|point| {
            let number = usize::try_from(point.point)
                .map_err(|_negative| ResultsReadError::Point { point: point.point })?;
            let finding = if point.passed {
                Finding::Passed
            } else {
                Finding::Failed {
                    wrong: Prose::parse(&point.wrong).map_err(ResultsReadError::Wrong)?,
                    to_do: Prose::parse(&point.to_do).map_err(ResultsReadError::ToDo)?,
                }
            };
            Ok(PointResult {
                point: number,
                finding,
            })
        })
        .collect::<Result<Vec<_>, ResultsReadError>>()?;
    let other = if given.other.trim().is_empty() {
        None
    } else {
        Some(Prose::parse(&given.other).map_err(ResultsReadError::Other)?)
    };
    let small = given
        .small
        .iter()
        .map(|difference| {
            Ok(SmallDifference {
                screen: Line::parse(&difference.screen).map_err(ResultsReadError::Screen)?,
                what: Prose::parse(&difference.what).map_err(ResultsReadError::Difference)?,
            })
        })
        .collect::<Result<Vec<_>, ResultsReadError>>()?;
    Results::new(points, other)
        .map(|results| Some(results.with_small(small)))
        .map_err(ResultsReadError::Twice)
}

#[derive(Debug, thiserror::Error)]
pub enum ResultsReadError {
    #[error("point {point} is not a number a point can have")]
    Point { point: i64 },
    #[error("what is wrong with a failed point: {0}")]
    Wrong(TextError),
    #[error("what to do about a failed point: {0}")]
    ToDo(TextError),
    #[error("the other fault: {0}")]
    Other(TextError),
    #[error("the screen of a small difference: {0}")]
    Screen(TextError),
    #[error("what a small difference is: {0}")]
    Difference(TextError),
    #[error(transparent)]
    Twice(ResultsError),
}

pub fn level(raw: i32) -> Result<ItemLevel, impl Display> {
    pb::ItemLevel::try_from(raw).map(|level| match level {
        pb::ItemLevel::Unspecified | pb::ItemLevel::Standard => ItemLevel::Standard,
        pb::ItemLevel::Light => ItemLevel::Light,
        pb::ItemLevel::Deep => ItemLevel::Deep,
    })
}

pub fn edited_level(raw: i32) -> Result<Option<ItemLevel>, impl Display> {
    pb::ItemLevel::try_from(raw).map(|level| match level {
        pb::ItemLevel::Unspecified => None,
        pb::ItemLevel::Light => Some(ItemLevel::Light),
        pb::ItemLevel::Standard => Some(ItemLevel::Standard),
        pb::ItemLevel::Deep => Some(ItemLevel::Deep),
    })
}

pub fn status_source(raw: i32) -> Result<StatusSource, impl Display> {
    enum Unsaid {
        Source,
    }
    impl Display for Unsaid {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            match self {
                Unsaid::Source => f.write_str("say the source: reported or observed"),
            }
        }
    }
    match pb::StatusSource::try_from(raw) {
        Ok(pb::StatusSource::Unspecified | pb::StatusSource::Reported) => {
            Ok(StatusSource::Reported)
        }
        Ok(pb::StatusSource::Observed) => Ok(StatusSource::Observed),
        Err(_) => Err(Unsaid::Source),
    }
}

pub fn phase(raw: i32) -> Result<Phase, impl Display> {
    enum Unsaid {
        Phase,
    }
    impl Display for Unsaid {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            match self {
                Unsaid::Phase => {
                    f.write_str("say the phase: reading, building, checking, stuck or finishing")
                }
            }
        }
    }
    match pb::Phase::try_from(raw) {
        Ok(pb::Phase::Reading) => Ok(Phase::Reading),
        Ok(pb::Phase::Building) => Ok(Phase::Building),
        Ok(pb::Phase::Checking) => Ok(Phase::Checking),
        Ok(pb::Phase::Stuck) => Ok(Phase::Stuck),
        Ok(pb::Phase::Finishing) => Ok(Phase::Finishing),
        Ok(pb::Phase::Unspecified) | Err(_) => Err(Unsaid::Phase),
    }
}

fn phase_wire(phase: Phase) -> pb::Phase {
    match phase {
        Phase::Reading => pb::Phase::Reading,
        Phase::Building => pb::Phase::Building,
        Phase::Checking => pb::Phase::Checking,
        Phase::Stuck => pb::Phase::Stuck,
        Phase::Finishing => pb::Phase::Finishing,
    }
}

fn status(report: &StatusReport) -> pb::StatusReport {
    pb::StatusReport {
        plume: report.by.to_string(),
        at_ms: report.at.get(),
        phase: phase_wire(report.phase).into(),
        line: report.line.to_string(),
        issue: text(report.issue.as_ref()),
    }
}

pub fn rework_reason(raw: i32) -> Result<ReworkReason, impl Display> {
    enum Unsaid {
        Reason,
    }
    impl Display for Unsaid {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            match self {
                Unsaid::Reason => f.write_str("say why: conflict or CI failed"),
            }
        }
    }
    match pb::ReworkReason::try_from(raw) {
        Ok(pb::ReworkReason::Conflict) => Ok(ReworkReason::Conflict),
        Ok(pb::ReworkReason::CiFailed) => Ok(ReworkReason::CiFailed),
        Ok(pb::ReworkReason::Unspecified) | Err(_) => Err(Unsaid::Reason),
    }
}

pub fn verify_again_reason(raw: i32) -> Result<VerifyAgainReason, impl Display> {
    enum Unsaid {
        Reason,
    }
    impl Display for Unsaid {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            match self {
                Unsaid::Reason => f.write_str("say why: the diff changed"),
            }
        }
    }
    match pb::VerifyAgainReason::try_from(raw) {
        Ok(pb::VerifyAgainReason::DiffChanged) => Ok(VerifyAgainReason::DiffChanged),
        Ok(pb::VerifyAgainReason::Unspecified) | Err(_) => Err(Unsaid::Reason),
    }
}

#[derive(Debug, Default)]
pub struct Reader {
    pub violations: Vec<FieldViolation>,
}

impl Reader {
    pub fn one<T, E: Display>(&mut self, field: &'static str, parsed: Result<T, E>) -> Option<T> {
        match parsed {
            Ok(value) => Some(value),
            Err(error) => {
                self.violations.push(violation(field, &error));
                None
            }
        }
    }

    pub fn merge_wait(&mut self, wait: Option<&pb::MergeWait>) -> Option<MergeWait> {
        let wait = wait?;
        let why = self.one("wait.why", Line::parse(&wait.why));
        let pull_request = self.one("wait.pull_request", Line::parse(&wait.pull_request));
        let gate = if wait.gate.is_empty() {
            None
        } else {
            Some(self.gate("wait.gate", &wait.gate)?)
        };
        Some(MergeWait {
            why: why?,
            pull_request: pull_request?,
            gate,
        })
    }

    pub fn gate(&mut self, field: &'static str, slug: &str) -> Option<GateKind> {
        self.one(
            field,
            GateKind::from_slug(slug).ok_or("is not the name of a merge gate"),
        )
    }

    pub fn optional<T, E: Display>(
        &mut self,
        field: &'static str,
        raw: &str,
        parse: impl Fn(&str) -> Result<T, E>,
    ) -> Option<T> {
        if raw.trim().is_empty() {
            None
        } else {
            self.one(field, parse(raw))
        }
    }

    pub fn many<T, E: Display, C: FromIterator<T>>(
        &mut self,
        field: &'static str,
        raw: &[String],
        parse: impl Fn(&str) -> Result<T, E>,
    ) -> C {
        raw.iter()
            .filter_map(|one| self.one(field, parse(one)))
            .collect()
    }

    pub fn brief(&mut self, brief: Option<&pb::Brief>) -> Brief {
        let Some(brief) = brief else {
            return Brief::default();
        };
        Brief {
            outcome: self.optional("outcome", &brief.outcome, Outcome::parse),
            why: self.optional("why", &brief.why, Prose::parse),
            repo: self.optional("repo", &brief.repo, RepoName::parse),
            base_commit: self.optional("base_commit", &brief.base_commit, CommitId::parse),
            paths: self.many("paths", &brief.paths, Line::parse),
            out_of_scope: self.many("out_of_scope", &brief.out_of_scope, Line::parse),
            checks: self.many("checks", &brief.checks, CheckCommand::parse),
            judge: self.many("judge", &brief.judge, Line::parse),
            reads: self.many("reads", &brief.reads, RepoName::parse),
            verify: self
                .optional("verify_after_merge", &brief.verify_after_merge, Line::parse)
                .map_or(VerifyWhen::BeforeMerge, |reason| VerifyWhen::AfterMerge {
                    reason,
                }),
            hold_for_approval: brief.hold_for_approval,
        }
    }

    pub fn craft(&mut self, craft: Option<&pb::Craft>) -> Option<Craft> {
        let craft = craft?;
        let harness = self.one("craft.harness", HarnessName::parse(&craft.harness))?;
        Some(Craft {
            harness,
            model: self.optional("craft.model", &craft.model, ModelName::parse),
            effort: self.optional("craft.effort", &craft.effort, EffortLevel::parse),
        })
    }

    pub fn repos(&mut self, repo: &str, repos: &[String]) -> BTreeSet<RepoName> {
        let mut all: BTreeSet<RepoName> = self.many("repos", repos, RepoName::parse);
        if let Some(repo) = self.optional("repo", repo, RepoName::parse) {
            all.insert(repo);
        }
        if repo.is_empty() && repos.is_empty() {
            self.violations
                .push(violation("repo", &"at least one repo is needed"));
        }
        all
    }

    pub fn changes(&mut self, request: &pb::EditItemRequest) -> ItemChanges {
        ItemChanges {
            outcome: request
                .outcome
                .as_deref()
                .and_then(|raw| self.one("outcome", Outcome::parse(raw))),
            checks: request
                .checks
                .as_ref()
                .map(|set| self.many("checks", &set.entries, CheckCommand::parse)),
            needs: request
                .needs
                .as_ref()
                .map(|set| self.many("needs", &set.entries, ItemName::parse)),
            paths: request
                .paths
                .as_ref()
                .map(|set| self.many("paths", &set.entries, Line::parse)),
            out_of_scope: request
                .out_of_scope
                .as_ref()
                .map(|set| self.many("out_of_scope", &set.entries, Line::parse)),
            tags: request
                .tags
                .as_ref()
                .map(|set| self.many("tags", &set.entries, Tag::parse)),
            reads: request
                .reads
                .as_ref()
                .map(|set| self.many("reads", &set.entries, RepoName::parse)),
            repo: request
                .repo
                .as_deref()
                .and_then(|raw| self.one("repo", RepoName::parse(raw))),
            level: self.one("level", edited_level(request.level)).flatten(),
            priority: request.priority,
            hold_for_approval: request.hold_for_approval,
            project: request
                .project
                .as_deref()
                .and_then(|raw| self.one("project", ProjectId::parse(raw))),
            gives_back: request.give_back,
        }
    }

    pub fn check_runs(&mut self, raw: &[pb::CheckRun]) -> Option<CheckRuns> {
        let runs: Vec<CheckRun> = raw
            .iter()
            .filter_map(|run| {
                let command = self.one("checks", CheckCommand::parse(&run.command));
                let output = self.optional("checks", &run.output, CheckOutput::parse);
                command.map(|command| CheckRun {
                    command,
                    passed: run.passed,
                    output,
                })
            })
            .collect();
        self.one("checks", CheckRuns::new(runs))
    }

    pub fn ruling(&mut self, ruling: Option<&pb::Ruling>) -> Option<Ruling> {
        let missing = pb::Ruling::default();
        let raw = ruling.unwrap_or(&missing);
        let decided = self.one("ruling.decided", Line::parse(&raw.decided));
        let why = self.one("ruling.why", Prose::parse(&raw.why));
        let considered = self.many("ruling.considered", &raw.considered, Line::parse);
        Some(Ruling {
            decided: decided?,
            why: why?,
            considered,
        })
    }

    pub fn statement(&mut self, statement: Option<&pb::Statement>) -> Option<Statement> {
        let missing = pb::Statement::default();
        let raw = statement.unwrap_or(&missing);
        let question = self.one("question", QuestionText::parse(&raw.question));
        let why_it_matters = self.one("why_it_matters", Prose::parse(&raw.why_it_matters));
        let facts = self.one("facts", Prose::parse(&raw.facts));
        let choices: Vec<Choice> = raw
            .choices
            .iter()
            .filter_map(|choice| {
                let text = self.one("choices.text", Line::parse(&choice.text));
                let leads_to = self.one("choices.leads_to", Line::parse(&choice.leads_to));
                Some(Choice {
                    text: text?,
                    leads_to: leads_to?,
                })
            })
            .collect();
        let choices = self.one("choices", Choices::new(choices));
        Some(Statement {
            question: question?,
            why_it_matters: why_it_matters?,
            facts: facts?,
            choices: choices?,
        })
    }

    fn design(&mut self, design: Option<&pb::DesignWait>) -> Option<DesignWait> {
        let design = design?;
        let project = self.one("design.project", ProjectId::parse(&design.project));
        let name = self.one("design.name", Line::parse(&design.name));
        Some(DesignWait {
            project: project?,
            name: name?,
        })
    }

    pub fn links(&mut self, links: Option<&pb::Links>) -> Links {
        let Some(links) = links else {
            return Links::default();
        };
        Links {
            parent: self.optional("parent", &links.parent, ItemName::parse),
            needs: self.many("needs", &links.needs, ItemName::parse),
            reworks: self.optional("reworks", &links.reworks, ItemName::parse),
            decision: self.optional("decision", &links.decision, Line::parse),
            decided_in: None,
            project: self.optional("project", &links.project, ProjectId::parse),
            issues: self.many("issues", &links.issues, IssueRef::parse),
            design: self.design(links.design.as_ref()),
        }
    }
}

pub fn model_price(price: &ModelPrice) -> pb::ModelPrice {
    pb::ModelPrice {
        model: price.model.clone(),
        input_micros: price.input.0,
        output_micros: price.output.0,
        cache_read_micros: price.cache_read.map(|price| price.0),
        cache_write_micros: price.cache_write.map(|price| price.0),
        set_at_ms: price.set_at.get(),
    }
}

pub fn new_price(request: &pb::SetPriceRequest) -> NewPrice {
    NewPrice {
        model: request.model.clone(),
        input: Micros(request.input_micros),
        output: Micros(request.output_micros),
        cache_read: request.cache_read_micros.map(Micros),
        cache_write: request.cache_write_micros.map(Micros),
    }
}

#[cfg(test)]
mod tests {
    use plumage_kernel::IssueRef;
    use plumage_protocol::board::v1 as pb;

    use super::{Reader, links};

    fn sent(issues: &[&str]) -> pb::Links {
        pb::Links {
            issues: issues.iter().map(|raw| (*raw).to_owned()).collect(),
            ..pb::Links::default()
        }
    }

    #[test]
    fn issue_links_come_back_as_the_same_canonical_urls() {
        let mut reader = Reader::default();
        let read = reader.links(Some(&sent(&[
            "https://github.com/acme/widgets/issues/42/",
            "https://linear.app/acme/issue/ENG-123/some-slug",
        ])));

        assert!(reader.violations.is_empty());
        assert_eq!(
            links(&read, false).issues,
            [
                "https://github.com/acme/widgets/issues/42",
                "https://linear.app/acme/issue/ENG-123",
            ]
        );
        assert_eq!(read.issues.len(), 2);
        assert!(
            read.issues
                .contains(&IssueRef::parse("https://github.com/acme/widgets/issues/42").unwrap())
        );
    }

    #[test]
    fn a_bad_issue_link_is_refused_naming_the_field_and_the_problem() {
        let mut reader = Reader::default();
        reader.links(Some(&sent(&[
            "https://github.com/acme/widgets/pull/3",
            "https://example.com/acme/widgets/issues/3",
        ])));

        let found: Vec<(&str, &str)> = reader
            .violations
            .iter()
            .map(|violation| (violation.field, violation.problem.as_str()))
            .collect();
        assert_eq!(
            found,
            [
                (
                    "issues",
                    "a GitHub issue link must look like https://github.com/OWNER/REPO/issues/NUMBER"
                ),
                (
                    "issues",
                    "issues on \"example.com\" cannot be linked; use github.com, gitlab.com or linear.app"
                ),
            ]
        );
    }
}
