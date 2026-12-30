use plumage_kernel::{
    AnswerText, Choice, Choices, CommitId, Finding, ItemName, Line, Opening, PlumeName, Prose,
    Question, QuestionId, QuestionText, Remark, Results, Said, Statement, Step, StillFailing,
    UnixMillis,
};

use crate::{
    Asking, HoldError, Item, ItemState, Noted, ProgressEntry, ProgressNote, Task, WorkResult,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FailedVerdict<'a> {
    pub verification: &'a ItemName,
    pub reasons: &'a Prose,
    pub results: Option<&'a Results>,
}

pub fn still_failing<'a>(
    judged: &'a [Line],
    earlier: &[FailedVerdict<'a>],
    now: (&'a ItemName, &'a Results),
) -> Vec<StillFailing<'a>> {
    let (verification, results) = now;
    results
        .points()
        .iter()
        .filter_map(|result| {
            let Finding::Failed { wrong, to_do } = &result.finding else {
                return None;
            };
            let mut said: Vec<Said<'a>> = earlier
                .iter()
                .filter_map(|verdict| {
                    let before = verdict.results?;
                    before
                        .points()
                        .iter()
                        .find_map(|found| match &found.finding {
                            Finding::Failed { wrong, to_do } if found.point == result.point => {
                                Some(Said {
                                    by: verdict.verification,
                                    wrong,
                                    to_do,
                                })
                            }
                            Finding::Failed { .. } | Finding::Passed => None,
                        })
                })
                .collect();
            said.push(Said {
                by: verification,
                wrong,
                to_do,
            });
            Some(StillFailing {
                point: result.point,
                named: result
                    .point
                    .checked_sub(1)
                    .and_then(|index| judged.get(index)),
                said,
            })
        })
        .collect()
}

impl Item {
    pub fn is_waiting_for_news(&self) -> bool {
        self.needs_person && matches!(self.state, ItemState::Waiting(_))
    }

    #[must_use]
    pub(crate) fn waiting_for_news(
        self,
        by: &PlumeName,
        at: UnixMillis,
        failing: &[StillFailing<'_>],
        verdicts: Prose,
    ) -> Item {
        let question = Question {
            id: QuestionId::of(&self.name, 1),
            item: self.name.clone(),
            opening: Opening {
                by: by.clone(),
                at,
                statement: Statement {
                    question: QuestionText::failed_again(),
                    why_it_matters: Prose::rework_stuck(failing),
                    facts: verdicts,
                    choices: Choices::default(),
                },
            },
            later: Vec::new(),
        };
        Item {
            needs_person: true,
            ..self.with_state(ItemState::Waiting(Box::new(question)))
        }
    }

    pub fn learned(&self, by: &PlumeName, now: UnixMillis, what: &Remark) -> Option<Noted> {
        let ItemState::Waiting(question) = &self.state else {
            return None;
        };
        if !self.needs_person {
            return None;
        }
        let question = question.followed_by(by, now, Step::Withdrawn(what.clone()));
        Some(Noted {
            item: self.with_state(ItemState::Open).allowed(),
            entry: ProgressEntry {
                by: by.clone(),
                at: now,
                note: ProgressNote {
                    done: Prose::withdrawn(&question.id, what),
                    learned: None,
                    left: None,
                    branch: None,
                    commit: None,
                },
            },
            question,
        })
    }

    pub fn accepted_unchanged(
        &self,
        question: &Question,
        answer: &AnswerText,
    ) -> Option<(WorkResult, Prose)> {
        let statement = question.statement();
        let commit = self.brief.base_commit.as_ref()?;
        let handed_in = statement.question == QuestionText::handed_in_unchanged();
        if !handed_in || !answer.picks(&Choice::right_as_it_is()) {
            return None;
        }
        let result = WorkResult {
            by: None,
            summary: statement.facts.clone(),
            final_commit: Some(commit.clone()),
            checked: None,
            results: None,
        };
        Some((result, Prose::accepted_unchanged(&question.id, commit)))
    }

    pub fn hands_in_unchanged(&self, commit: Option<&CommitId>) -> bool {
        matches!(self.task, Task::Work)
            && self.links.reworks.is_some()
            && commit.is_some()
            && commit == self.brief.base_commit.as_ref()
    }

    pub fn wait_unchanged(
        &self,
        plume: &PlumeName,
        now: UnixMillis,
        handed_in: (&CommitId, &Prose),
        asked_before: usize,
    ) -> Result<Noted, HoldError> {
        let (commit, summary) = handed_in;
        let asking = Asking {
            statement: Statement {
                question: QuestionText::handed_in_unchanged(),
                why_it_matters: Prose::rework_waits(),
                facts: summary.clone(),
                choices: Choices::right_as_it_is(),
            },
            so_far: None,
            branch: None,
            commit: Some(commit.clone()),
        };
        let noted = self.ask(plume, now, &asking, asked_before)?;
        Ok(Noted {
            item: Item {
                needs_person: true,
                ..noted.item
            },
            ..noted
        })
    }
}
