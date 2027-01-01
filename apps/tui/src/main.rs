mod commands;
mod designer;
mod detail;
mod interactive;
mod markdown;
mod memory;
mod plumes;
mod project;
mod questions;
mod theme;
mod view;
mod watching;

use std::num::NonZeroU32;
use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Args as ClapArgs, Parser, Subcommand, ValueEnum};
use designer::Designer;
use memory::Memory;
use plumage_client_api::GrpcBoardApi;
use plumage_client_app::{ASKED_BY_VARIABLE, DESIGNER_VARIABLE, parse_dollars};
use plumage_client_control::{RoostSocket, default_home};
use plumage_kernel::{
    AnswerText, CheckCommand, CommitId, DecisionId, IdeaHost, IdeaLevel, ItemLevel, ItemName, Line,
    Micros, Outcome, PlumeName, ProjectId, ProposalId, Prose, QuestionId, ReleaseReason, Remark,
    RepoName, SpecCause, SpecLineId, Tag, TrackerName, Verdict, WorkId,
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
    #[arg(
        long = "acting-designer",
        id = "acting_designer",
        env = DESIGNER_VARIABLE,
        global = true,
        hide = true
    )]
    acting_designer: Option<PlumeName>,
    #[arg(
        long = "acting-for",
        id = "acting_for",
        env = ASKED_BY_VARIABLE,
        global = true,
        hide = true,
        requires = "acting_designer"
    )]
    acting_for: Option<PlumeName>,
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
        long,
        value_name = "PROJECT",
        help = "The project it belongs to; left out, that of the item it checks, reworks or is part \
                of, or else the only project whose work uses the repo"
    )]
    project: Option<ProjectId>,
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
    #[arg(
        long = "waits-for-design",
        value_name = "NAME",
        requires = "design_project",
        help = "A design to wait for: no plume is offered this until a person signs off a version"
    )]
    design: Option<Line>,
    #[arg(
        long = "design-project",
        value_name = "PROJECT",
        requires = "design",
        help = "The project the design is in"
    )]
    design_project: Option<ProjectId>,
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
    #[arg(
        long,
        help = "A person approves its pull request before it merges, whatever its project's gates say"
    )]
    hold_for_approval: bool,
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
}

#[derive(Debug, Subcommand)]
enum PlumeCommand {
    #[command(about = "Add a plume to this machine's roost; it starts looking for work at once.")]
    Spawn(SpawnArgs),
    #[command(about = "Print what each plume on this machine is doing.")]
    Plumes,
    #[command(
        about = "End every build, check and verification on this machine at once and start none \
                 until `plumage resume`; designers go on answering in projects' chat. Items are \
                 kept for a while and files stay as they are."
    )]
    Pause {
        #[arg(
            help = "Pause only this plume: its session ends, its work is kept, and the others \
                    carry on"
        )]
        name: Option<PlumeName>,
    },
    #[command(
        about = "Have every plume on this machine carry on after `plumage pause`, or only the \
                 plume named."
    )]
    Resume { name: Option<PlumeName> },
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
        about = "Print or set what plumes on this machine may use. With a count, how many may work \
                 at once: plumes at work keep their items when it is lowered, and the others \
                 wait for a free place. With --cores and --memory, how much of the machine all \
                 plumes together may use, with everything they start; it holds at once and after \
                 a restart, and starts at half the machine. With --unlimited, all of the machine, \
                 also after a restart. Where the system cannot hold plumes to a hard limit, \
                 this says so, and plumes run at low priority with fewer build jobs instead. \
                 With no options it prints the limits."
    )]
    Limit {
        #[arg(help = "The most plumes at work at once, above zero")]
        count: Option<NonZeroU32>,
        #[arg(
            long,
            conflicts_with_all = ["count", "cores", "memory"],
            help = "Take the limit on plumes at work away; every plume may work"
        )]
        none: bool,
        #[arg(
            long,
            requires = "memory",
            conflicts_with = "count",
            help = "The most cores all plumes together may use"
        )]
        cores: Option<NonZeroU32>,
        #[arg(
            long,
            requires = "cores",
            conflicts_with = "count",
            help = "The most memory all plumes together may use, like 8G or 512M"
        )]
        memory: Option<Memory>,
        #[arg(
            long,
            conflicts_with_all = ["count", "none", "cores", "memory"],
            help = "Take the limit on cores and memory away; plumes may use the whole machine"
        )]
        unlimited: bool,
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
        #[arg(
            long,
            help = "Add it even though what is missing for work in it is said"
        )]
        anyway: bool,
        #[arg(
            long,
            help = "A folder in a checkout of the same remote on this machine, to say if it is \
                    ahead; the folder you are in if left out"
        )]
        near: Option<std::path::PathBuf>,
    },
    #[command(
        about = "Say, in a line each, what is missing before work in a repo the roost has can \
                 start."
    )]
    Check {
        #[arg(help = "The repo, named as items name it")]
        name: RepoName,
        #[arg(
            long,
            help = "A folder in a checkout of the same remote on this machine, to say if it is \
                    ahead; the folder you are in if left out"
        )]
        near: Option<std::path::PathBuf>,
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

const AS_PERSON: &str = "The name to write under; made from your login name if left out";

#[derive(Debug, clap::Args)]
#[group(required = true, multiple = false)]
struct SpecCauseArgs {
    #[arg(long, help = "A decision of the work agreed to it")]
    agreed: Option<DecisionId>,
    #[arg(long, help = "The answer to this question changed it")]
    answered: Option<QuestionId>,
    #[arg(long, help = "This item failed a check, so what is built differs")]
    failed_check: Option<ItemName>,
}

impl SpecCauseArgs {
    fn cause(self) -> Option<SpecCause> {
        let Self {
            agreed,
            answered,
            failed_check,
        } = self;
        agreed
            .map(SpecCause::Agreed)
            .or_else(|| answered.map(SpecCause::Answered))
            .or_else(|| failed_check.map(SpecCause::FailedCheck))
    }
}

#[derive(Debug, Subcommand)]
enum SpecCommand {
    #[command(
        about = "Print a piece of work's spec: each line as it is now, every wording it had and \
                 what caused each, who gave the answers behind the rewrites, and what was built \
                 differently."
    )]
    Show { project: ProjectId, work: WorkId },
    #[command(
        about = "Add a line to a piece of work's spec, saying what caused it: a decision of the \
                 work, an answered question or an item that failed a check."
    )]
    Write {
        project: ProjectId,
        work: WorkId,
        text: Line,
        #[command(flatten)]
        cause: SpecCauseArgs,
        #[arg(long = "as", help = AS_PERSON)]
        person: Option<PlumeName>,
    },
    #[command(
        about = "Rewrite a spec line because an answer or a failed check changed what is built. \
                 The old wording is kept and the new one links its cause."
    )]
    Rewrite {
        project: ProjectId,
        line: SpecLineId,
        text: Line,
        #[command(flatten)]
        cause: SpecCauseArgs,
        #[arg(long = "as", help = AS_PERSON)]
        person: Option<PlumeName>,
    },
    #[command(
        about = "Say that you built a spec line differently from what it says. It needs the \
                 decision that agreed to it, or the question you asked a person about it."
    )]
    BuiltDifferently {
        project: ProjectId,
        item: ItemName,
        line: SpecLineId,
        #[arg(help = "What you built instead")]
        how: Line,
        #[arg(
            long,
            help = "The decision of the work that agreed to it",
            conflicts_with = "asked",
            required_unless_present = "asked"
        )]
        agreed: Option<DecisionId>,
        #[arg(long, help = "The question you asked a person about it")]
        asked: Option<QuestionId>,
        #[arg(long = "as", help = "The plume that built it")]
        plume: PlumeName,
    },
}

#[derive(Debug, Subcommand)]
enum WaitsCommand {
    #[command(
        about = "Print what a feature waits on and what waits on it, in any project, by the name a \
                 person knows each by."
    )]
    Show { project: ProjectId, work: WorkId },
    #[command(
        about = "Say that a feature waits for another to merge first, in the same project or \
                 another. A link that would make a feature wait on itself, through others, is \
                 refused with the features of the loop named."
    )]
    Add {
        project: ProjectId,
        work: WorkId,
        #[arg(help = "The project of the feature it waits for")]
        needs_project: ProjectId,
        #[arg(help = "The feature it waits for")]
        needs: WorkId,
    },
    #[command(about = "Say that a feature no longer waits for another.")]
    Remove {
        project: ProjectId,
        work: WorkId,
        #[arg(help = "The project of the feature it waited for")]
        needs_project: ProjectId,
        #[arg(help = "The feature it waited for")]
        needs: WorkId,
    },
}

#[derive(Debug, Subcommand)]
enum IdeasCommand {
    #[command(
        about = "Show where a project's ideas come from and each idea: its level, whether its \
                 text is held back, the feature it became and what Plumage last told the issue."
    )]
    Show { project: ProjectId },
    #[command(
        about = "Name the GitHub repo, GitLab project or Linear team or project a project's \
                 ideas come from. Only issues written or approved with a level label by the \
                 people named come in, and issues open now come in as Keep."
    )]
    Connect {
        project: ProjectId,
        #[arg(
            help = "The repo, as OWNER/REPO; on GitLab, GROUP/PROJECT or GROUP/SUBGROUP/PROJECT; \
                    on Linear a team's key, or TEAM/PROJECT with the slug of one of its projects"
        )]
        repo: String,
        #[arg(
            long = "on",
            default_value = "github",
            help = "Where the issues are: github, gitlab (gitlab.com) or linear"
        )]
        host: IdeaHost,
        #[arg(
            long = "person",
            help = "A login whose issues and labels count; repeat for more. The repo's owner if \
                    left out, which on GitLab names a person only when the project is theirs. \
                    On Linear the display name of a person; required"
        )]
        people: Vec<TrackerName>,
        #[arg(long = "as", help = AS_PERSON)]
        person: Option<PlumeName>,
    },
    #[command(about = "Stop a project taking ideas in, and forget the ones it had.")]
    Disconnect {
        project: ProjectId,
        #[arg(long = "as", help = AS_PERSON)]
        person: Option<PlumeName>,
    },
    #[command(
        about = "Set how far an idea goes: keep (nothing happens), work-it-out (the designer \
                 writes the spec, then waits for you) or build-it (the same, then it is built \
                 and merged by the gates). A level label a listed person puts on the issue later \
                 sets it again."
    )]
    Level {
        project: ProjectId,
        #[arg(help = "The number of the issue")]
        number: u64,
        level: IdeaLevel,
        #[arg(long = "as", help = AS_PERSON)]
        person: Option<PlumeName>,
    },
}

#[derive(Debug, Subcommand)]
enum AerieCommand {
    #[command(
        about = "List what Aerie did by itself in a project, newest first, each with what woke it \
                 and why, and which kinds of it are turned off."
    )]
    Show { project: ProjectId },
    #[command(
        about = "Turn off one kind of what Aerie does by itself in a project: answer-questions, \
                 get-stuck-work-going or put-fixes-on-board. Only a person does this."
    )]
    Stop {
        project: ProjectId,
        kind: String,
        #[arg(long = "as", help = AS_PERSON)]
        person: Option<PlumeName>,
    },
    #[command(
        about = "Set how many sessions of Aerie a project allows in a day; 0 allows none. A \
                 plume's question, stuck work or a repeated fault wakes Aerie only up to it. Only a \
                 person does this."
    )]
    Limit {
        project: ProjectId,
        wakes_a_day: u32,
        #[arg(long = "as", help = AS_PERSON)]
        person: Option<PlumeName>,
    },
    #[command(about = "Allow a kind of what Aerie does by itself in a project again.")]
    Allow {
        project: ProjectId,
        kind: String,
        #[arg(long = "as", help = AS_PERSON)]
        person: Option<PlumeName>,
    },
}

#[derive(Debug, Subcommand)]
enum GatesCommand {
    #[command(
        about = "Show the gates in order, and every change made to them with who made it and when."
    )]
    List { project: ProjectId },
    #[command(
        about = "Add a gate, at a place counted from 1 or last. The first three places are always \
                 fits-on-main, checks-are-green and matches-its-spec. Run a command and Cost \
                 limit take a setting after a colon: run-command:just test, cost-limit:5.00. Your \
                 approval holds only work that changes protected files by default, or all work \
                 as your-approval:everything."
    )]
    Add {
        project: ProjectId,
        gate: String,
        #[arg(long, help = "The place to put it at; last if left out")]
        place: Option<usize>,
        #[arg(long = "as", help = AS_PERSON)]
        person: Option<PlumeName>,
    },
    #[command(
        about = "Change the setting of a gate the project has, where it is: the command of \
                 run-command:COMMAND, the dollars of cost-limit:DOLLARS, or which work \
                 your-approval:everything or your-approval:protected-files holds."
    )]
    Set {
        project: ProjectId,
        gate: String,
        #[arg(long = "as", help = AS_PERSON)]
        person: Option<PlumeName>,
    },
    #[command(about = "Remove a gate. The first three cannot be removed.")]
    Remove {
        project: ProjectId,
        gate: String,
        #[arg(long = "as", help = AS_PERSON)]
        person: Option<PlumeName>,
    },
    #[command(about = "Move a gate to a place counted from 1, after the first three.")]
    Move {
        project: ProjectId,
        gate: String,
        place: usize,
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
    #[command(
        about = "Search the messages, decisions and work of every project, or of one, and print \
                 one short line for each match, at most ten, newest first."
    )]
    Find {
        #[arg(required = true, help = "Every word must be in a match")]
        words: Vec<String>,
        #[arg(long, help = "Look only in this project")]
        project: Option<ProjectId>,
    },
    #[command(about = "Start a project from a title, which gives it its id.")]
    StartProject { title: String },
    #[command(
        about = "Put a project aside so that the plumes work in others. What is being done is \
                 finished and handed in first; work that passed its check still merges."
    )]
    Suspend {
        project: ProjectId,
        #[arg(
            long,
            help = "End the sessions working in it at once; their work is saved and goes back to \
                    the board"
        )]
        now: bool,
        #[arg(long = "as", help = AS_PERSON)]
        person: Option<PlumeName>,
    },
    #[command(about = "Take a suspended project up again where it stopped.")]
    Unsuspend {
        project: ProjectId,
        #[arg(long = "as", help = AS_PERSON)]
        person: Option<PlumeName>,
    },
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
        about = "Print the page of a design a designer drew in a project's chat, exactly as it \
                 was kept. Every version stays; leave out --version for the latest."
    )]
    Design {
        project: ProjectId,
        name: String,
        #[arg(long, help = "The version to print; the latest if left out")]
        version: Option<u32>,
    },
    #[command(
        about = "Sign off one version of a design, or pick it from several. Only a person can; \
                 designers and plumes are refused. Leave out --version for the latest."
    )]
    SignOff {
        project: ProjectId,
        name: String,
        #[arg(long, help = "The version to sign off; the latest if left out")]
        version: Option<u32>,
        #[arg(long = "as", help = AS_PERSON)]
        person: Option<PlumeName>,
    },
    #[command(
        subcommand,
        about = "Read and write a piece of work's spec, kept as separate lines with what changed \
                 each."
    )]
    Spec(SpecCommand),
    #[command(
        subcommand,
        about = "Read and change which features wait for which to merge first, within a project \
                 or across projects."
    )]
    Waits(WaitsCommand),
    #[command(
        subcommand,
        about = "Show or change a project's merge gates: what work must pass before it merges by \
                 itself. The gates are fits-on-main, checks-are-green, matches-its-spec, \
                 design-sign-off and your-approval, and the ones a project adds: run-command and \
                 cost-limit."
    )]
    Gates(GatesCommand),
    #[command(
        subcommand,
        about = "Show what Aerie did by itself in a project, with what woke it and why, and turn \
                 off the kinds of it a project does not want: answer-questions, \
                 get-stuck-work-going and put-fixes-on-board."
    )]
    Aerie(AerieCommand),
    #[command(
        subcommand,
        about = "Take a project's ideas in from the issues of a GitHub repo or GitLab project, and set how far each \
                 goes."
    )]
    Ideas(IdeasCommand),
    #[command(
        about = "Say something in a project's chat without naming a thread. It starts a new \
                 thread, and the designer answers there and gives it a title."
    )]
    Say {
        project: ProjectId,
        text: Prose,
        #[arg(long = "as", help = AS_PERSON)]
        person: Option<PlumeName>,
    },
    #[command(about = "Say something in a thread of a project's chat.")]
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
        about = "Join two threads that are really one: every message, decision, proposal and item \
                 of the first moves into the second in time order, and the first is gone."
    )]
    JoinWork {
        project: ProjectId,
        #[arg(help = "The thread that goes away")]
        from: WorkId,
        #[arg(help = "The thread that keeps everything")]
        into: WorkId,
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
    Board {
        #[arg(long, help = "Also list the withdrawn items")]
        withdrawn: bool,
    },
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
        value_name = "PROJECT",
        help = "The project it belongs to, with everything that checks, reworks or splits it; alone, \
                it is taken whoever holds the item"
    )]
    project: Option<ProjectId>,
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
        value_name = "BOOL",
        num_args = 0..=1,
        default_missing_value = "true",
        help = "A person approves its pull request before it merges, whatever its project's \
                gates say: --hold-for-approval, or =false to let its project's gates alone \
                decide again; it is taken whoever holds the item, and while it waits to merge"
    )]
    hold_for_approval: Option<bool>,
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

fn start(mut args: Args) -> Result<ExitCode, StartError> {
    if let (Some(plume), Some(command)) = (args.acting_designer.take(), args.command.as_mut()) {
        let designer = Designer {
            plume,
            asked_by: args.acting_for.take(),
        };
        if let Err(refusal) = designer.prepare(command) {
            eprintln!("plumage: {refusal}");
            return Ok(ExitCode::FAILURE);
        }
    }
    let runtime = tokio::runtime::Runtime::new().map_err(StartError::Runtime)?;
    let _inside_runtime = runtime.enter();
    let board = match args.command {
        None => None,
        Some(Command::Board(command)) => Some(command),
        Some(Command::Project(command)) => {
            let api = GrpcBoardApi::new(&args.server).map_err(StartError::Server)?;
            let home = args
                .home
                .or_else(|| default_home(|name| std::env::var_os(name).map(PathBuf::from)));
            let roost = home.map(|home| RoostSocket::of(&home));
            return Ok(runtime.block_on(project::run(&api, roost.as_ref(), command)));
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
        Some(command) => {
            let home = args
                .home
                .or_else(|| default_home(|name| std::env::var_os(name).map(PathBuf::from)));
            let roost = home.map(|home| RoostSocket::of(&home));
            runtime.block_on(commands::run(&api, roost.as_ref(), command))
        }
    })
}
