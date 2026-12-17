use plumage_kernel::{
    AnswerText, Choices, ItemName, Outcome, PlumeName, Prose, QuestionId, QuestionText, Title,
    UnixMillis,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Answer {
    pub text: AnswerText,
    pub by: PlumeName,
    pub at: UnixMillis,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Question {
    pub id: QuestionId,
    pub item: ItemName,
    pub plume: PlumeName,
    pub asked_at: UnixMillis,
    pub text: QuestionText,
    pub considered: Prose,
    pub choices: Choices,
    pub answer: Option<Answer>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AskedQuestion {
    pub question: Question,
    pub title: Title,
    pub outcome: Option<Outcome>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuestionsView {
    pub now: UnixMillis,
    pub open: Vec<AskedQuestion>,
    pub answered: Vec<AskedQuestion>,
}

impl QuestionsView {
    pub fn arrange(now: UnixMillis, asked: Vec<AskedQuestion>) -> Self {
        let (open, answered) = asked
            .into_iter()
            .partition(|asked| asked.question.answer.is_none());
        Self {
            now,
            open,
            answered,
        }
    }
}

#[cfg(test)]
mod tests {
    use plumage_kernel::{Choices, ItemName, PlumeName, Prose, QuestionId, Title, UnixMillis};

    use super::{Answer, AskedQuestion, Question, QuestionsView};

    fn asked(number: u32, answered: bool) -> AskedQuestion {
        let item = ItemName::parse("greeting").unwrap();
        let answer = answered.then(|| Answer {
            text: "Hello.".parse().unwrap(),
            by: PlumeName::parse("barn").unwrap(),
            at: UnixMillis::new(2),
        });
        AskedQuestion {
            question: Question {
                id: QuestionId::of(&item, number),
                item,
                plume: PlumeName::parse("tawny").unwrap(),
                asked_at: UnixMillis::new(1),
                text: "Hello or hi?".parse().unwrap(),
                considered: Prose::parse("Both are used.").unwrap(),
                choices: Choices::default(),
                answer,
            },
            title: Title::parse("Greet").unwrap(),
            outcome: None,
        }
    }

    #[test]
    fn tells_open_questions_from_answered_ones() {
        let all = [asked(1, true), asked(2, false), asked(3, true)];
        let view = QuestionsView::arrange(UnixMillis::new(3), all.to_vec());
        let [first, second, third] = all;
        assert_eq!(view.open, [second]);
        assert_eq!(view.answered, [first, third]);
    }
}
