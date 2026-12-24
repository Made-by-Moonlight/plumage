use std::process::ExitCode;

use plumage_client_app::{BrainAuthor, Keeping, OpenWork, ProjectApi, ProjectView, age_label};
use plumage_kernel::{ChatMessage, UnixMillis, WorkState};

use crate::commands::{named, print, say};
use crate::markdown::plain;
use crate::{KeepingArgs, ProjectCommand};

fn keeping(args: KeepingArgs) -> Keeping {
    Keeping {
        repo: args.repo,
        commit: args.commit,
        author: BrainAuthor {
            plume: named(args.person),
            item: args.item,
            model: args.model,
        },
    }
}

fn open_text(open: &OpenWork, now: UnixMillis) -> String {
    let state = match open.work.state {
        WorkState::Open => "open",
        WorkState::Done => "done",
    };
    let mut text = format!(
        "  {:<24} {} ({state})\n",
        open.work.id.as_str(),
        open.work.label.as_str()
    );
    if let Some(asked) = &open.asked {
        text.push_str("      waits on a person: ");
        text.push_str(&asked.question.id.to_string());
        text.push_str(" about ");
        text.push_str(asked.title.as_str());
        text.push_str(", asked ");
        text.push_str(&age_label(now, asked.question.opening.at));
        text.push_str(" ago\n");
    }
    text
}

fn message_text(message: &ChatMessage, now: UnixMillis) -> String {
    let mut text = format!(
        "  {} on {}, {} ago\n",
        message.by,
        message.work,
        age_label(now, message.at)
    );
    for line in plain(message.text.as_str()).lines() {
        if !line.is_empty() {
            text.push_str("    ");
            text.push_str(line);
        }
        text.push('\n');
    }
    text
}

fn view_text(view: &ProjectView) -> String {
    let mut text = format!("{} ({})\n", view.project.title.as_str(), view.project.id);
    text.push_str("\nopen work\n");
    if view.open.is_empty() {
        text.push_str("  none\n");
    }
    for open in &view.open {
        text.push_str(&open_text(open, view.now));
    }
    text.push_str("\nchat\n");
    if view.messages.is_empty() {
        text.push_str("  nothing said yet\n");
    }
    for message in &view.messages {
        text.push_str(&message_text(message, view.now));
    }
    text
}

pub async fn run<A: ProjectApi>(api: &A, command: ProjectCommand) -> ExitCode {
    match command {
        ProjectCommand::Project { project, work } => print(
            api.read_project(&project, work.as_ref())
                .await
                .map(|view| view_text(&view)),
        ),
        ProjectCommand::SayInProject {
            project,
            work,
            text,
            person,
        } => {
            let said = api
                .say_in_project(&project, &work, &named(person), &text)
                .await;
            say(said.map(|_| format!("said in {project} under {work}")))
        }
        ProjectCommand::RemoveWork {
            project,
            work,
            keeping: args,
        } => {
            let removed = api.remove_work(&project, &work, &keeping(args)).await;
            say(removed.map(|()| format!("removed {work} from {project}")))
        }
        ProjectCommand::RemoveProject {
            project,
            keeping: args,
        } => {
            let removed = api.remove_project(&project, &keeping(args)).await;
            say(removed.map(|()| format!("removed {project}")))
        }
    }
}
