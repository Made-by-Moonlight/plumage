use std::error::Error;
use std::process::ExitCode;

use plumage_client_app::{
    BoardActions, BoardApi, BoardView, Brief, Card, ClaimAction, Draft, Links,
};
use plumage_kernel::Title;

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
    match result {
        Ok(card) => {
            println!("{verb} {}", card.name);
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
        BoardCommand::Done { name, plume } => finish(
            actions.act(&name, &plume, ClaimAction::Complete).await,
            "finished",
        ),
    }
}
