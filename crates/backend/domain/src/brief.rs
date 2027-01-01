use std::collections::{BTreeMap, BTreeSet};

use plumage_kernel::{
    CheckCommand, CommitId, DecisionId, DesignWait, IssueRef, ItemName, Line, Outcome, ProjectId,
    Prose, RepoName, VerifyWhen,
};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Brief {
    pub outcome: Option<Outcome>,
    pub why: Option<Prose>,
    pub repo: Option<RepoName>,
    pub base_commit: Option<CommitId>,
    pub paths: Vec<Line>,
    pub out_of_scope: Vec<Line>,
    pub checks: Vec<CheckCommand>,
    pub judge: Vec<Line>,
    pub reads: BTreeSet<RepoName>,
    pub verify: VerifyWhen,
    pub hold_for_approval: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Links {
    pub project: Option<ProjectId>,
    pub parent: Option<ItemName>,
    pub needs: BTreeSet<ItemName>,
    pub reworks: Option<ItemName>,
    pub decision: Option<Line>,
    pub decided_in: Option<DecisionId>,
    pub issues: BTreeSet<IssueRef>,
    pub design: Option<DesignWait>,
}

impl Links {
    pub fn items(&self) -> impl Iterator<Item = &ItemName> {
        self.parent.iter().chain(&self.needs).chain(&self.reworks)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DefaultChecks(BTreeMap<RepoName, Vec<CheckCommand>>);

impl DefaultChecks {
    pub fn add(&mut self, repo: RepoName, check: CheckCommand) {
        self.0.entry(repo).or_default().push(check);
    }

    #[must_use]
    pub fn fill(&self, brief: Brief) -> Brief {
        let defaults = brief.repo.as_ref().and_then(|repo| self.0.get(repo));
        match defaults {
            Some(checks) if brief.checks.is_empty() => Brief {
                checks: checks.clone(),
                ..brief
            },
            Some(_) | None => brief,
        }
    }

    #[must_use]
    pub fn fill_besides(&self, brief: Brief) -> Brief {
        let own = brief.checks.clone();
        let mut filled = self.fill(Brief {
            checks: Vec::new(),
            ..brief
        });
        for check in own {
            if !filled.checks.contains(&check) {
                filled.checks.push(check);
            }
        }
        filled
    }
}

#[cfg(test)]
mod tests {
    use plumage_kernel::{CheckCommand, RepoName};

    use super::{Brief, DefaultChecks};

    fn check(raw: &str) -> CheckCommand {
        CheckCommand::parse(raw).unwrap()
    }

    fn brief(repo: Option<&str>, checks: &[&str]) -> Brief {
        Brief {
            repo: repo.map(|raw| RepoName::parse(raw).unwrap()),
            checks: checks.iter().map(|raw| check(raw)).collect(),
            ..Brief::default()
        }
    }

    #[test]
    fn a_repos_checks_apply_only_when_the_brief_names_none() {
        let mut defaults = DefaultChecks::default();
        let repo = RepoName::parse("plumage").unwrap();
        defaults.add(repo.clone(), check("just check"));
        defaults.add(repo, check("just test"));

        assert_eq!(
            defaults.fill(brief(Some("plumage"), &[])).checks,
            [check("just check"), check("just test")]
        );
        assert_eq!(
            defaults.fill(brief(Some("plumage"), &["make"])).checks,
            [check("make")]
        );
        assert_eq!(
            defaults.fill(brief(Some("ninox"), &[])),
            brief(Some("ninox"), &[])
        );
        assert_eq!(defaults.fill(brief(None, &[])), brief(None, &[]));
    }

    #[test]
    fn a_repos_checks_run_besides_the_ones_a_brief_names() {
        let mut defaults = DefaultChecks::default();
        let repo = RepoName::parse("plumage").unwrap();
        defaults.add(repo.clone(), check("just check"));
        defaults.add(repo, check("just test"));

        assert_eq!(
            defaults
                .fill_besides(brief(Some("plumage"), &["make", "just test"]))
                .checks,
            [check("just check"), check("just test"), check("make")]
        );
        assert_eq!(
            defaults
                .fill_besides(brief(Some("ninox"), &["make"]))
                .checks,
            [check("make")]
        );
    }
}
