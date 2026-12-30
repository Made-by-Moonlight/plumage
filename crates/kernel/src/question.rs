use crate::{
    AnswerText, Choices, Given, Giver, ItemName, PlumeName, Prose, QuestionId, QuestionText,
    Remark, UnixMillis,
};

/// A question for somebody who has not seen the code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Statement {
    /// What is to be decided.
    pub question: QuestionText,
    pub why_it_matters: Prose,
    /// What the plume found out, with the files to look at.
    pub facts: Prose,
    pub choices: Choices,
}

/// The first time a question was put to a person.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Opening {
    pub by: PlumeName,
    pub at: UnixMillis,
    pub statement: Statement,
}

/// What somebody did about an open question.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    /// A plume put it into words again, for a person who wanted more context.
    Stated(Statement),
    /// A person wants more context before they answer, and may have said what is missing.
    MoreWanted(Option<Remark>),
    Answered(AnswerText),
    /// A plume found that nobody has to answer it.
    Withdrawn(Remark),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Turn {
    pub by: PlumeName,
    pub at: UnixMillis,
    pub step: Step,
}

/// One question of a plume to a person, with everything said about it until it is settled.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Question {
    pub id: QuestionId,
    pub item: ItemName,
    pub opening: Opening,
    /// Oldest first.
    pub later: Vec<Turn>,
}

/// Why nothing more can be said about a question.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Settled {
    #[error("{by} already answered this question")]
    Answered { by: PlumeName },
    #[error("{by} withdrew this question")]
    Withdrawn { by: PlumeName },
}

/// Who a question waits for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Stage {
    AwaitsPerson,
    AwaitsPlume { wanted_by: PlumeName },
    Settled(Settled),
}

impl Question {
    pub fn asked_by(&self) -> &PlumeName {
        &self.opening.by
    }

    /// The question as it was last put to a person.
    pub fn statement(&self) -> &Statement {
        self.last_stated().1
    }

    fn last_stated(&self) -> (&PlumeName, &Statement) {
        self.later
            .iter()
            .rev()
            .find_map(|turn| match &turn.step {
                Step::Stated(statement) => Some((&turn.by, statement)),
                Step::MoreWanted(_) | Step::Answered(_) | Step::Withdrawn(_) => None,
            })
            .unwrap_or((&self.opening.by, &self.opening.statement))
    }

    pub fn stage(&self) -> Stage {
        let Some(last) = self.later.last() else {
            return Stage::AwaitsPerson;
        };
        let by = last.by.clone();
        match &last.step {
            Step::Stated(_) => Stage::AwaitsPerson,
            Step::MoreWanted(_) => Stage::AwaitsPlume { wanted_by: by },
            Step::Answered(_) => Stage::Settled(Settled::Answered { by }),
            Step::Withdrawn(_) => Stage::Settled(Settled::Withdrawn { by }),
        }
    }

    /// The answer, with who gave it, if the question was answered.
    pub fn given(&self, agents: &[PlumeName]) -> Option<Given> {
        self.later.last().and_then(|turn| match &turn.step {
            Step::Answered(text) => Some(Given {
                question: self.id.clone(),
                giver: Giver::of(&turn.by, agents),
                at: turn.at,
                text: text.clone(),
            }),
            Step::Stated(_) | Step::MoreWanted(_) | Step::Withdrawn(_) => None,
        })
    }

    pub fn settled_at(&self) -> Option<UnixMillis> {
        match self.stage() {
            Stage::Settled(_) => self.later.last().map(|turn| turn.at),
            Stage::AwaitsPerson | Stage::AwaitsPlume { .. } => None,
        }
    }

    /// Whether the plume asked exactly this and no person wanted more since.
    pub fn was_put_by(&self, plume: &PlumeName, statement: &Statement) -> bool {
        self.last_stated() == (plume, statement)
            && !matches!(self.stage(), Stage::AwaitsPlume { .. })
    }

    pub fn ends_with(&self, by: &PlumeName, step: &Step) -> bool {
        self.later
            .last()
            .is_some_and(|turn| &turn.by == by && &turn.step == step)
    }

    /// Everything said so far, oldest first. The first turn is the opening.
    pub fn turns(&self) -> impl Iterator<Item = Turn> + '_ {
        let Opening { by, at, statement } = self.opening.clone();
        let step = Step::Stated(statement);
        std::iter::once(Turn { by, at, step }).chain(self.later.iter().cloned())
    }

    pub fn still_open(&self) -> Result<(), Settled> {
        match self.stage() {
            Stage::AwaitsPerson | Stage::AwaitsPlume { .. } => Ok(()),
            Stage::Settled(settled) => Err(settled),
        }
    }

    #[must_use]
    pub fn followed_by(&self, by: &PlumeName, at: UnixMillis, step: Step) -> Question {
        let mut question = self.clone();
        question.later.push(Turn {
            by: by.clone(),
            at,
            step,
        });
        question
    }
}

#[cfg(test)]
mod tests {
    use super::{Opening, Question, Settled, Stage, Statement, Step};
    use crate::{Choices, ItemName, PlumeName, Prose, QuestionId, UnixMillis};

    fn name(raw: &str) -> PlumeName {
        PlumeName::parse(raw).unwrap()
    }

    fn statement(asked: &str) -> Statement {
        Statement {
            question: asked.parse().unwrap(),
            why_it_matters: Prose::parse("Every page starts with it.").unwrap(),
            facts: Prose::parse("README.md uses both.").unwrap(),
            choices: Choices::default(),
        }
    }

    #[test]
    fn the_last_turn_tells_who_a_question_waits_for() {
        let item = ItemName::parse("greeting").unwrap();
        let (tawny, barn) = (name("tawny"), name("barn"));
        let asked = Question {
            id: QuestionId::of(&item, 1),
            item,
            opening: Opening {
                by: tawny.clone(),
                at: UnixMillis::new(1),
                statement: statement("Hello or hi?"),
            },
            later: Vec::new(),
        };
        assert_eq!(asked.stage(), Stage::AwaitsPerson);
        let unclear = asked.followed_by(&barn, UnixMillis::new(2), Step::MoreWanted(None));
        assert_eq!(
            unclear.stage(),
            Stage::AwaitsPlume {
                wanted_by: barn.clone()
            }
        );
        assert_eq!(unclear.still_open(), Ok(()));
        let clearer = Step::Stated(statement("Which greeting?"));
        let explained = unclear.followed_by(&tawny, UnixMillis::new(3), clearer);
        assert_eq!(explained.stage(), Stage::AwaitsPerson);
        assert_eq!(explained.statement(), &statement("Which greeting?"));
        assert_eq!(explained.turns().count(), 3);

        for (by, step, settled) in [
            (
                &barn,
                Step::Answered("Hello.".parse().unwrap()),
                Settled::Answered { by: barn.clone() },
            ),
            (
                &tawny,
                Step::Withdrawn("STYLE.md says it.".parse().unwrap()),
                Settled::Withdrawn { by: tawny.clone() },
            ),
        ] {
            let over = explained.followed_by(by, UnixMillis::new(4), step);
            assert_eq!(over.still_open(), Err(settled));
            assert_eq!(over.settled_at(), Some(UnixMillis::new(4)));
        }
        assert_eq!(explained.given(&[]), None);
        let agent = PlumeName::parse("kite-for-tawny").unwrap();
        let answered = explained.followed_by(
            &agent,
            UnixMillis::new(5),
            Step::Answered("Hello.".parse().unwrap()),
        );
        let given = answered.given(&[]).unwrap();
        assert!(given.giver.is_agent());
        assert_eq!(given.at, UnixMillis::new(5));
    }
}
