use std::process::ExitCode;

use plumage_client_app::{
    AcceptedProposal, DesignActions, DesignApi, DesignView, Designing, NewThread,
    ProposalAcceptance, ProposalActionError, RoostControl, ThreadView, add_proposed_repos,
    age_label,
};
use plumage_kernel::{
    Decision, DraftItem, ItemName, Message, PlumeName, Proposal, ProposalId, Prose, Ruling, Tag,
    Thread, ThreadFiling, ThreadId, ThreadKind, Title, UnixMillis,
};

use crate::commands::{named, print, say};
use crate::detail::{row, rows};
use crate::markdown::plain;
use crate::questions::{needs, question_rows};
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
        reads: args.reads.into_iter().collect(),
        needs: args.needs.into_iter().collect(),
        issues: std::collections::BTreeSet::default(),
        priority: args.priority,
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
        0 => "No design thread is open. Start one with `plumage new-thread WHAT YOU WANT TO \
              WORK OUT`.\n"
            .to_owned(),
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
        row("why", Some(&plain(latest.ruling.why.as_str()))),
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
        row("outcome", Some(&plain(draft.outcome.as_str()))),
        row(
            "why",
            draft.why.as_ref().map(|why| plain(why.as_str())).as_ref(),
        ),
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

fn designing_text(designing: &Designing) -> Option<String> {
    match designing {
        Designing::Off => None,
        Designing::Ready => Some("design agent: on\n".to_owned()),
        Designing::Writing { .. } => {
            Some("design agent: a designer is writing a reply\n".to_owned())
        }
        Designing::Waiting => Some("design agent: a designer will reply soon\n".to_owned()),
        Designing::NobodyAround => Some(
            "design agent: on, but no designer plume is running, so nobody will \
             reply; add one with `plumage spawn --designer`, or resume a paused one\n"
                .to_owned(),
        ),
    }
}

fn proposal_text(proposal: &Proposal, now: UnixMillis) -> String {
    let fate = match &proposal.handled {
        None => "waits for you: `plumage accept` or `plumage put-aside`".to_owned(),
        Some(handled) if handled.accepted => format!("accepted by {}", handled.by),
        Some(handled) => format!("put aside by {}", handled.by),
    };
    let mut text = format!(
        "  {} proposed {} ago, {fate}\n",
        proposal.id,
        age_label(now, proposal.at)
    );
    let ruling = proposal.ruling.iter();
    let decided = ruling.clone().map(|ruling| {
        let why = plain(ruling.why.as_str()).replace('\n', "\n         ");
        format!("    decide: {}\n    why: {why}\n", ruling.decided)
    });
    let considered = ruling
        .flat_map(|ruling| &ruling.considered)
        .map(|considered| format!("    considered: {considered}\n"));
    let refused = proposal.refused.iter().map(|refused| {
        format!(
            "    not accepted: {}'s try failed: {}\n",
            refused.by, refused.reason
        )
    });
    let drafts = proposal.drafts.iter().map(|draft| match &draft.repo {
        Some(repo) => format!(
            "    draft {} in {repo}: {}\n",
            draft.name,
            draft.title.as_str()
        ),
        None => format!("    draft {}: {}\n", draft.name, draft.title.as_str()),
    });
    let repos = proposal
        .repos
        .iter()
        .map(|repo| format!("    add repo {} from {}\n", repo.name, repo.remote));
    let threads = proposal.threads.iter().map(|split| {
        let follows: Vec<String> = split.follows.iter().map(ToString::to_string).collect();
        if follows.is_empty() {
            format!("    feature thread: {}\n", split.title.as_str())
        } else {
            format!(
                "    feature thread: {}, following {}\n",
                split.title.as_str(),
                follows.join(", ")
            )
        }
    });
    text.extend(
        refused
            .chain(decided)
            .chain(considered)
            .chain(drafts)
            .chain(threads)
            .chain(repos),
    );
    text
}

fn message_text(message: &Message, now: UnixMillis) -> String {
    let ago = age_label(now, message.at);
    let speaker = if message.designer {
        "designer"
    } else {
        message.by.as_str()
    };
    let mut text = format!("  {speaker} {ago} ago\n");
    for line in plain(message.text.as_str()).lines() {
        if !line.is_empty() {
            text.push_str("    ");
            text.push_str(line);
        }
        text.push('\n');
    }
    text
}

pub fn thread_text(view: &ThreadView, design: &DesignView) -> String {
    let now = design.now;
    let Thread {
        id,
        title,
        tags,
        repo,
        reads,
        started_by,
        started_at,
        messages,
        decisions,
        drafts,
        sent,
        closed,
        design_agent: _,
        awaited: _,
        proposals,
        untitled,
        kind,
        follows,
        opened_for,
        issues: _,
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
        untitled.then(|| {
            "untitled: named after its first words until a designer or you name it\n".to_owned()
        }),
        (*kind == ThreadKind::BigPicture).then(|| {
            "big picture: decisions across features; it drafts no work, start feature threads \
             from it with `plumage new-thread --follows DECISION`\n"
                .to_owned()
        }),
        rows("follows", &follows.iter().collect::<Vec<_>>()),
        row("opened for", opened_for.as_ref()),
        row("hints at", repo.as_ref()),
        rows("hints at", &reads.iter().collect::<Vec<_>>()),
        rows("tags", &tags.iter().collect::<Vec<_>>()),
        designing_text(&design.designing(view)),
    ];
    let said = messages.iter().map(|message| message_text(message, now));
    let asked = view.questions.iter().map(|asked| {
        let question = &asked.question;
        let first = format!(
            "  {}: {}, asked {} ago\n",
            asked.title.as_str(),
            needs(question),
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
        section(
            "Proposed by designers",
            &proposals
                .iter()
                .map(|proposal| proposal_text(proposal, now))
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
            .map(|found| thread_text(found, &view))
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

fn title(raw: Option<String>) -> Result<Option<Title>, ExitCode> {
    raw.map(|raw| Title::parse(&raw))
        .transpose()
        .map_err(|error| {
            eprintln!("plumage: --title: {error}");
            ExitCode::FAILURE
        })
}

async fn start<A: DesignApi>(
    actions: &DesignActions<'_, A>,
    words: &[String],
    new: impl FnOnce(Prose) -> NewThread,
) -> ExitCode {
    match Prose::parse(&words.join(" ")) {
        Ok(first) => {
            let started = actions.start(&new(first)).await;
            say(started.map(|thread| {
                format!(
                    "started {}; a designer answers there and files it. Read it with `plumage \
                     thread {}`",
                    thread.id, thread.id
                )
            }))
        }
        Err(error) => {
            eprintln!("plumage: what you say: {error}");
            ExitCode::FAILURE
        }
    }
}

fn filed_text(thread: &Thread) -> String {
    let tags: Vec<&str> = thread.tags.iter().map(Tag::as_str).collect();
    let tags = if tags.is_empty() {
        "no tags".to_owned()
    } else {
        format!("tags {}", tags.join(", "))
    };
    format!("{} is \"{}\", {tags}", thread.id, thread.title.as_str())
}

async fn accept<A: DesignApi>(
    actions: &DesignActions<'_, A>,
    roost: Option<&impl RoostControl>,
    proposal: &ProposalId,
    acceptance: &ProposalAcceptance,
) -> ExitCode {
    let accepted = match actions.accept_proposal(proposal, acceptance).await {
        Ok(accepted) => accepted,
        Err(error) => {
            if let ProposalActionError::Replaces(_) = &error {
                eprintln!(
                    "plumage: accept it again with --replace to replace them; their items will \
                     not go on the board"
                );
            }
            return say(Err::<String, _>(error));
        }
    };
    println!("{}", accepted_text(proposal, &accepted));
    let Some(taken) = accepted.thread.proposal(proposal) else {
        return ExitCode::SUCCESS;
    };
    let Some(roost) = roost else {
        for repo in &taken.repos {
            eprintln!(
                "plumage: there is no roost here; add {} with `plumage repo add {} {}`",
                repo.name, repo.name, repo.remote
            );
        }
        return ExitCode::SUCCESS;
    };
    say(add_proposed_repos(roost, taken).await.map(|added| {
        let names: Vec<String> = added.iter().map(ToString::to_string).collect();
        if names.is_empty() {
            "it proposed no repos to add".to_owned()
        } else {
            format!(
                "plumes here take work from {} and can read it",
                names.join(", ")
            )
        }
    }))
}

fn accepted_text(proposal: &ProposalId, accepted: &AcceptedProposal) -> String {
    let names: Vec<&str> = accepted.items.iter().map(ItemName::as_str).collect();
    if names.is_empty() {
        return format!("accepted {proposal}; it put nothing on the board");
    }
    format!(
        "accepted {proposal}; {} on the board, linked to its decision: {}",
        counted(names.len(), "item is", "items are"),
        names.join(", ")
    )
}

async fn with_designer<A: DesignApi>(
    actions: &DesignActions<'_, A>,
    roost: Option<&impl RoostControl>,
    command: DesignCommand,
) -> ExitCode {
    match command {
        DesignCommand::DesignAgent { thread, off } => {
            let switched = actions.switch_design_agent(&thread, !off).await;
            say(switched.map(|thread| {
                let on = if thread.design_agent { "on" } else { "off" };
                format!("the design agent of {} is {on}", thread.id)
            }))
        }
        DesignCommand::Accept {
            proposal,
            decided,
            why,
            considered,
            person,
            replace,
        } => {
            let edited = match (decided, why) {
                (None, None) => None,
                (Some(decided), Some(why)) => Some(Ruling {
                    decided,
                    why,
                    considered,
                }),
                (Some(_), None) | (None, Some(_)) => {
                    eprintln!("plumage: to word the decision anew, give both --decided and --why");
                    return ExitCode::FAILURE;
                }
            };
            let acceptance = ProposalAcceptance {
                by: named(person),
                edited,
                replace,
                labels: Vec::new(),
            };
            accept(actions, roost, &proposal, &acceptance).await
        }
        DesignCommand::PutAside { proposal, person } => {
            let discarded = actions.discard_proposal(&proposal, &named(person)).await;
            say(discarded.map(|thread| format!("put {proposal} aside in {}", thread.id)))
        }
        DesignCommand::Threads
        | DesignCommand::Thread { .. }
        | DesignCommand::BigPicture { .. }
        | DesignCommand::NewThread { .. }
        | DesignCommand::Say { .. }
        | DesignCommand::Decide { .. }
        | DesignCommand::Redecide { .. }
        | DesignCommand::Draft(_)
        | DesignCommand::Discard { .. }
        | DesignCommand::Send { .. }
        | DesignCommand::EditThread { .. }
        | DesignCommand::CloseThread { .. } => ExitCode::FAILURE,
    }
}

async fn filing<A: DesignApi>(actions: &DesignActions<'_, A>, command: DesignCommand) -> ExitCode {
    match command {
        DesignCommand::NewThread {
            words,
            title: named_as,
            tags,
            follows,
            person,
        } => match title(named_as) {
            Ok(title) => {
                start(actions, &words, |first| NewThread {
                    title,
                    tags,
                    repo: None,
                    reads: Vec::new(),
                    by: named(person),
                    first: Some(first),
                    follows,
                })
                .await
            }
            Err(code) => code,
        },
        DesignCommand::EditThread {
            thread,
            title: named_as,
            tags,
            no_tags,
        } => {
            let title = match title(named_as) {
                Ok(title) => title,
                Err(code) => return code,
            };
            let filing = ThreadFiling {
                title,
                tags: (no_tags || !tags.is_empty()).then(|| tags.into_iter().collect()),
                repo: None,
                reads: None,
                issues: None,
            };
            if filing == ThreadFiling::default() {
                eprintln!("plumage: say what to change: --title, --tag or --no-tags");
                return ExitCode::FAILURE;
            }
            let changed = actions.file(&thread, &filing).await;
            say(changed.map(|thread| filed_text(&thread)))
        }
        DesignCommand::Threads
        | DesignCommand::Thread { .. }
        | DesignCommand::BigPicture { .. }
        | DesignCommand::DesignAgent { .. }
        | DesignCommand::Accept { .. }
        | DesignCommand::PutAside { .. }
        | DesignCommand::Say { .. }
        | DesignCommand::Decide { .. }
        | DesignCommand::Redecide { .. }
        | DesignCommand::Draft(_)
        | DesignCommand::Discard { .. }
        | DesignCommand::Send { .. }
        | DesignCommand::CloseThread { .. } => ExitCode::FAILURE,
    }
}

pub async fn run<A: DesignApi>(
    api: &A,
    roost: Option<&impl RoostControl>,
    command: DesignCommand,
) -> ExitCode {
    let actions = DesignActions { api };
    match command {
        DesignCommand::Threads => print(actions.load().await.map(|view| threads_text(&view))),
        DesignCommand::Thread { thread } => show(&actions, &thread).await,
        DesignCommand::BigPicture { person } => {
            match actions.open_big_picture(&named(person)).await {
                Ok(opened) => show(&actions, &opened.id).await,
                Err(error) => say(Err::<String, _>(error)),
            }
        }
        command @ (DesignCommand::DesignAgent { .. }
        | DesignCommand::Accept { .. }
        | DesignCommand::PutAside { .. }) => with_designer(&actions, roost, command).await,
        command @ (DesignCommand::NewThread { .. } | DesignCommand::EditThread { .. }) => {
            filing(&actions, command).await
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

    use super::{accepted_text, thread_text, threads_text};
    use crate::questions::tests::answered;

    #[test]
    fn accepting_says_which_items_went_on_the_board() {
        let proposal = "token-lives-p1".parse().unwrap();
        let mut accepted = plumage_client_app::AcceptedProposal {
            thread: thread().thread,
            items: vec!["token-rotation".parse().unwrap(), "clock".parse().unwrap()],
        };
        assert_eq!(
            accepted_text(&proposal, &accepted),
            "accepted token-lives-p1; 2 items are on the board, linked to its decision: \
             token-rotation, clock"
        );
        accepted.items.clear();
        assert_eq!(
            accepted_text(&proposal, &accepted),
            "accepted token-lives-p1; it put nothing on the board"
        );
    }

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
            reads: BTreeSet::from(["design".parse().unwrap()]),
            needs: BTreeSet::from(["clock-port".parse().unwrap()]),
            issues: std::collections::BTreeSet::default(),
            priority: false,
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
                opened_for: None,
                reads: std::collections::BTreeSet::default(),
                id: ThreadId::parse("token-lives").unwrap(),
                title: Title::parse("Token lives").unwrap(),
                tags: BTreeSet::from(["auth".parse().unwrap()]),
                repo: Some("made-by-moonlight/plumage".parse().unwrap()),
                started_by: ana(),
                started_at: UnixMillis::new(0),
                messages: vec![
                    Message {
                        by: ana(),
                        at: UnixMillis::new(0),
                        text: "How long should a token live?\nA day seems enough."
                            .parse()
                            .unwrap(),
                        designer: false,
                    },
                    Message {
                        by: "owl".parse().unwrap(),
                        at: UnixMillis::new(30_000),
                        text:
                            "I would take **a day**.\n\n| Life | Leads to |\n|---|---|\n| A day | \
                           A leak lasts a day |\n| `never` | Leaks last |"
                                .parse()
                                .unwrap(),
                        designer: true,
                    },
                ],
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
                design_agent: false,
                awaited: None,
                proposals: Vec::new(),
                untitled: false,
                kind: plumage_kernel::ThreadKind::Feature,
                follows: std::collections::BTreeSet::new(),
                issues: std::collections::BTreeSet::default(),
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
        let design = DesignView {
            now: UnixMillis::new(120_000),
            threads: Vec::new(),
            designers: Vec::new(),
        };
        insta::assert_snapshot!(thread_text(&view, &design));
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
            designers: Vec::new(),
        };
        insta::assert_snapshot!(threads_text(&view));
        let none = DesignView {
            now: UnixMillis::new(0),
            threads: Vec::new(),
            designers: Vec::new(),
        };
        assert!(threads_text(&none).starts_with("No design thread is open."));
    }
}
