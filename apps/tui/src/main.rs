mod commands;
mod design;
mod detail;
mod interactive;
mod markdown;
mod plumes;
mod project;
mod questions;
mod theme;
mod view;
mod watching;

use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Args as ClapArgs, Parser, Subcommand, ValueEnum};
use plumage_client_api::GrpcBoardApi;
use plumage_client_app::parse_dollars;
use plumage_client_control::{RoostSocket, default_home};
use plumage_kernel::{
    AnswerText, CheckCommand, CommitId, DecisionId, ItemLevel, ItemName, Line, Micros, Outcome,
    PlumeName, ProjectId, ProposalId, Prose, QuestionId, ReleaseReason, Remark, RepoName, Tag,
    ThreadId, Verdict, WorkId,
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
    #[arg(
        long = "read",
        help = "Another repo to read beside it, checked out apart; repeat for more"
    )]
    reads: Vec<RepoName>,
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
    #[arg(
        long = "verify-after-merge",
        value_name = "REASON",
        help = "Why this can only be judged once merged, such as an install trial or a deploy"
    )]
    verify_after_merge: Option<Line>,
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
    #[arg(
        long,
        value_enum,
        help = "How hard the item is: light, standard or deep; standard if left out"
    )]
    level: Option<LevelArg>,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum LevelArg {
    Light,
    Standard,
    Deep,
}

impl From<LevelArg> for ItemLevel {
    fn from(level: LevelArg) -> Self {
        match level {
            LevelArg::Light => ItemLevel::Light,
            LevelArg::Standard => ItemLevel::Standard,
            LevelArg::Deep => ItemLevel::Deep,
        }
    }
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
    #[arg(
        long,
        help = "How hard the harness is asked to think, as it names the level. Recorded with the \
                plume's work; the harness's own choice if left out"
    )]
    effort: Option<String>,
    #[arg(
        long,
        requires = "remote",
        help = "A repo to add to this machine's roost first, unless it is there; plumes work on \
                every repo the roost has"
    )]
    repo: Option<RepoName>,
    #[arg(
        long,
        requires = "repo",
        help = "Where git fetches that repo from and pushes to"
    )]
    remote: Option<String>,
    #[arg(
        long = "tag",
        help = "It is given items with this tag first; repeat for more"
    )]
    tags: Vec<Tag>,
    #[arg(
        long,
        help = "It answers in design threads whose design agent is on, and takes no items"
    )]
    designer: bool,
}

#[derive(Debug, Subcommand)]
enum PlumeCommand {
    #[command(about = "Add a plume to this machine's roost; it starts looking for work at once.")]
    Spawn(SpawnArgs),
    #[command(about = "Print what each plume on this machine is doing.")]
    Plumes,
    #[command(
        about = "End every build, check and verification on this machine at once and start none \
                 until `plumage resume`; designers go on answering in design threads. Items are \
                 kept for a while and files stay as they are."
    )]
    Pause {
        #[arg(
            long,
            help = "Stop the designers too, so that nothing answers in design threads"
        )]
        design: bool,
    },
    #[command(about = "Have every plume on this machine carry on after `plumage pause`.")]
    Resume,
    #[command(
        about = "Watch a plume's session as it happens: what it says, its tool calls and what \
                 they print. Read only: nothing typed here reaches the plume, and closing it \
                 changes nothing for the plume."
    )]
    Watch {
        name: PlumeName,
        #[arg(long, help = "Print what the session has done so far and stop")]
        once: bool,
    },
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
    #[command(
        about = "Print or set the folders that sessions and checks on this machine find first on \
                 PATH, such as mise's shims, and the variables they get; with no options it \
                 prints them."
    )]
    Toolchain {
        #[arg(
            long = "path",
            value_name = "DIR",
            help = "A folder to search first; repeat for more, in order. Replaces the folders set \
                    before"
        )]
        paths: Vec<PathBuf>,
        #[arg(
            long = "env",
            value_name = "NAME=VALUE",
            help = "A variable to set as well, such as one that lets a tool manager trust the \
                    plumes' folders; repeat for more"
        )]
        variables: Vec<String>,
        #[arg(
            long,
            conflicts_with_all = ["paths", "variables"],
            help = "Put no folders in front of PATH and set no variables"
        )]
        clear: bool,
    },
    #[command(
        about = "Print or set the git identity that plumes' commits carry. By default they carry \
                 this machine's own (git config user.name and user.email); this sets one for the \
                 whole roost, or with --plume for one plume, in place of it. With no options it \
                 prints what each plume commits with."
    )]
    Identity {
        #[arg(
            long,
            help = "Set or clear this plume's own identity instead of the roost's"
        )]
        plume: Option<PlumeName>,
        #[arg(long, requires = "email", help = "The name commits carry")]
        name: Option<String>,
        #[arg(long, requires = "name", help = "The email commits carry")]
        email: Option<String>,
        #[arg(
            long,
            conflicts_with_all = ["name", "email"],
            help = "Take the identity set here away; plumes fall back to the next one"
        )]
        clear: bool,
    },
    #[command(
        subcommand,
        about = "List, add or remove the repos plumes on this machine work on."
    )]
    Repo(RepoCommand),
}

#[derive(Debug, Subcommand)]
enum RepoCommand {
    #[command(about = "Let plumes on this machine take work from a repo, and read it.")]
    Add {
        #[arg(help = "The repo, named as items name it")]
        name: RepoName,
        #[arg(help = "Where git fetches it from and pushes to")]
        remote: String,
    },
    #[command(about = "Print the repos plumes on this machine work on.")]
    List,
    #[command(
        about = "Take no more work from a repo; refused while a plume holds an item in it. Its \
                 files stay on disk."
    )]
    Remove { name: RepoName },
    #[command(
        about = "Set the checks an item in a repo gets when it is claimed naming none of its own; \
                 no --check clears them."
    )]
    Checks {
        name: RepoName,
        #[arg(
            long = "check",
            help = "A command that must pass; repeat for more, in order"
        )]
        checks: Vec<CheckCommand>,
    },
}

#[derive(Debug, ClapArgs)]
struct RulingArgs {
    #[arg(help = "What was decided, in one line")]
    decided: Line,
    #[arg(long, help = "Why it was decided so")]
    why: Prose,
    #[arg(
        long = "considered",
        help = "Another way that was weighed and not taken; repeat for more"
    )]
    considered: Vec<Line>,
}

#[derive(Debug, ClapArgs)]
struct DraftArgs {
    #[arg(help = "As `plumage threads` prints it")]
    thread: ThreadId,
    #[arg(help = "What the item is called on the board")]
    name: ItemName,
    #[arg(long)]
    title: String,
    #[arg(
        long,
        help = "The thread's decision this carries out, such as token-lives-d1"
    )]
    decision: DecisionId,
    #[arg(long, help = "One sentence saying what is true once this is done")]
    outcome: Outcome,
    #[arg(long, help = "Why it matters")]
    why: Option<Prose>,
    #[arg(long, help = "The repo it is about; the thread's if left out")]
    repo: Option<RepoName>,
    #[arg(
        long = "read",
        help = "Another repo to read beside it, checked out apart; repeat for more"
    )]
    reads: Vec<RepoName>,
    #[arg(long = "tag", help = "Left out, the item gets the thread's tags")]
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
    #[arg(
        long = "needs",
        help = "An item on the board, or another draft of the thread, to finish first"
    )]
    needs: Vec<ItemName>,
    #[arg(long, help = "Take it, verify it and merge it before other work")]
    priority: bool,
}

const AS_PERSON: &str = "The name to write under; made from your login name if left out";

#[derive(Debug, Subcommand)]
enum DesignCommand {
    #[command(about = "Print the design threads, the open ones first.")]
    Threads,
    #[command(about = "Print everything said, decided and drafted in one design thread.")]
    Thread {
        #[arg(help = "As `plumage threads` prints it")]
        thread: ThreadId,
    },
    #[command(
        about = "Print the big-picture thread, where the design as a whole is talked over before \
                 any of it is a feature; started if there is none. Talk in it with `plumage say`."
    )]
    BigPicture {
        #[arg(long = "as", help = AS_PERSON)]
        person: Option<PlumeName>,
    },
    #[command(
        about = "Start a design thread, to work out what to build before it goes on the board."
    )]
    NewThread {
        #[arg(
            required = true,
            help = "What you want to work out, in your own words; a designer answers and files it"
        )]
        words: Vec<String>,
        #[arg(long, help = "Name it yourself; left out, the designer names it")]
        title: Option<String>,
        #[arg(
            long = "tag",
            help = "Work drafted in it gets these tags unless it names its own"
        )]
        tags: Vec<Tag>,
        #[arg(
            long = "follows",
            help = "A decision, as of the big-picture thread, that this feature starts from; \
                    repeat for more"
        )]
        follows: Vec<DecisionId>,
        #[arg(long = "as", help = AS_PERSON)]
        person: Option<PlumeName>,
    },
    #[command(about = "Turn a thread's design agent on, or off with --off.")]
    DesignAgent {
        thread: ThreadId,
        #[arg(long)]
        off: bool,
    },
    #[command(
        about = "Take what a designer proposed, in one step: its decision is recorded under your \
                 name and its drafts go on the board, linked to it. If any cannot go, nothing is \
                 taken and the designer is told why. Repos it proposes adding are added to the \
                 roost on this machine."
    )]
    Accept {
        #[arg(help = "As `plumage thread` prints it, such as token-lives-p1")]
        proposal: ProposalId,
        #[arg(long, help = "Word the decision anew; give --why with it")]
        decided: Option<Line>,
        #[arg(long, help = "Why it was decided so")]
        why: Option<Prose>,
        #[arg(
            long = "considered",
            help = "Another way that was weighed and not taken; repeat for more"
        )]
        considered: Vec<Line>,
        #[arg(long = "as", help = AS_PERSON)]
        person: Option<PlumeName>,
        #[arg(
            long,
            help = "Replace drafts of other decisions that have its drafts' names; without it, \
                    accepting names them and stops"
        )]
        replace: bool,
    },
    #[command(about = "Put aside what a designer proposed.")]
    PutAside {
        proposal: ProposalId,
        #[arg(long = "as", help = AS_PERSON)]
        person: Option<PlumeName>,
    },
    #[command(about = "Write in a design thread.")]
    Say {
        thread: ThreadId,
        text: Prose,
        #[arg(long = "as", help = AS_PERSON)]
        person: Option<PlumeName>,
    },
    #[command(
        about = "Record a decision in a design thread: what, why, and what else was weighed."
    )]
    Decide {
        thread: ThreadId,
        #[command(flatten)]
        ruling: RulingArgs,
        #[arg(long = "as", help = AS_PERSON)]
        person: Option<PlumeName>,
    },
    #[command(about = "Word a decision anew; the earlier wording is kept and shown with it.")]
    Redecide {
        #[arg(help = "As `plumage thread` prints it, such as token-lives-d1")]
        decision: DecisionId,
        #[command(flatten)]
        ruling: RulingArgs,
        #[arg(long = "as", help = AS_PERSON)]
        person: Option<PlumeName>,
    },
    #[command(about = "Draft a work item in a design thread, or replace the draft with that name.")]
    Draft(Box<DraftArgs>),
    #[command(about = "Take a draft that is not sent out of a design thread.")]
    Discard { thread: ThreadId, name: ItemName },
    #[command(
        about = "Put every draft you wrote by hand in a design thread on the board at once, each \
                 linked to its decision; if one cannot go, none does. Accepting a proposal sends \
                 its own drafts."
    )]
    Send {
        thread: ThreadId,
        #[arg(long = "as", help = AS_PERSON)]
        person: Option<PlumeName>,
    },
    #[command(
        about = "Rename or retag a design thread. What you leave out stays; drafts sent before \
                 keep their tags. A thread belongs to no repo: each draft names its own."
    )]
    EditThread {
        thread: ThreadId,
        #[arg(long, help = "A new title")]
        title: Option<String>,
        #[arg(long = "tag", help = "A tag; replaces them all; repeat for more")]
        tags: Vec<Tag>,
        #[arg(long, conflicts_with = "tags", help = "Have no tags")]
        no_tags: bool,
    },
    #[command(about = "Close a design thread, or open it again.")]
    CloseThread {
        thread: ThreadId,
        #[arg(long)]
        reopen: bool,
        #[arg(long = "as", help = AS_PERSON)]
        person: Option<PlumeName>,
    },
}

#[derive(Debug, Subcommand)]
enum ProjectCommand {
    #[command(about = "List the projects with their open work and the questions waiting.")]
    Projects {
        #[arg(long, help = "Print each waiting question in full, not in one line")]
        more: bool,
        #[arg(long, help = "Include archived work")]
        archived: bool,
    },
    #[command(about = "Start a project from a title, which gives it its id.")]
    StartProject { title: String },
    #[command(
        about = "Print a project's open work with the questions waiting, and its chat, whole or \
                 of one piece of work."
    )]
    Project {
        project: ProjectId,
        #[arg(long, help = "Print only the chat of this piece of work")]
        work: Option<WorkId>,
        #[arg(long, help = "Print each waiting question in full, not in one line")]
        more: bool,
        #[arg(long, help = "Include archived work and its messages")]
        archived: bool,
    },
    #[command(
        about = "Say something in a project's chat without naming work, as a new idea or about \
                 open work. It is kept at once, and the designer files it under the work it is \
                 about, or under new work it names, and answers there."
    )]
    Say {
        project: ProjectId,
        text: Prose,
        #[arg(long = "as", help = AS_PERSON)]
        person: Option<PlumeName>,
    },
    #[command(about = "Say something in a project's chat, filed under one piece of its work.")]
    SayInProject {
        project: ProjectId,
        work: WorkId,
        text: Prose,
        #[arg(long = "as", help = AS_PERSON)]
        person: Option<PlumeName>,
    },
    #[command(
        about = "Send what the designer proposed in a project's chat to the board in one step: \
                 its decision is recorded under your name and its drafts become items."
    )]
    AcceptProposal {
        project: ProjectId,
        proposal: ProposalId,
        #[arg(long = "as", help = AS_PERSON)]
        person: Option<PlumeName>,
    },
    #[command(about = "Put aside what the designer proposed in a project's chat.")]
    DiscardProposal {
        project: ProjectId,
        proposal: ProposalId,
        #[arg(long = "as", help = AS_PERSON)]
        person: Option<PlumeName>,
    },
    #[command(
        about = "Archive pieces of work: put them away, with their messages and decisions, out of \
                 the chat and the work list. Work a plume waits on you for is named and kept \
                 unless you pass --anyway."
    )]
    ArchiveWork {
        project: ProjectId,
        #[arg(required = true)]
        work: Vec<WorkId>,
        #[arg(long, help = "Archive work even if a plume waits on you for it")]
        anyway: bool,
    },
    #[command(about = "Bring archived pieces of work back, as they were.")]
    RestoreWork {
        project: ProjectId,
        #[arg(required = true)]
        work: Vec<WorkId>,
    },
    #[command(
        about = "Remove a piece of work with its messages; a summary of it goes to the brain first."
    )]
    RemoveWork { project: ProjectId, work: WorkId },
    #[command(
        about = "Remove a project with its work and chat; its decisions and a summary of it go to \
                 the brain first."
    )]
    RemoveProject { project: ProjectId },
}

#[derive(Debug, Subcommand)]
enum Command {
    #[command(flatten)]
    Project(ProjectCommand),
    #[command(flatten)]
    Board(BoardCommand),
    #[command(flatten)]
    Design(DesignCommand),
    #[command(flatten)]
    Plume(PlumeCommand),
    #[command(flatten)]
    Curate(CurateCommand),
}

#[derive(Debug, ClapArgs)]
struct PriceArgs {
    model: String,
    #[arg(long, value_parser = parse_dollars, help = "Dollars per million input tokens")]
    input: Micros,
    #[arg(long, value_parser = parse_dollars, help = "Dollars per million output tokens")]
    output: Micros,
    #[arg(
        long,
        value_parser = parse_dollars,
        help = "Dollars per million cached tokens read; left out, runs that read the cache stay unpriced"
    )]
    cache_read: Option<Micros>,
    #[arg(
        long,
        value_parser = parse_dollars,
        help = "Dollars per million tokens written to the cache; left out, runs that wrote it stay unpriced"
    )]
    cache_write: Option<Micros>,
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
        #[arg(
            long,
            requires = "why",
            help = "Also record this, in one line, as a decision of the design thread the item \
                    came from"
        )]
        decide: Option<Line>,
        #[arg(long, requires = "decide", help = "Why it was decided so")]
        why: Option<Prose>,
        #[arg(
            long = "considered",
            requires = "decide",
            help = "Another way that was weighed and not taken; repeat for more"
        )]
        considered: Vec<Line>,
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
    #[command(about = "Print what a million tokens of each model cost, and when each was set.")]
    Prices,
    #[command(
        about = "Set what a million tokens of a model cost, in dollars, or add the model. Every \
                 item's cost is worked out again from the new price."
    )]
    Price(PriceArgs),
}

#[derive(Debug, Subcommand)]
enum CurateCommand {
    #[command(
        about = "Take an item no plume holds off the work. It stays on the board, withdrawn, and \
                 nothing that needs it is offered."
    )]
    Withdraw {
        name: ItemName,
        #[arg(long, help = "Why, for whoever reads the board later")]
        reason: Remark,
        #[arg(long = "as", help = AS_PERSON)]
        person: Option<PlumeName>,
    },
    #[command(
        about = "Change what an item no plume holds asks for. Only the fields given change; the \
                 item records who changed what."
    )]
    Edit(Box<EditArgs>),
    #[command(
        about = "Delete items no plume ever claimed. Items that others need go only with those \
                 others; all go, or none."
    )]
    Delete {
        #[arg(required = true)]
        names: Vec<ItemName>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum Listed {
    Checks,
    Needs,
    Paths,
    OutOfScope,
    Tags,
    Reads,
}

#[derive(Debug, ClapArgs)]
struct EditArgs {
    name: ItemName,
    #[arg(long, help = "One sentence saying what is true once this is done")]
    outcome: Option<Outcome>,
    #[arg(
        long = "clear",
        value_enum,
        help = "Leave this field empty; repeat for more"
    )]
    clear: Vec<Listed>,
    #[arg(
        long = "check",
        help = "A command that passes once this is done; replaces them all"
    )]
    checks: Vec<CheckCommand>,
    #[arg(
        long = "needs",
        help = "An item to finish before this one; replaces them all"
    )]
    needs: Vec<ItemName>,
    #[arg(long = "path", help = "A path worth reading first; replaces them all")]
    paths: Vec<Line>,
    #[arg(
        long = "out-of-scope",
        help = "Something to leave alone; replaces them all"
    )]
    out_of_scope: Vec<Line>,
    #[arg(long = "tag", help = "Replaces all its tags")]
    tags: Vec<Tag>,
    #[arg(
        long = "read",
        help = "Another repo to read beside it; replaces them all"
    )]
    reads: Vec<RepoName>,
    #[arg(long, help = "The one repo it changes")]
    repo: Option<RepoName>,
    #[arg(
        long,
        value_enum,
        help = "How hard the item is: light, standard or deep"
    )]
    level: Option<LevelArg>,
    #[arg(
        long,
        conflicts_with = "no_priority",
        help = "Take it, verify it and merge it before other work"
    )]
    priority: bool,
    #[arg(long, help = "Take it in its turn again, like other work")]
    no_priority: bool,
    #[arg(
        long,
        help = "If a plume holds it, give it back so it starts again as changed; without it, \
                editing an item a plume holds is refused"
    )]
    give_back: bool,
    #[arg(long = "as", help = AS_PERSON)]
    person: Option<PlumeName>,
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
        Some(Command::Design(command)) => {
            let api = GrpcBoardApi::new(&args.server).map_err(StartError::Server)?;
            let roost = args
                .home
                .or_else(|| default_home(|name| std::env::var_os(name).map(PathBuf::from)))
                .map(|home| RoostSocket::of(&home));
            return Ok(runtime.block_on(design::run(&api, roost.as_ref(), command)));
        }
        Some(Command::Project(command)) => {
            let api = GrpcBoardApi::new(&args.server).map_err(StartError::Server)?;
            return Ok(runtime.block_on(project::run(&api, command)));
        }
        Some(Command::Curate(command)) => {
            let api = GrpcBoardApi::new(&args.server).map_err(StartError::Server)?;
            return Ok(runtime.block_on(commands::curate(&api, command)));
        }
        Some(Command::Plume(command)) => {
            let home = args
                .home
                .or_else(|| default_home(|name| std::env::var_os(name).map(PathBuf::from)))
                .ok_or(StartError::NoHome)?;
            let api = GrpcBoardApi::new(&args.server).map_err(StartError::Server)?;
            let roost = RoostSocket::of(&home);
            return Ok(runtime.block_on(plumes::run(&roost, &api, command)));
        }
    };
    let api = GrpcBoardApi::new(&args.server).map_err(StartError::Server)?;
    Ok(match board {
        None => interactive::run(&runtime, &api, &args.server),
        Some(command) => runtime.block_on(commands::run(&api, command)),
    })
}
