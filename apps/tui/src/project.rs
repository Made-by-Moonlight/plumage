use std::process::ExitCode;

use plumage_client_app::{
    Accepted, AerieView, Archival, AskedQuestion, OpenWork, ProjectApi, ProjectApiError,
    ProjectGates, ProjectIdeas, ProjectList, ProjectView, RoostControl, Said, Searchable,
    ShownDesign, Suspended, age_label, chat_notice, find_lines, read_in_full_hint, show_designs,
};
use plumage_kernel::{
    AerieKind, Approval, BuiltDifferently, ChatMessage, ChatProposal, Gate, GateChange, GateKind,
    Given, IdeaHost, Line, NamedWork, PlumeName, Preview, Project, ProjectId, ProposalId, Prose,
    SentItem, Settlement, Spec, SpecCause, SpecLine, SpecLineId, Title, Told, TrackerName,
    UnixMillis, WHOLE_TEAM, WorkId, WorkIdeas, WorkRef, WorkState, WorkWait, WorkWaits,
};

use crate::commands::{named, print, say};
use crate::markdown::plain;
use crate::plumes::now;
use crate::questions::{needs, question_rows};
use crate::{AerieCommand, GatesCommand, IdeasCommand, ProjectCommand, SpecCommand, WaitsCommand};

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
        let rows: String = question_rows(question, asked.answered_by.as_ref(), now)
            .into_iter()
            .flatten()
            .collect();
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
    for version in &open.awaiting_sign_off {
        text.extend([format!(
            "      design {} version {} waits for your sign-off, drawn {} ago\n",
            version.name.as_str(),
            version.version,
            age_label(now, version.at)
        )]);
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

async fn sign_off<A: ProjectApi>(
    api: &A,
    project: &ProjectId,
    name: &str,
    version: Option<u32>,
    person: Option<PlumeName>,
) -> ExitCode {
    let name = match Line::parse(name) {
        Ok(name) => name,
        Err(error) => {
            eprintln!("plumage: name: {error}");
            return ExitCode::FAILURE;
        }
    };
    let signed = api
        .sign_off_design(project, &name, version, &named(person))
        .await;
    say(signed.map(|signed| {
        format!(
            "{} signed off {} version {} in {project}",
            signed.by,
            signed.name.as_str(),
            signed.version
        )
    }))
}

fn gates_text(project: &ProjectId, shown: &ProjectGates) -> String {
    let gates: Vec<String> = shown
        .gates
        .gates()
        .iter()
        .enumerate()
        .map(|(index, gate)| {
            let who = if let Gate::YourApproval(approval) = gate {
                match approval {
                    Approval::Everything => "a person decides every piece of work",
                    Approval::ProtectedFiles => {
                        "a person decides work that changes protected files or stored data; \
                         where a repo lists no protected files, nothing is held"
                    }
                }
            } else if gate.kind() == GateKind::CostLimit {
                "decided by Plumage, then by a person if it costs more"
            } else if gate.kind().waits_for_a_person() {
                "a person decides"
            } else {
                "decided by Plumage"
            };
            format!("  {}. {} ({}): {who}", index + 1, gate.label(), gate.text())
        })
        .collect();
    let changes: Vec<String> = shown
        .changes
        .iter()
        .map(|change| {
            format!(
                "  {} {} {}",
                age_stamp(change.at),
                change.by,
                change.what.as_str()
            )
        })
        .collect();
    let history = if changes.is_empty() {
        "  no changes yet".to_owned()
    } else {
        changes.join("\n")
    };
    format!(
        "merge gates of {project}, in order:\n{}\nchanges:\n{history}",
        gates.join("\n")
    )
}

fn age_stamp(at: UnixMillis) -> String {
    let seconds = at.get().div_euclid(1000);
    let days = seconds.div_euclid(86_400);
    let minutes = seconds.rem_euclid(86_400) / 60;
    let shifted = days + 719_468;
    let era = shifted.div_euclid(146_097);
    let day_of_era = shifted.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_part = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_part + 2) / 5 + 1;
    let month = if month_part < 10 {
        month_part + 3
    } else {
        month_part - 9
    };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02} {:02}:{:02} UTC",
        minutes / 60,
        minutes % 60
    )
}

fn place(host: IdeaHost, owner: &TrackerName, repo: &TrackerName) -> String {
    match host {
        IdeaHost::GitHub => format!("github.com/{owner}/{repo}"),
        IdeaHost::GitLab => format!("gitlab.com/{owner}/{repo}"),
        IdeaHost::Linear if repo.as_str() == WHOLE_TEAM => format!("Linear team {owner}"),
        IdeaHost::Linear => format!("Linear team {owner}, project {repo}"),
    }
}

fn ideas_text(project: &ProjectId, shown: &ProjectIdeas) -> String {
    let Some(source) = &shown.source else {
        return format!("{project} takes no ideas in\n");
    };
    let people: Vec<&str> = source.people.iter().map(TrackerName::as_str).collect();
    let mut text = format!(
        "{project} takes its ideas from {}, counting {}\n",
        place(source.host, &source.owner, &source.repo),
        people.join(", ")
    );
    let lines: Vec<String> = shown
        .ideas
        .iter()
        .map(|idea| {
            let held = if idea.held {
                "  (text held back: no listed person wrote or approved it)"
            } else {
                ""
            };
            let work = idea
                .work
                .as_ref()
                .map_or_else(String::new, |work| format!("  feature {work}"));
            let told = match idea.told {
                Told::Nothing => "",
                Told::Started => "  told: started",
                Told::NeedsPerson => "  told: needs you",
                Told::Closed => "  told: closed",
            };
            let title = if idea.title.is_empty() {
                "(no text a listed person wrote or approved)"
            } else {
                &idea.title
            };
            format!(
                "  #{} {} {title}{work}{told}{held}\n    {}\n",
                idea.number, idea.level, idea.url
            )
        })
        .collect();
    text.push_str(&lines.concat());
    text
}

async fn ideas_command<A: ProjectApi>(api: &A, command: IdeasCommand) -> ExitCode {
    match command {
        IdeasCommand::Show { project } => say(api
            .read_ideas(&project)
            .await
            .map(|shown| ideas_text(&project, &shown))),
        IdeasCommand::Connect {
            project,
            repo,
            host,
            people,
            person,
        } => {
            let split = match (host, repo.rsplit_once('/')) {
                (IdeaHost::Linear, None) => Some((repo.as_str(), WHOLE_TEAM)),
                (_, split) => split,
            };
            let Some((owner, name)) = split else {
                eprintln!("plumage: repo: {repo:?} is not OWNER/REPO");
                return ExitCode::FAILURE;
            };
            let owner = match host {
                IdeaHost::GitLab => TrackerName::parse_namespace(owner),
                IdeaHost::GitHub | IdeaHost::Linear => TrackerName::parse(owner),
            };
            let (owner, name) = match (owner, TrackerName::parse(name)) {
                (Ok(owner), Ok(name)) => (owner, name),
                (Err(error), _) | (_, Err(error)) => {
                    eprintln!("plumage: repo: {error}");
                    return ExitCode::FAILURE;
                }
            };
            let people = if people.is_empty() && host == IdeaHost::Linear {
                eprintln!("plumage: name at least one person with --person");
                return ExitCode::FAILURE;
            } else if people.is_empty() {
                let first = owner.as_str().split('/').next().unwrap_or_default();
                match TrackerName::parse(first) {
                    Ok(person) => vec![person],
                    Err(error) => {
                        eprintln!("plumage: repo: {error}");
                        return ExitCode::FAILURE;
                    }
                }
            } else {
                people
            };
            say(api
                .connect_ideas(&named(person), &project, host, &owner, &name, &people)
                .await
                .map(|()| {
                    format!(
                        "{project} takes its ideas from {}\n",
                        place(host, &owner, &name)
                    )
                }))
        }
        IdeasCommand::Disconnect { project, person } => say(api
            .disconnect_ideas(&named(person), &project)
            .await
            .map(|()| format!("{project} takes no ideas in\n"))),
        IdeasCommand::Level {
            project,
            number,
            level,
            person,
        } => say(api
            .set_idea_level(&named(person), &project, number, level)
            .await
            .map(|()| format!("#{number} is set to {level}\n"))),
    }
}

fn aerie_text(project: &ProjectId, view: &AerieView) -> String {
    let switches: Vec<String> = view
        .switches
        .iter()
        .map(|switch| {
            format!(
                "  {} ({}): {}",
                switch.kind.title(),
                switch.kind.slug(),
                if switch.allowed { "on" } else { "turned off" }
            )
        })
        .collect();
    let acts = if view.rows.is_empty() {
        "  nothing yet".to_owned()
    } else {
        view.rows
            .iter()
            .map(|row| format!("  {}", row.line()))
            .collect::<Vec<_>>()
            .join("\n")
    };
    format!(
        "what Aerie may do by itself in {project}:\n{}\nwhat it did, newest first:\n{acts}",
        switches.join("\n")
    )
}

async fn aerie_show<A: ProjectApi>(api: &A, project: &ProjectId) -> ExitCode {
    say(api
        .read_aerie(project)
        .await
        .map(|shown| aerie_text(project, &AerieView::of(&shown.switches, &shown.acts, now()))))
}

async fn aerie_switch<A: ProjectApi>(
    api: &A,
    project: &ProjectId,
    kind: &str,
    allowed: bool,
    person: Option<PlumeName>,
) -> ExitCode {
    let Some(kind) = AerieKind::from_slug(kind) else {
        eprintln!(
            "plumage: aerie: {kind:?} is not a kind of what Aerie does by itself; the kinds are {}",
            AerieKind::ALL.map(AerieKind::slug).join(", ")
        );
        return ExitCode::FAILURE;
    };
    let changed = api
        .set_aerie_allowed(project, kind, allowed, &named(person))
        .await;
    say(changed.map(|_switches| {
        format!(
            "{} is {} in {project}",
            kind.title(),
            if allowed { "allowed" } else { "turned off" }
        )
    }))
}

async fn aerie_command<A: ProjectApi>(api: &A, command: AerieCommand) -> ExitCode {
    match command {
        AerieCommand::Limit {
            project,
            wakes_a_day,
            person,
        } => {
            let set = api
                .set_aerie_limit(&project, wakes_a_day, &named(person))
                .await;
            say(set.map(|limit| format!("Aerie is woken at most {limit} times a day in {project}")))
        }
        AerieCommand::Show { project } => aerie_show(api, &project).await,
        AerieCommand::Stop {
            project,
            kind,
            person,
        } => aerie_switch(api, &project, &kind, false, person).await,
        AerieCommand::Allow {
            project,
            kind,
            person,
        } => aerie_switch(api, &project, &kind, true, person).await,
    }
}

async fn gates_command<A: ProjectApi>(api: &A, command: GatesCommand) -> ExitCode {
    match command {
        GatesCommand::List { project } => gates(api, &project).await,
        GatesCommand::Add {
            project,
            gate,
            place,
            person,
        } => {
            change_gates(api, &project, &gate, person, |gate| GateChange::Add {
                gate,
                place,
            })
            .await
        }
        GatesCommand::Set {
            project,
            gate,
            person,
        } => change_gates(api, &project, &gate, person, GateChange::Set).await,
        GatesCommand::Remove {
            project,
            gate,
            person,
        } => change_kind(api, &project, &gate, person, GateChange::Remove).await,
        GatesCommand::Move {
            project,
            gate,
            place,
            person,
        } => {
            change_kind(api, &project, &gate, person, |gate| GateChange::Move {
                gate,
                place,
            })
            .await
        }
    }
}

async fn gates<A: ProjectApi>(api: &A, project: &ProjectId) -> ExitCode {
    say(api
        .merge_gates(project)
        .await
        .map(|shown| gates_text(project, &shown)))
}

async fn change_gates<A: ProjectApi>(
    api: &A,
    project: &ProjectId,
    gate: &str,
    person: Option<PlumeName>,
    change: impl FnOnce(Gate) -> GateChange,
) -> ExitCode {
    let gate = match Gate::parse(gate) {
        Ok(gate) => gate,
        Err(error) => {
            eprintln!("plumage: gate: {gate:?}: {error}; {GATES_ARE}");
            return ExitCode::FAILURE;
        }
    };
    let changed = api
        .change_merge_gates(project, change(gate), &named(person))
        .await;
    say(changed.map(|shown| gates_text(project, &shown)))
}

const GATES_ARE: &str = "the gates are fits-on-main, checks-are-green, matches-its-spec, \
                         design-sign-off, your-approval, your-approval:everything, \
                         run-command:COMMAND and cost-limit:DOLLARS";

async fn change_kind<A: ProjectApi>(
    api: &A,
    project: &ProjectId,
    gate: &str,
    person: Option<PlumeName>,
    change: impl FnOnce(GateKind) -> GateChange,
) -> ExitCode {
    let slug = gate.split_once(':').map_or(gate, |(slug, _)| slug);
    let Some(kind) = GateKind::from_slug(slug.trim()) else {
        eprintln!("plumage: gate: {gate:?} is not a merge gate; {GATES_ARE}");
        return ExitCode::FAILURE;
    };
    let changed = api
        .change_merge_gates(project, change(kind), &named(person))
        .await;
    say(changed.map(|shown| gates_text(project, &shown)))
}

fn design_text(shown: &ShownDesign, project: &ProjectId) -> String {
    let version = &shown.version;
    let state = match &shown.preview {
        Some(Preview::Picture(_)) => "picture in the app".to_owned(),
        Some(Preview::Failed(failure)) => format!("no picture: {}", failure.reason.as_str()),
        None => "no picture yet: no roost has drawn it".to_owned(),
    };
    let signed = shown.sign_off.as_ref().map_or_else(String::new, |signed| {
        format!("      signed off by {}\n", signed.by)
    });
    format!(
        "    design {} version {} ({state})\n{signed}      open it: plumage design {project} {:?} --version {} > design.html\n",
        version.name.as_str(),
        version.version,
        version.name.as_str(),
        version.version,
    )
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

fn view_text(
    view: &ProjectView,
    designs: &[ShownDesign],
    notice: Option<&str>,
    more: bool,
) -> String {
    let mut text = format!("{} ({})\n", view.project.title.as_str(), view.project.id);
    text.push_str(&suspended_line(&view.project, view.now));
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
        for shown in designs.iter().filter(|shown| shown.made_in(message)) {
            text.push_str(&design_text(shown, &view.project.id));
        }
        text.push_str(&answer_text(view, index, message));
    }
    text
}

fn suspended_line(project: &Project, now: UnixMillis) -> String {
    project
        .suspended
        .as_ref()
        .map_or_else(String::new, |suspension| {
            format!(
                "  suspended by {} {} ago\n",
                suspension.by,
                age_label(now, suspension.at)
            )
        })
}

fn suspended_text(project: &ProjectId, suspended: &Suspended) -> String {
    let what = if suspended.began {
        format!("suspended {project}")
    } else {
        format!(
            "{project} was already suspended by {}",
            suspended.suspension.by
        )
    };
    let under_way = if suspended.suspension.ends_sessions {
        "the sessions working in it save their work and end within a few minutes"
    } else {
        "what is being done is finished and handed in first"
    };
    format!("{what}; {under_way}")
}

async fn suspend<A: ProjectApi>(
    api: &A,
    project: &ProjectId,
    now: bool,
    person: Option<PlumeName>,
) -> ExitCode {
    let suspended = api.suspend_project(project, &named(person), now).await;
    say(suspended.map(|suspended| suspended_text(project, &suspended)))
}

async fn unsuspend<A: ProjectApi>(
    api: &A,
    project: &ProjectId,
    person: Option<PlumeName>,
) -> ExitCode {
    let ended = api.unsuspend_project(project, &named(person)).await;
    say(ended.map(|ended| {
        if ended.is_some() {
            format!("{project} goes on where it stopped")
        } else {
            format!("{project} was not suspended")
        }
    }))
}

fn list_text(list: &ProjectList, more: bool) -> String {
    let mut text = String::new();
    for listed in &list.projects {
        text.push_str(listed.project.title.as_str());
        text.push_str(" (");
        text.push_str(listed.project.id.as_str());
        text.push_str(")\n");
        text.push_str(&suspended_line(&listed.project, list.now));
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

async fn show<A: ProjectApi, R: RoostControl>(
    api: &A,
    roost: Option<&R>,
    project: &ProjectId,
    work: Option<&WorkId>,
    archived: bool,
    more: bool,
) -> ExitCode {
    let read = api.read_project(project, work, archived).await;
    let seen = match read {
        Ok(view) => show_designs(api, project)
            .await
            .map(|designs| (view, designs)),
        Err(failed) => Err(failed),
    };
    let notice = match &seen {
        Ok(_) => chat_notice(roost).await,
        Err(_failed) => None,
    };
    print(seen.map(|(view, designs)| view_text(&view, &designs, notice, more)))
}

async fn page<A: ProjectApi>(
    api: &A,
    project: &ProjectId,
    name: &str,
    version: Option<u32>,
) -> ExitCode {
    match Line::parse(name) {
        Ok(name) => print(
            api.read_design(project, &name, version.unwrap_or(0))
                .await
                .map(|kept| kept.html),
        ),
        Err(error) => {
            eprintln!("plumage: name: {error}");
            ExitCode::FAILURE
        }
    }
}

fn given_text(given: &Given) -> String {
    format!("answered by {}", given.giver.described())
}

fn cause_text(cause: &SpecCause, spec: &Spec) -> String {
    match cause {
        SpecCause::Agreed(decision) => format!("agreed in {decision}"),
        SpecCause::Answered(question) => {
            let given = spec
                .answers
                .iter()
                .find(|given| &given.question == question);
            let who = given.map_or_else(String::new, |given| format!(", {}", given_text(given)));
            format!("answered {question}{who}")
        }
        SpecCause::FailedCheck(item) => format!("{item} failed a check"),
    }
}

fn settled_text(settled: &Settlement) -> String {
    match settled {
        Settlement::Agreed(decision) => format!("agreed in {decision}"),
        Settlement::Asked(question) => format!("asked in {question}"),
    }
}

fn line_text(line: &SpecLine, spec: &Spec) -> String {
    let wordings = line
        .wordings()
        .map(|wording| {
            format!(
                "    {} wrote {:?}: {}\n",
                wording.by,
                wording.text.as_str(),
                cause_text(&wording.cause, spec)
            )
        })
        .collect::<Vec<String>>()
        .concat();
    format!("{}  {}\n{wordings}", line.id, line.latest().text.as_str())
}

fn built_text(built: &BuiltDifferently) -> String {
    format!(
        "built differently: {} by {} in {}: {} ({})\n",
        built.line,
        built.by,
        built.item,
        built.how.as_str(),
        settled_text(&built.settled)
    )
}

fn spec_text(spec: &Spec, work: &WorkId) -> String {
    if spec.lines.is_empty() {
        return format!("{work} has no spec lines\n");
    }
    let lines = spec.lines.iter().map(|line| line_text(line, spec));
    let built = spec.built_differently.iter().map(built_text);
    lines.chain(built).collect()
}

async fn write_spec<A: ProjectApi>(
    api: &A,
    project: &ProjectId,
    work: &WorkId,
    text: &Line,
    cause: Option<SpecCause>,
    person: Option<PlumeName>,
) -> ExitCode {
    let Some(cause) = cause else {
        eprintln!("plumage: a spec line needs its cause");
        return ExitCode::FAILURE;
    };
    say(api
        .write_spec_line(project, work, &named(person), text, &cause)
        .await
        .map(|line| format!("wrote {}", line.id)))
}

async fn rewrite_spec<A: ProjectApi>(
    api: &A,
    project: &ProjectId,
    line: &SpecLineId,
    text: &Line,
    cause: Option<SpecCause>,
    person: Option<PlumeName>,
) -> ExitCode {
    let Some(cause) = cause else {
        eprintln!("plumage: a rewritten line needs its cause");
        return ExitCode::FAILURE;
    };
    say(api
        .rewrite_spec_line(project, line, &named(person), text, &cause)
        .await
        .map(|line| {
            format!(
                "rewrote {}; it was written {} times",
                line.id,
                line.wordings().count()
            )
        }))
}

async fn spec_run<A: ProjectApi>(api: &A, command: SpecCommand) -> ExitCode {
    match command {
        SpecCommand::Show { project, work } => print(
            api.read_spec(&project, &work)
                .await
                .map(|spec| spec_text(&spec, &work)),
        ),
        SpecCommand::Write {
            project,
            work,
            text,
            cause,
            person,
        } => write_spec(api, &project, &work, &text, cause.cause(), person).await,
        SpecCommand::Rewrite {
            project,
            line,
            text,
            cause,
            person,
        } => rewrite_spec(api, &project, &line, &text, cause.cause(), person).await,
        SpecCommand::BuiltDifferently {
            project,
            item,
            line,
            how,
            agreed,
            asked,
            plume,
        } => {
            let settled = agreed
                .map(Settlement::Agreed)
                .or_else(|| asked.map(Settlement::Asked));
            let Some(settled) = settled else {
                eprintln!("plumage: say which decision agreed to it or which question you asked");
                return ExitCode::FAILURE;
            };
            say(api
                .report_built_differently(&project, &item, &plume, &line, &how, &settled)
                .await
                .map(|kept| format!("kept that {} was built differently", kept.line)))
        }
    }
}

fn feature_line(named: &NamedWork) -> String {
    format!("  {} ({})\n", named.label, named.work)
}

fn waits_text(feature: &WorkRef, waits: &WorkWaits) -> String {
    let section = |heading: &str, none: &str, features: &[NamedWork]| {
        if features.is_empty() {
            format!("{none}\n")
        } else {
            let lines: String = features.iter().map(feature_line).collect();
            format!("{heading}\n{lines}")
        }
    };
    format!(
        "{}{}",
        section(
            &format!("{feature} waits for:"),
            &format!("{feature} waits for nothing"),
            &waits.needs
        ),
        section(
            &format!("{feature} is waited for by:"),
            &format!("nothing waits for {feature}"),
            &waits.needed_by
        )
    )
}

async fn waits_run<A: ProjectApi>(api: &A, command: WaitsCommand) -> ExitCode {
    match command {
        WaitsCommand::Show { project, work } => {
            let feature = WorkRef { project, work };
            print(
                api.read_work_waits(&feature)
                    .await
                    .map(|waits| waits_text(&feature, &waits)),
            )
        }
        WaitsCommand::Add {
            project,
            work,
            needs_project,
            needs,
        } => {
            let wait = WorkWait {
                work: WorkRef { project, work },
                needs: WorkRef {
                    project: needs_project,
                    work: needs,
                },
            };
            say(api
                .add_work_wait(&wait)
                .await
                .map(|()| format!("{} now waits for {}", wait.work, wait.needs)))
        }
        WaitsCommand::Remove {
            project,
            work,
            needs_project,
            needs,
        } => {
            let wait = WorkWait {
                work: WorkRef { project, work },
                needs: WorkRef {
                    project: needs_project,
                    work: needs,
                },
            };
            say(api
                .remove_work_wait(&wait)
                .await
                .map(|()| format!("{} no longer waits for {}", wait.work, wait.needs)))
        }
    }
}

async fn speak<A: ProjectApi>(
    api: &A,
    project: &ProjectId,
    work: Option<&WorkId>,
    text: &Prose,
    person: Option<PlumeName>,
) -> ExitCode {
    let said = api
        .say_in_project(project, work, &named(person), text, &[])
        .await;
    say(said.map(|_| match work {
        Some(work) => format!("said in {project} under {work}"),
        None => format!("said in {project}, in a new thread; the designer answers there"),
    }))
}

async fn find<A: ProjectApi>(
    api: &A,
    words: &[String],
    only: Option<ProjectId>,
) -> Result<String, ProjectApiError> {
    let projects = match only {
        Some(project) => vec![project],
        None => api
            .list_projects(true)
            .await?
            .projects
            .into_iter()
            .map(|listed| listed.project.id)
            .collect(),
    };
    let mut everything = Vec::new();
    for project in &projects {
        let view = api.read_project(project, None, true).await?;
        everything.extend(searchable_in(&view));
    }
    let lines = find_lines(words, &everything);
    let mut text = String::new();
    for line in &lines {
        text.push_str(line);
        text.push('\n');
    }
    match read_in_full_hint(&lines) {
        Some(hint) => text.push_str(hint),
        None => text.push_str("nothing matches"),
    }
    text.push('\n');
    Ok(text)
}

fn searchable_in(view: &ProjectView) -> Vec<Searchable> {
    let project = view.project.id.to_string();
    let label_of = |work: &WorkId| {
        view.open
            .iter()
            .find(|open| open.work.id == *work)
            .map_or_else(String::new, |open| open.work.label.as_str().to_owned())
    };
    let mut found = Vec::new();
    for open in &view.open {
        found.push(Searchable {
            project: project.clone(),
            work: open.work.id.to_string(),
            label: open.work.label.as_str().to_owned(),
            said: Said::Work,
            by: String::new(),
            text: open.work.label.as_str().to_owned(),
            at: UnixMillis::new(0),
        });
    }
    for message in &view.messages {
        found.push(Searchable {
            project: project.clone(),
            work: message.work.to_string(),
            label: label_of(&message.work),
            said: Said::Message,
            by: message.by.to_string(),
            text: message.text.as_str().to_owned(),
            at: message.at,
        });
    }
    for ideas in &view.ideas {
        for decision in &ideas.decisions {
            let recorded = decision.latest();
            found.push(Searchable {
                project: project.clone(),
                work: ideas.work.to_string(),
                label: label_of(&ideas.work),
                said: Said::Decision,
                by: recorded.by.to_string(),
                text: format!("{} {}", recorded.ruling.decided, recorded.ruling.why),
                at: recorded.at,
            });
        }
    }
    found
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
        ProjectCommand::Find { words, project } => print(find(api, &words, project).await),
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
        } => show(api, roost, &project, work.as_ref(), archived, more).await,
        ProjectCommand::Design {
            project,
            name,
            version,
        } => page(api, &project, &name, version).await,
        ProjectCommand::Suspend {
            project,
            now,
            person,
        } => suspend(api, &project, now, person).await,
        ProjectCommand::Unsuspend { project, person } => unsuspend(api, &project, person).await,
        ProjectCommand::Gates(command) => gates_command(api, command).await,
        ProjectCommand::Aerie(command) => aerie_command(api, command).await,
        ProjectCommand::Ideas(command) => ideas_command(api, command).await,
        ProjectCommand::SignOff {
            project,
            name,
            version,
            person,
        } => sign_off(api, &project, &name, version, person).await,
        ProjectCommand::Spec(spec) => spec_run(api, spec).await,
        ProjectCommand::Waits(waits) => waits_run(api, waits).await,
        ProjectCommand::SayInProject {
            project,
            work,
            text,
            person,
        } => speak(api, &project, Some(&work), &text, person).await,
        ProjectCommand::Say {
            project,
            text,
            person,
        } => speak(api, &project, None, &text, person).await,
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

    use plumage_client_app::ShownDesign;
    use plumage_kernel::{
        ChatImage, ChatMessage, ChatProposal, DesignVersion, DraftItem, Handled, Line, Outcome,
        Preview, PreviewFailure, Project, ProjectId, Ruling, SentItem, SignOff, Suspension, Title,
        UnixMillis, Work, WorkIdeas, WorkState,
    };

    use super::{
        aerie_text, age_stamp, gates_text, ideas_text, list_text, searchable_in, suspended_text,
        view_text, waits_text,
    };

    const PNG: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    use crate::questions::tests::question;

    fn work(id: &str, label: &str, waiting: bool) -> OpenWork {
        let asked: Vec<AskedQuestion> = waiting
            .then(|| AskedQuestion {
                question: question("token-rotation", 1),
                title: Title::parse("Rotate tokens").unwrap(),
                outcome: None,
                explainer: None,
                answered_by: None,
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
            awaiting_sign_off: Vec::new(),
        }
    }

    fn said(work: &str, by: &str, text: &str) -> ChatMessage {
        ChatMessage {
            work: work.parse().unwrap(),
            by: by.parse().unwrap(),
            at: UnixMillis::new(90_000),
            text: text.parse().unwrap(),
            images: Vec::new(),
            told: None,
        }
    }

    fn view() -> ProjectView {
        ProjectView {
            now: UnixMillis::new(120_000),
            project: Project {
                id: "plumage".parse().unwrap(),
                title: Title::parse("Plumage").unwrap(),
                created_at: UnixMillis::new(0),
                suspended: None,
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
    fn find_prints_one_short_line_for_each_match_across_messages_and_work() {
        let found =
            plumage_client_app::find_lines(&["midnight".to_owned()], &searchable_in(&view()));
        assert_eq!(
            found,
            vec!["plumage/tokens message heron: Rotating at midnight.".to_owned()]
        );
        let by_label = plumage_client_app::find_lines(
            &["side".to_owned(), "rail".to_owned()],
            &searchable_in(&view()),
        );
        assert_eq!(by_label.len(), 2);
        assert!(
            by_label
                .iter()
                .any(|line| line.starts_with("plumage/rail work"))
        );
    }

    #[test]
    fn find_looks_through_the_decisions_of_a_thread_too() {
        let mut shown = view();
        shown.ideas.push(WorkIdeas {
            work: "tokens".parse().unwrap(),
            decisions: vec![plumage_kernel::Decision {
                id: "tokens-d1".parse().unwrap(),
                answers: None,
                first: plumage_kernel::Recorded {
                    by: "heron".parse().unwrap(),
                    at: UnixMillis::new(100_000),
                    ruling: Ruling {
                        decided: Line::parse("Rotate daily").unwrap(),
                        why: "Old tokens leak.".parse().unwrap(),
                        considered: Vec::new(),
                    },
                },
                edits: Vec::new(),
            }],
            proposals: Vec::new(),
            sent: Vec::new(),
        });
        let found = plumage_client_app::find_lines(&["leak".to_owned()], &searchable_in(&shown));
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(
            found[0].starts_with("plumage/tokens decision heron:"),
            "{found:?}"
        );
    }

    #[test]
    fn labels_each_message_with_its_work_and_shows_a_question_in_one_line() {
        let text = view_text(&view(), &[], None, false);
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
        let text = view_text(&view, &[], None, false);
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
        let text = view_text(&view, &[], None, false);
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
        assert!(!view_text(&view, &[], None, false).contains("tokens-p1"));
    }

    #[test]
    fn shows_the_details_of_a_question_on_request() {
        let text = view_text(&view(), &[], None, true);
        assert!(text.contains("choices"));
        assert!(text.contains("At midnight, which leads to: everyone is signed out at once"));
    }

    #[test]
    fn the_chat_says_when_github_cannot_be_reached() {
        let text = view_text(
            &view(),
            &[],
            Some("GitHub can't be reached; unlock your keys."),
            false,
        );
        let (_, chat) = text.split_once("\nchat\n").unwrap();
        assert!(chat.starts_with("  GitHub can't be reached"), "{chat}");
        assert!(!view_text(&view(), &[], None, false).contains("GitHub"));
    }

    fn drawn(version: u32, preview: Option<Preview>) -> ShownDesign {
        ShownDesign {
            version: DesignVersion {
                name: Line::parse("board").unwrap(),
                version,
                by: "heron".parse().unwrap(),
                at: UnixMillis::new(90_000),
            },
            preview,
            sign_off: None,
        }
    }

    #[test]
    fn shows_who_signed_a_version_off() {
        let mut view = view();
        view.messages = vec![said("tokens", "heron", "here is the board")];
        let mut signed = drawn(1, None);
        signed.sign_off = Some(SignOff {
            name: Line::parse("board").unwrap(),
            version: 1,
            by: "tawny".parse().unwrap(),
            at: UnixMillis::new(95_000),
        });
        let text = view_text(&view, &[signed, drawn(2, None)], None, false);
        assert!(text.contains("signed off by tawny"), "{text}");
        assert_eq!(text.matches("signed off by").count(), 1, "{text}");
    }

    #[test]
    fn lists_each_design_version_under_its_reply_with_how_to_open_it() {
        let mut view = view();
        view.messages = vec![said("tokens", "heron", "here is the board")];
        let picture = ChatImage::parse("board.png", PNG.to_vec()).unwrap();
        let designs = [
            drawn(1, Some(Preview::Picture(picture))),
            drawn(
                2,
                Some(Preview::Failed(PreviewFailure::new(
                    &view.project.id,
                    &Line::parse("board").unwrap(),
                    2,
                    "no browser",
                ))),
            ),
            drawn(3, None),
        ];

        let text = view_text(&view, &designs, None, false);

        assert!(
            text.contains("design board version 1 (picture in the app)"),
            "{text}"
        );
        assert!(
            text.contains("design board version 2 (no picture: no browser)"),
            "{text}"
        );
        assert!(
            text.contains("design board version 3 (no picture yet"),
            "{text}"
        );
        assert!(
            text.contains("open it: plumage design plumage \"board\" --version 2 > design.html"),
            "{text}"
        );
    }

    #[test]
    fn says_which_design_of_a_thread_waits_for_a_sign_off() {
        let mut view = view();
        view.open[0].awaiting_sign_off = vec![drawn(2, None).version];

        let text = view_text(&view, &[], None, false);

        assert!(
            text.contains("design board version 2 waits for your sign-off"),
            "{text}"
        );
    }

    #[test]
    fn leaves_a_design_out_of_a_reply_it_did_not_come_from() {
        let mut view = view();
        view.messages = vec![said("tokens", "ana", "no design here")];

        let text = view_text(&view, &[drawn(1, None)], None, false);

        assert!(!text.contains("design board"), "{text}");
    }

    #[test]
    fn a_spec_shows_each_line_with_its_old_wording_its_cause_and_who_answered() {
        use plumage_kernel::{
            AnswerText, BuiltDifferently, DecisionId, Given, Giver, QuestionId, Settlement, Spec,
            SpecCause, SpecLine, SpecLineId, SpecWording,
        };
        let work: plumage_kernel::WorkId = "tokens".parse().unwrap();
        let item: plumage_kernel::ItemName = "tokens-build".parse().unwrap();
        let wording = |text: &str, cause: SpecCause| SpecWording {
            by: "aerie".parse().unwrap(),
            at: UnixMillis::new(1),
            text: Line::parse(text).unwrap(),
            cause,
        };
        let question = QuestionId::of(&item, 1);
        let spec = Spec {
            lines: vec![SpecLine {
                id: SpecLineId::of(&work, 1),
                first: wording(
                    "Tokens live a day",
                    SpecCause::Agreed(DecisionId::of(&work, 1)),
                ),
                rewrites: vec![wording(
                    "Tokens live an hour",
                    SpecCause::Answered(question.clone()),
                )],
            }],
            answers: vec![Given {
                question: question.clone(),
                giver: Giver::Agent {
                    plume: "kite".parse().unwrap(),
                    for_person: Some("tawny".parse().unwrap()),
                },
                at: UnixMillis::new(2),
                text: AnswerText::parse("An hour.").unwrap(),
            }],
            built_differently: vec![BuiltDifferently {
                line: SpecLineId::of(&work, 1),
                item: item.clone(),
                by: "owl".parse().unwrap(),
                at: UnixMillis::new(3),
                how: Line::parse("Tokens live ten minutes").unwrap(),
                settled: Settlement::Asked(question),
            }],
        };
        let text = super::spec_text(&spec, &work);
        assert!(text.contains("tokens-s1  Tokens live an hour\n"));
        assert!(text.contains("wrote \"Tokens live a day\": agreed in tokens-d1"));
        assert!(text.contains(
            "wrote \"Tokens live an hour\": answered tokens-build-q1, answered by kite, an agent, for tawny"
        ));
        assert!(text.contains("built differently: tokens-s1 by owl in tokens-build"));
        assert!(text.contains("asked in tokens-build-q1"));
        let none = Spec {
            lines: Vec::new(),
            answers: Vec::new(),
            built_differently: Vec::new(),
        };
        assert_eq!(super::spec_text(&none, &work), "tokens has no spec lines\n");
    }

    #[test]
    fn gates_with_a_setting_are_listed_with_it_and_who_decides() {
        let gates = plumage_kernel::MergeGates::standard()
            .changed(plumage_kernel::GateChange::Add {
                gate: plumage_kernel::Gate::parse("run-command:just gate").unwrap(),
                place: None,
            })
            .unwrap()
            .changed(plumage_kernel::GateChange::Add {
                gate: plumage_kernel::Gate::parse("cost-limit:5.00").unwrap(),
                place: None,
            })
            .unwrap();
        let shown = plumage_client_app::ProjectGates {
            gates,
            changes: Vec::new(),
        };
        let text = gates_text(&plumage_kernel::ProjectId::parse("shop").unwrap(), &shown);
        assert!(
            text.contains(
                "6. Run a command (just gate) (run-command:just gate): decided by Plumage\n"
            ),
            "{text}"
        );
        assert!(
            text.contains("7. Cost limit ($5.00) (cost-limit:5.00): decided by Plumage, then by a person if it costs more"),
            "{text}"
        );
    }

    #[test]
    fn a_suspended_project_is_listed_with_who_suspended_it_and_when() {
        let suspension = Suspension {
            by: "ana".parse().unwrap(),
            at: UnixMillis::new(0),
            ends_sessions: false,
        };
        let mut listed = plumage_client_app::ProjectList {
            now: UnixMillis::new(120_000),
            projects: vec![plumage_client_app::ProjectOpen {
                project: view().project,
                open: Vec::new(),
            }],
        };
        assert!(!list_text(&listed, false).contains("suspended"));
        listed.projects[0].project.suspended = Some(suspension.clone());
        let mut shown = view();
        shown.project.suspended = Some(suspension.clone());
        let header = "Plumage (plumage)\n  suspended by ana 2 min ago\n";
        assert!(view_text(&shown, &[], None, false).starts_with(header));
        assert!(list_text(&listed, false).contains("  suspended by ana 2 min ago\n"));

        let finch: ProjectId = "finch".parse().unwrap();
        let mut suspended = plumage_client_app::Suspended {
            suspension,
            began: true,
        };
        assert_eq!(
            suspended_text(&finch, &suspended),
            "suspended finch; what is being done is finished and handed in first"
        );
        suspended.began = false;
        suspended.suspension.ends_sessions = true;
        assert_eq!(
            suspended_text(&finch, &suspended),
            "finch was already suspended by ana; the sessions working in it save their work and \
             end within a few minutes"
        );
    }

    #[test]
    fn what_aerie_did_is_listed_with_its_cause_and_reason_and_what_is_turned_off() {
        use plumage_kernel::{AerieAct, AerieKind, AerieSwitches};
        let act = AerieAct {
            kind: AerieKind::AnswerQuestions,
            at: UnixMillis::new(0),
            woken_by: Line::parse("kite asked how long a token lasts").unwrap(),
            did: Line::parse("answered: an hour").unwrap(),
            why: Line::parse("the spec says so").unwrap(),
        };
        let switches = AerieSwitches::default().with(AerieKind::PutFixesOnBoard, false);
        let view = plumage_client_app::AerieView::of(&switches, &[act], UnixMillis::new(180_000));
        assert_eq!(
            aerie_text(&ProjectId::parse("shop").unwrap(), &view),
            "what Aerie may do by itself in shop:\n  Answer questions (answer-questions): on\n  Get stuck work going (get-stuck-work-going): on\n  Put fixes on the board (put-fixes-on-board): turned off\nwhat it did, newest first:\n  3 min ago | Answer questions | woken by: kite asked how long a token lasts | did: answered: an hour | why: the spec says so"
        );
        let nothing =
            plumage_client_app::AerieView::of(&AerieSwitches::default(), &[], UnixMillis::new(0));
        assert!(
            aerie_text(&ProjectId::parse("shop").unwrap(), &nothing).ends_with("  nothing yet")
        );
    }

    #[test]
    fn gates_are_listed_in_order_with_who_changed_them_and_when() {
        let gates = plumage_kernel::MergeGates::standard()
            .changed(plumage_kernel::GateChange::Remove(
                plumage_kernel::GateKind::DesignSignOff,
            ))
            .unwrap();
        let shown = plumage_client_app::ProjectGates {
            gates,
            changes: vec![plumage_kernel::GateRecord::of(
                &plumage_kernel::GateChange::Remove(plumage_kernel::GateKind::DesignSignOff),
                plumage_kernel::PlumeName::parse("sam").unwrap(),
                UnixMillis::new(1_798_549_380_000),
            )],
        };
        let text = gates_text(&plumage_kernel::ProjectId::parse("shop").unwrap(), &shown);
        assert_eq!(
            text,
            "merge gates of shop, in order:\n  1. Fits onto main (fits-on-main): decided by Plumage\n  2. Checks are green (checks-are-green): decided by Plumage\n  3. Matches its spec (matches-its-spec): decided by Plumage\n  4. Your approval (protected files) (your-approval): a person decides work that changes protected files or stored data; where a repo lists no protected files, nothing is held\nchanges:\n  2026-12-29 13:03 UTC sam removed Design sign-off"
        );
        assert_eq!(age_stamp(UnixMillis::new(0)), "1970-01-01 00:00 UTC");
    }

    #[test]
    fn your_approval_says_which_work_it_holds() {
        let gates = plumage_kernel::MergeGates::standard()
            .changed(plumage_kernel::GateChange::Set(
                plumage_kernel::Gate::parse("your-approval:everything").unwrap(),
            ))
            .unwrap();
        let shown = plumage_client_app::ProjectGates {
            gates,
            changes: Vec::new(),
        };
        let text = gates_text(&plumage_kernel::ProjectId::parse("shop").unwrap(), &shown);
        assert!(
            text.contains(
                "5. Your approval (everything) (your-approval:everything): a person decides every piece of work"
            ),
            "{text}"
        );
    }

    #[test]
    fn waits_are_printed_by_the_name_a_person_knows_with_their_project() {
        let named = |project: &str, work: &str, label: &str| plumage_kernel::NamedWork {
            work: plumage_kernel::WorkRef {
                project: project.parse().unwrap(),
                work: work.parse().unwrap(),
            },
            label: label.to_owned(),
        };
        let cart = plumage_kernel::WorkRef {
            project: "shop".parse().unwrap(),
            work: "cart".parse().unwrap(),
        };
        let waits = plumage_kernel::WorkWaits {
            needs: vec![named("accounts", "login", "Logging in")],
            needed_by: Vec::new(),
        };
        assert_eq!(
            waits_text(&cart, &waits),
            "shop/cart waits for:\n  Logging in (accounts/login)\nnothing waits for shop/cart\n"
        );
        assert_eq!(
            waits_text(&cart, &plumage_kernel::WorkWaits::default()),
            "shop/cart waits for nothing\nnothing waits for shop/cart\n"
        );
    }

    #[tokio::test]
    async fn a_gitlab_project_inside_groups_is_connected_and_named_by_where_it_lives() {
        use std::process::ExitCode;
        use std::time::Duration;

        use plumage_client_app::ProjectApi;
        use plumage_client_testing::{FakeClock, FakeProjectApi};
        use plumage_kernel::IdeaHost;

        use super::ideas_command;
        use crate::IdeasCommand;

        let project: ProjectId = "shop".parse().unwrap();
        let api = FakeProjectApi::new(&FakeClock::at(UnixMillis::new(5)), Duration::from_secs(60))
            .with_project(Project {
                id: project.clone(),
                title: Title::parse("Shop").unwrap(),
                created_at: UnixMillis::new(1),
                suspended: None,
            });

        let code = ideas_command(
            &api,
            IdeasCommand::Connect {
                project: project.clone(),
                repo: "Moon/Tools/Shop".to_owned(),
                host: IdeaHost::GitLab,
                people: Vec::new(),
                person: None,
            },
        )
        .await;

        assert_eq!(code, ExitCode::SUCCESS);
        let source = api.read_ideas(&project).await.unwrap().source.unwrap();
        assert_eq!(
            (
                source.host,
                source.owner.as_str(),
                source.repo.as_str(),
                source
                    .people
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
            ),
            (
                IdeaHost::GitLab,
                "moon/tools",
                "shop",
                vec!["moon".to_owned()]
            )
        );
        let text = ideas_text(&project, &api.read_ideas(&project).await.unwrap());
        assert!(
            text.starts_with(
                "shop takes its ideas from gitlab.com/moon/tools/shop, counting moon\n"
            )
        );
        let bare = ideas_command(
            &api,
            IdeasCommand::Connect {
                project,
                repo: "shop".to_owned(),
                host: IdeaHost::GitLab,
                people: Vec::new(),
                person: None,
            },
        )
        .await;
        assert_eq!(bare, ExitCode::FAILURE);
    }

    #[test]
    fn ideas_are_listed_with_their_level_and_what_is_held_back() {
        use plumage_client_app::{IdeaSourceView, IdeaView, ProjectIdeas};
        use plumage_kernel::{IdeaHost, IdeaLevel, Told, TrackerName};

        let project = "shop".parse().unwrap();
        let name = |raw: &str| TrackerName::parse(raw).unwrap();
        let shown = ProjectIdeas {
            source: Some(IdeaSourceView {
                host: IdeaHost::GitHub,
                owner: name("moon"),
                repo: name("shop"),
                people: vec![name("ada")],
                connected_at: UnixMillis::new(1),
            }),
            ideas: vec![
                IdeaView {
                    number: 7,
                    level: IdeaLevel::BuildIt,
                    title: "Dark mode".into(),
                    held: false,
                    work: Some("idea-7".parse().unwrap()),
                    told: Told::NeedsPerson,
                    blocked_by: Vec::new(),
                    url: "https://github.com/moon/shop/issues/7".into(),
                },
                IdeaView {
                    number: 8,
                    level: IdeaLevel::WorkItOut,
                    title: String::new(),
                    held: true,
                    work: None,
                    told: Told::Nothing,
                    blocked_by: Vec::new(),
                    url: "https://github.com/moon/shop/issues/8".into(),
                },
            ],
        };

        let text = ideas_text(&project, &shown);

        assert!(text.starts_with("shop takes its ideas from github.com/moon/shop, counting ada\n"));
        assert!(text.contains("#7 build-it Dark mode  feature idea-7  told: needs you\n"));
        assert!(text.contains("#8 work-it-out (no text a listed person wrote or approved)"));
        assert!(text.contains("(text held back"));
        assert_eq!(
            ideas_text(&project, &ProjectIdeas::default()),
            "shop takes no ideas in\n"
        );
    }
}
