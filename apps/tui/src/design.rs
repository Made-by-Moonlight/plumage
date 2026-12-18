use std::process::ExitCode;

use plumage_client_app::{DesignActions, DesignApi, DesignView, NewThread, ThreadView, age_label};
use plumage_kernel::{
    Decision, DraftItem, ItemName, PlumeName, Ruling, Thread, ThreadId, Title, UnixMillis,
};

use crate::commands::{named, print, say};
use crate::detail::{row, rows};
use crate::questions::question_rows;
use crate::{DesignCommand, DraftArgs, RulingArgs};

const HOW: &str = "Print one with `plumage thread ID`.";

fn ruling(args: RulingArgs) -> Ruling {
    Ruling {
        decided: args.decided,
        why: args.why,
        considered: args.considered,
    }
}

fn draft(args: DraftArgs, title: Title) -> DraftItem {
    DraftItem {
        name: args.name,
        title,
        decision: args.decision,
        tags: args.tags.into_iter().collect(),
        outcome: args.outcome,
        why: args.why,
        repo: args.repo,
        checks: args.checks,
        paths: args.paths,
        out_of_scope: args.out_of_scope,
        needs: args.needs.into_iter().collect(),
    }
}

fn counted(count: usize, one: &str, many: &str) -> String {
    match count {
        1 => format!("1 {one}"),
        count => format!("{count} {many}"),
    }
}

fn summary(view: &ThreadView, now: UnixMillis) -> String {
    let thread = &view.thread;
    let state = match &thread.closed {
        Some(closing) => format!("closed by {}", closing.by),
        None => format!("active {} ago", age_label(now, thread.last_active())),
    };
    let mut parts = vec![
        state,
        counted(thread.decisions.len(), "decision", "decisions"),
        counted(thread.drafts.len(), "draft", "drafts"),
    ];
    if !thread.sent.is_empty() {
        parts.push(format!("{} on the board", thread.sent.len()));
    }
    let waiting = view.open_questions().count();
    if waiting > 0 {
        parts.push(counted(waiting, "question waits", "questions wait"));
    }
    format!(
        "  {:<32} {}\n      {}\n",
        thread.id.as_str(),
        thread.title.as_str(),
        parts.join(", ")
    )
}

pub fn threads_text(view: &DesignView) -> String {
    let open = view
        .threads
        .iter()
        .filter(|thread| thread.is_open())
        .count();
    let mut text = match open {
        0 => "No design thread is open. Start one with `plumage new-thread TITLE`.\n".to_owned(),
        1 => format!("1 design thread is open. {HOW}\n"),
        many => format!("{many} design threads are open. {HOW}\n"),
    };
    for thread in &view.threads {
        text.push_str(&summary(thread, view.now));
    }
    text
}

pub fn decision_text(decision: &Decision, now: UnixMillis) -> String {
    let latest = decision.latest();
    let mut text = format!(
        "  {}, {} decided {} ago\n",
        decision.id,
        decision.first.by,
        age_label(now, decision.first.at)
    );
    let mut lines = vec![
        row("decided", Some(&latest.ruling.decided)),
        row("why", Some(&latest.ruling.why)),
        rows("considered", &latest.ruling.considered),
        row("answers", decision.answers.as_ref()),
    ];
    for earlier in decision.wordings().take(decision.edits.len()) {
        lines.push(row("worded once", Some(&earlier.ruling.decided)));
    }
    if !decision.edits.is_empty() {
        lines.push(Some(format!(
            "    edited by {} {} ago\n",
            latest.by,
            age_label(now, latest.at)
        )));
    }
    text.extend(lines.into_iter().flatten());
    text
}

fn draft_text(draft: &DraftItem) -> String {
    let lines = [
        row("title", Some(&draft.title.as_str())),
        row("decision", Some(&draft.decision)),
        row("outcome", Some(&draft.outcome)),
        row("why", draft.why.as_ref()),
        row("repo", draft.repo.as_ref()),
        rows("tags", &draft.tags.iter().collect::<Vec<_>>()),
        rows("checks", &draft.checks),
        rows("paths", &draft.paths),
        rows("out of scope", &draft.out_of_scope),
        rows("needs", &draft.needs.iter().collect::<Vec<_>>()),
    ];
    let mut text = format!("  {}\n", draft.name);
    text.extend(lines.into_iter().flatten());
    text
}

fn section(heading: &str, body: &[String]) -> String {
    if body.is_empty() {
        String::new()
    } else {
        format!("\n{heading}\n{}", body.concat())
    }
}

pub fn thread_text(view: &ThreadView, now: UnixMillis) -> String {
    let Thread {
        id,
        title,
        tags,
        repo,
        started_by,
        started_at,
        messages,
        decisions,
        drafts,
        sent,
        closed,
    } = &view.thread;
    let state = match closed {
        Some(closing) => format!(
            "closed by {} {} ago",
            closing.by,
            age_label(now, closing.at)
        ),
        None => "open".to_owned(),
    };
    let heading = [
        Some(format!("{id}: {}\n{state}\n", title.as_str())),
        row(
            "started",
            Some(&format!(
                "by {started_by} {} ago",
                age_label(now, *started_at)
            )),
        ),
        row("repo", repo.as_ref()),
        rows("tags", &tags.iter().collect::<Vec<_>>()),
    ];
    let said = messages.iter().map(|message| {
        let ago = age_label(now, message.at);
        let mut text = format!("  {} {ago} ago\n", message.by);
        for line in message.text.as_str().lines() {
            text.push_str("    ");
            text.push_str(line);
            text.push('\n');
        }
        text
    });
    let asked = view.questions.iter().map(|asked| {
        let question = &asked.question;
        let first = format!(
            "  {} about {}, {} asked {} ago\n",
            question.id,
            question.item,
            question.asked_by(),
            age_label(now, question.opening.at)
        );
        std::iter::once(Some(first))
            .chain(question_rows(question, now))
            .flatten()
            .collect::<String>()
    });
    let on_board = sent.iter().map(|sent| {
        format!(
            "  {:<28} sent by {} {} ago\n",
            sent.draft.name.as_str(),
            sent.by,
            age_label(now, sent.at)
        )
    });
    [
        heading.into_iter().flatten().collect(),
        section("Said", &said.collect::<Vec<_>>()),
        section(
            "Decisions",
            &decisions
                .iter()
                .map(|decision| decision_text(decision, now))
                .collect::<Vec<_>>(),
        ),
        section("Questions from the swarm", &asked.collect::<Vec<_>>()),
        section("Drafts", &drafts.iter().map(draft_text).collect::<Vec<_>>()),
        section("On the board", &on_board.collect::<Vec<_>>()),
    ]
    .concat()
}

async fn show<A: DesignApi>(actions: &DesignActions<'_, A>, thread: &ThreadId) -> ExitCode {
    let loaded = actions.load().await.map(|view| {
        view.thread(thread.as_str())
            .map(|found| thread_text(found, view.now))
    });
    match loaded {
        Ok(None) => {
            eprintln!("plumage: there is no thread {thread}");
            ExitCode::FAILURE
        }
        Ok(Some(text)) => print(Ok::<_, std::io::Error>(text)),
        Err(error) => print(Err::<String, _>(error)),
    }
}

async fn draft_work<A: DesignApi>(actions: &DesignActions<'_, A>, args: DraftArgs) -> ExitCode {
    match Title::parse(&args.title) {
        Ok(title) => {
            let thread = args.thread.clone();
            let drafted = draft(args, title);
            let name = drafted.name.clone();
            let written = actions.draft(&thread, &drafted).await;
            say(written.map(|thread| {
                format!(
                    "drafted {name} in {}; {} waiting to be sent",
                    thread.id,
                    counted(thread.drafts.len(), "draft is", "drafts are")
                )
            }))
        }
        Err(error) => {
            eprintln!("plumage: --title: {error}");
            ExitCode::FAILURE
        }
    }
}

async fn send<A: DesignApi>(
    actions: &DesignActions<'_, A>,
    thread: &ThreadId,
    person: Option<PlumeName>,
) -> ExitCode {
    let sent = actions.send(thread, &named(person)).await;
    say(sent.map(|sent| match sent.items.as_slice() {
        [] => format!(
            "everything drafted in {} is on the board already",
            sent.thread.id
        ),
        items => {
            let names: Vec<&str> = items.iter().map(ItemName::as_str).collect();
            format!(
                "put {} on the board: {}",
                counted(items.len(), "item", "items"),
                names.join(", ")
            )
        }
    }))
}

async fn start<A: DesignApi>(
    actions: &DesignActions<'_, A>,
    title: &str,
    new: impl FnOnce(Title) -> NewThread,
) -> ExitCode {
    match Title::parse(title) {
        Ok(title) => {
            let started = actions.start(&new(title)).await;
            say(started.map(|thread| format!("started {}", thread.id)))
        }
        Err(error) => {
            eprintln!("plumage: title: {error}");
            ExitCode::FAILURE
        }
    }
}

pub async fn run<A: DesignApi>(api: &A, command: DesignCommand) -> ExitCode {
    let actions = DesignActions { api };
    match command {
        DesignCommand::Threads => print(actions.load().await.map(|view| threads_text(&view))),
        DesignCommand::Thread { thread } => show(&actions, &thread).await,
        DesignCommand::NewThread {
            title,
            tags,
            repo,
            text,
            person,
        } => {
            start(&actions, &title, |title| NewThread {
                title,
                tags,
                repo,
                by: named(person),
                first: text,
            })
            .await
        }
        DesignCommand::Say {
            thread,
            text,
            person,
        } => {
            let said = actions.say(&thread, &named(person), &text).await;
            say(said.map(|thread| format!("said in {}", thread.id)))
        }
        DesignCommand::Decide {
            thread,
            ruling: args,
            person,
        } => {
            let decided = actions.decide(&thread, &named(person), &ruling(args)).await;
            say(decided.map(|decision| format!("recorded {}", decision.id)))
        }
        DesignCommand::Redecide {
            decision,
            ruling: args,
            person,
        } => {
            let edited = actions.edit(&decision, &named(person), &ruling(args)).await;
            say(edited.map(|decision| {
                format!(
                    "worded {} anew; its {} earlier wordings are kept",
                    decision.id,
                    decision.edits.len()
                )
            }))
        }
        DesignCommand::Draft(args) => draft_work(&actions, *args).await,
        DesignCommand::Discard { thread, name } => {
            let discarded = actions.discard(&thread, &name).await;
            say(discarded.map(|thread| format!("discarded {name} from {}", thread.id)))
        }
        DesignCommand::Send { thread, person } => send(&actions, &thread, person).await,
        DesignCommand::CloseThread {
            thread,
            reopen,
            person,
        } => {
            let changed = actions.close(&thread, &named(person), reopen).await;
            say(changed.map(|thread| match thread.closed {
                Some(_) => format!("closed {}", thread.id),
                None => format!("{} is open", thread.id),
            }))
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use plumage_client_app::{AskedQuestion, DesignView, ThreadView};
    use plumage_kernel::{
        Closing, Decision, DecisionId, DraftItem, Message, PlumeName, Recorded, Ruling, SentItem,
        Thread, ThreadId, Title, UnixMillis,
    };

    use super::{thread_text, threads_text};
    use crate::questions::tests::answered;

    fn ana() -> PlumeName {
        PlumeName::parse("ana").unwrap()
    }

    fn ruling(decided: &str) -> Ruling {
        Ruling {
            decided: decided.parse().unwrap(),
            why: "A leak lasts no longer.".parse().unwrap(),
            considered: vec!["A week".parse().unwrap(), "Never".parse().unwrap()],
        }
    }

    fn draft(name: &str) -> DraftItem {
        DraftItem {
            name: name.parse().unwrap(),
            title: Title::parse("Rotate plume tokens daily").unwrap(),
            decision: DecisionId::parse("token-lives-d1").unwrap(),
            tags: BTreeSet::from(["auth".parse().unwrap()]),
            outcome: "No token lives longer than a day.".parse().unwrap(),
            why: Some("Tokens leak.".parse().unwrap()),
            repo: None,
            checks: vec!["just test".parse().unwrap()],
            paths: Vec::new(),
            out_of_scope: vec!["The login page".parse().unwrap()],
            needs: BTreeSet::from(["clock-port".parse().unwrap()]),
        }
    }

    fn thread() -> ThreadView {
        let first = Decision {
            id: DecisionId::parse("token-lives-d1").unwrap(),
            answers: None,
            first: Recorded {
                by: ana(),
                at: UnixMillis::new(30_000),
                ruling: ruling("Tokens live a week."),
            },
            edits: Vec::new(),
        };
        ThreadView {
            thread: Thread {
                id: ThreadId::parse("token-lives").unwrap(),
                title: Title::parse("Token lives").unwrap(),
                tags: BTreeSet::from(["auth".parse().unwrap()]),
                repo: Some("made-by-moonlight/plumage".parse().unwrap()),
                started_by: ana(),
                started_at: UnixMillis::new(0),
                messages: vec![Message {
                    by: ana(),
                    at: UnixMillis::new(0),
                    text: "How long should a token live?\nA day seems enough."
                        .parse()
                        .unwrap(),
                }],
                decisions: vec![first.edited(
                    &ana(),
                    UnixMillis::new(60_000),
                    ruling("Tokens live a day."),
                )],
                drafts: vec![draft("token-rotation")],
                sent: vec![SentItem {
                    draft: draft("clock-port"),
                    by: ana(),
                    at: UnixMillis::new(90_000),
                }],
                closed: None,
            },
            questions: Vec::<AskedQuestion>::new(),
        }
    }

    #[test]
    fn prints_everything_in_a_thread() {
        let mut view = thread();
        let mut asked = answered("token-rotation", 1);
        asked.later.clear();
        view.questions.push(AskedQuestion {
            question: asked,
            title: Title::parse("Rotate plume tokens daily").unwrap(),
            outcome: None,
            explainer: None,
        });
        insta::assert_snapshot!(thread_text(&view, UnixMillis::new(120_000)));
    }

    #[test]
    fn lists_open_threads_first() {
        let mut closed = thread();
        closed.thread.id = ThreadId::parse("old-idea").unwrap();
        closed.thread.closed = Some(Closing {
            by: ana(),
            at: UnixMillis::new(100_000),
        });
        let view = DesignView {
            now: UnixMillis::new(120_000),
            threads: vec![thread(), closed],
        };
        insta::assert_snapshot!(threads_text(&view));
        let none = DesignView {
            now: UnixMillis::new(0),
            threads: Vec::new(),
        };
        assert!(threads_text(&none).starts_with("No design thread is open."));
    }
}
