mod commands;
mod detail;
mod interactive;
mod plumes;
mod questions;
mod theme;
mod view;

use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Args as ClapArgs, Parser, Subcommand, ValueEnum};
use plumage_client_api::GrpcBoardApi;
use plumage_client_control::{RoostSocket, default_home};
use plumage_kernel::{
    AnswerText, CheckCommand, CommitId, ItemName, Line, Outcome, PlumeName, Prose, QuestionId,
    ReleaseReason, Remark, RepoName, Tag, Verdict,
};

#[derive(Debug, Parser)]
#[command(
    name = "plumage",
    version,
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
    #[arg(
        long,
        env = "PLUMAGE_HOME",
        global = true,
        help = "The folder of this machine's roost; the one in your data folder if left out"
    )]
    home: Option<PathBuf>,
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
    #[value(help = "You could not do it; it is never assigned to you again")]
    GaveUp,
    #[value(help = "The workspace for it could not be prepared")]
    WorkspaceFailed,
    #[value(help = "It waits for smaller items split from it")]
    Split,
}

impl From<Reason> for ReleaseReason {
    fn from(reason: Reason) -> Self {
        match reason {
            Reason::GaveUp => ReleaseReason::GaveUp,
            Reason::WorkspaceFailed => ReleaseReason::WorkspaceFailed,
            Reason::Split => ReleaseReason::Split,
        }
    }
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum VerdictArg {
    Pass,
    Fail,
}

impl From<VerdictArg> for Verdict {
    fn from(verdict: VerdictArg) -> Self {
        match verdict {
            VerdictArg::Pass => Verdict::Pass,
            VerdictArg::Fail => Verdict::Fail,
        }
    }
}

#[derive(Debug, ClapArgs)]
struct SpawnArgs {
    name: PlumeName,
    #[arg(long, help = "The harness it runs on, such as claude or codex")]
    harness: String,
    #[arg(
        long,
        help = "The model, as its harness names it; the harness's own choice if left out"
    )]
    model: Option<String>,
    #[arg(long, help = "The repo it works on, named as items name it")]
    repo: RepoName,
    #[arg(long, help = "Where git fetches that repo from and pushes to")]
    remote: String,
    #[arg(
        long = "tag",
        help = "It is given items with this tag first; repeat for more"
    )]
    tags: Vec<Tag>,
}

#[derive(Debug, Subcommand)]
enum PlumeCommand {
    #[command(about = "Add a plume to this machine's roost; it starts looking for work at once.")]
    Spawn(SpawnArgs),
    #[command(about = "Print what each plume on this machine is doing.")]
    Plumes,
    #[command(
        about = "End every session on this machine at once and start none until `plumage resume`; \
                 items are kept for a while and files stay as they are."
    )]
    Pause,
    #[command(about = "Have every plume on this machine carry on after `plumage pause`.")]
    Resume,
    #[command(about = "Clear a plume's faults and notices, and have it try again now.")]
    Retry { name: PlumeName },
    #[command(
        about = "Stop a plume, save its work on a branch, give its item back, and delete its files."
    )]
    Remove {
        name: PlumeName,
        #[arg(
            long,
            help = "If its work cannot be saved, delete it for good; without this, nothing is \
                    deleted then"
        )]
        delete_unsaved_work: bool,
    },
}

#[derive(Debug, Subcommand)]
enum Command {
    #[command(flatten)]
    Board(BoardCommand),
    #[command(flatten)]
    Plume(PlumeCommand),
}

#[derive(Debug, Subcommand)]
enum BoardCommand {
    #[command(about = "Print the board once and exit.")]
    Board,
    #[command(about = "Put a new item on the board.")]
    Add(Box<AddArgs>),
    #[command(about = "Print everything known about one item.")]
    Show { name: ItemName },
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
    #[command(about = "Hand in the work you hold, to be checked.")]
    Submit {
        name: ItemName,
        #[arg(long = "as", env = "PLUMAGE_PLUME")]
        plume: PlumeName,
        #[arg(long, help = "What is now true")]
        summary: Prose,
        #[arg(
            long,
            help = "The full id of the commit to check; work in a repo needs one"
        )]
        commit: Option<CommitId>,
    },
    #[command(
        about = "Say that every check of the work you submitted passed, which closes it and opens \
                 its verification."
    )]
    Done {
        name: ItemName,
        #[arg(long = "as", env = "PLUMAGE_PLUME")]
        plume: PlumeName,
    },
    #[command(about = "Say which checks of the work you submitted failed; the rest passed.")]
    ChecksFailed {
        name: ItemName,
        #[arg(long = "as", env = "PLUMAGE_PLUME")]
        plume: PlumeName,
        #[arg(
            long = "check",
            required = true,
            help = "A check that failed, worded as the item words it; repeat for more"
        )]
        checks: Vec<CheckCommand>,
    },
    #[command(about = "Close the verification you hold: its work passes or fails.")]
    Verdict {
        name: ItemName,
        #[arg(value_enum)]
        verdict: VerdictArg,
        #[arg(long = "as", env = "PLUMAGE_PLUME")]
        plume: PlumeName,
        #[arg(long, help = "Why, for each point that was to be judged")]
        reasons: Prose,
    },
    #[command(about = "Print the questions that plumes asked, the open ones first.")]
    Questions,
    #[command(about = "Answer a plume's question, so that plumes can go on with its item.")]
    Answer {
        #[arg(help = "As `plumage questions` prints it, such as token-rotation-q1")]
        question: QuestionId,
        answer: AnswerText,
        #[arg(
            long = "as",
            help = "The name to answer under; made from your login name if left out"
        )]
        person: Option<PlumeName>,
    },
    #[command(
        about = "Have a plume explain a question that does not say enough to decide, and ask again."
    )]
    MoreContext {
        #[arg(help = "As `plumage questions` prints it, such as token-rotation-q1")]
        question: QuestionId,
        #[arg(help = "What is missing, if you can say it")]
        missing: Option<Remark>,
        #[arg(
            long = "as",
            help = "The name to ask under; made from your login name if left out"
        )]
        person: Option<PlumeName>,
    },
    #[command(about = "Let plumes take an item that waits for a person.")]
    Allow { name: ItemName },
}

#[derive(Debug, thiserror::Error)]
enum StartError {
    #[error(transparent)]
    Server(plumage_client_api::BadServerUrl),
    #[error("there is no home folder to find the roost in; name its folder with --home")]
    NoHome,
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
    let board = match args.command {
        None => None,
        Some(Command::Board(command)) => Some(command),
        Some(Command::Plume(command)) => {
            let home = args
                .home
                .or_else(|| default_home(|name| std::env::var_os(name).map(PathBuf::from)))
                .ok_or(StartError::NoHome)?;
            return Ok(runtime.block_on(plumes::run(&RoostSocket::of(&home), command)));
        }
    };
    let api = GrpcBoardApi::new(&args.server).map_err(StartError::Server)?;
    Ok(match board {
        None => interactive::run(&runtime, &api, &args.server),
        Some(command) => runtime.block_on(commands::run(&api, command)),
    })
}
