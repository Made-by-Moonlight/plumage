use plumage_client_app::{AskedQuestion, Question, QuestionsView, age_label};
use plumage_kernel::UnixMillis;

use crate::detail::{row, rows};

pub fn question_rows(question: &Question, now: UnixMillis) -> Vec<Option<String>> {
    let answer = question.answer.as_ref();
    let answered = answer.map(|answer| format!("{}, {} ago", answer.by, age_label(now, answer.at)));
    vec![
        row("question", Some(&question.text)),
        row("considered", Some(&question.considered)),
        rows("choices", question.choices.as_slice()),
        row("answered by", answered.as_ref()),
        row("answer", answer.map(|answer| &answer.text)),
    ]
}

fn asked_text(asked: &AskedQuestion, now: UnixMillis) -> String {
    let question = &asked.question;
    let rows = [
        row("title", Some(&asked.title.as_str())),
        row("outcome", asked.outcome.as_ref()),
    ]
    .into_iter()
    .chain(question_rows(question, now));
    let rows: String = rows.flatten().collect();
    format!(
        "\n{}  {} asked {} ago\n{rows}",
        question.id,
        question.plume,
        age_label(now, question.asked_at),
    )
}

pub fn questions_text(view: &QuestionsView) -> String {
    let mut text = match view.open.len() {
        0 => "No question waits for an answer.\n".to_owned(),
        1 => "1 question waits for an answer. Use `plumage answer <id> <answer>`.\n".to_owned(),
        many => {
            format!("{many} questions wait for an answer. Use `plumage answer <id> <answer>`.\n")
        }
    };
    for asked in &view.open {
        text.push_str(&asked_text(asked, view.now));
    }
    if !view.answered.is_empty() {
        text.push_str("\nAnswered last\n");
    }
    for asked in &view.answered {
        text.push_str(&asked_text(asked, view.now));
    }
    text
}

#[cfg(test)]
pub mod tests {
    use plumage_client_app::{Answer, AskedQuestion, Question, QuestionsView};
    use plumage_kernel::{Choices, ItemName, PlumeName, QuestionId, Title, UnixMillis};

    use super::questions_text;

    pub fn question(item: &str, number: u32) -> Question {
        let item = ItemName::parse(item).unwrap();
        Question {
            id: QuestionId::of(&item, number),
            item,
            plume: PlumeName::parse("ethan-tawny").unwrap(),
            asked_at: UnixMillis::new(60_000),
            text: "Should tokens rotate at midnight,\nor a day after they were made?"
                .parse()
                .unwrap(),
            considered: "Both keep the outcome true.".parse().unwrap(),
            choices: Choices::new(vec![
                "At midnight".parse().unwrap(),
                "A day later".parse().unwrap(),
            ])
            .unwrap(),
            answer: None,
        }
    }

    pub fn answered(item: &str, number: u32) -> Question {
        Question {
            answer: Some(Answer {
                text: "At midnight.\nIn UTC.".parse().unwrap(),
                by: PlumeName::parse("barn").unwrap(),
                at: UnixMillis::new(90_000),
            }),
            ..question(item, number)
        }
    }

    fn asked(question: Question) -> AskedQuestion {
        AskedQuestion {
            question,
            title: Title::parse("Rotate plume tokens daily").unwrap(),
            outcome: Some("No token lives longer than a day.".parse().unwrap()),
        }
    }

    #[test]
    fn prints_open_questions_and_then_answered_ones() {
        let view = QuestionsView {
            now: UnixMillis::new(120_000),
            open: vec![asked(question("token-rotation", 2))],
            answered: vec![asked(answered("token-rotation", 1))],
        };
        insta::assert_snapshot!(questions_text(&view));
        let quiet = QuestionsView {
            open: Vec::new(),
            answered: Vec::new(),
            ..view
        };
        assert_eq!(questions_text(&quiet), "No question waits for an answer.\n");
    }
}
