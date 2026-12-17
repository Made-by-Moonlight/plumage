use plumage_backend_domain::{Answer, Question};
use plumage_kernel::{
    AnswerText, Choices, ItemName, Line, PlumeName, Prose, QuestionId, QuestionText, UnixMillis,
};

use crate::row::{CorruptRow, bad_name, bad_text, joined, lines};

#[derive(Debug, sqlx::FromRow)]
pub struct QuestionRow {
    pub id: String,
    pub item: String,
    pub plume: String,
    pub asked_at: i64,
    pub question: String,
    pub considered: String,
    pub choices: String,
    pub answer: Option<String>,
    pub answered_by: Option<String>,
    pub answered_at: Option<i64>,
}

pub fn choices_column(choices: &Choices) -> String {
    joined(choices.as_slice().iter().map(Line::as_str), "\n")
}

impl QuestionRow {
    pub fn into_question(self) -> Result<Question, CorruptRow> {
        let row = self.item.as_str();
        let missing = |column| CorruptRow::Missing {
            row: row.to_owned(),
            column,
        };
        let choices = lines(&self.choices, Line::parse).map_err(bad_text(row, "choices"))?;
        let answer = match &self.answer {
            None => None,
            Some(text) => Some(Answer {
                text: AnswerText::parse(text).map_err(bad_text(row, "answer"))?,
                by: self
                    .answered_by
                    .as_deref()
                    .ok_or_else(|| missing("answered_by"))
                    .and_then(|by| PlumeName::parse(by).map_err(bad_name(row, "answered_by")))?,
                at: self
                    .answered_at
                    .map(UnixMillis::new)
                    .ok_or_else(|| missing("answered_at"))?,
            }),
        };
        Ok(Question {
            id: QuestionId::parse(&self.id).map_err(bad_name(row, "question id"))?,
            item: ItemName::parse(row).map_err(bad_name(row, "item"))?,
            asked_by: PlumeName::parse(&self.plume).map_err(bad_name(row, "question plume"))?,
            asked_at: UnixMillis::new(self.asked_at),
            text: QuestionText::parse(&self.question).map_err(bad_text(row, "question"))?,
            considered: Prose::parse(&self.considered).map_err(bad_text(row, "considered"))?,
            choices: Choices::new(choices).map_err(|source| CorruptRow::Choices {
                row: row.to_owned(),
                source,
            })?,
            answer,
        })
    }
}
