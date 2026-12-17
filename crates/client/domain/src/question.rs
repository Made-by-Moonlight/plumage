use plumage_kernel::{Outcome, PlumeName, Question, Stage, Title, UnixMillis};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AskedQuestion {
    pub question: Question,
    pub title: Title,
    pub outcome: Option<Outcome>,
    pub explainer: Option<PlumeName>,
}

impl AskedQuestion {
    pub fn awaited_plume(&self) -> String {
        match &self.explainer {
            Some(plume) => format!("Waiting for {plume} to explain"),
            None => "Waiting for a plume to explain".to_owned(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuestionsView {
    pub now: UnixMillis,
    pub open: Vec<AskedQuestion>,
    pub unclear: Vec<AskedQuestion>,
    pub settled: Vec<AskedQuestion>,
}

impl QuestionsView {
    pub fn arrange(now: UnixMillis, asked: Vec<AskedQuestion>) -> Self {
        let mut view = Self {
            now,
            open: Vec::new(),
            unclear: Vec::new(),
            settled: Vec::new(),
        };
        for asked in asked {
            match asked.question.stage() {
                Stage::AwaitsPerson => view.open.push(asked),
                Stage::AwaitsPlume { .. } => view.unclear.push(asked),
                Stage::Settled(_) => view.settled.push(asked),
            }
        }
        view
    }
}

#[cfg(test)]
mod tests {
    use plumage_kernel::{
        Choices, ItemName, Opening, PlumeName, Prose, Question, QuestionId, Statement, Step, Title,
        UnixMillis,
    };

    use super::{AskedQuestion, QuestionsView};

    fn asked(number: u32, then: Option<Step>) -> AskedQuestion {
        let item = ItemName::parse("greeting").unwrap();
        let question = Question {
            id: QuestionId::of(&item, number),
            item,
            opening: Opening {
                by: PlumeName::parse("tawny").unwrap(),
                at: UnixMillis::new(1),
                statement: Statement {
                    question: "Hello or hi?".parse().unwrap(),
                    why_it_matters: Prose::parse("Every page starts with it.").unwrap(),
                    facts: Prose::parse("Both are used.").unwrap(),
                    choices: Choices::default(),
                },
            },
            later: Vec::new(),
        };
        let barn = PlumeName::parse("barn").unwrap();
        AskedQuestion {
            question: match then {
                Some(step) => question.followed_by(&barn, UnixMillis::new(2), step),
                None => question,
            },
            title: Title::parse("Greet").unwrap(),
            outcome: None,
            explainer: None,
        }
    }

    #[test]
    fn tells_apart_who_a_question_waits_for() {
        let all = [
            asked(1, Some(Step::Answered("Hello.".parse().unwrap()))),
            asked(2, None),
            asked(3, Some(Step::MoreWanted(None))),
            asked(4, Some(Step::Withdrawn("It is known.".parse().unwrap()))),
        ];
        let view = QuestionsView::arrange(UnixMillis::new(3), all.to_vec());
        let [first, second, third, fourth] = all;
        assert_eq!(view.open, [second]);
        assert_eq!(view.unclear, std::slice::from_ref(&third));
        assert_eq!(view.settled, [first, fourth]);

        assert_eq!(third.awaited_plume(), "Waiting for a plume to explain");
        let at_work = AskedQuestion {
            explainer: Some(PlumeName::parse("tawny").unwrap()),
            ..third
        };
        assert_eq!(at_work.awaited_plume(), "Waiting for tawny to explain");
    }
}
