mod commands;
mod detail;
mod interactive;
mod theme;
mod view;

use std::process::ExitCode;

use clap::{Args as ClapArgs, Parser, Subcommand, ValueEnum};
use plumage_client_api::GrpcBoardApi;
use plumage_kernel::{
    CheckCommand, CommitId, ItemName, Line, Outcome, PlumeName, Prose, ReleaseReason, RepoName, Tag,
};

#[derive(Debug, Parser)]
#[command(
    name = "plumage",
    about = "Watch the swarm's board, or act on it as a plume"
)]
struct Args {
    #[arg(
        long,
        env = "PLUMAGE_SERVER",
        default_value = "http://127.0.0.1:7457",
        global = true
    )]
    server: String,
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Debug, ClapArgs)]
struct AddArgs {
    name: ItemName,
    #[arg(long)]
    title: String,
    #[arg(
        long,
        help = "One sentence saying what is true once this is done; work needs one"
    )]
    outcome: Option<Outcome>,
    #[arg(long, help = "Why it matters")]
    why: Option<Prose>,
    #[arg(
        long,
        help = "The repo it is about, named as the server's default checks name it"
    )]
    repo: Option<RepoName>,
    #[arg(long = "base", help = "The full id of the commit to start from")]
    base_commit: Option<CommitId>,
    #[arg(long = "tag")]
    tags: Vec<Tag>,
    #[arg(long = "path", help = "A path worth reading first")]
    paths: Vec<Line>,
    #[arg(long = "out-of-scope", help = "Something to leave alone")]
    out_of_scope: Vec<Line>,
    #[arg(
        long = "check",
        help = "A command that passes once this is done; left out, the repo's defaults apply"
    )]
    checks: Vec<CheckCommand>,
    #[arg(long = "judge", help = "A point for the verifier to judge")]
    judge: Vec<Line>,
    #[arg(long, help = "Makes this a verification of the named work item")]
    verifies: Option<ItemName>,
    #[arg(long, help = "The item this is part of")]
    parent: Option<ItemName>,
    #[arg(long = "needs", help = "An item to finish before this one")]
    needs: Vec<ItemName>,
    #[arg(long, help = "The item whose failed verification this puts right")]
    reworks: Option<ItemName>,
    #[arg(long, help = "Where the decision behind this is written down")]
    decision: Option<Line>,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum Reason {
    #[value(help = "You could not do it; it is not offered to you again")]
    GaveUp,
    #[value(help = "The workspace for it could not be prepared")]
    WorkspaceFailed,
    #[value(help = "It waits for smaller items split from it")]
    Split,
    #[value(help = "It waits for a person to answer a question")]
    AskedQuestion,
}

impl From<Reason> for ReleaseReason {
    fn from(reason: Reason) -> Self {
        match reason {
            Reason::GaveUp => ReleaseReason::GaveUp,
            Reason::WorkspaceFailed => ReleaseReason::WorkspaceFailed,
            Reason::Split => ReleaseReason::Split,
            Reason::AskedQuestion => ReleaseReason::AskedQuestion,
        }
    }
}

#[derive(Debug, Subcommand)]
enum Command {
    #[command(about = "Print the board once and exit.")]
    Board,
    #[command(about = "Put a new item on the board.")]
    Add(Box<AddArgs>),
    #[command(about = "Print everything known about one item.")]
    Show { name: ItemName },
    #[command(about = "Take the item the server picks for you, or get back the one you hold.")]
    Next {
        #[arg(long = "as", env = "PLUMAGE_PLUME")]
        plume: PlumeName,
        #[arg(long, help = "The repo you work in; only its items are offered")]
        repo: RepoName,
        #[arg(
            long = "tag",
            help = "An area you work on; items sharing one come first"
        )]
        tags: Vec<Tag>,
    },
    #[command(about = "Take an open item, or renew your claim on it.")]
    Claim {
        name: ItemName,
        #[arg(long = "as", env = "PLUMAGE_PLUME")]
        plume: PlumeName,
    },
    #[command(about = "Extend your lease on an item you hold.")]
    Renew {
        name: ItemName,
        #[arg(long = "as", env = "PLUMAGE_PLUME")]
        plume: PlumeName,
    },
    #[command(about = "Give an item you hold back to the board, unfinished.")]
    Release {
        name: ItemName,
        #[arg(long = "as", env = "PLUMAGE_PLUME")]
        plume: PlumeName,
        #[arg(long, value_enum, default_value = "gave-up")]
        reason: Reason,
    },
    #[command(about = "Mark an item you hold as done.")]
    Done {
        name: ItemName,
        #[arg(long = "as", env = "PLUMAGE_PLUME")]
        plume: PlumeName,
    },
}

#[derive(Debug, thiserror::Error)]
enum StartError {
    #[error(transparent)]
    Server(plumage_client_api::BadServerUrl),
    #[error("could not start the async runtime")]
    Runtime(#[source] std::io::Error),
}

fn main() -> ExitCode {
    let args = Args::parse();
    match start(args) {
        Ok(code) => code,
        Err(error) => {
            eprintln!("plumage: {}", commands::report(&error));
            ExitCode::FAILURE
        }
    }
}

fn start(args: Args) -> Result<ExitCode, StartError> {
    let runtime = tokio::runtime::Runtime::new().map_err(StartError::Runtime)?;
    let _inside_runtime = runtime.enter();
    let api = GrpcBoardApi::new(&args.server).map_err(StartError::Server)?;
    Ok(match args.command {
        None => interactive::run(&runtime, &api, &args.server),
        Some(command) => runtime.block_on(commands::run(&api, command)),
    })
}
