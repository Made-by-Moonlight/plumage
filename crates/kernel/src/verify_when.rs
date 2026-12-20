use crate::Line;

/// Whether the work of an item is verified before it is merged, or only once it is merged.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum VerifyWhen {
    /// The pull request is merged once a verifier passed it.
    #[default]
    BeforeMerge,
    /// Some work can only be judged on the default branch, such as packaging, an install trial or
    /// a deploy. The pull request is merged first and verification opens on what was merged.
    AfterMerge { reason: Line },
}

impl VerifyWhen {
    pub fn reason(&self) -> Option<&Line> {
        match self {
            Self::BeforeMerge => None,
            Self::AfterMerge { reason } => Some(reason),
        }
    }

    pub fn after_merge(&self) -> bool {
        matches!(self, Self::AfterMerge { .. })
    }
}

#[cfg(test)]
mod tests {
    use super::VerifyWhen;
    use crate::Line;

    #[test]
    fn work_is_verified_before_the_merge_unless_it_says_otherwise() {
        assert_eq!(VerifyWhen::default(), VerifyWhen::BeforeMerge);
        assert!(!VerifyWhen::BeforeMerge.after_merge());
        assert_eq!(VerifyWhen::BeforeMerge.reason(), None);
    }

    #[test]
    fn work_verified_after_the_merge_keeps_its_reason() {
        let reason = Line::parse("the install trial runs on main").unwrap();
        let when = VerifyWhen::AfterMerge {
            reason: reason.clone(),
        };
        assert!(when.after_merge());
        assert_eq!(when.reason(), Some(&reason));
    }
}
