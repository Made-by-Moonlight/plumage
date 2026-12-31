use std::ffi::OsString;
use std::path::Path;
use std::sync::Arc;

use plumage_client_acp::Confinement;
use plumage_client_app::{Limit, Sandbox, SandboxError, SandboxPolicy, Wrapped, full_reason};

const ADVICE: &str = "agents and checks cannot be confined on this machine, so none of them run; \
                      on Linux install bubblewrap and allow unprivileged user namespaces";

#[derive(Debug)]
pub struct Refusing {
    reason: String,
}

impl Refusing {
    pub fn because(error: &SandboxError) -> Self {
        Self {
            reason: format!("{ADVICE}: {}", full_reason(error)),
        }
    }

    pub fn reason(&self) -> &str {
        &self.reason
    }

    fn refusal(&self) -> SandboxError {
        SandboxError::LimitNotApplied {
            limit: Limit::Workspace,
            reason: self.reason.clone(),
        }
    }
}

impl Sandbox for Refusing {
    fn wrap(
        &self,
        _policy: &SandboxPolicy,
        _program: &Path,
        _arguments: &[OsString],
    ) -> Result<Wrapped, SandboxError> {
        Err(self.refusal())
    }

    fn confine(&self, _policy: &SandboxPolicy) -> Result<(), SandboxError> {
        Err(self.refusal())
    }

    fn puts_copies_in_place(&self) -> bool {
        false
    }
}

pub fn confined_or_refusing(
    found: Result<Arc<dyn Sandbox>, SandboxError>,
    home: &Path,
    shape: impl Fn(Arc<dyn Sandbox>) -> Confinement,
) -> (Confinement, Option<String>) {
    let checked = found.and_then(|sandbox| {
        let confinement = shape(sandbox);
        confinement.check(home).map(|()| confinement)
    });
    match checked {
        Ok(confinement) => (confinement, None),
        Err(error) => {
            let refusing = Refusing::because(&error);
            let reason = refusing.reason().to_owned();
            (shape(Arc::new(refusing)), Some(reason))
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::sync::Arc;

    use plumage_client_acp::Confinement;
    use plumage_client_app::{Limit, Sandbox, SandboxError};

    use super::{ADVICE, confined_or_refusing};

    #[derive(Debug)]
    struct Probed {
        works: bool,
    }

    impl Sandbox for Probed {
        fn wrap(
            &self,
            _policy: &plumage_client_app::SandboxPolicy,
            program: &Path,
            arguments: &[std::ffi::OsString],
        ) -> Result<plumage_client_app::Wrapped, SandboxError> {
            Ok(plumage_client_app::Wrapped {
                program: program.to_path_buf(),
                arguments: arguments.to_vec(),
            })
        }

        fn confine(&self, _policy: &plumage_client_app::SandboxPolicy) -> Result<(), SandboxError> {
            if self.works {
                return Ok(());
            }
            Err(SandboxError::LimitNotApplied {
                limit: Limit::Workspace,
                reason: "bwrap: setting up uid map: Permission denied".to_owned(),
            })
        }

        fn puts_copies_in_place(&self) -> bool {
            true
        }
    }

    fn shape(sandbox: Arc<dyn Sandbox>) -> Confinement {
        Confinement::new(sandbox, "/nonexistent")
    }

    #[test]
    fn a_roost_without_a_sandbox_starts_but_refuses_every_agent_and_check_and_says_why() {
        let home = tempfile::tempdir().unwrap();
        let (confinement, said) =
            confined_or_refusing(Err(SandboxError::Unsupported), home.path(), shape);
        let said = said.unwrap();
        assert!(said.starts_with(ADVICE), "{said}");
        assert!(said.contains("no way to apply the limits"), "{said}");
        let refused = confinement.check(home.path());
        assert!(
            matches!(
                &refused,
                Err(SandboxError::LimitNotApplied {
                    limit: Limit::Workspace,
                    reason,
                }) if *reason == said
            ),
            "{refused:?}"
        );
    }

    #[test]
    fn a_roost_whose_sandbox_works_confines_with_it() {
        let home = tempfile::tempdir().unwrap();
        let works = Ok(Arc::new(Probed { works: true }) as Arc<dyn Sandbox>);
        let (confinement, said) = confined_or_refusing(works, home.path(), shape);
        assert_eq!(said, None);
        assert!(confinement.check(home.path()).is_ok());
    }

    #[test]
    fn a_sandbox_that_cannot_start_here_is_replaced_by_one_that_refuses() {
        let home = tempfile::tempdir().unwrap();
        let fails = Ok(Arc::new(Probed { works: false }) as Arc<dyn Sandbox>);
        let (confinement, said) = confined_or_refusing(fails, home.path(), shape);
        let said = said.unwrap();
        assert!(
            said.ends_with("setting up uid map: Permission denied"),
            "{said}"
        );
        let refused = confinement.check(home.path());
        assert!(
            matches!(refused, Err(SandboxError::LimitNotApplied { reason, .. }) if reason == said)
        );
    }
}
