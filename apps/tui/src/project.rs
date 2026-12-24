use std::process::ExitCode;

use plumage_client_app::{
    Archival, AskedQuestion, OpenWork, ProjectApi, ProjectApiError, ProjectList, ProjectView,
    age_label,
};
use plumage_kernel::{ChatMessage, Title, UnixMillis, WorkId, WorkState};

use crate::ProjectCommand;
use crate::commands::{named, print, say};
use crate::markdown::plain;
use crate::questions::{needs, question_rows};

fn names(work: &[WorkId]) -> String {
    work.iter()
        .map(WorkId::as_str)
        .collect::<Vec<_>>()
        .join(", ")
}

fn asked_text(asked: &AskedQuestion, now: UnixMillis, more: bool) -> String {
    let question = &asked.question;
    let ago = age_label(now, question.opening.at);
    if more {
        let rows: String = question_rows(question, now).into_iter().flatten().collect();
        return format!(
            "      {}: {}, asked {ago} ago\n{rows}",
            asked.title.as_str(),
            needs(question)
        );
    }
    let line = question
        .statement()
        .question
        .as_str()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    format!("      waits for your answer, asked {ago} ago: {line}\n")
}

fn open_text(open: &OpenWork, now: UnixMillis, more: bool) -> String {
    let state = match (open.work.archived, open.work.state) {
        (true, _) => "archived",
        (false, WorkState::Open) => "open",
        (false, WorkState::Done) => "done",
    };
    let mut text = format!(
        "  {:<24} {} ({state})\n",
        open.work.id.as_str(),
        open.work.label.as_str()
    );
    if let Some(asked) = &open.asked {
        text.push_str(&asked_text(asked, now, more));
    }
    text
}

fn message_text(message: &ChatMessage, label: &str, now: UnixMillis) -> String {
    let mut text = format!(
        "  {} on {label}, {} ago\n",
        message.by,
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

fn view_text(view: &ProjectView, more: bool) -> String {
    let mut text = format!("{} ({})\n", view.project.title.as_str(), view.project.id);
    text.push_str("\nopen work\n");
    if view.open.is_empty() {
        text.push_str("  none\n");
    }
    for open in &view.open {
        text.push_str(&open_text(open, view.now, more));
    }
    text.push_str("\nchat\n");
    if view.messages.is_empty() {
        text.push_str("  nothing said yet\n");
    }
    for message in &view.messages {
        let label = view
            .open
            .iter()
            .find(|open| open.work.id == message.work)
            .map_or_else(
                || message.work.to_string(),
                |open| open.work.label.as_str().to_owned(),
            );
        text.push_str(&message_text(message, &label, view.now));
    }
    text
}

fn list_text(list: &ProjectList, more: bool) -> String {
    let mut text = String::new();
    for listed in &list.projects {
        text.push_str(listed.project.title.as_str());
        text.push_str(" (");
        text.push_str(listed.project.id.as_str());
        text.push_str(")\n");
        if listed.open.is_empty() {
            text.push_str("  no open work\n");
        }
        for open in &listed.open {
            text.push_str(&open_text(open, list.now, more));
        }
    }
    if text.is_empty() {
        text.push_str("no projects\n");
    }
    text
}

pub async fn run<A: ProjectApi>(api: &A, command: ProjectCommand) -> ExitCode {
    match command {
        ProjectCommand::Projects { more, archived } => print(
            api.list_projects(archived)
                .await
                .map(|list| list_text(&list, more)),
        ),
        ProjectCommand::StartProject { title } => match Title::parse(&title) {
            Ok(title) => say(api
                .start_project(&title)
                .await
                .map(|started| format!("started {}", started.id))),
            Err(error) => {
                eprintln!("plumage: title: {error}");
                ExitCode::FAILURE
            }
        },
        ProjectCommand::Project {
            project,
            work,
            more,
            archived,
        } => print(
            api.read_project(&project, work.as_ref(), archived)
                .await
                .map(|view| view_text(&view, more)),
        ),
        ProjectCommand::SayInProject {
            project,
            work,
            text,
            person,
        } => {
            let said = api
                .say_in_project(&project, Some(&work), &named(person), &text)
                .await;
            say(said.map(|_| format!("said in {project} under {work}")))
        }
        ProjectCommand::Say {
            project,
            text,
            person,
        } => {
            let said = api
                .say_in_project(&project, None, &named(person), &text)
                .await;
            say(said.map(|_| {
                format!("said in {project}; the designer files it under the work it is about")
            }))
        }
        ProjectCommand::ArchiveWork {
            project,
            work,
            anyway,
        } => match api.archive_work(&project, &work, anyway).await {
            Ok(Archival::Done) => {
                say::<ProjectApiError>(Ok(format!("archived {} in {project}", names(&work))))
            }
            Ok(Archival::Waiting(waiting)) => {
                eprintln!(
                    "plumage: a plume waits on you for {}; nothing was archived. Answer it, or \
                     archive again with --anyway.",
                    names(&waiting)
                );
                ExitCode::FAILURE
            }
            Err(error) => say(Err::<String, _>(error)),
        },
        ProjectCommand::RestoreWork { project, work } => {
            let restored = api.restore_work(&project, &work).await;
            say(restored.map(|()| format!("brought back {} in {project}", names(&work))))
        }
        ProjectCommand::RemoveWork { project, work } => {
            let removed = api.remove_work(&project, &work).await;
            say(removed.map(|()| format!("removed {work} from {project}")))
        }
        ProjectCommand::RemoveProject { project } => {
            let removed = api.remove_project(&project).await;
            say(removed.map(|()| format!("removed {project}")))
        }
    }
}

#[cfg(test)]
mod tests {
    use plumage_client_app::{AskedQuestion, OpenWork, ProjectView};
    use plumage_kernel::{ChatMessage, Project, Title, UnixMillis, Work, WorkState};

    use super::view_text;
    use crate::questions::tests::question;

    fn work(id: &str, label: &str, waiting: bool) -> OpenWork {
        let asked = waiting.then(|| AskedQuestion {
            question: question("token-rotation", 1),
            title: Title::parse("Rotate tokens").unwrap(),
            outcome: None,
            explainer: None,
        });
        OpenWork {
            work: Work {
                id: id.parse().unwrap(),
                project: "plumage".parse().unwrap(),
                label: Title::parse(label).unwrap(),
                state: WorkState::Open,
                waiting: asked.as_ref().map(|asked| asked.question.id.clone()),
                archived: false,
                awaited: None,
            },
            asked,
        }
    }

    fn said(work: &str, by: &str, text: &str) -> ChatMessage {
        ChatMessage {
            work: work.parse().unwrap(),
            by: by.parse().unwrap(),
            at: UnixMillis::new(90_000),
            text: text.parse().unwrap(),
        }
    }

    fn view() -> ProjectView {
        ProjectView {
            now: UnixMillis::new(120_000),
            project: Project {
                id: "plumage".parse().unwrap(),
                title: Title::parse("Plumage").unwrap(),
                created_at: UnixMillis::new(0),
            },
            open: vec![
                work("tokens", "Token rotation", true),
                work("rail", "Side rail", false),
            ],
            messages: vec![
                said("tokens", "heron", "Rotating at midnight."),
                said("rail", "heron", "The rail ends in Settings."),
            ],
            ideas: Vec::new(),
        }
    }

    #[test]
    fn labels_each_message_with_its_work_and_shows_a_question_in_one_line() {
        let text = view_text(&view(), false);
        assert!(text.contains("heron on Token rotation, "));
        assert!(text.contains("heron on Side rail"));
        assert!(text.contains(
            "waits for your answer, asked 1 min ago: Should tokens rotate at midnight, or a day after they were made?\n"
        ));
        assert!(!text.contains("choices"));
    }

    #[test]
    fn shows_the_details_of_a_question_on_request() {
        let text = view_text(&view(), true);
        assert!(text.contains("choices"));
        assert!(text.contains("At midnight, which leads to: everyone is signed out at once"));
    }
}
