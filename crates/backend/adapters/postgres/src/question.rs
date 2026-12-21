use std::collections::BTreeMap;

use plumage_backend_domain::{Opening, Question, Statement, Step, Turn};
use plumage_kernel::{
    AnswerText, Choice, Choices, ItemName, Line, PlumeName, Prose, QuestionId, QuestionText,
    Remark, UnixMillis,
};

use crate::row::{CorruptRow, bad_name, bad_text, joined, lines, optional};

#[derive(Debug, sqlx::FromRow)]
pub struct TurnRow {
    id: String,
    item: String,
    kind: String,
    by_name: String,
    at: i64,
    body: Option<String>,
    why_it_matters: Option<String>,
    facts: Option<String>,
    choices: String,
    leads_to: String,
}

pub struct TurnColumns<'q> {
    pub kind: &'static str,
    pub by: &'q str,
    pub at: i64,
    pub body: Option<&'q str>,
    pub why_it_matters: Option<&'q str>,
    pub facts: Option<&'q str>,
    pub choices: String,
    pub leads_to: String,
}

impl<'q> TurnColumns<'q> {
    fn said(kind: &'static str, by: &'q PlumeName, at: UnixMillis, body: Option<&'q str>) -> Self {
        Self {
            kind,
            by: by.as_str(),
            at: at.get(),
            body,
            why_it_matters: None,
            facts: None,
            choices: String::new(),
            leads_to: String::new(),
        }
    }

    fn stated(by: &'q PlumeName, at: UnixMillis, statement: &'q Statement) -> Self {
        let choices = statement.choices.as_slice();
        Self {
            why_it_matters: Some(statement.why_it_matters.as_str()),
            facts: Some(statement.facts.as_str()),
            choices: joined(choices.iter().map(|choice| choice.text.as_str()), "\n"),
            leads_to: joined(choices.iter().map(|choice| choice.leads_to.as_str()), "\n"),
            ..Self::said("stated", by, at, Some(statement.question.as_str()))
        }
    }

    pub fn of(question: &'q Question) -> Vec<Self> {
        let Opening { by, at, statement } = &question.opening;
        let later = question.later.iter().map(|turn| {
            let said = |kind, body| Self::said(kind, &turn.by, turn.at, body);
            match &turn.step {
                Step::Stated(statement) => Self::stated(&turn.by, turn.at, statement),
                Step::MoreWanted(missing) => {
                    said("more_wanted", missing.as_ref().map(Remark::as_str))
                }
                Step::Answered(answer) => said("answered", Some(answer.as_str())),
                Step::Withdrawn(reason) => said("withdrawn", Some(reason.as_str())),
            }
        });
        std::iter::once(Self::stated(by, *at, statement))
            .chain(later)
            .collect()
    }
}

impl TurnRow {
    fn missing(&self, column: &'static str) -> CorruptRow {
        CorruptRow::Missing {
            row: self.item.clone(),
            column,
        }
    }

    fn body(&self) -> Result<&str, CorruptRow> {
        self.body.as_deref().ok_or_else(|| self.missing("body"))
    }

    fn by(&self) -> Result<PlumeName, CorruptRow> {
        PlumeName::parse(&self.by_name).map_err(bad_name(&self.item, "by_name"))
    }

    fn statement(&self) -> Result<Statement, CorruptRow> {
        let row = self.item.as_str();
        let column =
            |value: &'_ Option<String>, column| value.clone().ok_or_else(|| self.missing(column));
        let texts = lines(&self.choices, Line::parse).map_err(bad_text(row, "choices"))?;
        let outcomes = lines(&self.leads_to, Line::parse).map_err(bad_text(row, "leads_to"))?;
        if texts.len() != outcomes.len() {
            return Err(self.missing("leads_to"));
        }
        let choices = texts
            .into_iter()
            .zip(outcomes)
            .map(|(text, leads_to)| Choice { text, leads_to })
            .collect();
        Ok(Statement {
            question: QuestionText::parse_stored(self.body()?).map_err(bad_text(row, "body"))?,
            why_it_matters: Prose::parse(&column(&self.why_it_matters, "why_it_matters")?)
                .map_err(bad_text(row, "why_it_matters"))?,
            facts: Prose::parse(&column(&self.facts, "facts")?).map_err(bad_text(row, "facts"))?,
            choices: Choices::stored(choices).map_err(|source| CorruptRow::Choices {
                row: row.to_owned(),
                source,
            })?,
        })
    }

    fn opened(&self) -> Result<Question, CorruptRow> {
        let row = self.item.as_str();
        Ok(Question {
            id: QuestionId::parse(&self.id).map_err(bad_name(row, "question id"))?,
            item: ItemName::parse(row).map_err(bad_name(row, "item"))?,
            opening: Opening {
                by: self.by()?,
                at: UnixMillis::new(self.at),
                statement: self.statement()?,
            },
            later: Vec::new(),
        })
    }

    fn turn(&self) -> Result<Turn, CorruptRow> {
        let row = self.item.as_str();
        let step = match self.kind.as_str() {
            "stated" => Step::Stated(self.statement()?),
            "more_wanted" => Step::MoreWanted(
                optional(self.body.as_deref(), Remark::parse).map_err(bad_text(row, "body"))?,
            ),
            "answered" => {
                Step::Answered(AnswerText::parse(self.body()?).map_err(bad_text(row, "body"))?)
            }
            "withdrawn" => {
                Step::Withdrawn(Remark::parse(self.body()?).map_err(bad_text(row, "body"))?)
            }
            other => {
                return Err(CorruptRow::Turn {
                    row: row.to_owned(),
                    kind: other.to_owned(),
                });
            }
        };
        Ok(Turn {
            by: self.by()?,
            at: UnixMillis::new(self.at),
            step,
        })
    }
}

pub fn into_questions(rows: Vec<TurnRow>) -> Result<Vec<Question>, CorruptRow> {
    let mut questions: Vec<Question> = Vec::new();
    for row in rows {
        match questions.last_mut() {
            Some(question) if question.id.as_str() == row.id => question.later.push(row.turn()?),
            Some(_) | None => questions.push(row.opened()?),
        }
    }
    Ok(questions)
}

pub type OpenQuestions = BTreeMap<String, Question>;

pub fn by_item(questions: Vec<Question>) -> OpenQuestions {
    questions
        .into_iter()
        .map(|question| (question.item.to_string(), question))
        .collect()
}
