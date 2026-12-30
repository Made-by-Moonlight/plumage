use plumage_kernel::{
    CommitId, Craft, Line, PlumeName, PointResult, Prose, QuestionId, Results, ResultsError,
    UnixMillis, Verdict,
};

use crate::{CheckRuns, Checked, Claim, Completion, HoldError, Item, ItemState, Task, WorkResult};

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SubmitError {
    #[error(transparent)]
    NotHeld(#[from] HoldError),
    #[error("a verification is submitted with a verdict: pass or fail")]
    MissingVerdict,
    #[error("work in a repo is submitted with the commit to check")]
    MissingCommit,
    #[error("{question} is still open")]
    QuestionOpen { question: QuestionId },
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum JudgeError {
    #[error(transparent)]
    NotHeld(#[from] HoldError),
    #[error("only a verification has a verdict")]
    VerdictOnWork,
    #[error("the work to verify is not built yet")]
    WorkNotBuilt,
    #[error("the verdict is about another commit than the one to verify")]
    OtherCommit,
    #[error("{question} is still open")]
    QuestionOpen { question: QuestionId },
    #[error(transparent)]
    Results(ResultsError),
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CheckError {
    #[error(transparent)]
    NotHeld(#[from] HoldError),
    #[error("a verification is finished by its verdict and has no checks")]
    ChecksOnVerification,
    #[error("the plume has not submitted this item")]
    NotSubmitted,
    #[error("the results are about another commit than the one submitted last")]
    OtherCommit,
    #[error("the results are not for exactly the checks this item names")]
    ChecksDiffer,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Judgement {
    pub verdict: Verdict,
    pub reasons: Prose,
    pub commit: Option<CommitId>,
    pub results: Option<Results>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reviewed<'a> {
    pub work: &'a Item,
    pub commit: Option<&'a CommitId>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tested {
    pub item: Item,
    pub result: WorkResult,
    pub passed: bool,
    pub known_already: bool,
}

impl Item {
    pub fn submit(
        &self,
        plume: &PlumeName,
        now: UnixMillis,
        summary: Prose,
        final_commit: Option<CommitId>,
    ) -> Result<(Item, WorkResult), SubmitError> {
        self.held_by(plume, now)?;
        if let Some(question) = &self.to_explain {
            return Err(SubmitError::QuestionOpen {
                question: question.id.clone(),
            });
        }
        match &self.task {
            Task::Verify(_) => return Err(SubmitError::MissingVerdict),
            Task::Work if self.brief.repo.is_some() && final_commit.is_none() => {
                return Err(SubmitError::MissingCommit);
            }
            Task::Work => {}
        }
        let result = WorkResult {
            by: Some(plume.clone()),
            summary,
            final_commit,
            checked: None,
            results: None,
        };
        Ok((self.worked_on_by(plume), result))
    }

    pub fn check(
        &self,
        plume: &PlumeName,
        now: UnixMillis,
        submitted: Option<&WorkResult>,
        commit: Option<&CommitId>,
        runs: CheckRuns,
    ) -> Result<Tested, CheckError> {
        if let Task::Verify(_) = self.task {
            return Err(CheckError::ChecksOnVerification);
        }
        let submitted = submitted.filter(|result| {
            self.to_explain.is_none()
                && result
                    .by
                    .as_ref()
                    .is_none_or(|submitter| submitter == plume)
        });
        if let (ItemState::Done(done), Some(result)) = (&self.state, submitted)
            && &done.by == plume
            && result.checked.is_some()
            && result.final_commit.as_ref() == commit
        {
            return Ok(self.known(result, true));
        }
        let claim = self.held_by(plume, now)?;
        let result = submitted.ok_or(CheckError::NotSubmitted)?;
        if result.final_commit.as_ref() != commit {
            return Err(CheckError::OtherCommit);
        }
        if let Some(checked) = &result.checked {
            return Ok(self.known(result, checked.runs.all_passed()));
        }
        if !runs.cover(&self.brief.checks) {
            return Err(CheckError::ChecksDiffer);
        }
        let passed = runs.all_passed();
        let state = if passed {
            closed(plume, now, None, claim.craft.clone())
        } else {
            ItemState::Claimed(Claim {
                failed_tries: claim.failed_tries.saturating_add(1),
                ..claim.clone()
            })
        };
        Ok(Tested {
            item: if passed {
                self.stopped(now).with_state(state)
            } else {
                self.with_state(state)
            },
            result: WorkResult {
                checked: Some(Checked { at: now, runs }),
                ..result.clone()
            },
            passed,
            known_already: false,
        })
    }

    fn known(&self, result: &WorkResult, passed: bool) -> Tested {
        Tested {
            item: self.clone(),
            result: result.clone(),
            passed,
            known_already: true,
        }
    }

    pub fn has_judged(&self, plume: &PlumeName, verdict: Verdict) -> bool {
        match &self.state {
            ItemState::Done(done) => &done.by == plume && done.verdict == Some(verdict),
            ItemState::Open | ItemState::Waiting(_) | ItemState::Claimed(_) => false,
        }
    }

    pub fn judge(
        &self,
        plume: &PlumeName,
        now: UnixMillis,
        judgement: &Judgement,
        reviewed: &Reviewed,
    ) -> Result<(Item, WorkResult), JudgeError> {
        let claim = self.held_by(plume, now)?;
        if matches!(self.task, Task::Work) {
            return Err(JudgeError::VerdictOnWork);
        }
        if let Some(question) = &self.to_explain {
            return Err(JudgeError::QuestionOpen {
                question: question.id.clone(),
            });
        }
        if !matches!(reviewed.work.state, ItemState::Done(_)) {
            return Err(JudgeError::WorkNotBuilt);
        }
        if judgement.commit.is_some() && judgement.commit.as_ref() != reviewed.commit {
            return Err(JudgeError::OtherCommit);
        }
        let (summary, results) = Self::told(judgement, &reviewed.work.brief.judge)?;
        let result = WorkResult {
            by: Some(plume.clone()),
            summary,
            final_commit: reviewed.commit.cloned(),
            checked: None,
            results,
        };
        let state = closed(plume, now, Some(judgement.verdict), claim.craft.clone());
        Ok((self.stopped(now).with_state(state), result))
    }
}

impl Item {
    fn told(
        judgement: &Judgement,
        judged: &[Line],
    ) -> Result<(Prose, Option<Results>), JudgeError> {
        let Some(results) = &judgement.results else {
            if judged.is_empty() {
                return Ok((judgement.reasons.clone(), None));
            }
            return Err(JudgeError::Results(ResultsError::PointsMissing {
                missing: (1..=judged.len()).collect(),
            }));
        };
        results
            .agree(judged.len(), judgement.verdict)
            .map_err(JudgeError::Results)?;
        let points: Vec<(&Line, &PointResult)> = results
            .points()
            .iter()
            .filter_map(|result| Some((judged.get(result.point.checked_sub(1)?)?, result)))
            .collect();
        let summary = Prose::judged_point_by_point(
            &judgement.reasons,
            &points,
            results.other(),
            results.small(),
        );
        Ok((summary, Some(results.clone())))
    }
}

fn closed(
    by: &PlumeName,
    at: UnixMillis,
    verdict: Option<Verdict>,
    craft: Option<Craft>,
) -> ItemState {
    ItemState::Done(Completion {
        by: by.clone(),
        at,
        verdict,
        craft,
    })
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::time::Duration;

    use plumage_kernel::{
        CheckCommand, CommitId, Craft, ItemName, Outcome, PlumeName, Prose, ReleaseReason, Title,
        UnixMillis, Verdict,
    };

    use plumage_kernel::{Finding, Line, PointResult, Results, ResultsError};

    use super::{CheckError, JudgeError, Judgement, Reviewed, SubmitError};
    use crate::{
        Brief, CheckRun, CheckRuns, HoldError, Item, ItemState, Lease, Links, Task, WorkResult,
    };

    const LEASE: Lease = Lease {
        ttl: Duration::from_secs(60),
    };
    fn at(secs: i64) -> UnixMillis {
        UnixMillis::new(secs * 1000)
    }

    fn plume(raw: &str) -> PlumeName {
        PlumeName::parse(raw).unwrap()
    }

    fn commit(digit: &str) -> CommitId {
        CommitId::parse(&digit.repeat(40)).unwrap()
    }

    fn prose(raw: &str) -> Prose {
        Prose::parse(raw).unwrap()
    }

    fn open(task: Task) -> Item {
        Item::new(
            ItemName::parse("x").unwrap(),
            Title::parse("Rotate plume tokens daily").unwrap(),
            task,
            BTreeSet::new(),
            Brief {
                outcome: Some(Outcome::parse("Tokens rotate.").unwrap()),
                repo: Some("plumage".parse().unwrap()),
                checks: ["just check", "just test"]
                    .map(|raw| CheckCommand::parse(raw).unwrap())
                    .into(),
                ..Brief::default()
            },
            Links::default(),
            at(0),
        )
        .unwrap()
    }

    fn held(task: Task, by: &str) -> Item {
        open(task).claim(&plume(by), at(0), LEASE).unwrap()
    }

    fn verification() -> Task {
        Task::Verify(ItemName::parse("work").unwrap())
    }

    fn runs(results: &[(&str, bool)]) -> CheckRuns {
        let runs = results.iter().map(|(command, passed)| CheckRun {
            command: CheckCommand::parse(command).unwrap(),
            passed: *passed,
            output: None,
        });
        CheckRuns::new(runs.collect()).unwrap()
    }

    fn all(passed: bool) -> CheckRuns {
        runs(&[("just check", true), ("just test", passed)])
    }

    fn submitted(digit: &str) -> (Item, WorkResult) {
        held(Task::Work, "tawny")
            .submit(&plume("tawny"), at(1), prose("Done."), Some(commit(digit)))
            .unwrap()
    }

    #[test]
    fn submitting_records_the_work_and_keeps_the_claim() {
        let (item, result) = submitted("a");
        assert_eq!(item.state, held(Task::Work, "tawny").state);
        assert_eq!(item.built_by, [plume("tawny")].into());
        assert_eq!(result.by, Some(plume("tawny")));
        assert_eq!(result.final_commit, Some(commit("a")));
        assert_eq!(result.checked, None);
    }

    #[test]
    fn only_held_work_with_a_commit_is_submitted() {
        let submit = |item: &Item, by, now, commit| {
            item.submit(&plume(by), at(now), prose("Done."), commit)
                .map(|_| ())
        };
        let (work, sent) = (held(Task::Work, "tawny"), Some(commit("a")));
        assert_eq!(
            submit(&work, "snowy", 1, sent.clone()),
            Err(SubmitError::NotHeld(HoldError::ClaimedByOther {
                by: plume("tawny")
            }))
        );
        assert_eq!(
            submit(&work, "tawny", 1, None),
            Err(SubmitError::MissingCommit)
        );
        let mut errand = work;
        errand.brief.repo = None;
        assert_eq!(submit(&errand, "tawny", 1, None), Ok(()));
        assert_eq!(
            submit(&held(verification(), "snowy"), "snowy", 1, sent),
            Err(SubmitError::MissingVerdict)
        );
    }

    #[test]
    fn passing_checks_close_the_work() {
        let (item, result) = submitted("a");
        let tested = item
            .check(
                &plume("tawny"),
                at(2),
                Some(&result),
                Some(&commit("a")),
                all(true),
            )
            .unwrap();
        assert!(tested.passed && !tested.known_already);
        assert!(matches!(
            &tested.item.state,
            ItemState::Done(done) if done.by == plume("tawny") && done.at == at(2) && done.verdict.is_none()
        ));
        let checked = tested.result.checked.unwrap();
        assert_eq!((checked.at, checked.runs), (at(2), all(true)));
    }

    #[test]
    fn work_without_checks_closes_on_an_empty_report() {
        let (mut item, result) = submitted("a");
        item.brief.checks.clear();
        let report = |runs| {
            item.check(
                &plume("tawny"),
                at(2),
                Some(&result),
                Some(&commit("a")),
                runs,
            )
        };
        assert!(report(CheckRuns::default()).unwrap().passed);
        assert_eq!(report(all(true)), Err(CheckError::ChecksDiffer));
    }

    #[test]
    fn failed_checks_count_a_try_and_keep_the_claim_until_the_next_submission() {
        let (mut item, mut result) = submitted("a");
        for try_number in 1..=3 {
            let tested = item
                .check(
                    &plume("tawny"),
                    at(2),
                    Some(&result),
                    Some(&commit("a")),
                    all(false),
                )
                .unwrap();
            assert!(!tested.passed);
            assert_eq!(tested.item.failed_tries(), try_number);
            (item, result) = tested
                .item
                .submit(&plume("tawny"), at(3), prose("Again."), Some(commit("a")))
                .unwrap();
            assert_eq!(item.failed_tries(), try_number);
            assert_eq!(result.checked, None);
        }

        let again = item.claim(&plume("tawny"), at(90), LEASE).unwrap();
        assert_eq!(again.failed_tries(), 3, "a lapse does not forgive");
        let released = item
            .release(&plume("tawny"), at(4), ReleaseReason::GaveUp)
            .unwrap();
        let next = released.claim(&plume("snowy"), at(5), LEASE).unwrap();
        assert_eq!(next.failed_tries(), 0);
    }

    #[test]
    fn the_first_report_on_a_submission_stands() {
        for first in [true, false] {
            let (item, result) = submitted("a");
            let report = |item: &Item, result: &WorkResult, runs| {
                item.check(
                    &plume("tawny"),
                    at(2),
                    Some(result),
                    Some(&commit("a")),
                    runs,
                )
                .unwrap()
            };
            let tested = report(&item, &result, all(first));
            for second in [all(true), all(false), CheckRuns::default()] {
                let again = report(&tested.item, &tested.result, second);
                assert!(again.known_already);
                assert_eq!(again.passed, first);
                assert_eq!(again.item, tested.item);
                assert_eq!(again.result, tested.result);
            }
        }
    }

    #[test]
    fn results_count_only_for_the_holders_latest_submission() {
        let (item, result) = submitted("b");
        let check = |item: &Item, by, now, result: Option<&WorkResult>, on, runs| {
            item.check(&plume(by), at(now), result, Some(&commit(on)), runs)
                .map(|_| ())
        };
        let some = Some(&result);
        assert_eq!(
            check(&item, "tawny", 2, some, "a", all(true)),
            Err(CheckError::OtherCommit)
        );
        assert_eq!(
            check(&item, "tawny", 2, None, "b", all(true)),
            Err(CheckError::NotSubmitted)
        );
        for partial in [
            runs(&[("just check", true)]),
            runs(&[("just check", true), ("make", true)]),
        ] {
            assert_eq!(
                check(&item, "tawny", 2, some, "b", partial),
                Err(CheckError::ChecksDiffer)
            );
        }
        assert_eq!(
            check(&item, "tawny", 60, some, "b", all(true)),
            Err(CheckError::NotHeld(HoldError::LeaseExpired))
        );

        let taken = item.claim(&plume("snowy"), at(60), LEASE).unwrap();
        assert_eq!(
            check(&taken, "tawny", 61, some, "b", all(true)),
            Err(CheckError::NotHeld(HoldError::ClaimedByOther {
                by: plume("snowy")
            }))
        );
        assert_eq!(
            check(&taken, "snowy", 61, some, "b", all(true)),
            Err(CheckError::NotSubmitted)
        );
        let from_before = WorkResult {
            by: None,
            ..result.clone()
        };
        assert_eq!(
            check(&item, "tawny", 2, Some(&from_before), "b", all(true)),
            Ok(())
        );
        assert_eq!(
            check(
                &held(verification(), "snowy"),
                "snowy",
                2,
                some,
                "b",
                all(true)
            ),
            Err(CheckError::ChecksOnVerification)
        );
    }

    #[test]
    fn a_verdict_records_what_the_judge_worked_with() {
        let craft = Craft::parse("claude", Some("opus"), Some("high")).unwrap();
        let work = done();
        let reviewed = Reviewed {
            work: &work,
            commit: Some(&commit("a")),
        };
        let judgement = Judgement {
            verdict: Verdict::Pass,
            reasons: prose("Seen it."),
            commit: None,
            results: None,
        };
        let (item, _) = held(verification(), "snowy")
            .crafted_with(Some(&craft))
            .judge(&plume("snowy"), at(2), &judgement, &reviewed)
            .unwrap();
        assert!(matches!(
            &item.state,
            ItemState::Done(done) if done.craft.as_ref() == Some(&craft)
        ));
    }

    #[test]
    fn passing_checks_record_what_the_builder_worked_with() {
        let craft = Craft::parse("codex", None, None).unwrap();
        let (item, result) = submitted("a");
        let item = item.crafted_with(Some(&craft));
        let tested = item
            .check(
                &plume("tawny"),
                at(2),
                Some(&result),
                Some(&commit("a")),
                all(true),
            )
            .unwrap();
        assert!(matches!(
            &tested.item.state,
            ItemState::Done(done) if done.craft.as_ref() == Some(&craft)
        ));
    }

    #[test]
    fn a_verdict_closes_a_verification_at_once() {
        for verdict in [Verdict::Pass, Verdict::Fail] {
            let work = done();
            let reviewed = Reviewed {
                work: &work,
                commit: Some(&commit("a")),
            };
            let judgement = Judgement {
                verdict,
                reasons: prose("Seen it."),
                commit: None,
                results: None,
            };
            let (item, result) = held(verification(), "snowy")
                .judge(&plume("snowy"), at(2), &judgement, &reviewed)
                .unwrap();
            assert!(matches!(
                &item.state,
                ItemState::Done(done) if done.verdict == Some(verdict) && done.by == plume("snowy")
            ));
            assert_eq!(result.summary, prose("Seen it."));
            assert_eq!(result.final_commit, Some(commit("a")));
            assert!(item.has_judged(&plume("snowy"), verdict));
            assert!(!item.has_judged(&plume("barn"), verdict));
            let other = match verdict {
                Verdict::Pass => Verdict::Fail,
                Verdict::Fail => Verdict::Pass,
            };
            assert!(!item.has_judged(&plume("snowy"), other));
        }
    }

    fn done() -> Item {
        let (item, result) = submitted("a");
        let tested = item.check(
            &plume("tawny"),
            at(1),
            Some(&result),
            Some(&commit("a")),
            all(true),
        );
        tested.unwrap().item
    }

    #[test]
    fn a_verdict_is_refused_unless_it_is_about_built_work() {
        let (built, unbuilt, seen) = (done(), submitted("a").0, commit("a"));
        let judge = |item: &Item, by, work, on| {
            let reviewed = Reviewed {
                work,
                commit: Some(&seen),
            };
            let judgement = Judgement {
                verdict: Verdict::Pass,
                reasons: prose("Seen it."),
                commit: Some(commit(on)),
                results: None,
            };
            item.judge(&plume(by), at(2), &judgement, &reviewed)
                .map(|_| ())
        };
        let verifying = held(verification(), "snowy");
        assert_eq!(judge(&verifying, "snowy", &built, "a"), Ok(()));
        assert_eq!(
            judge(&verifying, "owl", &built, "a"),
            Err(JudgeError::NotHeld(HoldError::ClaimedByOther {
                by: plume("snowy")
            }))
        );
        assert_eq!(
            judge(&verifying, "snowy", &unbuilt, "a"),
            Err(JudgeError::WorkNotBuilt)
        );
        assert_eq!(
            judge(&verifying, "snowy", &built, "b"),
            Err(JudgeError::OtherCommit)
        );
        assert_eq!(
            judge(&held(Task::Work, "snowy"), "snowy", &built, "a"),
            Err(JudgeError::VerdictOnWork)
        );
    }

    fn judged_work() -> Item {
        let built = done();
        Item {
            brief: crate::Brief {
                judge: vec![
                    Line::parse("It parses").unwrap(),
                    Line::parse("It prints").unwrap(),
                ],
                ..built.brief.clone()
            },
            ..built
        }
    }

    fn point(point: usize, passed: bool) -> PointResult {
        PointResult {
            point,
            finding: if passed {
                Finding::Passed
            } else {
                Finding::Failed {
                    wrong: prose("Nothing is printed."),
                    to_do: prose("Print the table."),
                }
            },
        }
    }

    fn judge_by_points(
        verdict: Verdict,
        points: Option<Vec<PointResult>>,
        other: Option<Prose>,
    ) -> Result<(Item, WorkResult), JudgeError> {
        let work = judged_work();
        let reviewed = Reviewed {
            work: &work,
            commit: Some(&commit("a")),
        };
        let judgement = Judgement {
            verdict,
            reasons: prose("Seen it."),
            commit: None,
            results: points.map(|points| Results::new(points, other).unwrap()),
        };
        held(verification(), "snowy").judge(&plume("snowy"), at(2), &judgement, &reviewed)
    }

    #[test]
    fn a_verdict_is_kept_with_its_results_and_names_the_points_that_failed() {
        let (item, result) = judge_by_points(
            Verdict::Fail,
            Some(vec![point(1, true), point(2, false)]),
            None,
        )
        .unwrap();
        assert!(item.has_judged(&plume("snowy"), Verdict::Fail));
        assert_eq!(result.results.as_ref().map(Results::failed), Some(vec![2]));
        let told = result.summary.as_str();
        assert!(told.contains("1. It parses: passed"));
        assert!(told.contains("2. It prints: FAILED"));
        assert!(told.contains("Wrong: Nothing is printed."));
    }

    #[test]
    fn a_verdict_leaving_a_point_out_is_refused_and_says_which() {
        assert_eq!(
            judge_by_points(Verdict::Pass, Some(vec![point(2, true)]), None).map(|_| ()),
            Err(JudgeError::Results(ResultsError::PointsMissing {
                missing: vec![1]
            }))
        );
        assert_eq!(
            judge_by_points(Verdict::Pass, None, None).map(|_| ()),
            Err(JudgeError::Results(ResultsError::PointsMissing {
                missing: vec![1, 2]
            }))
        );
    }

    #[test]
    fn a_verdict_against_its_results_is_refused() {
        let against = Err(JudgeError::Results(ResultsError::VerdictAgainst {
            expected: Verdict::Fail,
            given: Verdict::Pass,
        }));
        assert_eq!(
            judge_by_points(
                Verdict::Pass,
                Some(vec![point(1, true), point(2, false)]),
                None
            )
            .map(|_| ()),
            against
        );
        assert_eq!(
            judge_by_points(
                Verdict::Pass,
                Some(vec![point(1, true), point(2, true)]),
                Some(prose("The docs are stale."))
            )
            .map(|_| ()),
            against
        );
        assert!(
            judge_by_points(
                Verdict::Pass,
                Some(vec![point(1, true), point(2, true)]),
                None
            )
            .is_ok()
        );
    }

    #[test]
    fn a_result_for_a_point_that_does_not_exist_is_refused() {
        assert_eq!(
            judge_by_points(
                Verdict::Pass,
                Some(vec![point(1, true), point(2, true), point(3, true)]),
                None
            )
            .map(|_| ()),
            Err(JudgeError::Results(ResultsError::PointUnknown { point: 3 }))
        );
    }
}
