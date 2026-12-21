use plumage_kernel::{Prose, Statement, Thread};

pub const SHORT_QUESTION: usize = 400;
pub use plumage_kernel::MOST_FACTS;
pub const SHORT_REPLY: usize = 1_200;
pub const DETAILED: usize = 4_000;

const ASKING_FOR_DETAIL: [&str; 14] = [
    "detail",
    "elaborate",
    "expand on",
    "explain",
    "more context",
    "in depth",
    "in-depth",
    "deeper",
    "tell me more",
    "say more",
    "specifics",
    "walk me through",
    "spell it out",
    "full picture",
];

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

pub fn asks_for_detail(text: &str) -> bool {
    let lower = text.to_lowercase();
    ASKING_FOR_DETAIL.iter().any(|words| lower.contains(words))
}

pub fn reply_fits(thread: &Thread, text: &Prose) -> Result<(), TooLong> {
    let detail_wanted = thread
        .messages
        .iter()
        .rev()
        .take_while(|message| !message.designer)
        .any(|message| asks_for_detail(message.text.as_str()));
    let max = if detail_wanted { DETAILED } else { SHORT_REPLY };
    within(text.as_str().chars().count(), max)
}

#[cfg(test)]
mod tests {
    use plumage_kernel::{
        Choices, Message, PlumeName, Prose, QuestionText, Statement, Thread, UnixMillis,
    };

    use crate::thread::{big_picture, big_picture_id};

    use super::{
        DETAILED, MOST_FACTS, SHORT_QUESTION, SHORT_REPLY, TooLong, asks_for_detail, question_fits,
        reply_fits,
    };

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

    #[test]
    fn hears_a_request_for_more_detail() {
        assert!(asks_for_detail("Can you go into more Detail on option B?"));
        assert!(asks_for_detail("Explain why, please"));
        assert!(asks_for_detail("Tell me more."));
        assert!(!asks_for_detail("Option B sounds good."));
    }

    fn message(text: &str, designer: bool) -> Message {
        Message {
            by: PlumeName::parse(if designer { "barn" } else { "ethan" }).unwrap(),
            at: UnixMillis::new(1),
            text: Prose::parse(text).unwrap(),
            designer,
        }
    }

    fn thread(messages: Vec<Message>) -> Thread {
        let ethan = PlumeName::parse("ethan").unwrap();
        Thread {
            messages,
            ..big_picture(big_picture_id(1), &ethan, UnixMillis::new(1))
        }
    }

    fn reply(length: usize) -> Prose {
        Prose::parse(&"r".repeat(length)).unwrap()
    }

    #[test]
    fn a_reply_fits_in_twelve_hundred_characters_unless_detail_was_asked_for() {
        let plain = thread(vec![message("Which way?", false)]);
        assert_eq!(reply_fits(&plain, &reply(SHORT_REPLY)), Ok(()));
        assert_eq!(
            reply_fits(&plain, &reply(SHORT_REPLY + 1)),
            Err(TooLong { max: SHORT_REPLY })
        );
        let detailed = thread(vec![
            message("Which way?", false),
            message("Short answer.", true),
            message("Give me the details.", false),
            message("And the files?", false),
        ]);
        assert_eq!(reply_fits(&detailed, &reply(DETAILED)), Ok(()));
        assert_eq!(
            reply_fits(&detailed, &reply(DETAILED + 1)),
            Err(TooLong { max: DETAILED })
        );
    }

    #[test]
    fn only_what_the_person_wrote_since_the_last_reply_asks_for_detail() {
        let answered = thread(vec![
            message("Explain it all.", false),
            message("Here it is.", true),
            message("Thanks, go with A.", false),
        ]);
        assert_eq!(
            reply_fits(&answered, &reply(SHORT_REPLY + 1)),
            Err(TooLong { max: SHORT_REPLY })
        );
    }
}
