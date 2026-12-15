use std::error::Error;
use std::process::ExitCode;

use plumage_client_app::{BoardActions, BoardApi, ClaimAction, Draft};
use plumage_client_app::{BoardView, Card};
use plumage_kernel::Title;

use crate::Command;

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

pub async fn run<A: BoardApi>(api: &A, command: Command) -> ExitCode {
    let actions = BoardActions { api };
    match command {
        Command::Board => match actions.load().await {
            Ok(view) => {
                print!("{}", board_text(&view));
                ExitCode::SUCCESS
            }
            Err(error) => {
                eprintln!("plumage: {}", report(&error));
                ExitCode::FAILURE
            }
        },
        Command::Add {
            name,
            title,
            verifies,
            tags,
        } => match Title::parse(&title) {
            Ok(title) => finish(
                actions
                    .add(&Draft {
                        name,
                        title,
                        verifies,
                        tags,
                    })
                    .await,
                "added",
            ),
            Err(error) => {
                eprintln!("plumage: --title: {error}");
                ExitCode::FAILURE
            }
        },
        Command::Claim { name, plume } => finish(actions.claim(&name, &plume).await, "claimed"),
        Command::Renew { name, plume } => finish(
            actions.act(&name, &plume, ClaimAction::Renew).await,
            "renewed",
        ),
        Command::Release { name, plume } => finish(
            actions.act(&name, &plume, ClaimAction::Release).await,
            "released",
        ),
        Command::Done { name, plume } => finish(
            actions.act(&name, &plume, ClaimAction::Complete).await,
            "finished",
        ),
    }
}
