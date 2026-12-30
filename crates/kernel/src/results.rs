use crate::{ItemName, Line, Prose, Verdict};

/// What a checker found about one point.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Finding {
    /// The point holds.
    Passed,
    /// The point does not hold.
    Failed {
        /// What is wrong.
        wrong: Prose,
        /// What the next builder is to do about it.
        to_do: Prose,
    },
}

/// A difference from the design that nothing depends on: nothing is missing, unreadable,
/// misleading, out of reach by keyboard or cut off. It does not fail work.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SmallDifference {
    /// The screen it is on.
    pub screen: Line,
    /// What differs, and what it should be.
    pub what: Prose,
}

/// The finding about one point, by its number: the first point is 1.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PointResult {
    pub point: usize,
    pub finding: Finding,
}

/// What one verification said about a point that failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Said<'a> {
    pub by: &'a ItemName,
    pub wrong: &'a Prose,
    pub to_do: &'a Prose,
}

/// A point that fails in the verdict just given, with what each verification that failed it
/// said, oldest first and the verdict just given last.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StillFailing<'a> {
    pub point: usize,
    pub named: Option<&'a Line>,
    pub said: Vec<Said<'a>>,
}

/// Why results cannot be kept, or do not fit the points and the verdict.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ResultsError {
    #[error("point {point} has more than one result")]
    PointTwice { point: usize },
    #[error("no result for {}", listed(missing))]
    PointsMissing { missing: Vec<usize> },
    #[error("there is no point {point} to give a result for")]
    PointUnknown { point: usize },
    #[error("the results make the verdict {expected}, not {given}")]
    VerdictAgainst { expected: Verdict, given: Verdict },
}

fn listed(points: &[usize]) -> String {
    let numbers: Vec<String> = points.iter().map(usize::to_string).collect();
    match numbers.as_slice() {
        [one] => format!("point {one}"),
        _ => format!("points {}", numbers.join(", ")),
    }
}

/// What a checker found, point by point, and a fault that belongs to no point.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Results {
    points: Vec<PointResult>,
    other: Option<Prose>,
    small: Vec<SmallDifference>,
}

impl Results {
    /// The results in the order of their points.
    pub fn new(mut points: Vec<PointResult>, other: Option<Prose>) -> Result<Self, ResultsError> {
        points.sort_by_key(|result| result.point);
        let twice = points.windows(2).find_map(|pair| match pair {
            [first, second] if first.point == second.point => Some(first.point),
            _ => None,
        });
        if let Some(point) = twice {
            return Err(ResultsError::PointTwice { point });
        }
        Ok(Self {
            points,
            other,
            small: Vec::new(),
        })
    }

    /// The same results with small visual differences, which do not change the verdict.
    #[must_use]
    pub fn with_small(self, small: Vec<SmallDifference>) -> Self {
        Self { small, ..self }
    }

    /// The small visual differences found, which a pass keeps and a fail passes on.
    pub fn small(&self) -> &[SmallDifference] {
        &self.small
    }

    pub fn points(&self) -> &[PointResult] {
        &self.points
    }

    /// A fault that belongs to no point.
    pub fn other(&self) -> Option<&Prose> {
        self.other.as_ref()
    }

    /// A pass only if every point passed and no other fault is given.
    pub fn verdict(&self) -> Verdict {
        let failed = self
            .points
            .iter()
            .any(|result| matches!(result.finding, Finding::Failed { .. }));
        if failed || self.other.is_some() {
            Verdict::Fail
        } else {
            Verdict::Pass
        }
    }

    /// Whether the points of `judged` points all have a result, no result is for a point that is
    /// not there, and the verdict is the one the results make.
    pub fn agree(&self, judged: usize, verdict: Verdict) -> Result<(), ResultsError> {
        if let Some(unknown) = self
            .points
            .iter()
            .find(|result| result.point == 0 || result.point > judged)
        {
            return Err(ResultsError::PointUnknown {
                point: unknown.point,
            });
        }
        let missing: Vec<usize> = (1..=judged)
            .filter(|number| self.points.iter().all(|result| result.point != *number))
            .collect();
        if !missing.is_empty() {
            return Err(ResultsError::PointsMissing { missing });
        }
        let expected = self.verdict();
        if expected != verdict {
            return Err(ResultsError::VerdictAgainst {
                expected,
                given: verdict,
            });
        }
        Ok(())
    }

    /// The numbers of the points that failed.
    pub fn failed(&self) -> Vec<usize> {
        self.points
            .iter()
            .filter(|result| matches!(result.finding, Finding::Failed { .. }))
            .map(|result| result.point)
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::{Finding, PointResult, Results, ResultsError, SmallDifference};
    use crate::{Line, Prose, Verdict};

    fn failed(point: usize) -> PointResult {
        PointResult {
            point,
            finding: Finding::Failed {
                wrong: Prose::parse("wrong").unwrap(),
                to_do: Prose::parse("fix").unwrap(),
            },
        }
    }

    fn passed(point: usize) -> PointResult {
        PointResult {
            point,
            finding: Finding::Passed,
        }
    }

    fn results(points: Vec<PointResult>) -> Results {
        Results::new(points, None).unwrap()
    }

    #[test]
    fn a_point_given_twice_is_refused() {
        assert_eq!(
            Results::new(vec![passed(1), failed(1)], None),
            Err(ResultsError::PointTwice { point: 1 })
        );
    }

    #[test]
    fn the_verdict_passes_only_when_every_point_passed_and_no_other_fault_is_given() {
        assert_eq!(results(vec![passed(1), passed(2)]).verdict(), Verdict::Pass);
        assert_eq!(results(vec![passed(1), failed(2)]).verdict(), Verdict::Fail);
        let other = Some(Prose::parse("the docs are stale").unwrap());
        assert_eq!(
            Results::new(vec![passed(1)], other).unwrap().verdict(),
            Verdict::Fail
        );
    }

    #[test]
    fn small_differences_do_not_change_the_verdict() {
        let small = vec![SmallDifference {
            screen: Line::parse("Under way").unwrap(),
            what: Prose::parse("The gap is 8, not 12").unwrap(),
        }];
        let passing = results(vec![passed(1)]).with_small(small.clone());
        assert_eq!(passing.verdict(), Verdict::Pass);
        assert_eq!(passing.small(), small.as_slice());
        assert_eq!(
            results(vec![failed(1)]).with_small(small).verdict(),
            Verdict::Fail
        );
    }

    #[test]
    fn a_point_left_out_is_named() {
        let refusal = results(vec![passed(2)])
            .agree(3, Verdict::Pass)
            .unwrap_err();
        assert_eq!(refusal.to_string(), "no result for points 1, 3");
        assert_eq!(
            results(vec![passed(2)]).agree(3, Verdict::Pass),
            Err(ResultsError::PointsMissing {
                missing: vec![1, 3]
            })
        );
    }

    #[test]
    fn a_result_for_a_point_that_is_not_there_is_refused() {
        for point in [0, 3] {
            assert_eq!(
                results(vec![passed(1), passed(2), passed(point)]).agree(2, Verdict::Pass),
                Err(ResultsError::PointUnknown { point })
            );
        }
    }

    #[test]
    fn a_verdict_against_the_results_is_refused() {
        assert_eq!(
            results(vec![passed(1), failed(2)]).agree(2, Verdict::Pass),
            Err(ResultsError::VerdictAgainst {
                expected: Verdict::Fail,
                given: Verdict::Pass
            })
        );
        assert_eq!(
            results(vec![passed(1)]).agree(1, Verdict::Fail),
            Err(ResultsError::VerdictAgainst {
                expected: Verdict::Pass,
                given: Verdict::Fail
            })
        );
        assert_eq!(results(vec![failed(1)]).agree(1, Verdict::Fail), Ok(()));
    }
}
