use plumage_kernel::Statement;

pub const SHORT_QUESTION: usize = 400;
pub use plumage_kernel::MOST_FACTS;
pub const DETAILED: usize = 4_000;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error(
    "it is over {max} characters; say it shorter, leave the detail out, and offer it if the person \
     wants it"
)]
pub struct TooLong {
    pub max: usize,
}

fn within(length: usize, max: usize) -> Result<(), TooLong> {
    if length > max {
        Err(TooLong { max })
    } else {
        Ok(())
    }
}

pub fn question_fits(statement: &Statement, explaining: bool) -> Result<(), TooLong> {
    let max = if explaining { DETAILED } else { SHORT_QUESTION };
    let length = statement.question.as_str().chars().count()
        + statement.why_it_matters.as_str().chars().count();
    within(length, max)?;
    if explaining {
        Ok(())
    } else {
        within(statement.facts.as_str().chars().count(), MOST_FACTS)
    }
}

#[cfg(test)]
mod tests {
    use plumage_kernel::{Choices, Prose, QuestionText, Statement};

    use super::{DETAILED, MOST_FACTS, SHORT_QUESTION, TooLong, question_fits};

    fn statement(question: usize, why: usize) -> Statement {
        with_facts(question, why, 1_000)
    }

    fn with_facts(question: usize, why: usize, facts: usize) -> Statement {
        Statement {
            question: QuestionText::parse(&"q".repeat(question)).unwrap(),
            why_it_matters: Prose::parse(&"w".repeat(why)).unwrap(),
            facts: Prose::parse(&"f".repeat(facts)).unwrap(),
            choices: Choices::default(),
        }
    }

    #[test]
    fn a_question_and_why_it_matters_fit_in_four_hundred_characters() {
        assert_eq!(question_fits(&statement(150, 250), false), Ok(()));
        assert_eq!(
            question_fits(&statement(150, 251), false),
            Err(TooLong {
                max: SHORT_QUESTION
            })
        );
    }

    #[test]
    fn explaining_to_a_person_who_wanted_more_context_may_run_longer() {
        assert_eq!(question_fits(&statement(150, 3_850), true), Ok(()));
        assert_eq!(
            question_fits(&statement(150, 3_851), true),
            Err(TooLong { max: DETAILED })
        );
        assert_eq!(question_fits(&with_facts(100, 100, 5_000), true), Ok(()));
    }

    #[test]
    fn the_facts_that_come_with_a_question_are_short() {
        assert_eq!(
            question_fits(&with_facts(100, 100, MOST_FACTS), false),
            Ok(())
        );
        assert_eq!(
            question_fits(&with_facts(100, 100, MOST_FACTS + 1), false),
            Err(TooLong { max: MOST_FACTS })
        );
    }
}
