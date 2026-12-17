use std::sync::Arc;

use plumage_client_app::{AgentCall, Handoff, Inquiry};
use plumage_kernel::{Choices, ChoicesError, Line, Prose, QuestionText, TextError, Verdict};
use rmcp::model::Tool;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};

const WHOAMI: &str = "whoami";
const SAVE_HANDOFF: &str = "save_handoff";
const SUBMIT: &str = "submit";
const ASK: &str = "ask";
const RELEASE: &str = "release";
const VERDICT: &str = "verdict";
const CHOICES: &str = "choices";

#[derive(Debug, thiserror::Error)]
pub(crate) enum CallProblem {
    #[error(
        "there is no tool called `{0}`. The tools are `whoami`, `save_handoff`, `submit`, `ask` and `release`"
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
    considered: String,
    choices: Option<Vec<String>>,
    done: Option<String>,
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
                considered,
                choices,
                done,
            } = read(arguments)?;
            let text = |field| move |problem| CallProblem::Text { field, problem };
            let choices = choices.unwrap_or_default();
            let choices = choices.iter().filter(|choice| !choice.trim().is_empty());
            let choices = choices
                .map(|choice| Line::parse(choice).map_err(text(CHOICES)))
                .collect::<Result<_, _>>()?;
            Ok(AgentCall::Ask(Inquiry {
                question: QuestionText::parse(&question).map_err(text("question"))?,
                considered: prose("considered", &considered)?,
                choices: Choices::new(choices).map_err(CallProblem::Choices)?,
                so_far: optional("done", done)?,
            }))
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

fn prose(field: &'static str, raw: &str) -> Result<Prose, CallProblem> {
    Prose::parse(raw).map_err(|problem| CallProblem::Text { field, problem })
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
             changes the result, and you cannot find it out yourself. Your files are saved and the \
             item waits for the answer. This ends your work: end your turn afterwards.",
            &[
                (
                    "question",
                    "One question, which makes sense to someone who has not seen your work.",
                ),
                (
                    "considered",
                    "What you looked at and thought about, and what hangs on the answer.",
                ),
            ],
            &[
                (
                    CHOICES,
                    "A few short answers to pick from, best first, if you see some. Others can \
                     still be given.",
                ),
                (
                    "done",
                    "What is finished so far, for whoever goes on with the answer.",
                ),
            ],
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
                    let items = json!({"type": "string"});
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
                json!({"question": "Which?", "considered": "x", "choices": vec!["y"; 9]}),
                "at most 8 choices",
            ),
            (
                "ask",
                json!({"question": "Which?", "considered": "x", "choices": ["a\nb"]}),
                "`choices` is wrong",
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
            "considered": "Both are used.",
            "choices": ["Hello", "", "Hi"],
        });
        let AgentCall::Ask(inquiry) = parse("ask", object(arguments)).unwrap() else {
            panic!("expected a question");
        };
        let choices = inquiry.choices.as_slice().iter().map(ToString::to_string);
        assert_eq!(choices.collect::<Vec<_>>(), ["Hello", "Hi"]);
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
