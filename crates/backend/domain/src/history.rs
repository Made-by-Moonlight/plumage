use plumage_kernel::{
    BranchName, CheckCommand, CheckOutput, CommitId, Line, Phase, PlumeName, Prose, Results,
    UnixMillis,
};

const MOST_OUTPUT: usize = 100_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProgressNote {
    pub done: Prose,
    pub learned: Option<Prose>,
    pub left: Option<Prose>,
    pub branch: Option<BranchName>,
    pub commit: Option<CommitId>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProgressEntry {
    pub by: PlumeName,
    pub at: UnixMillis,
    pub note: ProgressNote,
}

impl ProgressNote {
    pub fn names_work(&self) -> bool {
        self.branch.is_some() || self.commit.is_some()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatusReport {
    pub by: PlumeName,
    pub at: UnixMillis,
    pub phase: Phase,
    pub line: Line,
    pub issue: Option<Line>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckRun {
    pub command: CheckCommand,
    pub passed: bool,
    pub output: Option<CheckOutput>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CheckRunsError {
    #[error("the checks together printed more than {max} characters")]
    TooMuchOutput { max: usize },
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CheckRuns(Vec<CheckRun>);

impl CheckRuns {
    pub fn new(runs: Vec<CheckRun>) -> Result<Self, CheckRunsError> {
        let printed: usize = runs
            .iter()
            .filter_map(|run| run.output.as_ref())
            .map(|output| output.as_str().chars().count())
            .sum();
        if printed > MOST_OUTPUT {
            Err(CheckRunsError::TooMuchOutput { max: MOST_OUTPUT })
        } else {
            Ok(Self(runs))
        }
    }

    pub fn as_slice(&self) -> &[CheckRun] {
        &self.0
    }

    pub fn all_passed(&self) -> bool {
        self.0.iter().all(|run| run.passed)
    }

    pub fn cover(&self, checks: &[CheckCommand]) -> bool {
        let mut named: Vec<&CheckCommand> = checks.iter().collect();
        let mut ran: Vec<&CheckCommand> = self.0.iter().map(|run| &run.command).collect();
        named.sort();
        ran.sort();
        named == ran
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Checked {
    pub at: UnixMillis,
    pub runs: CheckRuns,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkResult {
    pub by: Option<PlumeName>,
    pub summary: Prose,
    pub final_commit: Option<CommitId>,
    pub checked: Option<Checked>,
    pub results: Option<Results>,
}

#[cfg(test)]
mod tests {
    use plumage_kernel::{CheckCommand, CheckOutput};

    use super::{CheckRun, CheckRuns, CheckRunsError, MOST_OUTPUT};

    fn run(command: &str, passed: bool, printed: usize) -> CheckRun {
        CheckRun {
            command: CheckCommand::parse(command).unwrap(),
            passed,
            output: CheckOutput::parse(&"é".repeat(printed)).ok(),
        }
    }

    #[test]
    fn the_output_of_all_checks_together_is_limited() {
        let half = MOST_OUTPUT / 2;
        assert!(CheckRuns::new(vec![run("a", true, half), run("b", true, half)]).is_ok());
        assert_eq!(
            CheckRuns::new(vec![run("a", true, half), run("b", true, half + 1)]),
            Err(CheckRunsError::TooMuchOutput { max: MOST_OUTPUT })
        );
    }

    #[test]
    fn one_failure_is_a_failure_and_no_checks_is_a_pass() {
        let runs = |runs| CheckRuns::new(runs).unwrap();
        assert!(runs(vec![]).all_passed());
        assert!(runs(vec![run("a", true, 0)]).all_passed());
        assert!(!runs(vec![run("a", true, 0), run("b", false, 0)]).all_passed());
    }

    #[test]
    fn runs_cover_the_checks_when_each_ran_once_in_any_order() {
        let checks = ["a", "b", "b"].map(|raw| CheckCommand::parse(raw).unwrap());
        for (ran, covered) in [
            (vec!["b", "a", "b"], true),
            (vec!["a", "b"], false),
            (vec!["a", "b", "b", "c"], false),
            (vec!["a", "a", "b"], false),
        ] {
            let runs = ran.iter().map(|command| run(command, true, 0)).collect();
            assert_eq!(
                CheckRuns::new(runs).unwrap().cover(&checks),
                covered,
                "{ran:?}"
            );
        }
    }
}
