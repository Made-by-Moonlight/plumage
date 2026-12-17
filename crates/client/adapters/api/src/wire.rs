use std::fmt::Display;

use plumage_client_app::{Asking, CheckReport, ProgressNote, Questions};
use plumage_client_domain::{
    Answer, AskedQuestion, Brief, Card, CardState, CheckRun, Checked, ItemDetail, Links, Pausing,
    ProgressEntry, Question, WorkResult,
};
use plumage_kernel::{
    AnswerText, BranchName, CheckCommand, CheckOutput, Choices, ChoicesError, CommitId,
    CommitIdError, ItemKind, ItemName, Line, NameError, Outcome, PlumeName, Prose, QuestionId,
    QuestionText, ReleaseReason, RepoName, Tag, TextError, Title, TitleError, UnixMillis, Verdict,
};
use plumage_protocol::board::v1 as pb;

#[derive(Debug, thiserror::Error)]
pub enum WireError {
    #[error("the response has no item")]
    MissingItem,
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
    #[error("`{field}` holds an invalid commit id")]
    BadCommit {
        field: &'static str,
        #[source]
        source: CommitIdError,
    },
    #[error("the response has no question")]
    MissingQuestion,
    #[error("a question has impossible choices")]
    BadChoices(#[source] ChoicesError),
    #[error("verdict {0} is not one this client knows")]
    UnknownVerdict(i32),
    #[error("error reason {0:?} is not one this client knows")]
    UnknownReason(String),
    #[error("the error has no reason attached")]
    NoReason,
}

pub fn name(field: &'static str, raw: &str) -> Result<ItemName, WireError> {
    ItemName::parse(raw).map_err(|source| WireError::BadName { field, source })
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

pub fn question_id(field: &'static str, raw: &str) -> Result<QuestionId, WireError> {
    QuestionId::parse(raw).map_err(|source| WireError::BadName { field, source })
}

fn answer(answer: &pb::Answer) -> Result<Answer, WireError> {
    Ok(Answer {
        text: text("answer", AnswerText::parse)(&answer.text)?,
        by: plume("by", &answer.by)?,
        at: UnixMillis::new(answer.at_ms),
    })
}

fn question(question: &pb::Question) -> Result<Question, WireError> {
    let choices = each(&question.choices, text("choices", Line::parse))?;
    Ok(Question {
        id: question_id("id", &question.id)?,
        item: name("item", &question.item)?,
        plume: plume("plume", &question.plume)?,
        asked_at: UnixMillis::new(question.asked_at_ms),
        text: text("question", QuestionText::parse)(&question.question)?,
        considered: text("considered", Prose::parse)(&question.considered)?,
        choices: Choices::new(choices).map_err(WireError::BadChoices)?,
        answer: question.answer.as_ref().map(answer).transpose()?,
    })
}

pub fn required_question(sent: Option<&pb::Question>) -> Result<Question, WireError> {
    sent.ok_or(WireError::MissingQuestion).and_then(question)
}

pub fn questions(response: &pb::ListQuestionsResponse) -> Result<Questions, WireError> {
    let asked = response.questions.iter().map(|asked| {
        Ok(AskedQuestion {
            question: required_question(asked.question.as_ref())?,
            title: Title::parse(&asked.title).map_err(WireError::BadTitle)?,
            outcome: given(&asked.outcome, text("outcome", Outcome::parse))?,
        })
    });
    Ok(Questions {
        now: UnixMillis::new(response.now_ms),
        asked: asked.collect::<Result<_, _>>()?,
    })
}

pub fn ask_request(name: &ItemName, plume: &PlumeName, asking: &Asking) -> pb::AskQuestionRequest {
    pb::AskQuestionRequest {
        name: name.to_string(),
        plume: plume.to_string(),
        question: asking.question.to_string(),
        considered: asking.considered.to_string(),
        choices: all_sent(asking.choices.as_slice()),
        done: sent(asking.so_far.as_ref()),
        branch: sent(asking.branch.as_ref()),
        commit: sent(asking.commit.as_ref()),
    }
}

pub fn card(item: pb::Item) -> Result<Card, WireError> {
    let state = match item.state {
        None => return Err(WireError::MissingState { item: item.name }),
        Some(pb::item::State::Open(_)) => match &item.question {
            None => CardState::Open,
            Some(asked) => CardState::Waiting(Box::new(question(asked)?)),
        },
        Some(pb::item::State::Claimed(claim)) => CardState::Claimed {
            plume: plume("plume", &claim.plume)?,
            renewed_at: UnixMillis::new(claim.renewed_at_ms),
            paused: claim.paused_at_ms.map(|since| Pausing {
                since: UnixMillis::new(since),
                until: UnixMillis::new(claim.expires_at_ms),
            }),
            failed_tries: claim.failed_tries,
        },
        Some(pb::item::State::Done(done)) => CardState::Done {
            plume: plume("plume", &done.plume)?,
            at: UnixMillis::new(done.done_at_ms),
            verdict: verdict(done.verdict)?,
        },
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
    })
}

fn given<T>(
    raw: &str,
    parse: impl Fn(&str) -> Result<T, WireError>,
) -> Result<Option<T>, WireError> {
    if raw.is_empty() {
        Ok(None)
    } else {
        parse(raw).map(Some)
    }
}

fn each<T>(
    raw: &[String],
    parse: impl Fn(&str) -> Result<T, WireError>,
) -> Result<Vec<T>, WireError> {
    raw.iter().map(|one| parse(one)).collect()
}

fn text<T>(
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
    })
}

fn links(links: &pb::Links) -> Result<Links, WireError> {
    Ok(Links {
        parent: given(&links.parent, |raw| name("parent", raw))?,
        needs: each(&links.needs, |raw| name("needs", raw))?,
        reworks: given(&links.reworks, |raw| name("reworks", raw))?,
        decision: given(&links.decision, text("decision", Line::parse))?,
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
        result: response.result.as_ref().map(result).transpose()?,
        questions: response
            .questions
            .iter()
            .map(question)
            .collect::<Result<_, _>>()?,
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

pub fn check_run_request(run: &CheckRun) -> pb::CheckRun {
    pb::CheckRun {
        command: run.command.to_string(),
        passed: run.passed,
        output: sent(run.output.as_ref()),
    }
}

pub fn sent<T: Display>(value: Option<&T>) -> String {
    value.map(ToString::to_string).unwrap_or_default()
}

fn all_sent<T: Display>(values: &[T]) -> Vec<String> {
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
    }
}

pub fn links_request(links: &Links) -> pb::Links {
    pb::Links {
        parent: sent(links.parent.as_ref()),
        needs: all_sent(&links.needs),
        reworks: sent(links.reworks.as_ref()),
        decision: sent(links.decision.as_ref()),
    }
}

#[cfg(test)]
mod tests {
    use plumage_client_domain::{Brief, CardState, Links};
    use plumage_kernel::ItemKind;
    use plumage_protocol::board::v1 as pb;

    use super::{WireError, card, detail};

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
        }
    }

    #[test]
    fn reads_items() {
        let parsed = card(item(Some(pb::item::State::Claimed(pb::Claimed {
            plume: "tawny".to_owned(),
            claimed_at_ms: 1,
            renewed_at_ms: 2,
            expires_at_ms: 3,
            paused_at_ms: None,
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
            result: None,
            questions: Vec::new(),
        })
        .unwrap();

        assert_eq!(old.brief, Brief::default());
        assert_eq!(old.links, Links::default());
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
    fn rejects_details_it_cannot_read() {
        let full = || pb::GetItemResponse {
            now_ms: 9,
            item: Some(item(Some(pb::item::State::Open(pb::Open {})))),
            brief: Some(pb::Brief::default()),
            links: Some(pb::Links::default()),
            progress: Vec::new(),
            result: None,
            questions: Vec::new(),
        };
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
            plume: "tawny".to_owned(),
            done_at_ms: 1,
            verdict: 9,
        })));
        assert!(matches!(
            card(from_the_future),
            Err(WireError::UnknownVerdict(9))
        ));
    }
}
