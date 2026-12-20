use std::error::Error;
use std::process::ExitCode;

use plumage_client_app::{
    BoardActions, BoardApi, BoardView, Brief, Card, CardLinks, CheckReport, ClaimAction,
    DesignActions, DesignApi, Draft, ItemChanges, Judgement, Links, Submission,
};
use plumage_kernel::{
    AnswerText, CommitId, ItemEdit, ItemField, ItemName, PlumeName, Prose, QuestionId, Remark,
    Ruling, Title,
};

use crate::detail::item_text;
use crate::questions::questions_text;
use crate::{AddArgs, BoardCommand, CurateCommand, EditArgs, Listed};

pub fn report(error: &dyn Error) -> String {
    let mut text = error.to_string();
    let mut source = error.source();
    while let Some(cause) = source {
        text.push_str(": ");
        text.push_str(&cause.to_string());
        source = cause.source();
    }
    text
}

fn finish<E: Error>(result: Result<Card, E>, verb: &str) -> ExitCode {
    say(result.map(|card| format!("{verb} {}", card.name)))
}

fn report_text(name: &ItemName, report: &CheckReport) -> String {
    match (&report.verification, report.passed) {
        (Some(verification), _) => format!("{name} is built; {verification} is next"),
        (None, true) => format!("{name} is built"),
        (None, false) => format!(
            "{name} failed its checks, {} in a row now; it can be submitted again",
            report.failed_tries
        ),
    }
}

pub fn print<E: Error>(result: Result<String, E>) -> ExitCode {
    match result {
        Ok(text) => {
            print!("{text}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("plumage: {}", report(&error));
            ExitCode::FAILURE
        }
    }
}

pub fn say<E: Error>(result: Result<String, E>) -> ExitCode {
    match result {
        Ok(text) => {
            println!("{text}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("plumage: {}", report(&error));
            ExitCode::FAILURE
        }
    }
}

pub fn board_text(view: &BoardView) -> String {
    let waiting = (!view.waiting.cards.is_empty()).then_some(&view.waiting);
    waiting
        .into_iter()
        .chain(&view.columns)
        .flat_map(|column| {
            let heading = format!("{} ({})\n", column.kind.heading(), column.cards.len());
            let cards = column.cards.iter().map(|card| {
                let links = view.links.get(&card.name).map(CardLinks::lines);
                let links: String = links
                    .into_iter()
                    .flatten()
                    .map(|link| ["      ", link.as_str(), "\n"].concat())
                    .collect();
                format!(
                    "  {:<28} {:<14} {}\n      {}\n{links}",
                    card.name.as_str(),
                    card.hands(),
                    card.when(view.now),
                    card.subtitle()
                )
            });
            std::iter::once(heading).chain(cards)
        })
        .collect()
}

fn draft(args: AddArgs, title: Title) -> Draft {
    Draft {
        name: args.name,
        title,
        verifies: args.verifies,
        tags: args.tags,
        brief: Brief {
            outcome: args.outcome,
            why: args.why,
            repo: args.repo,
            base_commit: args.base_commit,
            paths: args.paths,
            out_of_scope: args.out_of_scope,
            checks: args.checks,
            judge: args.judge,
            reads: args.reads,
        },
        links: Links {
            parent: args.parent,
            needs: args.needs,
            reworks: args.reworks,
            decision: args.decision,
            decided_in: None,
        },
    }
}

pub fn named(person: Option<PlumeName>) -> PlumeName {
    let login = || std::env::var("USER").unwrap_or_default();
    person.unwrap_or_else(|| PlumeName::for_person(&login()))
}

async fn answer_question<A: BoardApi>(
    actions: &BoardActions<'_, A>,
    question: &QuestionId,
    person: &PlumeName,
    answer: &AnswerText,
) -> ExitCode {
    let answered = actions.answer(question, person, answer).await;
    say(answered.map(|answered| format!("answered {question}; {} can go on", answered.item)))
}

async fn want_more<A: BoardApi>(
    actions: &BoardActions<'_, A>,
    question: &QuestionId,
    person: &PlumeName,
    missing: Option<&Remark>,
) -> ExitCode {
    let wanted = actions.request_context(question, person, missing).await;
    say(wanted.map(|wanted| {
        let item = wanted.item;
        format!("{question} goes back to the plumes; the next one to take {item} explains it")
    }))
}

async fn submit<A: BoardApi>(
    actions: &BoardActions<'_, A>,
    name: &ItemName,
    plume: &PlumeName,
    summary: Prose,
    final_commit: Option<CommitId>,
) -> ExitCode {
    let submission = Submission {
        summary,
        final_commit,
    };
    let submitted = actions.submit(name, plume, &submission).await;
    say(submitted.map(|()| format!("submitted {name}; its checks come next")))
}

async fn judge<A: BoardApi>(
    actions: &BoardActions<'_, A>,
    name: &ItemName,
    plume: &PlumeName,
    judgement: &Judgement,
) -> ExitCode {
    let judged = actions.judge(name, plume, judgement).await;
    say(judged.map(|rework| match rework {
        Some(rework) => format!("{name} closed; {rework} will put the work right"),
        None => format!("{name} closed"),
    }))
}

async fn answer_as_decision<A: DesignApi>(
    api: &A,
    question: &QuestionId,
    person: &PlumeName,
    answer: &AnswerText,
    ruling: &Ruling,
) -> ExitCode {
    let decided = DesignActions { api }
        .decide_question(question, person, answer, ruling)
        .await;
    say(decided.map(|decided| {
        format!(
            "answered {question}; {} can go on, and {} records it in {}",
            decided.question.item, decided.decision.id, decided.thread
        )
    }))
}

pub async fn run<A: BoardApi + DesignApi>(api: &A, command: BoardCommand) -> ExitCode {
    let actions = BoardActions { api };
    match command {
        BoardCommand::Board => print(actions.load().await.map(|view| board_text(&view))),
        BoardCommand::Show { name } => {
            print(actions.show(&name).await.map(|item| item_text(&item)))
        }
        BoardCommand::Add(args) => match Title::parse(&args.title) {
            Ok(title) => finish(actions.add(&draft(*args, title)).await, "added"),
            Err(error) => {
                eprintln!("plumage: --title: {error}");
                ExitCode::FAILURE
            }
        },
        BoardCommand::Claim { name, plume } => {
            finish(actions.claim(&name, &plume).await, "claimed")
        }
        BoardCommand::Renew { name, plume } => finish(
            actions.act(&name, &plume, ClaimAction::Renew).await,
            "renewed",
        ),
        BoardCommand::Release {
            name,
            plume,
            reason,
        } => finish(
            actions
                .act(&name, &plume, ClaimAction::Release(reason.into()))
                .await,
            "released",
        ),
        BoardCommand::Submit {
            name,
            plume,
            summary,
            commit,
        } => submit(&actions, &name, &plume, summary, commit).await,
        BoardCommand::Done { name, plume } => {
            let reported = actions.report_checks_by_hand(&name, &plume, &[]).await;
            say(reported.map(|report| report_text(&name, &report)))
        }
        BoardCommand::ChecksFailed {
            name,
            plume,
            checks,
        } => {
            let reported = actions.report_checks_by_hand(&name, &plume, &checks).await;
            say(reported.map(|report| report_text(&name, &report)))
        }
        BoardCommand::Verdict {
            name,
            verdict,
            plume,
            reasons,
        } => {
            let judgement = Judgement {
                verdict: verdict.into(),
                reasons,
                commit: None,
            };
            judge(&actions, &name, &plume, &judgement).await
        }
        BoardCommand::Questions => print(
            actions
                .questions()
                .await
                .map(|questions| questions_text(&questions)),
        ),
        BoardCommand::Answer {
            question,
            answer,
            person,
            decide,
            why,
            considered,
        } => {
            let person = named(person);
            match (decide, why) {
                (Some(decided), Some(why)) => {
                    let ruling = Ruling {
                        decided,
                        why,
                        considered,
                    };
                    answer_as_decision(api, &question, &person, &answer, &ruling).await
                }
                (Some(_) | None, _) => answer_question(&actions, &question, &person, &answer).await,
            }
        }
        BoardCommand::MoreContext {
            question,
            missing,
            person,
        } => {
            let person = named(person);
            want_more(&actions, &question, &person, missing.as_ref()).await
        }
        BoardCommand::Allow { name } => finish(actions.allow(&name).await, "allowed"),
    }
}

pub async fn curate<A: BoardApi>(api: &A, command: CurateCommand) -> ExitCode {
    let actions = BoardActions { api };
    match command {
        CurateCommand::Withdraw {
            name,
            reason,
            person,
        } => finish(
            actions.withdraw(&name, &named(person), &reason).await,
            "withdrew",
        ),
        CurateCommand::Edit(args) => {
            let (name, person, changes) = changes(*args);
            say(actions
                .edit(&name, &named(person), &changes)
                .await
                .map(|edited| match edited.edit {
                    Some(edit) => format!("edited {}: {}", edited.card.name, changed(&edit)),
                    None => format!("{} already says that; nothing changed", edited.card.name),
                }))
        }
        CurateCommand::Delete { names } => say(actions
            .delete(&names)
            .await
            .map(|()| format!("deleted {}", joined(&names)))),
    }
}

fn joined<T: std::fmt::Display>(values: &[T]) -> String {
    values
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(", ")
}

fn changed(edit: &ItemEdit) -> String {
    let fields: Vec<&str> = edit
        .changes
        .iter()
        .map(|change| field_word(change.field))
        .collect();
    fields.join(", ")
}

pub fn field_word(field: ItemField) -> &'static str {
    match field {
        ItemField::Outcome => "outcome",
        ItemField::Checks => "checks",
        ItemField::Needs => "needs",
        ItemField::Paths => "paths",
        ItemField::OutOfScope => "out of scope",
        ItemField::Tags => "tags",
        ItemField::Reads => "repos to read",
        ItemField::Repo => "repo",
    }
}

fn replaced<T>(values: Vec<T>, cleared: &[Listed], field: Listed) -> Option<Vec<T>> {
    (cleared.contains(&field) || !values.is_empty()).then_some(values)
}

fn changes(args: EditArgs) -> (ItemName, Option<PlumeName>, ItemChanges) {
    let changes = ItemChanges {
        outcome: args.outcome,
        checks: replaced(args.checks, &args.clear, Listed::Checks),
        needs: replaced(args.needs, &args.clear, Listed::Needs),
        paths: replaced(args.paths, &args.clear, Listed::Paths),
        out_of_scope: replaced(args.out_of_scope, &args.clear, Listed::OutOfScope),
        tags: replaced(args.tags, &args.clear, Listed::Tags),
        reads: replaced(args.reads, &args.clear, Listed::Reads),
        repo: args.repo,
        give_back: args.give_back,
    };
    (args.name, args.person, changes)
}
