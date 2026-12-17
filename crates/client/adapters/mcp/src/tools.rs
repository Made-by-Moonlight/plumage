use std::sync::Arc;

use plumage_client_app::{AgentCall, Handoff, Inquiry};
use plumage_kernel::{
    Choice, Choices, ChoicesError, Line, Prose, QuestionText, Remark, Statement, TextError, Verdict,
};
use rmcp::model::Tool;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};

const WHOAMI: &str = "whoami";
const SAVE_HANDOFF: &str = "save_handoff";
const SUBMIT: &str = "submit";
const ASK: &str = "ask";
const WITHDRAW_QUESTION: &str = "withdraw_question";
const RELEASE: &str = "release";
const VERDICT: &str = "verdict";
const CHOICES: &str = "choices";

#[derive(Debug, thiserror::Error)]
pub(crate) enum CallProblem {
    #[error(
        "there is no tool called `{0}`. The tools are `whoami`, `save_handoff`, `submit`, `ask`, `withdraw_question` and `release`"
    )]
    UnknownTool(String),
    #[error("the arguments are wrong: {0}")]
    Arguments(#[source] serde_json::Error),
    #[error("`{field}` is wrong: {problem}")]
    Text {
        field: &'static str,
        problem: TextError,
    },
    #[error("`choices` is wrong: {0}")]
    Choices(#[source] ChoicesError),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct HandoffArguments {
    done: String,
    learned: Option<String>,
    left: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SubmitArguments {
    summary: String,
    verdict: Option<VerdictArgument>,
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum VerdictArgument {
    Pass,
    Fail,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AskArguments {
    question: String,
    why_it_matters: String,
    facts: String,
    choices: Option<Vec<ChoiceArgument>>,
    done: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ChoiceArgument {
    choice: String,
    leads_to: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WithdrawArguments {
    why: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReleaseArguments {
    why: String,
}

pub(crate) fn parse(tool: &str, arguments: Map<String, Value>) -> Result<AgentCall, CallProblem> {
    match tool {
        WHOAMI => Ok(AgentCall::Whoami),
        SAVE_HANDOFF => {
            let HandoffArguments {
                done,
                learned,
                left,
            } = read(arguments)?;
            Ok(AgentCall::SaveHandoff(Handoff {
                done: prose("done", &done)?,
                learned: optional("learned", learned)?,
                left: optional("left", left)?,
            }))
        }
        SUBMIT => {
            let SubmitArguments { summary, verdict } = read(arguments)?;
            Ok(AgentCall::Submit {
                summary: prose("summary", &summary)?,
                verdict: verdict.map(|verdict| match verdict {
                    VerdictArgument::Pass => Verdict::Pass,
                    VerdictArgument::Fail => Verdict::Fail,
                }),
            })
        }
        ASK => {
            let AskArguments {
                question,
                why_it_matters,
                facts,
                choices,
                done,
            } = read(arguments)?;
            let choices = choices
                .unwrap_or_default()
                .iter()
                .map(|offered| {
                    Ok(Choice {
                        text: text("choice", Line::parse(&offered.choice))?,
                        leads_to: text("leads_to", Line::parse(&offered.leads_to))?,
                    })
                })
                .collect::<Result<_, _>>()?;
            Ok(AgentCall::Ask(Inquiry {
                statement: Statement {
                    question: text("question", QuestionText::parse(&question))?,
                    why_it_matters: prose("why_it_matters", &why_it_matters)?,
                    facts: prose("facts", &facts)?,
                    choices: Choices::new(choices).map_err(CallProblem::Choices)?,
                },
                so_far: optional("done", done)?,
            }))
        }
        WITHDRAW_QUESTION => {
            let WithdrawArguments { why } = read(arguments)?;
            Ok(AgentCall::WithdrawQuestion {
                why: text("why", Remark::parse(&why))?,
            })
        }
        RELEASE => {
            let ReleaseArguments { why } = read(arguments)?;
            Ok(AgentCall::Release {
                why: prose("why", &why)?,
            })
        }
        unknown => Err(CallProblem::UnknownTool(unknown.to_owned())),
    }
}

fn read<T: DeserializeOwned>(arguments: Map<String, Value>) -> Result<T, CallProblem> {
    serde_json::from_value(Value::Object(arguments)).map_err(CallProblem::Arguments)
}

fn text<T>(field: &'static str, parsed: Result<T, TextError>) -> Result<T, CallProblem> {
    parsed.map_err(|problem| CallProblem::Text { field, problem })
}

fn prose(field: &'static str, raw: &str) -> Result<Prose, CallProblem> {
    text(field, Prose::parse(raw))
}

fn optional(field: &'static str, raw: Option<String>) -> Result<Option<Prose>, CallProblem> {
    raw.filter(|raw| !raw.trim().is_empty())
        .map(|raw| prose(field, &raw))
        .transpose()
}

pub(crate) fn definitions() -> Vec<Tool> {
    vec![
        tool(
            WHOAMI,
            "Call this first. Returns who you are, the one item you work on in this session, the \
             folder with its files, and what to do. Safe to call again: you get the same item.",
            &[],
            &[],
        ),
        tool(
            SAVE_HANDOFF,
            "Save notes and your files for whoever works on the item next. Use it before you stop \
             with the item unfinished, and after each large step. You keep the item.",
            &[("done", "What is finished.")],
            &[
                (
                    "learned",
                    "What the next one should know and could not see from the files.",
                ),
                ("left", "What still has to be done."),
            ],
        ),
        tool(
            SUBMIT,
            "Hand in the item when its outcome is true, or your verdict when you are the verifier. \
             If the answer does not say otherwise, this ends your work: end your turn afterwards.",
            &[(
                "summary",
                "Builder: what is now true, and how you know. Verifier: the reason for each point.",
            )],
            &[(
                VERDICT,
                "Verifier only, and then it must be given: whether the outcome is true. A builder \
                 leaves it out.",
            )],
        ),
        tool(
            ASK,
            "Put one question to a person when you cannot go on without a decision: the answer \
             changes the result, and you cannot find it out yourself. Or explain the question that \
             `whoami` told you to explain. Write for someone who has not seen the code. Your files \
             are saved and the item waits for the person. This ends your work: end your turn \
             afterwards.",
            &[
                ("question", "What is to be decided, as one question."),
                (
                    "why_it_matters",
                    "What hangs on it for the item: what the person would notice.",
                ),
                (
                    "facts",
                    "What you found out, with the files or places to look at, and why that does not \
                     settle it.",
                ),
            ],
            &[
                (
                    CHOICES,
                    "The answers you see, best first, each with what it would lead to. The person \
                     can still answer something else.",
                ),
                (
                    "done",
                    "What is finished so far, for whoever goes on with the answer.",
                ),
            ],
        ),
        tool(
            WITHDRAW_QUESTION,
            "Only when `whoami` told you to explain a question: take it back, because the repo or \
             the item settles it and nobody has to answer. You keep the item. Call `whoami` again \
             afterwards and go on with it.",
            &[("why", "What settles it, and where that is written.")],
            &[],
        ),
        tool(
            RELEASE,
            "Give the item back because you cannot do it. Your files are saved for whoever takes \
             it next. This ends your work: end your turn afterwards.",
            &[(
                "why",
                "Why you cannot do it, and what would have to change.",
            )],
            &[],
        ),
    ]
}

fn tool(
    name: &'static str,
    description: &'static str,
    required: &[(&str, &str)],
    optional: &[(&str, &str)],
) -> Tool {
    let properties: Map<String, Value> = required
        .iter()
        .chain(optional)
        .map(|(field, meaning)| {
            let schema = match *field {
                VERDICT => {
                    json!({"type": "string", "enum": ["pass", "fail"], "description": meaning})
                }
                CHOICES => {
                    let items = json!({
                        "type": "object",
                        "properties": {
                            "choice": {"type": "string", "description": "A short answer."},
                            "leads_to": {"type": "string", "description": "What happens then."},
                        },
                        "required": ["choice", "leads_to"],
                        "additionalProperties": false,
                    });
                    json!({"type": "array", "items": items, "description": meaning})
                }
                _ => json!({"type": "string", "description": meaning}),
            };
            ((*field).to_owned(), schema)
        })
        .collect();
    let needed: Vec<&str> = required.iter().map(|(field, _)| *field).collect();
    let schema = Map::from_iter([
        ("type".to_owned(), json!("object")),
        ("properties".to_owned(), Value::Object(properties)),
        ("required".to_owned(), json!(needed)),
        ("additionalProperties".to_owned(), json!(false)),
    ]);
    Tool::new(name, description, Arc::new(schema))
}

#[cfg(test)]
mod tests {
    use super::{CallProblem, definitions, parse};
    use plumage_client_app::AgentCall;
    use plumage_kernel::Verdict;
    use serde_json::{Map, Value, json};

    fn object(value: Value) -> Map<String, Value> {
        serde_json::from_value(value).unwrap()
    }

    #[test]
    fn every_tool_accepts_its_required_fields() {
        for tool in definitions() {
            let needed = tool.input_schema["required"].as_array().unwrap();
            let arguments = needed
                .iter()
                .map(|field| (field.as_str().unwrap().to_owned(), json!("text")))
                .collect();
            parse(&tool.name, arguments).unwrap();
            if !needed.is_empty() {
                assert!(matches!(
                    parse(&tool.name, Map::new()),
                    Err(CallProblem::Arguments(_))
                ));
            }
        }
    }

    #[test]
    fn a_wrong_call_says_what_is_wrong() {
        for (tool, arguments, part) in [
            ("submit", json!({}), "missing field `summary`"),
            ("submit", json!({"summary": 7}), "expected a string"),
            ("submit", json!({"summary": " "}), "`summary` is wrong"),
            (
                "submit",
                json!({"summary": "x", "verdict": "PASS"}),
                "expected `pass` or `fail`",
            ),
            (
                "save_handoff",
                json!({"done": "x", "lft": "y"}),
                "unknown field `lft`",
            ),
            (
                "ask",
                json!({"question": "Which?", "why_it_matters": "x", "facts": "x",
                    "choices": vec![json!({"choice": "y", "leads_to": "z"}); 9]}),
                "at most 8 choices",
            ),
            (
                "ask",
                json!({"question": "Which?", "why_it_matters": "x", "facts": "x",
                    "choices": [{"choice": "y"}]}),
                "missing field `leads_to`",
            ),
            (
                "ask",
                json!({"question": "Which?", "why_it_matters": "x", "facts": "x",
                    "choices": [{"choice": "y", "leads_to": " "}]}),
                "`leads_to` is wrong",
            ),
            (
                "ask",
                json!({"question": "Which?", "facts": "x"}),
                "missing field `why_it_matters`",
            ),
            (
                "ask",
                json!({"question": "Which?", "why_it_matters": "x", "facts": "  "}),
                "`facts` is wrong",
            ),
            (
                "ask",
                json!({"question": "", "why_it_matters": "x", "facts": "x"}),
                "`question` is wrong",
            ),
            ("finish", json!({}), "no tool called `finish`"),
        ] {
            let problem = parse(tool, object(arguments)).unwrap_err().to_string();
            assert!(problem.contains(part), "{problem}");
        }
    }

    #[test]
    fn a_verdict_is_read_from_its_own_field_only() {
        for (arguments, expected) in [
            (json!({"summary": "PASS"}), None),
            (json!({"summary": "x", "verdict": null}), None),
            (
                json!({"summary": "FAIL", "verdict": "pass"}),
                Some(Verdict::Pass),
            ),
            (
                json!({"summary": "x", "verdict": "fail"}),
                Some(Verdict::Fail),
            ),
        ] {
            let call = parse("submit", object(arguments)).unwrap();
            assert!(matches!(call, AgentCall::Submit { verdict, .. } if verdict == expected));
        }
    }

    #[test]
    fn a_question_comes_with_its_choices() {
        let arguments = json!({
            "question": "Hello or hi?",
            "why_it_matters": "Every page starts with it.",
            "facts": "README.md uses both.",
            "choices": [
                {"choice": "Hello", "leads_to": "A formal page."},
                {"choice": "Hi", "leads_to": "A casual page."},
            ],
        });
        let AgentCall::Ask(inquiry) = parse("ask", object(arguments)).unwrap() else {
            panic!("expected a question");
        };
        let choices = inquiry.statement.choices.as_slice().iter();
        let choices = choices.map(|choice| format!("{}: {}", choice.text, choice.leads_to));
        assert_eq!(
            choices.collect::<Vec<_>>(),
            ["Hello: A formal page.", "Hi: A casual page."]
        );
        assert_eq!(inquiry.so_far, None);
    }

    #[test]
    fn empty_optional_notes_are_left_out() {
        let arguments = object(json!({"done": "x", "learned": "", "left": null}));
        let AgentCall::SaveHandoff(handoff) = parse("save_handoff", arguments).unwrap() else {
            panic!("expected a handoff");
        };
        assert_eq!((handoff.learned, handoff.left), (None, None));
    }
}
