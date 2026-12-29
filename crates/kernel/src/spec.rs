use crate::{
    AnswerText, DecisionId, ItemName, Line, NameError, PlumeName, QuestionId, SpecLineId,
    UnixMillis,
};

const ACTING_FOR: &str = "-for-";

/// Who gave an answer: a person, or an agent of the plumes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Giver {
    Person(PlumeName),
    /// A plume or the designer answered. `for_person` is whom it answered for, when its name says,
    /// as `kite-for-tawny` does.
    Agent {
        plume: PlumeName,
        for_person: Option<PlumeName>,
    },
}

impl Giver {
    /// Who `by` is, given the names of every plume and designer that is known. A name that is not
    /// one of theirs and does not say it acts for somebody is a person.
    pub fn of(by: &PlumeName, agents: &[PlumeName]) -> Self {
        if let Some((plume, person)) = by.as_str().split_once(ACTING_FOR) {
            match (PlumeName::parse(plume), PlumeName::parse(person)) {
                (Ok(plume), Ok(for_person)) => {
                    return Self::Agent {
                        plume,
                        for_person: Some(for_person),
                    };
                }
                (Err(_), _) | (_, Err(_)) => {}
            }
        }
        if agents.contains(by) {
            return Self::Agent {
                plume: by.clone(),
                for_person: None,
            };
        }
        Self::Person(by.clone())
    }

    /// Who gave the answer, in words: `tawny`, `kite, an agent` or `kite, an agent, for tawny`.
    pub fn described(&self) -> String {
        match self {
            Self::Person(person) => person.to_string(),
            Self::Agent {
                plume,
                for_person: Some(person),
            } => format!("{plume}, an agent, for {person}"),
            Self::Agent {
                plume,
                for_person: None,
            } => format!("{plume}, an agent"),
        }
    }

    pub fn is_agent(&self) -> bool {
        match self {
            Self::Agent { .. } => true,
            Self::Person(_) => false,
        }
    }
}

/// An answer to a question, with who gave it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Given {
    pub question: QuestionId,
    pub giver: Giver,
    pub at: UnixMillis,
    pub text: AnswerText,
}

/// What made a spec line say what it says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SpecCause {
    /// A decision of the work.
    Agreed(DecisionId),
    /// The answer to a plume's question.
    Answered(QuestionId),
    /// An item whose checks or verdict failed, so what is built had to differ from the line.
    FailedCheck(ItemName),
}

/// A cause kept as a kind and a name could not be read back.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CauseParts {
    #[error("{0:?} is not a kind of cause")]
    UnknownKind(String),
    #[error("the cause names something invalid")]
    BadName(#[source] NameError),
}

impl SpecCause {
    /// The kind and the name that keep this cause.
    pub fn parts(&self) -> (&'static str, String) {
        match self {
            Self::Agreed(decision) => ("agreed", decision.to_string()),
            Self::Answered(question) => ("answered", question.to_string()),
            Self::FailedCheck(item) => ("failed-check", item.to_string()),
        }
    }

    pub fn from_parts(kind: &str, name: &str) -> Result<Self, CauseParts> {
        let named = CauseParts::BadName;
        match kind {
            "agreed" => DecisionId::parse(name).map(Self::Agreed).map_err(named),
            "answered" => QuestionId::parse(name).map(Self::Answered).map_err(named),
            "failed-check" => ItemName::parse(name).map(Self::FailedCheck).map_err(named),
            other => Err(CauseParts::UnknownKind(other.to_owned())),
        }
    }
}

/// One wording of a spec line, with what caused it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpecWording {
    pub by: PlumeName,
    pub at: UnixMillis,
    pub text: Line,
    pub cause: SpecCause,
}

/// A line was rewritten to the very words it already has.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Unchanged {
    #[error("the line already says this")]
    SameWording,
}

/// One line of a piece of work's spec. A rewrite is added after the first wording and never
/// takes it away, so anyone can see what the line said before and what changed it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpecLine {
    pub id: SpecLineId,
    pub first: SpecWording,
    /// Oldest first. The last one is what holds now.
    pub rewrites: Vec<SpecWording>,
}

impl SpecLine {
    pub fn latest(&self) -> &SpecWording {
        self.rewrites.last().unwrap_or(&self.first)
    }

    /// Every wording, oldest first. The first one is how the line was written.
    pub fn wordings(&self) -> impl Iterator<Item = &SpecWording> {
        std::iter::once(&self.first).chain(&self.rewrites)
    }

    pub fn rewritten(&self, wording: SpecWording) -> Result<SpecLine, Unchanged> {
        if wording.text == self.latest().text {
            return Err(Unchanged::SameWording);
        }
        let mut line = self.clone();
        line.rewrites.push(wording);
        Ok(line)
    }
}

/// Why building something other than a spec line says is not a fault: it was agreed, or a person
/// was asked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Settlement {
    /// A decision of the work agreed to it.
    Agreed(DecisionId),
    /// A question to a person, whatever its answer will be.
    Asked(QuestionId),
}

impl Settlement {
    /// The kind and the name that keep this settlement.
    pub fn parts(&self) -> (&'static str, String) {
        match self {
            Self::Agreed(decision) => ("agreed", decision.to_string()),
            Self::Asked(question) => ("asked", question.to_string()),
        }
    }

    pub fn from_parts(kind: &str, name: &str) -> Result<Self, CauseParts> {
        let named = CauseParts::BadName;
        match kind {
            "agreed" => DecisionId::parse(name).map(Self::Agreed).map_err(named),
            "asked" => QuestionId::parse(name).map(Self::Asked).map_err(named),
            other => Err(CauseParts::UnknownKind(other.to_owned())),
        }
    }
}

/// A plume built something other than what a spec line says, and said so.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuiltDifferently {
    pub line: SpecLineId,
    /// The item that was built.
    pub item: ItemName,
    pub by: PlumeName,
    pub at: UnixMillis,
    /// What was built instead.
    pub how: Line,
    pub settled: Settlement,
}

/// A piece of work's spec as it is now, with what is needed to read it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Spec {
    pub lines: Vec<SpecLine>,
    /// The answers that caused any wording of any line, each with who gave it.
    pub answers: Vec<Given>,
    /// Oldest first.
    pub built_differently: Vec<BuiltDifferently>,
}

#[cfg(test)]
mod tests {
    use super::{CauseParts, Giver, Settlement, SpecCause, SpecLine, SpecWording, Unchanged};
    use crate::{DecisionId, Line, PlumeName, SpecLineId, UnixMillis, WorkId};

    fn wording(text: &str, at: i64) -> SpecWording {
        let work = WorkId::parse("tokens").unwrap();
        SpecWording {
            by: PlumeName::parse("aerie").unwrap(),
            at: UnixMillis::new(at),
            text: Line::parse(text).unwrap(),
            cause: SpecCause::Agreed(DecisionId::of(&work, 1)),
        }
    }

    fn line() -> SpecLine {
        SpecLine {
            id: SpecLineId::of(&WorkId::parse("tokens").unwrap(), 1),
            first: wording("Tokens last a day", 1),
            rewrites: Vec::new(),
        }
    }

    #[test]
    fn a_rewrite_holds_and_the_first_wording_stays() {
        let rewritten = line().rewritten(wording("Tokens last an hour", 2)).unwrap();
        assert_eq!(rewritten.latest().text.as_str(), "Tokens last an hour");
        let all: Vec<_> = rewritten.wordings().map(|w| w.text.as_str()).collect();
        assert_eq!(all, ["Tokens last a day", "Tokens last an hour"]);
    }

    #[test]
    fn rewriting_to_the_same_words_is_refused() {
        let same = line().rewritten(wording("Tokens last a day", 2));
        assert_eq!(same, Err(Unchanged::SameWording));
    }

    #[test]
    fn a_cause_is_kept_as_a_kind_and_a_name() {
        let work = WorkId::parse("tokens").unwrap();
        let item = crate::ItemName::parse("tokens-build").unwrap();
        for cause in [
            SpecCause::Agreed(DecisionId::of(&work, 2)),
            SpecCause::Answered(crate::QuestionId::of(&item, 1)),
            SpecCause::FailedCheck(item),
        ] {
            let (kind, name) = cause.parts();
            assert_eq!(SpecCause::from_parts(kind, &name), Ok(cause));
        }
        assert_eq!(
            SpecCause::from_parts("hunch", "x"),
            Err(CauseParts::UnknownKind("hunch".to_owned()))
        );
        assert!(matches!(
            SpecCause::from_parts("agreed", "x"),
            Err(CauseParts::BadName(_))
        ));
    }

    #[test]
    fn a_settlement_is_kept_as_a_kind_and_a_name() {
        let work = WorkId::parse("tokens").unwrap();
        let item = crate::ItemName::parse("tokens-build").unwrap();
        for settled in [
            Settlement::Agreed(DecisionId::of(&work, 1)),
            Settlement::Asked(crate::QuestionId::of(&item, 2)),
        ] {
            let (kind, name) = settled.parts();
            assert_eq!(Settlement::from_parts(kind, &name), Ok(settled));
        }
        assert_eq!(
            Settlement::from_parts("hunch", "x"),
            Err(CauseParts::UnknownKind("hunch".to_owned()))
        );
        assert!(matches!(
            Settlement::from_parts("asked", ""),
            Err(CauseParts::BadName(_))
        ));
    }

    #[test]
    fn a_plume_acting_for_a_person_is_an_agent() {
        let by = PlumeName::parse("kite-for-tawny").unwrap();
        let giver = Giver::of(&by, &[]);
        assert_eq!(
            giver,
            Giver::Agent {
                plume: PlumeName::parse("kite").unwrap(),
                for_person: Some(PlumeName::parse("tawny").unwrap()),
            }
        );
        assert!(giver.is_agent());
        let person = PlumeName::parse("tawny").unwrap();
        assert_eq!(Giver::of(&person, &[]), Giver::Person(person));
        assert!(!Giver::of(&PlumeName::parse("tawny").unwrap(), &[]).is_agent());
    }

    #[test]
    fn a_known_plume_or_designer_answering_as_itself_is_an_agent() {
        let aerie = PlumeName::parse("aerie").unwrap();
        let giver = Giver::of(&aerie, std::slice::from_ref(&aerie));
        assert_eq!(
            giver,
            Giver::Agent {
                plume: aerie.clone(),
                for_person: None,
            }
        );
        assert_eq!(Giver::of(&aerie, &[]), Giver::Person(aerie));
    }
}
