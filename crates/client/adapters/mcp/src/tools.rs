use std::sync::Arc;

use plumage_client_app::{
    AgentCall, BrainLearn, Division, Draft, Handoff, Inquiry, PointAnswer, Reply, StatusSaid,
};
use plumage_client_domain::{Brief, Links};
use plumage_kernel::{
    ChatFiling, CheckCommand, Choice, Choices, ChoicesError, CommitId, CommitIdError, DecisionId,
    DraftItem, EntryKind, EntryName, Finding, ItemName, Line, NameError, Outcome, Phase,
    PointResult, Prose, QuestionText, Remark, RepoName, Results, ResultsError, Ruling, Settling,
    SmallDifference, Statement, StatusSource, Tag, TextError, Title, TitleError, Verdict, WorkId,
};
use rmcp::model::Tool;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};

const WHOAMI: &str = "whoami";
const SAVE_HANDOFF: &str = "save_handoff";
const STATUS: &str = "status";
const PHASE: &str = "phase";
const SUBMIT: &str = "submit";
const ASK: &str = "ask";
const WITHDRAW_QUESTION: &str = "withdraw_question";
const RELEASE: &str = "release";
const SPLIT: &str = "split";
const SUGGEST: &str = "suggest";
const PARTS: &str = "parts";
const CHECKS: &str = "checks";
const PATHS: &str = "paths";
const OUT_OF_SCOPE: &str = "out_of_scope";
const NEEDS: &str = "needs";
const REPLY: &str = "reply";
const READ_REPO: &str = "read_repo";
const RECALL: &str = "recall";
const LEARN: &str = "learn";
const CONFIRM_ENTRY: &str = "confirm_entry";
const RETIRE_ENTRY: &str = "retire_entry";
const TAGS: &str = "tags";
const READS: &str = "reads";
const DECISION: &str = "decision";
const DRAFTS: &str = "drafts";
const FILE_UNDER: &str = "file_under";
const SETTLED: &str = "settled";
const VERDICT: &str = "verdict";
const CHOICES: &str = "choices";
const POINTS: &str = "points";
const RESULTS: &str = "results";
const OTHER_FAULT: &str = "other_fault";
const SMALL_DIFFERENCES: &str = "small_differences";
const BASE_MISSING: &str = "base_missing";

const DEFAULT_RECALL_LIMIT: usize = 10;
const MAX_RECALL_LIMIT: usize = 50;

#[derive(Debug, thiserror::Error)]
pub(crate) enum CallProblem {
    #[error(
        "there is no tool called `{0}`. The tools are `whoami`, `save_handoff`, `status`, `submit`, \
         `ask`, `withdraw_question`, `release`, `split`, `suggest`, `read_repo`, `reply`, \
         `recall`, `learn`, `confirm_entry` and `retire_entry`"
    )]
    UnknownTool(String),
    #[error("the arguments are wrong: {0}")]
    Arguments(#[source] serde_json::Error),
    #[error("`{field}` is wrong: {problem}")]
    Text {
        field: &'static str,
        problem: TextError,
    },
    #[error("`phase` is wrong: `{0}` is none of reading, building, checking, stuck or finishing")]
    Phase(String),
    #[error("`choices` is wrong: {0}")]
    Choices(#[source] ChoicesError),
    #[error("`{field}` is wrong: {problem}")]
    Name {
        field: &'static str,
        problem: NameError,
    },
    #[error("`{field}` is wrong: {problem}")]
    Commit {
        field: &'static str,
        problem: CommitIdError,
    },
    #[error("`title` is wrong: {0}")]
    Title(#[source] TitleError),
    #[error(
        "draft `{0}` carries out no decision: propose a `decision`, or name one the work has in \
         `carries_out`"
    )]
    NoDecision(String),
    #[error("`file_under` needs the `title` of the thread")]
    FileUnder,
    #[error("`results` is wrong: {0}")]
    Results(#[source] ResultsError),
    #[error("`small_differences` is wrong: {0}")]
    SmallDifference(#[source] TextError),
    #[error("`results` is wrong: point {0} failed, so it needs `wrong` and `to_do`")]
    FailedWithoutWords(usize),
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
struct StatusArguments {
    phase: String,
    line: String,
    issue: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SubmitArguments {
    summary: String,
    verdict: Option<VerdictArgument>,
    commit: Option<String>,
    evidence: Option<String>,
    points: Option<Vec<PointArgument>>,
    results: Option<Vec<ResultArgument>>,
    other_fault: Option<String>,
    small_differences: Option<Vec<SmallDifferenceArgument>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SmallDifferenceArgument {
    screen: String,
    what: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ResultArgument {
    point: usize,
    passed: bool,
    wrong: Option<String>,
    to_do: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PointArgument {
    point: usize,
    met: String,
    test: String,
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
    #[serde(default)]
    base_missing: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SplitArguments {
    parts: Vec<ItemArgument>,
    done: String,
    learned: Option<String>,
    left: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ItemArgument {
    name: String,
    title: String,
    outcome: String,
    why: Option<String>,
    repo: Option<String>,
    tags: Option<Vec<String>>,
    checks: Option<Vec<String>>,
    paths: Option<Vec<String>>,
    out_of_scope: Option<Vec<String>>,
    reads: Option<Vec<String>>,
    needs: Option<Vec<String>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReplyArguments {
    text: String,
    decision: Option<DecisionArgument>,
    drafts: Option<Vec<DraftArgument>>,
    file_under: Option<FileUnderArgument>,
    settled: Option<SettledArgument>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SettledArgument {
    item: String,
    decided: String,
    told: String,
    lines: Option<Vec<String>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FileUnderArgument {
    title: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReadRepoArguments {
    repo: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RecallArguments {
    query: String,
    limit: Option<usize>,
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum EntryKindArgument {
    Decision,
    Feature,
    Lesson,
    Repo,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LearnArguments {
    name: String,
    kind: EntryKindArgument,
    text: String,
    repos: Option<Vec<String>>,
    paths: Option<Vec<String>>,
    tags: Option<Vec<String>>,
    links: Option<Vec<String>>,
    confirmed_by: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EntryRefArguments {
    name: String,
    confirmed_by: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DecisionArgument {
    decided: String,
    why: String,
    considered: Option<Vec<String>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DraftArgument {
    name: String,
    title: String,
    outcome: String,
    why: Option<String>,
    carries_out: Option<String>,
    repo: Option<String>,
    tags: Option<Vec<String>>,
    checks: Option<Vec<String>>,
    paths: Option<Vec<String>>,
    out_of_scope: Option<Vec<String>>,
    judge: Option<Vec<String>>,
    reads: Option<Vec<String>>,
    needs: Option<Vec<String>>,
    priority: Option<bool>,
}

fn name<T>(field: &'static str, parsed: Result<T, NameError>) -> Result<T, CallProblem> {
    parsed.map_err(|problem| CallProblem::Name { field, problem })
}

fn lines<T>(
    field: &'static str,
    raw: Option<Vec<String>>,
    parse: impl Fn(&str) -> Result<T, TextError>,
) -> Result<Vec<T>, CallProblem> {
    raw.unwrap_or_default()
        .iter()
        .map(|line| text(field, parse(line)))
        .collect()
}

fn names<T: Ord>(
    field: &'static str,
    raw: Option<Vec<String>>,
    parse: impl Fn(&str) -> Result<T, NameError>,
) -> Result<std::collections::BTreeSet<T>, CallProblem> {
    raw.unwrap_or_default()
        .iter()
        .map(|each| name(field, parse(each)))
        .collect()
}

fn proposed_draft(draft: DraftArgument, proposes: bool) -> Result<DraftItem, CallProblem> {
    let decision = match (draft.carries_out, proposes) {
        (_, true) => {
            let placeholder = name("carries_out", WorkId::parse("proposed"))?;
            DecisionId::of(&placeholder, 0)
        }
        (Some(named), false) => name("carries_out", DecisionId::parse(&named))?,
        (None, false) => return Err(CallProblem::NoDecision(draft.name)),
    };
    Ok(DraftItem {
        name: name("name", ItemName::parse(&draft.name))?,
        title: Title::parse(&draft.title).map_err(CallProblem::Title)?,
        decision,
        tags: names("tags", draft.tags, Tag::parse)?,
        outcome: text("outcome", Outcome::parse(&draft.outcome))?,
        why: optional("why", draft.why)?,
        repo: draft
            .repo
            .filter(|repo| !repo.trim().is_empty())
            .map(|repo| text("repo", RepoName::parse(&repo)))
            .transpose()?,
        checks: lines("checks", draft.checks, CheckCommand::parse)?,
        paths: lines("paths", draft.paths, Line::parse)?,
        out_of_scope: lines("out_of_scope", draft.out_of_scope, Line::parse)?,
        judge: lines("judge", draft.judge, Line::parse)?,
        reads: lines("reads", draft.reads, RepoName::parse)?
            .into_iter()
            .collect(),
        needs: names("needs", draft.needs, ItemName::parse)?,
        issues: std::collections::BTreeSet::new(),
        priority: draft.priority.unwrap_or(false),
    })
}

fn new_work(item: ItemArgument) -> Result<Draft, CallProblem> {
    Ok(Draft {
        name: name("name", ItemName::parse(&item.name))?,
        title: Title::parse(&item.title).map_err(CallProblem::Title)?,
        verifies: None,
        tags: names("tags", item.tags, Tag::parse)?.into_iter().collect(),
        brief: Brief {
            outcome: Some(text("outcome", Outcome::parse(&item.outcome))?),
            why: optional("why", item.why)?,
            repo: item
                .repo
                .filter(|repo| !repo.trim().is_empty())
                .map(|repo| text("repo", RepoName::parse(&repo)))
                .transpose()?,
            checks: lines("checks", item.checks, CheckCommand::parse)?,
            paths: lines("paths", item.paths, Line::parse)?,
            out_of_scope: lines("out_of_scope", item.out_of_scope, Line::parse)?,
            reads: lines("reads", item.reads, RepoName::parse)?,
            ..Brief::default()
        },
        links: Links {
            needs: names("needs", item.needs, ItemName::parse)?
                .into_iter()
                .collect(),
            ..Links::default()
        },
        level: plumage_kernel::ItemLevel::Standard,
    })
}

fn division(arguments: SplitArguments) -> Result<Division, CallProblem> {
    let SplitArguments {
        parts,
        done,
        learned,
        left,
    } = arguments;
    Ok(Division {
        parts: parts.into_iter().map(new_work).collect::<Result<_, _>>()?,
        note: Handoff {
            done: prose("done", &done)?,
            learned: optional("learned", learned)?,
            left: optional("left", left)?,
        },
    })
}

fn reply(arguments: ReplyArguments) -> Result<Reply, CallProblem> {
    let ruling = arguments
        .decision
        .map(|decision| {
            Ok::<_, CallProblem>(Ruling {
                decided: text("decided", Line::parse(&decision.decided))?,
                why: prose("why", &decision.why)?,
                considered: lines("considered", decision.considered, Line::parse)?,
            })
        })
        .transpose()?;
    let proposes = ruling.is_some();
    Ok(Reply {
        text: prose("text", &arguments.text)?,
        ruling,
        drafts: arguments
            .drafts
            .unwrap_or_default()
            .into_iter()
            .map(|draft| proposed_draft(draft, proposes))
            .collect::<Result<_, _>>()?,
        filing: arguments.file_under.map(chat_filing).transpose()?,
        settling: arguments.settled.map(settling).transpose()?,
    })
}

fn settling(settled: SettledArgument) -> Result<Settling, CallProblem> {
    Ok(Settling {
        item: name("item", ItemName::parse(&settled.item))?,
        decided: text("decided", Line::parse(&settled.decided))?,
        told: prose("told", &settled.told)?,
        lines: lines("lines", settled.lines, Line::parse)?,
    })
}

fn chat_filing(file_under: FileUnderArgument) -> Result<ChatFiling, CallProblem> {
    match file_under.title {
        Some(title) => Ok(ChatFiling::New(
            Title::parse(&title).map_err(CallProblem::Title)?,
        )),
        None => Err(CallProblem::FileUnder),
    }
}

fn reported(arguments: StatusArguments) -> Result<StatusSaid, CallProblem> {
    let StatusArguments { phase, line, issue } = arguments;
    Ok(StatusSaid {
        source: StatusSource::Reported,
        phase: Phase::named(&phase).ok_or(CallProblem::Phase(phase))?,
        line: text("line", Line::parse(&line))?,
        issue: issue
            .filter(|raw| !raw.trim().is_empty())
            .map(|raw| text("issue", Line::parse(&raw)))
            .transpose()?,
    })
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
        STATUS => Ok(AgentCall::Status(reported(read(arguments)?)?)),
        SUBMIT => submit_call(arguments),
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
            let ReleaseArguments { why, base_missing } = read(arguments)?;
            Ok(AgentCall::Release {
                why: prose("why", &why)?,
                base_missing,
            })
        }
        SPLIT => Ok(AgentCall::Split(division(read(arguments)?)?)),
        SUGGEST => Ok(AgentCall::Suggest(Box::new(new_work(read(arguments)?)?))),
        REPLY => Ok(AgentCall::Reply(reply(read(arguments)?)?)),
        READ_REPO => {
            let ReadRepoArguments { repo } = read(arguments)?;
            Ok(AgentCall::ReadRepo(text(
                "repo",
                RepoName::parse(repo.trim()),
            )?))
        }
        RECALL => parse_recall(arguments),
        LEARN => parse_learn(arguments),
        CONFIRM_ENTRY => {
            let (name, confirmed_by) = parse_entry_ref(arguments)?;
            Ok(AgentCall::ConfirmEntry { name, confirmed_by })
        }
        RETIRE_ENTRY => {
            let (name, confirmed_by) = parse_entry_ref(arguments)?;
            Ok(AgentCall::RetireEntry { name, confirmed_by })
        }
        unknown => Err(CallProblem::UnknownTool(unknown.to_owned())),
    }
}

fn parse_entry_ref(
    arguments: Map<String, Value>,
) -> Result<(EntryName, Option<CommitId>), CallProblem> {
    let EntryRefArguments {
        name: raw,
        confirmed_by,
    } = read(arguments)?;
    Ok((
        name("name", EntryName::parse(raw.trim()))?,
        optional_commit("confirmed_by", confirmed_by)?,
    ))
}

fn parse_recall(arguments: Map<String, Value>) -> Result<AgentCall, CallProblem> {
    let RecallArguments { query, limit } = read(arguments)?;
    let limit = limit
        .unwrap_or(DEFAULT_RECALL_LIMIT)
        .clamp(1, MAX_RECALL_LIMIT);
    Ok(AgentCall::Recall {
        query: prose("query", &query)?,
        limit,
    })
}

fn parse_learn(arguments: Map<String, Value>) -> Result<AgentCall, CallProblem> {
    let arguments: LearnArguments = read(arguments)?;
    let kind = match arguments.kind {
        EntryKindArgument::Decision => EntryKind::Decision,
        EntryKindArgument::Feature => EntryKind::Feature,
        EntryKindArgument::Lesson => EntryKind::Lesson,
        EntryKindArgument::Repo => EntryKind::Repo,
    };
    Ok(AgentCall::Learn(BrainLearn {
        name: name("name", EntryName::parse(arguments.name.trim()))?,
        kind,
        text: prose("text", &arguments.text)?,
        repos: lines("repos", arguments.repos, RepoName::parse)?,
        paths: lines("paths", arguments.paths, Line::parse)?,
        tags: names("tags", arguments.tags, Tag::parse)?
            .into_iter()
            .collect(),
        links: lines("links", arguments.links, Line::parse)?,
        confirmed_by: optional_commit("confirmed_by", arguments.confirmed_by)?,
    }))
}

fn optional_commit(
    field: &'static str,
    raw: Option<String>,
) -> Result<Option<CommitId>, CallProblem> {
    raw.filter(|raw| !raw.trim().is_empty())
        .map(|raw| {
            CommitId::parse(raw.trim()).map_err(|problem| CallProblem::Commit { field, problem })
        })
        .transpose()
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

fn status_tool() -> Tool {
    tool(
        STATUS,
        "Say how it is going, in a phase and one line, each time you start something new or \
         something stops you. People read it next to the item. It does not renew your claim \
         and is not a handoff note: nothing is saved with it.",
        &[
            (
                PHASE,
                "Where you are: reading, building, checking, stuck or finishing.",
            ),
            ("line", "What you are doing now, in one line."),
        ],
        &[(
            "issue",
            "What is in your way, in one line. Leave it out when nothing is.",
        )],
    )
}

fn found(
    results: Option<Vec<ResultArgument>>,
    other_fault: Option<String>,
    small_differences: Option<Vec<SmallDifferenceArgument>>,
) -> Result<Option<Results>, CallProblem> {
    let other = optional("other_fault", other_fault)?;
    let small = small_differences
        .unwrap_or_default()
        .into_iter()
        .map(|given| {
            Ok(SmallDifference {
                screen: Line::parse(&given.screen).map_err(CallProblem::SmallDifference)?,
                what: Prose::parse(&given.what).map_err(CallProblem::SmallDifference)?,
            })
        })
        .collect::<Result<Vec<_>, CallProblem>>()?;
    let Some(given) = results else {
        return if other.is_none() && small.is_empty() {
            Ok(None)
        } else {
            Results::new(Vec::new(), other)
                .map(|results| Some(results.with_small(small)))
                .map_err(CallProblem::Results)
        };
    };
    let points = given
        .into_iter()
        .map(|result| {
            let finding = if result.passed {
                Finding::Passed
            } else {
                let said = |field, raw: Option<String>| {
                    optional(field, raw)?.ok_or(CallProblem::FailedWithoutWords(result.point))
                };
                Finding::Failed {
                    wrong: said("wrong", result.wrong)?,
                    to_do: said("to_do", result.to_do)?,
                }
            };
            Ok(PointResult {
                point: result.point,
                finding,
            })
        })
        .collect::<Result<Vec<_>, CallProblem>>()?;
    Results::new(points, other)
        .map(|results| Some(results.with_small(small)))
        .map_err(CallProblem::Results)
}

fn submit_call(arguments: Map<String, Value>) -> Result<AgentCall, CallProblem> {
    let SubmitArguments {
        summary,
        verdict,
        commit,
        evidence,
        points,
        results,
        other_fault,
        small_differences,
    } = read(arguments)?;
    let results = found(results, other_fault, small_differences)?;
    let points = points
        .unwrap_or_default()
        .iter()
        .map(|given| {
            Ok(PointAnswer {
                point: given.point,
                met: prose("met", &given.met)?,
                test: prose("test", &given.test)?,
            })
        })
        .collect::<Result<_, _>>()?;
    Ok(AgentCall::Submit {
        results,
        points,
        evidence: optional("evidence", evidence)?,
        summary: prose("summary", &summary)?,
        verdict: verdict.map(|verdict| match verdict {
            VerdictArgument::Pass => Verdict::Pass,
            VerdictArgument::Fail => Verdict::Fail,
        }),
        commit: commit
            .filter(|commit| !commit.trim().is_empty())
            .map(|commit| text("commit", Line::parse(&commit)))
            .transpose()?,
    })
}

fn submit_tool() -> Tool {
    tool(
        SUBMIT,
        "Hand in the item when its outcome is true, or your verdict when you are the verifier. \
             If the answer does not say otherwise, this ends your work: end your turn afterwards.",
        &[(
            "summary",
            "Builder: what is now true, and how you know. Verifier: the reason for each point.",
        )],
        &[
            (
                VERDICT,
                "Verifier only, and then it must be given: whether the outcome is true. It \
                     must be `pass` only if every point passed and no other fault is given. A \
                     builder leaves it out.",
            ),
            (
                "commit",
                "Builder only, for files you could not commit yourself: the subject line of \
                     the commit Plumage makes of every file that is changed or new and not \
                     ignored, worded as this repo words its commits. Without it, a submit with \
                     such files is refused.",
            ),
            (
                "evidence",
                "Builder only, when the default branch already makes the outcome true and you \
                     changed nothing: how you know, point by point. Without it, work that \
                     changes nothing is refused.",
            ),
            (
                RESULTS,
                "Verifier only: a result for each point under `Done when` or `The verifier will \
                     judge`, by its number: `passed`, and for one that failed `wrong` (what is \
                     wrong) and `to_do` (what the next builder is to do). A submit that leaves a \
                     point out is refused.",
            ),
            (
                OTHER_FAULT,
                "Verifier only: a fault that belongs to no point. Any makes the verdict `fail`.",
            ),
            (
                SMALL_DIFFERENCES,
                "Verifier only: what differs from the design on a screen, and is small: nothing \
                     is missing, unreadable, misleading, out of reach by keyboard or cut off, such \
                     as a shade or a gap. Leave out what needs no change, such as a difference \
                     that is fine either way. Give the `screen` and `what` for each. They are not \
                     faults: work with only these passes, and they are gathered in one follow-up \
                     item for the screen. Anything bigger is a fault.",
            ),
            (
                POINTS,
                "Builder only, when the item lists points the verifier will judge: an answer for \
                     each, by its number. A submit that leaves one out is refused.",
            ),
        ],
    )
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
        status_tool(),
        submit_tool(),
        tool(
            ASK,
            "Put one question to a person when you cannot go on without a decision: the answer \
             changes the result, and you cannot find it out yourself. Or explain the question that \
             `whoami` told you to explain. Write for someone who has not seen the code. Your files \
             are saved and the item waits for the person. This ends your work: end your turn \
             afterwards.",
            &[
                (
                    "question",
                    "One plain sentence, at most 150 characters, with no commit hashes or item ids.",
                ),
                (
                    "why_it_matters",
                    "One sentence: what hangs on it for the item, as the person would notice it. \
                     With `question`, at most 400 characters, or 4,000 when you explain a question.",
                ),
                (
                    "facts",
                    "What the person needs to choose, in plain words, at most 1,000 characters. Files, function names and API \
                     detail only when you explain a question to a person who wanted more context.",
                ),
            ],
            &[
                (
                    CHOICES,
                    "At most three answers you see, best first, each with what it would lead to. The \
                     person can still answer something else.",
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
            &[(
                BASE_MISSING,
                "True when you cannot do it only because what it builds on, such as a page it \
                 changes, is not on the default branch yet. That is not giving up: the item is \
                 kept from you until other work has ended, and no person is asked to allow it.",
            )],
        ),
        split_tool(),
        suggest_tool(),
        read_repo_tool(),
        reply_tool(),
        recall_tool(),
        learn_tool(),
        confirm_entry_tool(),
        retire_entry_tool(),
    ]
}

fn split_tool() -> Tool {
    tool(
        SPLIT,
        "Break the item into smaller work items when it is too big to do well in one go, and wait \
         for them. Either all of it happens or nothing does: the parts are put on the board, your \
         note is saved, your files are saved and the item is given back. It comes back to a plume \
         once its parts are done, and goes on from your files. Each part has a `name` \
         (lowercase-with-dashes), a `title`, an `outcome` that can be checked, and `checks`, unless \
         its repo has default ones; it may name other parts or any item on the board in `needs`. \
         This ends your work: end your turn afterwards.",
        &[
            (
                PARTS,
                "The work items to split into, in the order to do them. Each has a `name`, a \
                 `title`, an `outcome`, and may have `why`, `checks`, `paths`, `out_of_scope`, \
                 `needs`, `repo`, `reads` and `tags`. Without a `repo` it is about yours.",
            ),
            ("done", "What is finished so far."),
        ],
        &[
            (
                "learned",
                "What whoever carries on should know and could not see from the files.",
            ),
            ("left", "What still has to be done once the parts are done."),
        ],
    )
}

fn suggest_tool() -> Tool {
    tool(
        SUGGEST,
        "Propose one more work item you saw is needed but that is not yours to do. It is put on the \
         board, and no plume takes it until a person allows it. You keep your item and go on with it. \
         Give a `name` (lowercase-with-dashes), a `title`, an `outcome` that can be checked, and \
         `checks`, unless its repo has default ones.",
        &[
            ("name", "Lowercase words joined by hyphens."),
            ("title", "One line saying what it is."),
            (
                "outcome",
                "One sentence saying what is true once it is done.",
            ),
        ],
        &[
            ("why", "Why it is needed."),
            (CHECKS, "Commands that pass once it is done."),
            (PATHS, "Files or folders it is about."),
            (OUT_OF_SCOPE, "What it must leave alone."),
            (NEEDS, "Names of items that must be done first."),
            ("repo", "The one repo it changes."),
            (READS, "Other repos to read beside its own."),
            (
                TAGS,
                "Lowercase words joined by hyphens that say what it touches.",
            ),
        ],
    )
}

fn recall_tool() -> Tool {
    let properties = Map::from_iter([
        (
            "query".to_owned(),
            json!({
                "type": "string",
                "description": "What to look for: paths, repos, tags, or plain words."
            }),
        ),
        (
            "limit".to_owned(),
            json!({
                "type": "integer",
                "minimum": 1,
                "maximum": 50,
                "description": "Most entries to return (default 10)."
            }),
        ),
    ]);
    let schema = Map::from_iter([
        ("type".to_owned(), json!("object")),
        ("properties".to_owned(), Value::Object(properties)),
        ("required".to_owned(), json!(["query"])),
        ("additionalProperties".to_owned(), json!(false)),
    ]);
    Tool::new(
        RECALL,
        "Search the project brain for lasting knowledge: decisions, features, lessons and repos. \
         Use it before exploring code or a repo you do not know, even if your brief listed no \
         entries. Exact repo, tag and path matches rank first, then keywords and meaning. Does \
         not end your work.",
        Arc::new(schema),
    )
}

fn learn_tool() -> Tool {
    let strings = |description: &str| json!({"type": "array", "items": {"type": "string"}, "description": description});
    let properties = Map::from_iter([
        (
            "name".to_owned(),
            json!({
                "type": "string",
                "description": "Entry slug, such as `tokens-rotate-weekly`. Use an existing name \
                                to update or fix it."
            }),
        ),
        (
            "kind".to_owned(),
            json!({
                "type": "string",
                "enum": ["decision", "feature", "lesson", "repo"],
                "description": "What kind of entry this is."
            }),
        ),
        (
            "text".to_owned(),
            json!({
                "type": "string",
                "description": "One concise fact, decision, feature or lesson, at most 600 \
                                characters. Split larger topics and link them with `[[name]]`."
            }),
        ),
        (
            "repos".to_owned(),
            strings(
                "Repos this entry covers. Builders and verifiers may leave it out to use the \
                     item's repo.",
            ),
        ),
        (
            "paths".to_owned(),
            strings(
                "Paths in those repos this entry covers, used to flag it stale when they \
                     change.",
            ),
        ),
        (
            "tags".to_owned(),
            strings("Lowercase hyphenated tags for matching briefs and searches."),
        ),
        (
            "links".to_owned(),
            strings("Names of related brain entries."),
        ),
        (
            "confirmed_by".to_owned(),
            json!({
                "type": "string",
                "description": "40-character commit SHA confirming this entry. Builders and \
                                verifiers may leave it out; designers pass HEAD of the repo they \
                                read."
            }),
        ),
    ]);
    let schema = Map::from_iter([
        ("type".to_owned(), json!("object")),
        ("properties".to_owned(), Value::Object(properties)),
        ("required".to_owned(), json!(["name", "kind", "text"])),
        ("additionalProperties".to_owned(), json!(false)),
    ]);
    Tool::new(
        LEARN,
        "Write one small fact to the brain, in a sentence or two, linked to related entries; \
         several facts are several entries, never a summary. Update the entry that holds a fact \
         instead of adding another. Use it for what the next session would otherwise find out \
         again, not for progress or what the code already says. 600 characters is a ceiling. Does \
         not end your work.",
        Arc::new(schema),
    )
}

fn confirm_entry_tool() -> Tool {
    tool(
        CONFIRM_ENTRY,
        "Confirm that an existing (often stale) brain entry is still true at the current commit, \
         clearing its stale flag. Does not end your work.",
        &[(
            "name",
            "The entry's slug name, as shown in your brief or `recall`.",
        )],
        &[(
            "confirmed_by",
            "40-character commit SHA confirming it. Builders and verifiers may leave it out.",
        )],
    )
}

fn retire_entry_tool() -> Tool {
    tool(
        RETIRE_ENTRY,
        "Retire a brain entry that is no longer true so it stops appearing in briefs and \
         searches. Does not end your work.",
        &[(
            "name",
            "The entry's slug name, as shown in your brief or `recall`.",
        )],
        &[(
            "confirmed_by",
            "40-character commit SHA at which it stopped being true. Builders and verifiers may \
             leave it out.",
        )],
    )
}

fn read_repo_tool() -> Tool {
    tool(
        READ_REPO,
        "Designer only: check out one of the repos your roost holds, at its latest default \
         branch, to read. `whoami` lists them. Returns its folder. Nothing you change there is \
         kept. It does not end your work.",
        &[("repo", "The repo's name, as `whoami` lists it.")],
        &[],
    )
}

fn reply_tool() -> Tool {
    tool(
        REPLY,
        "Designer only: answer in your work's chat, once, in `text`, as a colleague would. You \
         may propose one decision and the work items that carry it out; a person accepts or \
         discards them. This ends your work: end your turn afterwards.",
        &[(
            "text",
            "Your answer as a colleague would say it: a few plain sentences, answer first, at \
             most one question, no headings, lists, tables, file names or ids unless asked, and \
             never a placeholder. At most 1,200 characters, or 4,000 when the person asked for \
             more detail.",
        )],
        &[
            (
                DECISION,
                "A decision to propose: `decided` in one line, `why`, and `considered`, the \
                 ways weighed and not taken.",
            ),
            (
                DRAFTS,
                "Work items to propose. Each has a `name` (lowercase-with-dashes), a `title`, \
                 an `outcome` that can be checked, and may have `why`, `checks` (commands only: \
                 the repo's own checks always run too), `judge` (what the verifier must judge \
                 by reading, which no command can check; a sentence in `checks` is refused), \
                 `paths`, `out_of_scope`, `needs` (names of other items) and `tags`. Each names \
                 in `repo` the one repo it changes, and in `reads` other repos to read beside \
                 it. Set `priority` to true only when the person asked for the work to be \
                 expedited: priority work is taken, verified and merged before the rest. Work that crosses repos is one item per repo, linked \
                 with `needs`. Without a `decision`, each names the decision it carries out in \
                 `carries_out`.",
            ),
            (
                FILE_UNDER,
                "Only when your brief says the message starts a thread: \
                 its `title`, a short label, and your answer with it.",
            ),
            (
                SETTLED,
                "Only once the person clearly decided what waits on them about an item: the \
                 `item`, `decided` (the decision in a few words), `told` (the conclusion and its \
                 reasons, which the builder gets as the answer or as its next note) and `lines` \
                 (spec lines the answer adds, only for a question). Its question is answered, or \
                 work builders gave back goes on. Leave it out while the matter is still open.",
            ),
        ],
    )
}

fn parts_schema(meaning: &str) -> Value {
    let lines = json!({"type": "array", "items": {"type": "string"}});
    let items = json!({
        "type": "object",
        "properties": {
            "name": {"type": "string"},
            "title": {"type": "string"},
            "outcome": {"type": "string"},
            "why": {"type": "string"},
            "repo": {"type": "string"},
            "tags": lines,
            "checks": lines,
            "paths": lines,
            "out_of_scope": lines,
            "reads": lines,
            "needs": lines,
        },
        "required": ["name", "title", "outcome"],
        "additionalProperties": false,
    });
    json!({"type": "array", "items": items, "description": meaning})
}

fn answers_schema(properties: &[(&str, Value)], required: &[&str], meaning: &str) -> Value {
    let properties: Map<String, Value> = properties
        .iter()
        .map(|(name, schema)| ((*name).to_owned(), schema.clone()))
        .collect();
    let items = json!({
        "type": "object",
        "properties": properties,
        "required": required,
        "additionalProperties": false,
    });
    json!({"type": "array", "items": items, "description": meaning})
}

fn results_schema(meaning: &str) -> Value {
    answers_schema(
        &[
            (
                "point",
                json!({"type": "integer", "description": "The point's number."}),
            ),
            ("passed", json!({"type": "boolean"})),
            (
                "wrong",
                json!({"type": "string", "description": "What is wrong, when it failed."}),
            ),
            (
                "to_do",
                json!({"type": "string", "description": "What to do, when it failed."}),
            ),
        ],
        &["point", "passed"],
        meaning,
    )
}

fn small_differences_schema(meaning: &str) -> Value {
    answers_schema(
        &[
            (
                "screen",
                json!({"type": "string", "description": "The screen it is on."}),
            ),
            (
                "what",
                json!({"type": "string", "description": "What differs, and what it should be."}),
            ),
        ],
        &["screen", "what"],
        meaning,
    )
}

fn points_schema(meaning: &str) -> Value {
    answers_schema(
        &[
            (
                "point",
                json!({"type": "integer", "description": "The point's number."}),
            ),
            (
                "met",
                json!({"type": "string", "description": "How the work meets it."}),
            ),
            (
                "test",
                json!({"type": "string", "description": "The test that shows it, or why there is none."}),
            ),
        ],
        &["point", "met", "test"],
        meaning,
    )
}

fn field_schema(field: &str, meaning: &str) -> Value {
    match field {
        TAGS | READS | CHECKS | PATHS | OUT_OF_SCOPE | NEEDS => {
            json!({"type": "array", "items": {"type": "string"}, "description": meaning})
        }
        PHASE => {
            let phases: Vec<&str> = Phase::ALL.iter().map(|phase| phase.name()).collect();
            json!({"type": "string", "enum": phases, "description": meaning})
        }
        VERDICT => {
            json!({"type": "string", "enum": ["pass", "fail"], "description": meaning})
        }
        BASE_MISSING => json!({"type": "boolean", "description": meaning}),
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
        RESULTS => results_schema(meaning),
        SMALL_DIFFERENCES => small_differences_schema(meaning),
        POINTS => points_schema(meaning),
        PARTS => parts_schema(meaning),
        DECISION => {
            let lines = json!({"type": "array", "items": {"type": "string"}});
            json!({
                "type": "object",
                "properties": {
                    "decided": {"type": "string"},
                    "why": {"type": "string"},
                    "considered": lines,
                },
                "required": ["decided", "why"],
                "additionalProperties": false,
                "description": meaning,
            })
        }
        DRAFTS => {
            let lines = json!({"type": "array", "items": {"type": "string"}});
            let items = json!({
                "type": "object",
                "properties": {
                    "name": {"type": "string"},
                    "title": {"type": "string"},
                    "outcome": {"type": "string"},
                    "why": {"type": "string"},
                    "carries_out": {"type": "string"},
                    "repo": {"type": "string"},
                    "tags": lines,
                    "checks": lines,
                    "paths": lines,
                    "out_of_scope": lines,
                    "judge": lines,
                    "reads": lines,
                    "needs": lines,
                    "priority": {"type": "boolean"},
                },
                "required": ["name", "title", "outcome"],
                "additionalProperties": false,
            });
            json!({"type": "array", "items": items, "description": meaning})
        }
        FILE_UNDER => json!({
            "type": "object",
            "properties": {
                "title": {"type": "string"},
            },
            "additionalProperties": false,
            "description": meaning,
        }),
        SETTLED => json!({
            "type": "object",
            "properties": {
                "item": {"type": "string"},
                "decided": {"type": "string"},
                "told": {"type": "string"},
                "lines": {"type": "array", "items": {"type": "string"}},
            },
            "required": ["item", "decided", "told"],
            "additionalProperties": false,
            "description": meaning,
        }),
        _ => json!({"type": "string", "description": meaning}),
    }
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
            let schema = field_schema(field, meaning);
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
    use plumage_kernel::{ChatFiling, Phase, Title, Verdict};
    use serde_json::{Map, Value, json};

    fn object(value: Value) -> Map<String, Value> {
        serde_json::from_value(value).unwrap()
    }

    #[test]
    fn every_tool_accepts_its_required_fields() {
        for tool in definitions() {
            let needed = tool.input_schema["required"].as_array().unwrap();
            let properties = tool.input_schema["properties"].as_object().unwrap();
            let arguments = needed
                .iter()
                .map(|field| {
                    let field = field.as_str().unwrap();
                    let first = &properties[field]["enum"][0];
                    let value = match properties[field]["type"].as_str() {
                        _ if !first.is_null() => first.clone(),
                        Some("array") => json!([]),
                        _ => json!("text"),
                    };
                    (field.to_owned(), value)
                })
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
    fn a_release_says_whether_what_the_item_builds_on_is_missing() {
        let release = |arguments: Value| match parse("release", object(arguments)) {
            Ok(AgentCall::Release { base_missing, .. }) => base_missing,
            other => panic!("expected a release: {other:?}"),
        };
        assert!(!release(json!({"why": "Too hard."})));
        assert!(release(json!({"why": "No page.", "base_missing": true})));
    }

    #[test]
    fn recall_and_learn_say_when_to_use_them_and_ask_for_one_small_fact() {
        let described = |name: &str| {
            definitions()
                .into_iter()
                .find(|tool| tool.name == name)
                .unwrap()
                .description
                .unwrap()
                .to_string()
        };
        let recall = described("recall");
        assert!(
            recall.contains("before exploring code or a repo you do not know"),
            "{recall}"
        );
        let learn = described("learn");
        for told in [
            "one small fact",
            "never a summary",
            "Update the entry that holds a fact",
            "600 characters is a ceiling",
        ] {
            assert!(learn.contains(told), "{told:?} missing from {learn}");
        }
    }

    #[test]
    fn a_plume_reports_its_status_with_a_phase_a_line_and_maybe_an_issue() {
        let said = |arguments| parse("status", object(arguments));
        let AgentCall::Status(plain) =
            said(json!({"phase": "building", "line": "Writing the job."})).unwrap()
        else {
            panic!("not a status");
        };
        assert_eq!((plain.phase, plain.issue), (Phase::Building, None));
        let AgentCall::Status(stuck) = said(
            json!({"phase": "stuck", "line": "Waiting on a fixture.", "issue": "It is gone."}),
        )
        .unwrap() else {
            panic!("not a status");
        };
        assert_eq!(stuck.issue.unwrap().as_str(), "It is gone.");
        assert!(matches!(
            said(json!({"phase": "dozing", "line": "x"})),
            Err(CallProblem::Phase(_))
        ));
        assert!(said(json!({"phase": "reading", "line": " "})).is_err());
    }

    #[test]
    fn brain_tools_parse_and_validate_arguments() {
        let AgentCall::Recall { query, limit } = parse(
            "recall",
            object(json!({"query": "token rotation", "limit": 200})),
        )
        .unwrap() else {
            panic!("not a recall");
        };
        assert_eq!(query.as_str(), "token rotation");
        assert_eq!(limit, 50);

        let sha = "a".repeat(40);
        let AgentCall::Learn(learn) = parse(
            "learn",
            object(json!({
                "name": "tokens-rotate",
                "kind": "lesson",
                "text": "Tokens rotate weekly.",
                "repos": ["plumage"],
                "paths": ["crates/auth"],
                "tags": ["auth"],
                "links": ["clock-port"],
                "confirmed_by": sha,
            })),
        )
        .unwrap() else {
            panic!("not a learn");
        };
        assert_eq!(learn.name.as_str(), "tokens-rotate");
        assert_eq!(learn.confirmed_by.unwrap().as_str(), sha);
        assert!(matches!(
            parse(
                "confirm_entry",
                object(json!({"name": "tokens-rotate", "confirmed_by": "bad"}))
            ),
            Err(CallProblem::Commit {
                field: "confirmed_by",
                ..
            })
        ));
        assert!(matches!(
            parse("retire_entry", object(json!({"name": "tokens-rotate"}))),
            Ok(AgentCall::RetireEntry { name, confirmed_by: None }) if name.as_str() == "tokens-rotate"
        ));
    }

    #[test]
    fn a_designer_reads_a_roost_repo_and_cannot_propose_one() {
        let AgentCall::ReadRepo(repo) =
            parse("read_repo", object(json!({"repo": "notes"}))).unwrap()
        else {
            panic!("not a read");
        };
        assert_eq!(repo.as_str(), "notes");
        assert!(parse("read_repo", object(json!({"repo": "Not A Repo!"}))).is_err());
        let arguments = json!({
            "text": "The billing repo holds this; add it?",
            "repos": [{"name": "billing", "remote": "git@example.com:acme/billing.git"}],
        });
        assert!(parse("reply", object(arguments)).is_err());
    }

    #[test]
    fn a_designer_proposes_a_decision_with_its_drafts() {
        let arguments = json!({
            "text": "Two ways; I would take the first.",
            "decision": {"decided": "Tokens live a day.", "why": "Leaks.", "considered": ["A week"]},
            "drafts": [{"name": "rotate", "title": "Rotate daily", "outcome": "No token lives longer.",
                        "checks": ["mise exec -- just test"], "judge": ["Reads well."],
                        "needs": ["clock"]}],
        });
        let AgentCall::Reply(reply) = parse("reply", object(arguments)).unwrap() else {
            panic!("not a reply");
        };
        assert_eq!(reply.ruling.unwrap().considered.len(), 1);
        assert_eq!(reply.drafts[0].needs.len(), 1);
        assert_eq!(reply.drafts[0].judge[0].as_str(), "Reads well.");
        assert_eq!(reply.drafts[0].checks.len(), 1);
        let without = json!({
            "text": "Here.",
            "drafts": [{"name": "rotate", "title": "Rotate daily", "outcome": "Done."}],
        });
        assert!(matches!(
            parse("reply", object(without)),
            Err(CallProblem::NoDecision(_))
        ));
        let carried = json!({
            "text": "Here.",
            "drafts": [{"name": "rotate", "title": "Rotate daily", "outcome": "Done.",
                        "carries_out": "tokens-d2"}],
        });
        let AgentCall::Reply(reply) = parse("reply", object(carried)).unwrap() else {
            panic!("not a reply");
        };
        assert_eq!(reply.drafts[0].decision.to_string(), "tokens-d2");
        let named = json!({"text": "New.", "file_under": {"title": "Dark mode"}});
        let AgentCall::Reply(reply) = parse("reply", object(named)).unwrap() else {
            panic!("not a reply");
        };
        assert_eq!(
            reply.filing,
            Some(ChatFiling::New(Title::parse("Dark mode").unwrap()))
        );
        assert!(matches!(
            parse("reply", object(json!({"text": "x", "file_under": {}}))),
            Err(CallProblem::FileUnder)
        ));
        assert!(matches!(
            parse(
                "reply",
                object(json!({"text": "x", "file_under": {"work": "store"}}))
            ),
            Err(CallProblem::Arguments(_))
        ));
        for (bad, problem) in [
            (
                json!({"text": "x", "drafts": [{"name": "Bad Name", "title": "t", "outcome": "o", "carries_out": "a-d1"}]}),
                "Name",
            ),
            (
                json!({"text": "x", "drafts": [{"name": "a", "title": " ", "outcome": "o", "carries_out": "a-d1"}]}),
                "Title",
            ),
        ] {
            let failed = parse("reply", object(bad)).unwrap_err();
            let named = match failed {
                CallProblem::Name { .. } => "Name",
                CallProblem::Title(_) => "Title",
                CallProblem::UnknownTool(_)
                | CallProblem::Arguments(_)
                | CallProblem::Text { .. }
                | CallProblem::Choices(_)
                | CallProblem::Phase(_)
                | CallProblem::Commit { .. }
                | CallProblem::NoDecision(_)
                | CallProblem::Results(_)
                | CallProblem::SmallDifference(_)
                | CallProblem::FailedWithoutWords(_)
                | CallProblem::FileUnder => "other",
            };
            assert_eq!(named, problem);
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
                    "choices": vec![json!({"choice": "y", "leads_to": "z"}); 4]}),
                "at most 3 choices",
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
    fn evidence_is_read_from_its_own_field_and_blank_evidence_is_none() {
        for (arguments, expected) in [
            (json!({"summary": "x"}), None),
            (json!({"summary": "x", "evidence": "  "}), None),
            (
                json!({"summary": "x", "evidence": "Merged."}),
                Some("Merged."),
            ),
        ] {
            let call = parse("submit", object(arguments)).unwrap();
            assert!(matches!(
                call,
                AgentCall::Submit { evidence, .. }
                    if evidence.as_ref().map(plumage_kernel::Prose::as_str) == expected
            ));
        }
    }

    #[test]
    fn a_submit_carries_an_answer_for_each_point() {
        let arguments = json!({
            "summary": "x",
            "points": [
                {"point": 2, "met": "It lasts.", "test": "token_lasts"},
                {"point": 1, "met": "Revoked.", "test": "none: nothing to run"},
            ],
        });
        let AgentCall::Submit { points, .. } = parse("submit", object(arguments)).unwrap() else {
            panic!("expected a submit");
        };
        let points: Vec<_> = points
            .iter()
            .map(|answer| (answer.point, answer.met.as_str(), answer.test.as_str()))
            .collect();
        assert_eq!(
            points,
            [
                (2, "It lasts.", "token_lasts"),
                (1, "Revoked.", "none: nothing to run")
            ]
        );
        let AgentCall::Submit { points, .. } =
            parse("submit", object(json!({"summary": "x"}))).unwrap()
        else {
            panic!("expected a submit");
        };
        assert_eq!(points.len(), 0);
    }

    #[test]
    fn a_submit_carries_a_result_for_each_point_and_a_fault_beside_them() {
        let arguments = json!({
            "summary": "x",
            "verdict": "fail",
            "results": [
                {"point": 2, "passed": false, "wrong": "No clock.", "to_do": "Read it."},
                {"point": 1, "passed": true},
            ],
            "other_fault": "The docs are stale.",
        });
        let AgentCall::Submit { results, .. } = parse("submit", object(arguments)).unwrap() else {
            panic!("expected a submit");
        };
        let results = results.unwrap();
        assert_eq!(results.failed(), [2]);
        assert_eq!(results.points().len(), 2);
        assert_eq!(
            results.other().map(plumage_kernel::Prose::as_str),
            Some("The docs are stale.")
        );
        let AgentCall::Submit { results, .. } =
            parse("submit", object(json!({"summary": "x"}))).unwrap()
        else {
            panic!("expected a submit");
        };
        assert_eq!(results, None);
        let AgentCall::Submit { results, .. } = parse(
            "submit",
            object(json!({"summary": "x", "other_fault": "Broken."})),
        )
        .unwrap() else {
            panic!("expected a submit");
        };
        assert_eq!(results.unwrap().verdict(), Verdict::Fail);
    }

    #[test]
    fn a_submit_carries_small_differences_that_do_not_change_the_verdict() {
        let arguments = json!({
            "summary": "x",
            "verdict": "pass",
            "results": [{"point": 1, "passed": true}],
            "small_differences": [
                {"screen": "Under way", "what": "The gap is 8, not 12."},
            ],
        });
        let AgentCall::Submit { results, .. } = parse("submit", object(arguments)).unwrap() else {
            panic!("expected a submit");
        };
        let results = results.unwrap();
        assert_eq!(results.verdict(), Verdict::Pass);
        assert_eq!(results.small().len(), 1);
        let alone = json!({
            "summary": "x",
            "small_differences": [{"screen": "Planned", "what": "Grey, not black."}],
        });
        let AgentCall::Submit { results, .. } = parse("submit", object(alone)).unwrap() else {
            panic!("expected a submit");
        };
        assert_eq!(results.unwrap().small().len(), 1);
        let blank = json!({"summary": "x", "small_differences": [{"screen": " ", "what": "x"}]});
        let problem = parse("submit", object(blank)).unwrap_err().to_string();
        assert!(
            problem.contains("`small_differences` is wrong"),
            "{problem}"
        );
    }

    #[test]
    fn a_wrong_result_for_a_point_says_what_is_wrong() {
        for (result, part) in [
            (
                json!({"point": 1, "passed": false}),
                "point 1 failed, so it needs `wrong` and `to_do`",
            ),
            (
                json!({"point": 1, "passed": false, "wrong": "x"}),
                "point 1 failed, so it needs `wrong` and `to_do`",
            ),
            (
                json!({"point": 1, "passed": false, "wrong": " ", "to_do": "y"}),
                "point 1 failed",
            ),
            (json!({"point": 1}), "missing field `passed`"),
        ] {
            let arguments = json!({"summary": "x", "results": [result]});
            let problem = parse("submit", object(arguments)).unwrap_err().to_string();
            assert!(problem.contains(part), "{problem}");
        }
        let twice = json!({"summary": "x", "results": [
            {"point": 1, "passed": true},
            {"point": 1, "passed": true},
        ]});
        let problem = parse("submit", object(twice)).unwrap_err().to_string();
        assert!(
            problem.contains("point 1 has more than one result"),
            "{problem}"
        );
    }

    #[test]
    fn a_wrong_answer_for_a_point_says_what_is_wrong() {
        for (point, part) in [
            (json!({"point": 1, "met": "x"}), "missing field `test`"),
            (
                json!({"point": 1, "met": " ", "test": "x"}),
                "`met` is wrong",
            ),
            (
                json!({"point": 1, "met": "x", "test": ""}),
                "`test` is wrong",
            ),
            (
                json!({"point": "one", "met": "x", "test": "y"}),
                "invalid type",
            ),
        ] {
            let arguments = json!({"summary": "x", "points": [point]});
            let problem = parse("submit", object(arguments)).unwrap_err().to_string();
            assert!(problem.contains(part), "{problem}");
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
