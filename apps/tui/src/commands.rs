use std::error::Error;
use std::process::ExitCode;

use plumage_client_app::{
    BoardActions, BoardApi, BoardView, Brief, Card, CheckReport, ClaimAction, Draft, Judgement,
    Links, Submission,
};
use plumage_kernel::{ItemName, Title};

use crate::detail::item_text;
use crate::{AddArgs, BoardCommand};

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

fn say<E: Error>(result: Result<String, E>) -> ExitCode {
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
    view.columns
        .iter()
        .flat_map(|column| {
            let heading = format!("{} ({})\n", column.kind.heading(), column.cards.len());
            let cards = column.cards.iter().map(|card| {
                let holder = card
                    .holder()
                    .map_or_else(|| "unclaimed".to_owned(), ToString::to_string);
                format!(
                    "  {:<28} {:<14} {}\n      {}\n",
                    card.name.as_str(),
                    holder,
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
        },
        links: Links {
            parent: args.parent,
            needs: args.needs,
            reworks: args.reworks,
            decision: args.decision,
        },
    }
}

pub async fn run<A: BoardApi>(api: &A, command: BoardCommand) -> ExitCode {
    let actions = BoardActions { api };
    match command {
        BoardCommand::Board => match actions.load().await {
            Ok(view) => {
                print!("{}", board_text(&view));
                ExitCode::SUCCESS
            }
            Err(error) => {
                eprintln!("plumage: {}", report(&error));
                ExitCode::FAILURE
            }
        },
        BoardCommand::Show { name } => match actions.show(&name).await {
            Ok(item) => {
                print!("{}", item_text(&item));
                ExitCode::SUCCESS
            }
            Err(error) => {
                eprintln!("plumage: {}", report(&error));
                ExitCode::FAILURE
            }
        },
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
        } => {
            let submission = Submission {
                summary,
                final_commit: commit,
            };
            let submitted = actions.submit(&name, &plume, &submission).await;
            say(submitted.map(|()| format!("submitted {name}; its checks come next")))
        }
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
            let judged = actions.judge(&name, &plume, &judgement).await;
            say(judged.map(|rework| match rework {
                Some(rework) => format!("{name} closed; {rework} will put the work right"),
                None => format!("{name} closed"),
            }))
        }
        BoardCommand::Allow { name } => finish(actions.allow(&name).await, "allowed"),
    }
}
