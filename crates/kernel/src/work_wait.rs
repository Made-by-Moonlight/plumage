use std::collections::BTreeSet;
use std::fmt;

use crate::{ProjectId, WorkId};

/// A feature of a project. A work id is only unique within its project.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct WorkRef {
    pub project: ProjectId,
    pub work: WorkId,
}

impl WorkRef {
    pub fn new(project: &ProjectId, work: &WorkId) -> Self {
        Self {
            project: project.clone(),
            work: work.clone(),
        }
    }
}

impl fmt::Display for WorkRef {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}/{}", self.project, self.work)
    }
}

/// A feature with the name a person knows it by.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NamedWork {
    pub work: WorkRef,
    pub label: String,
}

impl fmt::Display for NamedWork {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{} ({})", self.label, self.work.project)
    }
}

/// One feature cannot start before another has merged. The two may be of different projects.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct WorkWait {
    pub work: WorkRef,
    pub needs: WorkRef,
}

/// Why a link between features cannot be kept.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum WorkWaitError {
    #[error("{0} cannot wait on itself")]
    OnItself(WorkRef),
    /// `chain` starts with the feature that would wait and ends with the same feature again.
    #[error("these links make {} wait on itself: {}", chain.first().map_or_else(String::new, ToString::to_string), joined(chain))]
    Loop { chain: Vec<WorkRef> },
}

fn joined(chain: &[WorkRef]) -> String {
    chain
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(" -> ")
}

impl WorkWait {
    /// Whether the link may be kept beside the links already kept: it must not make a feature wait
    /// on itself, straight or through others.
    pub fn allowed_beside(&self, kept: &[WorkWait]) -> Result<(), WorkWaitError> {
        if self.work == self.needs {
            return Err(WorkWaitError::OnItself(self.work.clone()));
        }
        let mut seen: BTreeSet<&WorkRef> = BTreeSet::new();
        let mut path = vec![self.work.clone(), self.needs.clone()];
        if Self::reaches(&self.needs, &self.work, kept, &mut seen, &mut path) {
            return Err(WorkWaitError::Loop { chain: path });
        }
        Ok(())
    }

    /// The links that remain when the feature `from` is joined into `into`, both of `project`:
    /// links of `from` become links of `into`, repeats and links of a feature to itself are
    /// dropped. Refused when what remains makes a feature wait on itself, through others.
    pub fn joined(
        kept: &[WorkWait],
        project: &ProjectId,
        from: &WorkId,
        into: &WorkId,
    ) -> Result<Vec<WorkWait>, WorkWaitError> {
        let moved = |feature: &WorkRef| {
            if &feature.project == project && &feature.work == from {
                WorkRef::new(project, into)
            } else {
                feature.clone()
            }
        };
        let mut joined: Vec<WorkWait> = Vec::new();
        for link in kept {
            let link = WorkWait {
                work: moved(&link.work),
                needs: moved(&link.needs),
            };
            if link.work != link.needs && !joined.contains(&link) {
                joined.push(link);
            }
        }
        joined.sort();
        for link in &joined {
            let others: Vec<WorkWait> = joined
                .iter()
                .filter(|other| *other != link)
                .cloned()
                .collect();
            link.allowed_beside(&others)?;
        }
        Ok(joined)
    }

    fn reaches<'a>(
        from: &'a WorkRef,
        target: &WorkRef,
        kept: &'a [WorkWait],
        seen: &mut BTreeSet<&'a WorkRef>,
        path: &mut Vec<WorkRef>,
    ) -> bool {
        if !seen.insert(from) {
            return false;
        }
        let mut next: Vec<&WorkRef> = kept
            .iter()
            .filter(|link| &link.work == from)
            .map(|link| &link.needs)
            .collect();
        next.sort();
        for needed in next {
            path.push(needed.clone());
            if needed == target || Self::reaches(needed, target, kept, seen, path) {
                return true;
            }
            path.pop();
        }
        false
    }
}

/// What a feature waits on and what waits on it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WorkWaits {
    pub needs: Vec<NamedWork>,
    pub needed_by: Vec<NamedWork>,
}

#[cfg(test)]
mod tests {
    use super::{WorkRef, WorkWait, WorkWaitError};
    use crate::{ProjectId, WorkId};

    fn feature(project: &str, work: &str) -> WorkRef {
        WorkRef::new(
            &ProjectId::parse(project).unwrap(),
            &WorkId::parse(work).unwrap(),
        )
    }

    fn wait(work: WorkRef, needs: WorkRef) -> WorkWait {
        WorkWait { work, needs }
    }

    #[test]
    fn a_feature_cannot_wait_on_itself() {
        let own = feature("shop", "cart");
        assert_eq!(
            wait(own.clone(), own.clone()).allowed_beside(&[]),
            Err(WorkWaitError::OnItself(own))
        );
    }

    #[test]
    fn a_loop_across_projects_names_every_feature_in_it() {
        let cart = feature("shop", "cart");
        let login = feature("accounts", "login");
        let pay = feature("shop", "pay");
        let kept = [
            wait(login.clone(), pay.clone()),
            wait(pay.clone(), cart.clone()),
        ];
        let refused = wait(cart.clone(), login.clone()).allowed_beside(&kept);
        assert_eq!(
            refused,
            Err(WorkWaitError::Loop {
                chain: vec![cart.clone(), login, pay, cart]
            })
        );
        let message = refused.unwrap_err().to_string();
        assert_eq!(
            message,
            "these links make shop/cart wait on itself: shop/cart -> accounts/login -> shop/pay -> shop/cart"
        );
    }

    #[test]
    fn links_that_only_share_a_feature_are_allowed() {
        let cart = feature("shop", "cart");
        let login = feature("accounts", "login");
        let pay = feature("shop", "pay");
        let kept = [wait(cart.clone(), login.clone())];
        assert_eq!(
            wait(pay.clone(), login.clone()).allowed_beside(&kept),
            Ok(())
        );
        assert_eq!(wait(pay, cart).allowed_beside(&kept), Ok(()));
    }

    #[test]
    fn joining_features_through_another_makes_a_loop_naming_them() {
        let cart = feature("shop", "cart");
        let login = feature("accounts", "login");
        let pay = feature("shop", "pay");
        let kept = [
            wait(pay.clone(), login.clone()),
            wait(login.clone(), cart.clone()),
        ];
        let refused = WorkWait::joined(&kept, &cart.project, &cart.work, &pay.work);
        assert_eq!(
            refused,
            Err(WorkWaitError::Loop {
                chain: vec![login.clone(), pay.clone(), login]
            })
        );
    }

    #[test]
    fn joining_features_keeps_each_link_once_and_drops_the_one_between_them() {
        let cart = feature("shop", "cart");
        let login = feature("accounts", "login");
        let pay = feature("shop", "pay");
        let kept = [
            wait(cart.clone(), pay.clone()),
            wait(cart.clone(), login.clone()),
            wait(pay.clone(), login.clone()),
        ];
        assert_eq!(
            WorkWait::joined(&kept, &cart.project, &cart.work, &pay.work),
            Ok(vec![wait(pay, login)])
        );
    }
}
