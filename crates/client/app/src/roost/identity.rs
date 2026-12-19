/// The name and email that commits made for plumes carry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitIdentity {
    pub name: String,
    pub email: String,
}

/// An identity cannot be used as it is.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum IdentityError {
    #[error("the name is empty; give the name commits should carry")]
    EmptyName,
    #[error("{0:?} is not an email address; write one like name@example.com")]
    NotAnEmail(String),
    #[error("{0:?} has a line break or another control character, which git cannot hold")]
    ControlCharacter(String),
}

impl GitIdentity {
    pub fn parse(name: &str, email: &str) -> Result<Self, IdentityError> {
        let (name, email) = (name.trim(), email.trim());
        for text in [name, email] {
            if text.chars().any(char::is_control) {
                return Err(IdentityError::ControlCharacter(text.to_owned()));
            }
        }
        if name.is_empty() {
            return Err(IdentityError::EmptyName);
        }
        let at = email.find('@');
        let fits = at.is_some_and(|at| at > 0 && at + 1 < email.len())
            && !email.contains(char::is_whitespace)
            && !email.contains(['<', '>']);
        if !fits {
            return Err(IdentityError::NotAnEmail(email.to_owned()));
        }
        Ok(Self {
            name: name.to_owned(),
            email: email.to_owned(),
        })
    }

    /// `Name <email>`, as git writes it.
    pub fn words(&self) -> String {
        format!("{} <{}>", self.name, self.email)
    }
}

/// Where the identity a plume commits with was set.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IdentitySource {
    /// Set for this plume with `plumage identity --plume`.
    Plume,
    /// Set for the whole roost with `plumage identity`.
    Roost,
    /// Git's own settings on this machine.
    Machine,
}

/// The identity a plume commits with, and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChosenIdentity {
    pub identity: GitIdentity,
    pub source: IdentitySource,
}

impl ChosenIdentity {
    /// The plume's own identity first, then the roost's, then the machine's.
    pub fn choose(
        plume: Option<&GitIdentity>,
        roost: Option<&GitIdentity>,
        machine: Option<&GitIdentity>,
    ) -> Option<Self> {
        let (identity, source) = plume
            .map(|one| (one, IdentitySource::Plume))
            .or_else(|| roost.map(|one| (one, IdentitySource::Roost)))
            .or_else(|| machine.map(|one| (one, IdentitySource::Machine)))?;
        Some(Self {
            identity: identity.clone(),
            source,
        })
    }

    /// For a person, in one line.
    pub fn words(&self) -> String {
        let from = match self.source {
            IdentitySource::Plume => "set for this plume",
            IdentitySource::Roost => "set for this roost",
            IdentitySource::Machine => "from this machine's git settings",
        };
        format!("{} ({from})", self.identity.words())
    }
}

/// What a plume says while it has no identity to commit with, and what a person does about it.
pub const NO_IDENTITY: &str = "no git identity to commit with; set one for this machine with \
     `git config --global user.name NAME` and `git config --global user.email EMAIL`, or for \
     this roost with `plumage identity --name NAME --email EMAIL`, or for one plume with \
     `plumage identity --plume PLUME --name NAME --email EMAIL`";

#[cfg(test)]
mod tests {
    use super::{ChosenIdentity, GitIdentity, IdentityError, IdentitySource};

    fn one(name: &str) -> GitIdentity {
        GitIdentity::parse(name, "who@example.com").unwrap()
    }

    #[test]
    fn only_a_name_and_an_email_that_git_can_hold_are_taken() {
        assert_eq!(
            GitIdentity::parse(" ", "a@b.c"),
            Err(IdentityError::EmptyName)
        );
        for bad in ["", "a", "@b.c", "a@", "a b@c.d", "<a@b.c>"] {
            assert_eq!(
                GitIdentity::parse("Kit", bad),
                Err(IdentityError::NotAnEmail(bad.to_owned()))
            );
        }
        assert_eq!(
            GitIdentity::parse("Kit\nX", "a@b.c"),
            Err(IdentityError::ControlCharacter("Kit\nX".to_owned()))
        );
        let kept = GitIdentity::parse("  Kit ", " kit@b.c ").unwrap();
        assert_eq!(kept.words(), "Kit <kit@b.c>");
    }

    #[test]
    fn the_plumes_identity_beats_the_roosts_which_beats_the_machines() {
        let (plume, roost, machine) = (one("Plume"), one("Roost"), one("Machine"));
        let source = |plume, roost, machine| {
            ChosenIdentity::choose(plume, roost, machine).map(|chosen| chosen.source)
        };
        assert_eq!(
            source(Some(&plume), Some(&roost), Some(&machine)),
            Some(IdentitySource::Plume)
        );
        assert_eq!(
            source(None, Some(&roost), Some(&machine)),
            Some(IdentitySource::Roost)
        );
        assert_eq!(
            source(None, None, Some(&machine)),
            Some(IdentitySource::Machine)
        );
        assert_eq!(source(None, None, None), None);
        let chosen = ChosenIdentity::choose(None, None, Some(&machine)).unwrap();
        assert_eq!(
            chosen.words(),
            "Machine <who@example.com> (from this machine's git settings)"
        );
    }
}
