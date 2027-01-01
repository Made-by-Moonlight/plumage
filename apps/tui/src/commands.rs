use std::error::Error;
use std::process::ExitCode;

use plumage_client_app::{
    BoardActions, BoardApi, BoardView, Brief, Card, CardLinks, CheckReport, ClaimAction, Draft,
    ItemChanges, Judgement, Links, ModelPrice, PriceChange, RoostControl, Submission, date_label,
    price_dollars, waiting_work,
};
use plumage_kernel::{
    AnswerText, CommitId, DesignWait, ItemEdit, ItemField, ItemName, PlumeName, Prose, QuestionId,
    Remark, Title, VerifyWhen,
};

use crate::detail::item_text;
use crate::questions::questions_text;
use crate::{AddArgs, BoardCommand, CurateCommand, EditArgs, Listed, PriceArgs};

pub fn report(error: &dyn Error) -> String {
    let mut text = error.to_string();
    let mut source = error.source();
    while let Some(cause) = source {
        text.push_str(": ");
        text.push_str(&cause.to_string());
        source = cause.source();
    }
    text
}

fn finish<E: Error>(result: Result<Card, E>, verb: &str) -> ExitCode {
    say(result.map(|card| format!("{verb} {}", card.name)))
}

fn added_text(card: &Card) -> String {
    match &card.project {
        Some(project) => format!("added {} to {project}", card.name),
        None => format!(
            "added {}, which belongs to no project; give it one with `plumage edit {} --project \
             PROJECT`",
            card.name, card.name
        ),
    }
}

fn report_text(name: &ItemName, report: &CheckReport) -> String {
    match (&report.verification, report.passed) {
        (Some(verification), _) => format!("{name} is built; {verification} is next"),
        (None, true) => format!("{name} is built"),
        (None, false) => format!(
            "{name} failed its checks, {} in a row now; it can be submitted again",
            report.failed_tries
        ),
    }
}

pub fn print<E: Error>(result: Result<String, E>) -> ExitCode {
    match result {
        Ok(text) => {
            print!("{text}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("plumage: {}", report(&error));
            ExitCode::FAILURE
        }
    }
}

pub fn say<E: Error>(result: Result<String, E>) -> ExitCode {
    match result {
        Ok(text) => {
            println!("{text}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("plumage: {}", report(&error));
            ExitCode::FAILURE
        }
    }
}

fn price_line(price: &ModelPrice) -> String {
    let kind = |label: &str, each: Option<plumage_kernel::Micros>| match each {
        Some(each) => format!(", {label} ${}", price_dollars(each)),
        None => String::new(),
    };
    format!(
        "{}: input ${}, output ${}{}{} per million tokens, set {}",
        price.model,
        price_dollars(price.input),
        price_dollars(price.output),
        kind("cache read", price.cache_read),
        kind("cache write", price.cache_write),
        date_label(price.set_at),
    )
}

async fn list_prices<A: BoardApi>(actions: &BoardActions<'_, A>) -> ExitCode {
    print(actions.prices().await.map(|prices| prices_text(&prices)))
}

async fn set_price<A: BoardApi>(actions: &BoardActions<'_, A>, args: PriceArgs) -> ExitCode {
    let change = PriceChange {
        model: args.model,
        input: args.input,
        output: args.output,
        cache_read: args.cache_read,
        cache_write: args.cache_write,
    };
    say(actions
        .set_price(&change)
        .await
        .map(|price| format!("set {}", price_line(&price))))
}

pub fn prices_text(prices: &[ModelPrice]) -> String {
    if prices.is_empty() {
        return "no model has a price\n".to_owned();
    }
    let lines: Vec<String> = prices.iter().map(price_line).collect();
    format!("{}\n", lines.join("\n"))
}

pub fn board_text(view: &BoardView, with_withdrawn: bool) -> String {
    let waiting = (!view.waiting.cards.is_empty()).then_some(&view.waiting);
    let withdrawn = with_withdrawn.then_some(&view.withdrawn);
    waiting
        .into_iter()
        .chain(&view.columns)
        .chain(withdrawn)
        .flat_map(|column| {
            let heading = format!("{} ({})\n", column.kind.heading(), column.cards.len());
            let cards = column.cards.iter().map(|card| {
                let links = view.links.get(&card.name).map(CardLinks::lines);
                let links: String = links
                    .into_iter()
                    .flatten()
                    .map(|link| ["      ", link.as_str(), "\n"].concat())
                    .collect();
                let subtitle = card.subtitle();
                let status = if subtitle == card.title.as_str() {
                    String::new()
                } else {
                    format!("      {subtitle}\n")
                };
                format!(
                    "  {}\n      {} {}\n{status}{links}",
                    card.title.as_str(),
                    card.hands(),
                    card.when(view.now),
                )
            });
            std::iter::once(heading).chain(cards)
        })
        .collect()
}

fn draft(args: AddArgs, title: Title) -> Draft {
    Draft {
        name: args.name,
        title,
        verifies: args.verifies,
        level: args.level.map_or_else(Default::default, Into::into),
        tags: args.tags,
        brief: Brief {
            outcome: args.outcome,
            why: args.why,
            repo: args.repo,
            base_commit: args.base_commit,
            paths: args.paths,
            out_of_scope: args.out_of_scope,
            checks: args.checks,
            judge: args.judge,
            reads: args.reads,
            verify: args
                .verify_after_merge
                .map_or(VerifyWhen::BeforeMerge, |reason| VerifyWhen::AfterMerge {
                    reason,
                }),
            hold_for_approval: args.hold_for_approval,
        },
        links: Links {
            parent: args.parent,
            needs: args.needs,
            reworks: args.reworks,
            decision: args.decision,
            decided_in: None,
            project: args.project,
            issues: std::collections::BTreeSet::default(),
            design: args
                .design_project
                .zip(args.design)
                .map(|(project, name)| DesignWait { project, name }),
        },
    }
}

pub fn named(person: Option<PlumeName>) -> PlumeName {
    let login = || std::env::var("USER").unwrap_or_default();
    person.unwrap_or_else(|| PlumeName::for_person(&login()))
}

async fn answer_question<A: BoardApi>(
    actions: &BoardActions<'_, A>,
    question: &QuestionId,
    person: &PlumeName,
    answer: &AnswerText,
) -> ExitCode {
    let answered = actions.answer(question, person, answer).await;
    say(answered.map(|answered| format!("answered {question}; {} can go on", answered.item)))
}

async fn want_more<A: BoardApi>(
    actions: &BoardActions<'_, A>,
    question: &QuestionId,
    person: &PlumeName,
    missing: Option<&Remark>,
) -> ExitCode {
    let wanted = actions.request_context(question, person, missing).await;
    say(wanted.map(|wanted| {
        let item = wanted.item;
        format!("{question} goes back to the plumes; the next one to take {item} explains it")
    }))
}

async fn submit<A: BoardApi>(
    actions: &BoardActions<'_, A>,
    name: &ItemName,
    plume: &PlumeName,
    summary: Prose,
    final_commit: Option<CommitId>,
) -> ExitCode {
    let submission = Submission {
        summary,
        final_commit,
    };
    let submitted = actions.submit(name, plume, &submission).await;
    say(submitted.map(|()| format!("submitted {name}; its checks come next")))
}

async fn judge<A: BoardApi>(
    actions: &BoardActions<'_, A>,
    name: &ItemName,
    plume: &PlumeName,
    judgement: &Judgement,
) -> ExitCode {
    let judged = actions.judge(name, plume, judgement).await;
    say(judged.map(|rework| match rework {
        Some(rework) => format!("{name} closed; {rework} will put the work right"),
        None => format!("{name} closed"),
    }))
}

pub async fn run<A: BoardApi, R: RoostControl>(
    api: &A,
    roost: Option<&R>,
    command: BoardCommand,
) -> ExitCode {
    let actions = BoardActions { api };
    match command {
        BoardCommand::Board { withdrawn } => print(
            actions
                .load()
                .await
                .map(|view| board_text(&view, withdrawn)),
        ),
        BoardCommand::Show { name } => {
            let happening = waiting_work(roost, &name).await;
            let shown = actions.show(&name).await;
            print(shown.map(|item| item_text(&item, happening.as_deref())))
        }
        BoardCommand::Add(args) => match Title::parse(&args.title) {
            Ok(title) => say(actions
                .add(&draft(*args, title))
                .await
                .map(|card| added_text(&card))),
            Err(error) => {
                eprintln!("plumage: --title: {error}");
                ExitCode::FAILURE
            }
        },
        BoardCommand::Claim { name, plume } => {
            finish(actions.claim(&name, &plume).await, "claimed")
        }
        BoardCommand::Renew { name, plume } => finish(
            actions.act(&name, &plume, ClaimAction::Renew).await,
            "renewed",
        ),
        BoardCommand::Release {
            name,
            plume,
            reason,
        } => finish(
            actions
                .act(&name, &plume, ClaimAction::Release(reason.into()))
                .await,
            "released",
        ),
        BoardCommand::Submit {
            name,
            plume,
            summary,
            commit,
        } => submit(&actions, &name, &plume, summary, commit).await,
        BoardCommand::Done { name, plume } => {
            let reported = actions.report_checks_by_hand(&name, &plume, &[]).await;
            say(reported.map(|report| report_text(&name, &report)))
        }
        BoardCommand::ChecksFailed {
            name,
            plume,
            checks,
        } => {
            let reported = actions.report_checks_by_hand(&name, &plume, &checks).await;
            say(reported.map(|report| report_text(&name, &report)))
        }
        BoardCommand::Verdict {
            name,
            verdict,
            plume,
            reasons,
        } => {
            let judgement = Judgement {
                verdict: verdict.into(),
                reasons,
                commit: None,
                results: None,
            };
            judge(&actions, &name, &plume, &judgement).await
        }
        BoardCommand::Questions => print(actions.questions().await.map(|q| questions_text(&q))),
        BoardCommand::Answer {
            question,
            answer,
            person,
        } => {
            let person = named(person);
            answer_question(&actions, &question, &person, &answer).await
        }
        BoardCommand::MoreContext {
            question,
            missing,
            person,
        } => {
            let person = named(person);
            want_more(&actions, &question, &person, missing.as_ref()).await
        }
        BoardCommand::Allow { name } => finish(actions.allow(&name).await, "allowed"),
        BoardCommand::Prices => list_prices(&actions).await,
        BoardCommand::Price(args) => set_price(&actions, args).await,
    }
}

pub async fn curate<A: BoardApi>(api: &A, command: CurateCommand) -> ExitCode {
    let actions = BoardActions { api };
    match command {
        CurateCommand::Withdraw {
            name,
            reason,
            person,
        } => finish(
            actions.withdraw(&name, &named(person), &reason).await,
            "withdrew",
        ),
        CurateCommand::Edit(args) => {
            let (name, person, changes) = changes(*args);
            say(actions
                .edit(&name, &named(person), &changes)
                .await
                .map(|edited| match edited.edit {
                    Some(edit) => format!("edited {}: {}", edited.card.name, changed(&edit)),
                    None => format!("{} already says that; nothing changed", edited.card.name),
                }))
        }
        CurateCommand::Delete { names } => say(actions
            .delete(&names)
            .await
            .map(|()| format!("deleted {}", joined(&names)))),
    }
}

fn joined<T: std::fmt::Display>(values: &[T]) -> String {
    values
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(", ")
}

fn changed(edit: &ItemEdit) -> String {
    let fields: Vec<&str> = edit
        .changes
        .iter()
        .map(|change| field_word(change.field))
        .collect();
    fields.join(", ")
}

pub fn field_word(field: ItemField) -> &'static str {
    match field {
        ItemField::Outcome => "outcome",
        ItemField::Checks => "checks",
        ItemField::Needs => "needs",
        ItemField::Paths => "paths",
        ItemField::OutOfScope => "out of scope",
        ItemField::Tags => "tags",
        ItemField::Reads => "repos to read",
        ItemField::Repo => "repo",
        ItemField::Level => "level",
        ItemField::Priority => "priority",
        ItemField::Project => "project",
        ItemField::HoldForApproval => "held for approval",
    }
}

fn replaced<T>(values: Vec<T>, cleared: &[Listed], field: Listed) -> Option<Vec<T>> {
    (cleared.contains(&field) || !values.is_empty()).then_some(values)
}

fn changes(args: EditArgs) -> (ItemName, Option<PlumeName>, ItemChanges) {
    let changes = ItemChanges {
        outcome: args.outcome,
        checks: replaced(args.checks, &args.clear, Listed::Checks),
        needs: replaced(args.needs, &args.clear, Listed::Needs),
        paths: replaced(args.paths, &args.clear, Listed::Paths),
        out_of_scope: replaced(args.out_of_scope, &args.clear, Listed::OutOfScope),
        tags: replaced(args.tags, &args.clear, Listed::Tags),
        reads: replaced(args.reads, &args.clear, Listed::Reads),
        repo: args.repo,
        project: args.project,
        level: args.level.map(Into::into),
        priority: match (args.priority, args.no_priority) {
            (true, _) => Some(true),
            (false, true) => Some(false),
            (false, false) => None,
        },
        hold_for_approval: args.hold_for_approval,
        give_back: args.give_back,
    };
    (args.name, args.person, changes)
}

#[cfg(test)]
mod project_tests {
    use clap::Parser as _;
    use plumage_client_app::BoardActions;
    use plumage_client_testing::FakeBoardApi;
    use plumage_kernel::{Title, UnixMillis};

    use super::{added_text, changes, draft};
    use crate::{Args, BoardCommand, Command, CurateCommand};

    fn added(options: &[&str]) -> String {
        let words = [
            "plumage",
            "add",
            "song",
            "--title",
            "Sing",
            "--outcome",
            "It sings.",
        ];
        let parsed = Args::try_parse_from(words.iter().chain(options)).unwrap();
        let Some(Command::Board(BoardCommand::Add(args))) = parsed.command else {
            panic!("not an add");
        };
        let api = FakeBoardApi::new(UnixMillis::new(0));
        let new = draft(*args, Title::parse("Sing").unwrap());
        let card = tokio::runtime::Runtime::new()
            .unwrap()
            .block_on(BoardActions { api: &api }.add(&new))
            .unwrap();
        added_text(&card)
    }

    #[test]
    fn adding_says_which_project_the_item_belongs_to_or_that_it_has_none() {
        assert_eq!(added(&["--project", "finch"]), "added song to finch");
        assert_eq!(
            added(&[]),
            "added song, which belongs to no project; give it one with `plumage edit song \
             --project PROJECT`"
        );
    }

    #[test]
    fn an_item_is_moved_to_another_project_by_editing_it() {
        let words = ["plumage", "edit", "song", "--project", "wren"];
        let parsed = Args::try_parse_from(words).unwrap();
        let Some(Command::Curate(CurateCommand::Edit(args))) = parsed.command else {
            panic!("not an edit");
        };
        let (_name, _person, changes) = changes(*args);
        assert_eq!(changes.project.unwrap().as_str(), "wren");
        assert_eq!(changes.repo, None);
        assert_eq!(changes.hold_for_approval, None);
    }

    fn edit_changes(options: &[&str]) -> plumage_client_app::ItemChanges {
        let words = ["plumage", "edit", "song"];
        let parsed = Args::try_parse_from(words.iter().chain(options)).unwrap();
        let Some(Command::Curate(CurateCommand::Edit(args))) = parsed.command else {
            panic!("not an edit");
        };
        changes(*args).2
    }

    #[test]
    fn one_piece_is_held_for_approval_when_added_and_when_edited() {
        let words = [
            "plumage",
            "add",
            "song",
            "--title",
            "Sing",
            "--outcome",
            "It sings.",
        ];
        let parse = |more: &[&str]| {
            let parsed = Args::try_parse_from(words.iter().chain(more)).unwrap();
            let Some(Command::Board(BoardCommand::Add(args))) = parsed.command else {
                panic!("not an add");
            };
            draft(*args, Title::parse("Sing").unwrap())
                .brief
                .hold_for_approval
        };
        assert!(parse(&["--hold-for-approval"]));
        assert!(!parse(&[]));
        assert_eq!(
            edit_changes(&["--hold-for-approval"]).hold_for_approval,
            Some(true)
        );
        assert_eq!(
            edit_changes(&["--hold-for-approval=false"]).hold_for_approval,
            Some(false)
        );
        assert_eq!(edit_changes(&[]).hold_for_approval, None);
        assert!(
            Args::try_parse_from(["plumage", "edit", "song", "--hold-for-approval=maybe"]).is_err()
        );
    }
}

#[cfg(test)]
mod price_tests {
    use plumage_client_app::ModelPrice;
    use plumage_kernel::{Micros, UnixMillis};

    use super::prices_text;

    #[test]
    fn prices_show_each_model_with_the_day_it_was_set() {
        let prices = [
            ModelPrice {
                model: "claude-opus-5-5".to_owned(),
                input: Micros(4_000_000),
                output: Micros(20_000_000),
                cache_read: Some(Micros(200_000)),
                cache_write: None,
                set_at: UnixMillis::new(1_793_664_000_000),
            },
            ModelPrice {
                model: "gpt".to_owned(),
                input: Micros(1_250_000),
                output: Micros(10_000_000),
                cache_read: None,
                cache_write: Some(Micros(3_000_000)),
                set_at: UnixMillis::new(0),
            },
        ];
        assert_eq!(
            prices_text(&prices),
            "claude-opus-5-5: input $4.00, output $20.00, cache read $0.20 per million tokens, set 2026-11-03\n\
             gpt: input $1.25, output $10.00, cache write $3.00 per million tokens, set 1970-01-01\n"
        );
        assert_eq!(prices_text(&[]), "no model has a price\n");
    }
}
