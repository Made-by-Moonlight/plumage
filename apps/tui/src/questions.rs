use plumage_client_app::{AskedQuestion, QuestionsView, age_label};
use plumage_kernel::{Giver, Question, Stage, Statement, Step, UnixMillis};

use crate::detail::{row, rows};
use crate::markdown::plain;

fn statement_rows(statement: &Statement) -> [Option<String>; 4] {
    let choices = statement.choices.as_slice().iter();
    let choices: Vec<String> = choices
        .map(|choice| format!("{}, which leads to: {}", choice.text, choice.leads_to))
        .collect();
    [
        row("question", Some(&plain(statement.question.as_str()))),
        row("matters", Some(&plain(statement.why_it_matters.as_str()))),
        row("facts", Some(&plain(statement.facts.as_str()))),
        rows("choices", &choices),
    ]
}

pub fn question_rows(
    question: &Question,
    answered_by: Option<&Giver>,
    now: UnixMillis,
) -> Vec<Option<String>> {
    let mut all = Vec::from(statement_rows(&question.opening.statement));
    for turn in &question.later {
        let ago = age_label(now, turn.at);
        let said = |did: &str| Some(format!("  {did} {ago} ago\n"));
        match &turn.step {
            Step::Stated(statement) => {
                all.push(said("explained again"));
                all.extend(statement_rows(statement));
            }
            Step::MoreWanted(missing) => {
                all.push(said("more context was wanted"));
                let missing = missing.as_ref().map(|missing| plain(missing.as_str()));
                all.push(row("missing", missing.as_ref()));
            }
            Step::Answered(answer) => {
                all.push(said("answered"));
                let giver = answered_by.map(Giver::described);
                all.push(row("answered by", giver.as_ref()));
                all.push(row("answer", Some(&plain(answer.as_str()))));
            }
            Step::Withdrawn(reason) => {
                all.push(said("withdrawn"));
                all.push(row("why", Some(&plain(reason.as_str()))));
            }
        }
    }
    all
}

pub fn needs(question: &Question) -> &'static str {
    match question.stage() {
        Stage::AwaitsPerson => "waits for your answer",
        Stage::AwaitsPlume { .. } => "waits for more context, nothing for you to do yet",
        Stage::Settled(_) => "settled",
    }
}

fn asked_text(asked: &AskedQuestion, now: UnixMillis) -> String {
    let question = &asked.question;
    let rows = [
        row("title", Some(&asked.title.as_str())),
        row("outcome", asked.outcome.as_ref()),
    ]
    .into_iter()
    .chain(question_rows(question, asked.answered_by.as_ref(), now));
    let rows: String = rows.flatten().collect();
    format!(
        "\n{}: {}, {}, asked {} ago\n{rows}",
        asked.title.as_str(),
        question.id,
        needs(question),
        age_label(now, question.opening.at),
    )
}

pub fn questions_text(view: &QuestionsView) -> String {
    let mut text = match view.open.len() {
        0 => "No question waits for an answer.\n".to_owned(),
        1 => format!("1 question waits for an answer. {HOW}\n"),
        many => format!("{many} questions wait for an answer. {HOW}\n"),
    };
    for asked in &view.open {
        text.push_str(&asked_text(asked, view.now));
    }
    for asked in &view.unclear {
        text.extend(["\n", &asked.awaited_context(), "\n"]);
        text.push_str(&asked_text(asked, view.now));
    }
    if !view.settled.is_empty() {
        text.push_str("\nSettled last\n");
    }
    for asked in &view.settled {
        text.push_str(&asked_text(asked, view.now));
    }
    text
}

const HOW: &str = "Use `plumage answer <id> <answer>`, or `plumage more-context <id>` if it does \
     not say enough.";

#[cfg(test)]
pub mod tests {
    use plumage_client_app::{AskedQuestion, QuestionsView};
    use plumage_kernel::{
        Choice, Choices, ItemName, Opening, PlumeName, Question, QuestionId, Statement, Step,
        Title, UnixMillis,
    };

    use super::questions_text;

    fn statement(asked: &str) -> Statement {
        let choice = |text: &str, leads_to: &str| Choice {
            text: text.parse().unwrap(),
            leads_to: leads_to.parse().unwrap(),
        };
        Statement {
            question: plumage_kernel::QuestionText::parse_stored(asked).unwrap(),
            why_it_matters: "It decides when people are signed out.".parse().unwrap(),
            facts: "src/token.rs keeps no time zone.".parse().unwrap(),
            choices: Choices::new(vec![
                choice("At midnight", "everyone is signed out at once"),
                choice("A day later", "each person is signed out alone"),
            ])
            .unwrap(),
        }
    }

    pub fn question(item: &str, number: u32) -> Question {
        let item = ItemName::parse(item).unwrap();
        Question {
            id: QuestionId::of(&item, number),
            item,
            opening: Opening {
                by: PlumeName::parse("ethan-tawny").unwrap(),
                at: UnixMillis::new(60_000),
                statement: statement(
                    "Should tokens rotate at midnight,\nor a day after they were made?",
                ),
            },
            later: Vec::new(),
        }
    }

    fn unclear(item: &str, number: u32) -> Question {
        question(item, number).followed_by(
            &PlumeName::parse("barn").unwrap(),
            UnixMillis::new(70_000),
            Step::MoreWanted(Some("Who is signed in at midnight?".parse().unwrap())),
        )
    }

    pub fn answered(item: &str, number: u32) -> Question {
        let explained = Step::Stated(statement("When should tokens rotate?"));
        unclear(item, number)
            .followed_by(
                &PlumeName::parse("snowy").unwrap(),
                UnixMillis::new(80_000),
                explained,
            )
            .followed_by(
                &PlumeName::parse("barn").unwrap(),
                UnixMillis::new(90_000),
                Step::Answered("At midnight.\nIn UTC.".parse().unwrap()),
            )
    }

    fn asked(question: Question) -> AskedQuestion {
        AskedQuestion {
            question,
            title: Title::parse("Rotate plume tokens daily").unwrap(),
            outcome: Some("No token lives longer than a day.".parse().unwrap()),
            explainer: None,
            answered_by: None,
        }
    }

    #[test]
    fn prints_questions_by_who_they_wait_for() {
        let snowy = PlumeName::parse("snowy").unwrap();
        let withdrawn = Step::Withdrawn("docs/tokens.md says midnight.".parse().unwrap());
        let withdrawn =
            unclear("sign-in", 1).followed_by(&snowy, UnixMillis::new(95_000), withdrawn);
        let view = QuestionsView {
            now: UnixMillis::new(120_000),
            open: vec![asked(question("token-rotation", 2))],
            unclear: vec![AskedQuestion {
                explainer: Some(snowy),
                ..asked(unclear("token-size", 1))
            }],
            settled: vec![asked(answered("token-rotation", 1)), asked(withdrawn)],
        };
        insta::assert_snapshot!(questions_text(&view));
        let quiet = QuestionsView {
            open: Vec::new(),
            unclear: Vec::new(),
            settled: Vec::new(),
            ..view
        };
        assert_eq!(questions_text(&quiet), "No question waits for an answer.\n");
    }

    #[test]
    fn says_who_answered_and_that_an_agent_did_so_for_a_person() {
        use plumage_kernel::Giver;
        let now = UnixMillis::new(120_000);
        let answered_by = |giver: Giver| {
            let view = QuestionsView {
                now,
                open: Vec::new(),
                unclear: Vec::new(),
                settled: vec![AskedQuestion {
                    answered_by: Some(giver),
                    ..asked(answered("token-rotation", 1))
                }],
            };
            questions_text(&view)
        };
        let person = answered_by(Giver::Person(PlumeName::parse("ethan").unwrap()));
        assert!(person.contains("answered by    ethan\n"));
        let agent = Giver::Agent {
            plume: PlumeName::parse("kite").unwrap(),
            for_person: Some(PlumeName::parse("ethan").unwrap()),
        };
        assert!(answered_by(agent).contains("answered by    kite, an agent, for ethan\n"));
        let alone = Giver::Agent {
            plume: PlumeName::parse("aerie").unwrap(),
            for_person: None,
        };
        assert!(answered_by(alone).contains("answered by    aerie, an agent\n"));
    }
}
