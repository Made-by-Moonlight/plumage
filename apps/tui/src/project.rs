use std::process::ExitCode;

use plumage_client_app::{
    Accepted, Archival, AskedQuestion, OpenWork, ProjectApi, ProjectApiError, ProjectList,
    ProjectView, RoostControl, age_label, chat_notice,
};
use plumage_kernel::{
    ChatMessage, ChatProposal, PlumeName, ProjectId, ProposalId, SentItem, Title, UnixMillis,
    WorkId, WorkIdeas, WorkState,
};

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
    for asked in &open.asked {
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

fn accepted_text(accepted: &Accepted) -> String {
    let recorded = accepted
        .decision
        .iter()
        .map(|decision| format!("\n  recorded {}", decision.id));
    let items = accepted.items.iter().map(|item| format!("\n  item {item}"));
    ["sent to the board".to_owned()]
        .into_iter()
        .chain(recorded)
        .chain(items)
        .collect()
}

fn proposal_text(proposal: &ChatProposal, project: &ProjectId) -> String {
    let ruling = proposal.ruling.iter().flat_map(|ruling| {
        let why = plain(ruling.why.as_str())
            .lines()
            .filter(|line| !line.is_empty())
            .map(|line| format!("        {line}\n"))
            .collect::<Vec<_>>();
        let considered = ruling
            .considered
            .iter()
            .map(|other| format!("        not taken: {other}\n"));
        std::iter::once(format!("      decision: {}\n", ruling.decided))
            .chain(why)
            .chain(considered)
            .collect::<Vec<_>>()
    });
    let drafts = proposal.drafts.iter().flat_map(|draft| {
        let judge = draft
            .judge
            .iter()
            .map(|point| format!("        judge: {point}\n"));
        std::iter::once(format!(
            "      draft {}: {}\n",
            draft.name,
            draft.title.as_str()
        ))
        .chain(judge)
        .collect::<Vec<_>>()
    });
    let id = &proposal.id;
    std::iter::once(format!("    {} proposes ({id})\n", proposal.by))
        .chain(ruling)
        .chain(drafts)
        .chain([
            format!("      send to the board: plumage accept-proposal {project} {id}\n"),
            format!("      put aside: plumage discard-proposal {project} {id}\n"),
        ])
        .collect()
}

fn sent_text(sent: &SentItem, ideas: &WorkIdeas, project: &ProjectId, label: &str) -> String {
    format!(
        "    sent {}: {} (from {label}, plumage project {} --work {})\n",
        sent.draft.name,
        sent.draft.title.as_str(),
        project,
        ideas.work
    )
}

fn answer_text(view: &ProjectView, index: usize, message: &ChatMessage) -> String {
    view.ideas
        .iter()
        .flat_map(|ideas| {
            ideas
                .proposals
                .iter()
                .filter(|proposal| proposal.handled.is_none())
                .filter(move |proposal| ideas.answer_index(proposal, &view.messages) == Some(index))
        })
        .map(|proposal| proposal_text(proposal, &view.project.id))
        .chain(
            view.ideas
                .iter()
                .filter(|ideas| ideas.work == message.work && is_last_of_work(view, index, message))
                .flat_map(|ideas| ideas.sent.iter().map(move |sent| (ideas, sent)))
                .map(|(ideas, sent)| {
                    sent_text(sent, ideas, &view.project.id, &label_of(view, message))
                }),
        )
        .collect()
}

fn is_last_of_work(view: &ProjectView, index: usize, message: &ChatMessage) -> bool {
    view.messages
        .iter()
        .rposition(|other| other.work == message.work)
        == Some(index)
}

fn label_of(view: &ProjectView, message: &ChatMessage) -> String {
    view.open
        .iter()
        .find(|open| open.work.id == message.work)
        .map_or_else(
            || message.work.to_string(),
            |open| open.work.label.as_str().to_owned(),
        )
}

fn view_text(view: &ProjectView, notice: Option<&str>, more: bool) -> String {
    let mut text = format!("{} ({})\n", view.project.title.as_str(), view.project.id);
    text.push_str("\nopen work\n");
    if view.open.is_empty() {
        text.push_str("  none\n");
    }
    for open in &view.open {
        text.push_str(&open_text(open, view.now, more));
    }
    text.push_str("\nchat\n");
    if let Some(notice) = notice {
        text.push_str("  ");
        text.push_str(notice);
        text.push('\n');
    }
    if view.messages.is_empty() {
        text.push_str("  nothing said yet\n");
    }
    for (index, message) in view.messages.iter().enumerate() {
        let label = label_of(view, message);
        text.push_str(&message_text(message, &label, view.now));
        text.push_str(&answer_text(view, index, message));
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

async fn discard<A: ProjectApi>(
    api: &A,
    project: &ProjectId,
    proposal: &ProposalId,
    person: Option<PlumeName>,
) -> ExitCode {
    let discarded = api
        .discard_chat_proposal(project, proposal, &named(person))
        .await;
    say(discarded.map(|()| format!("put aside {proposal} in {project}")))
}

async fn archive<A: ProjectApi>(
    api: &A,
    project: &ProjectId,
    work: &[WorkId],
    anyway: bool,
) -> ExitCode {
    match api.archive_work(project, work, anyway).await {
        Ok(Archival::Done) => {
            say::<ProjectApiError>(Ok(format!("archived {} in {project}", names(work))))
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
    }
}

pub async fn run<A: ProjectApi, R: RoostControl>(
    api: &A,
    roost: Option<&R>,
    command: ProjectCommand,
) -> ExitCode {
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
        } => {
            let view = api.read_project(&project, work.as_ref(), archived).await;
            let notice = match &view {
                Ok(_) => chat_notice(roost).await,
                Err(_failed) => None,
            };
            print(view.map(|view| view_text(&view, notice, more)))
        }
        ProjectCommand::SayInProject {
            project,
            work,
            text,
            person,
        } => {
            let said = api
                .say_in_project(&project, Some(&work), &named(person), &text, &[])
                .await;
            say(said.map(|_| format!("said in {project} under {work}")))
        }
        ProjectCommand::Say {
            project,
            text,
            person,
        } => {
            let said = api
                .say_in_project(&project, None, &named(person), &text, &[])
                .await;
            say(said
                .map(|_| format!("said in {project}, in a new thread; the designer answers there")))
        }
        ProjectCommand::AcceptProposal {
            project,
            proposal,
            person,
        } => {
            let accepted = api
                .accept_chat_proposal(&project, &proposal, &named(person))
                .await;
            say(accepted.map(|accepted| accepted_text(&accepted)))
        }
        ProjectCommand::DiscardProposal {
            project,
            proposal,
            person,
        } => discard(api, &project, &proposal, person).await,
        ProjectCommand::ArchiveWork {
            project,
            work,
            anyway,
        } => archive(api, &project, &work, anyway).await,
        ProjectCommand::RestoreWork { project, work } => {
            let restored = api.restore_work(&project, &work).await;
            say(restored.map(|()| format!("brought back {} in {project}", names(&work))))
        }
        ProjectCommand::JoinWork {
            project,
            from,
            into,
        } => {
            let joined = api.join_work(&project, &from, &into).await;
            say(joined.map(|()| format!("joined {from} into {into} in {project}")))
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
    use std::collections::BTreeSet;

    use plumage_kernel::{
        ChatMessage, ChatProposal, DraftItem, Handled, Outcome, Project, Ruling, SentItem, Title,
        UnixMillis, Work, WorkIdeas, WorkState,
    };

    use super::view_text;
    use crate::questions::tests::question;

    fn work(id: &str, label: &str, waiting: bool) -> OpenWork {
        let asked: Vec<AskedQuestion> = waiting
            .then(|| AskedQuestion {
                question: question("token-rotation", 1),
                title: Title::parse("Rotate tokens").unwrap(),
                outcome: None,
                explainer: None,
            })
            .into_iter()
            .collect();
        OpenWork {
            work: Work {
                id: id.parse().unwrap(),
                project: "plumage".parse().unwrap(),
                label: Title::parse(label).unwrap(),
                state: WorkState::Open,
                waiting: asked.first().map(|asked| asked.question.id.clone()),
                archived: false,
                awaited: None,
            },
            asked,
            replies: 0,
            latest_reply: None,
            designer: None,
        }
    }

    fn said(work: &str, by: &str, text: &str) -> ChatMessage {
        ChatMessage {
            work: work.parse().unwrap(),
            by: by.parse().unwrap(),
            at: UnixMillis::new(90_000),
            text: text.parse().unwrap(),
            images: Vec::new(),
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
        let text = view_text(&view(), None, false);
        assert!(text.contains("heron on Token rotation, "));
        assert!(text.contains("heron on Side rail"));
        assert!(text.contains(
            "waits for your answer, asked 1 min ago: Should tokens rotate at midnight, or a day after they were made?\n"
        ));
        assert!(!text.contains("choices"));
    }

    #[test]
    fn shows_a_pending_proposal_and_a_sent_item_under_the_chat_of_their_work() {
        let draft = |name: &str| DraftItem {
            name: name.parse().unwrap(),
            title: Title::parse("Rotate at midnight").unwrap(),
            decision: "tokens-d1".parse().unwrap(),
            tags: BTreeSet::new(),
            outcome: Outcome::parse("Tokens rotate.").unwrap(),
            why: None,
            repo: None,
            checks: Vec::new(),
            paths: Vec::new(),
            out_of_scope: Vec::new(),
            judge: vec!["Tokens rotate at midnight".parse().unwrap()],
            reads: BTreeSet::new(),
            needs: BTreeSet::new(),
            issues: BTreeSet::new(),
            priority: false,
        };
        let mut ideas = WorkIdeas::none(&"tokens".parse().unwrap());
        ideas.proposals.push(ChatProposal {
            id: "tokens-p1".parse().unwrap(),
            by: "heron".parse().unwrap(),
            at: UnixMillis::new(100_000),
            ruling: Some(Ruling {
                decided: "Rotate at midnight".parse().unwrap(),
                why: "One moment is easy to explain.".parse().unwrap(),
                considered: vec!["A day after".parse().unwrap()],
            }),
            drafts: vec![draft("rotate-tokens")],
            handled: None,
        });
        ideas.sent.push(SentItem {
            draft: draft("earlier-item"),
            by: "ana".parse().unwrap(),
            at: UnixMillis::new(50_000),
        });
        let mut view = view();
        view.ideas = vec![ideas];
        let text = view_text(&view, None, false);
        assert!(text.contains("decision: Rotate at midnight"));
        assert!(text.contains("not taken: A day after"));
        assert!(text.contains("draft rotate-tokens: Rotate at midnight"));
        assert!(text.contains("judge: Tokens rotate at midnight"));
        assert!(text.contains("plumage accept-proposal plumage tokens-p1"));
        assert!(text.contains("plumage discard-proposal plumage tokens-p1"));
        assert!(text.contains("sent earlier-item: Rotate at midnight"));
        assert!(text.contains("plumage project plumage --work tokens"));
        let rail = text.find("heron on Side rail").unwrap();
        assert!(text.find("tokens-p1").unwrap() < rail);
    }

    #[test]
    fn shows_a_proposal_under_the_answer_that_made_it_not_a_later_message() {
        let mut ideas = WorkIdeas::none(&"tokens".parse().unwrap());
        ideas.proposals.push(ChatProposal {
            id: "tokens-p1".parse().unwrap(),
            by: "heron".parse().unwrap(),
            at: UnixMillis::new(80_000),
            ruling: None,
            drafts: Vec::new(),
            handled: None,
        });
        let mut view = view();
        view.messages = vec![
            said("tokens", "heron", "Rotating at midnight."),
            said("tokens", "ana", "Thanks, and the rail?"),
        ];
        view.ideas = vec![ideas];
        let text = view_text(&view, None, false);
        let proposal = text.find("tokens-p1").unwrap();
        assert!(text.find("Rotating at midnight.").unwrap() < proposal);
        assert!(proposal < text.find("Thanks, and the rail?").unwrap());
    }

    #[test]
    fn leaves_out_a_proposal_somebody_handled() {
        let mut ideas = WorkIdeas::none(&"tokens".parse().unwrap());
        ideas.proposals.push(ChatProposal {
            id: "tokens-p1".parse().unwrap(),
            by: "heron".parse().unwrap(),
            at: UnixMillis::new(100_000),
            ruling: None,
            drafts: Vec::new(),
            handled: Some(Handled {
                by: "ana".parse().unwrap(),
                at: UnixMillis::new(110_000),
                accepted: false,
            }),
        });
        let mut view = view();
        view.ideas = vec![ideas];
        assert!(!view_text(&view, None, false).contains("tokens-p1"));
    }

    #[test]
    fn shows_the_details_of_a_question_on_request() {
        let text = view_text(&view(), None, true);
        assert!(text.contains("choices"));
        assert!(text.contains("At midnight, which leads to: everyone is signed out at once"));
    }

    #[test]
    fn the_chat_says_when_github_cannot_be_reached() {
        let text = view_text(
            &view(),
            Some("GitHub can't be reached; unlock your keys."),
            false,
        );
        let (_, chat) = text.split_once("\nchat\n").unwrap();
        assert!(chat.starts_with("  GitHub can't be reached"), "{chat}");
        assert!(!view_text(&view(), None, false).contains("GitHub"));
    }
}
