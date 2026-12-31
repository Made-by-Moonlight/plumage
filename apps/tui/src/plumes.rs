use std::collections::{BTreeMap, BTreeSet};
use std::io::Write as _;
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;
use std::time::{SystemTime, UNIX_EPOCH};

use plumage_client_app::{
    BoardActions, BoardApi, BoardView, Doing, GitIdentity, IdentityError, NO_IDENTITY, PlumeSetup,
    RemoteAddress, Removed, RepoSource, ResourceLimit, Role, RoostControl, RoostControlError,
    RoostStatus, Toolchain, ToolchainError, ToolchainVariable, UnsavedWork, age_label, full_reason,
    plumes_words, total_text,
};

use crate::memory::Memory;
use crate::watching::Following;
use plumage_kernel::{ItemCost, ItemName, PlumeName, RepoName, Title, UnixMillis};

use crate::{PlumeCommand, RepoCommand, SpawnArgs};

pub(crate) fn now() -> UnixMillis {
    let since = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    UnixMillis::new(i64::try_from(since.as_millis()).unwrap_or(i64::MAX))
}

fn day_start_utc(now: UnixMillis) -> UnixMillis {
    const MILLIS_PER_DAY: i64 = 86_400_000;
    UnixMillis::new(now.get().div_euclid(MILLIS_PER_DAY) * MILLIS_PER_DAY)
}

fn local_midnight_in(now: UnixMillis, tz: jiff::tz::TimeZone) -> UnixMillis {
    let Ok(instant) = jiff::Timestamp::from_millisecond(now.get()) else {
        return day_start_utc(now);
    };
    match jiff::ZonedDateTime::new(instant, tz).start_of_day() {
        Ok(start) => UnixMillis::new(start.timestamp().as_millisecond()),
        Err(_unrepresentable) => day_start_utc(now),
    }
}

fn local_midnight(now: UnixMillis) -> UnixMillis {
    local_midnight_in(now, jiff::tz::TimeZone::system())
}

fn waiting_for_person(board: &BoardView) -> Vec<Title> {
    board
        .waiting
        .cards
        .iter()
        .map(|card| card.title.clone())
        .collect()
}

#[derive(Debug, Default)]
struct Skipped {
    gave_back: usize,
    held_back: usize,
    behind: BTreeSet<ItemName>,
}

fn given_back(board: &BoardView) -> BTreeMap<PlumeName, Skipped> {
    let columns = std::iter::once(&board.waiting).chain(&board.columns);
    let mut skipped: BTreeMap<PlumeName, Skipped> = BTreeMap::new();
    for card in columns.flat_map(|column| &column.cards) {
        for gave_up in &card.given_up {
            skipped.entry(gave_up.plume.clone()).or_default().gave_back += 1;
        }
        for held in &card.held_back {
            let entry = skipped.entry(held.plume.clone()).or_default();
            entry.held_back += 1;
            entry.behind.extend(held.behind.iter().cloned());
        }
    }
    skipped
}

impl Skipped {
    fn words(&self) -> String {
        let items = |count: usize| if count == 1 { "item" } else { "items" };
        let mut parts = Vec::new();
        if self.gave_back > 0 {
            parts.push(format!(
                "skipping {} {} it gave back",
                self.gave_back,
                items(self.gave_back)
            ));
        }
        if self.held_back > 0 {
            let behind = self.behind.iter().map(ToString::to_string);
            let behind: Vec<String> = behind.collect();
            let work = if behind.is_empty() {
                "work in progress".to_owned()
            } else {
                behind.join(", ")
            };
            parts.push(format!(
                "waiting for {work} to end before {} {} that {} the same files",
                self.held_back,
                items(self.held_back),
                if self.held_back == 1 {
                    "changes"
                } else {
                    "change"
                }
            ));
        }
        format!("idle, {}", parts.join(", "))
    }
}

fn plumes_text(
    roost: &RoostStatus,
    given_back: &BTreeMap<PlumeName, Skipped>,
    waiting: &[Title],
    today: Option<&BTreeMap<PlumeName, ItemCost>>,
    now: UnixMillis,
) -> String {
    let paused = roost.paused.map(|since| {
        format!(
            "paused since {} ago; carry on with `plumage resume`",
            age_label(now, since)
        )
    });
    let mut lines: Vec<String> = paused.into_iter().collect();
    if !roost.toolchain.is_empty() {
        lines.push(roost.toolchain.words());
    }
    if let Some(limit) = roost.work_limit {
        lines.push(format!(
            "{}; change it with `plumage limit`",
            limit_words(Some(limit))
        ));
    }
    if let Some(identity) = &roost.identity {
        lines.push(format!(
            "plumes without an identity of their own commit as {}",
            identity.words()
        ));
    }
    if let Some(disk) = &roost.disk {
        lines.push(disk.words(now));
    }
    lines.extend(roost.advice.iter().cloned());
    if roost.plumes.is_empty() {
        lines.push("no plumes here yet; add one with `plumage spawn`".to_owned());
    }
    if roost.repos.is_empty() {
        lines.push("no repos here yet; add one with `plumage repo add NAME REMOTE`".to_owned());
    }
    for plume in &roost.plumes {
        let repo = plume.repo.as_ref().map_or("-", |repo| repo.as_str());
        let skipped = given_back
            .get(&plume.plume)
            .filter(|skipped| skipped.gave_back + skipped.held_back > 0);
        let doing = match skipped {
            Some(skipped) if matches!(plume.doing, Doing::Idle) => skipped.words(),
            Some(_) | None => plume.doing.words(now),
        };
        lines.push(format!(
            "{:<14} {:<12} {:<16} {}",
            plume.plume.as_str(),
            plume.harness,
            repo,
            doing
        ));
        lines.push(match &plume.identity {
            Some(chosen) => format!("    commits as: {}", chosen.words()),
            None => "    commits as: nobody yet; `plumage identity` says how to set one".to_owned(),
        });
        if let Some(today) = today {
            let spent = today.get(&plume.plume).copied().unwrap_or_default();
            lines.push(format!("    today: {}", total_text(&spent)));
        }
        let waiting = plume.waiting.iter();
        lines.extend(waiting.map(|one| format!("    {}", one.words)));
        let notices = plume.notices.iter();
        lines.extend(notices.map(|notice| format!("    note: {notice}")));
    }
    let every_plume_idle = !roost.plumes.is_empty()
        && roost
            .plumes
            .iter()
            .all(|plume| matches!(plume.doing, Doing::Idle));
    if every_plume_idle && !waiting.is_empty() {
        let titles: Vec<&str> = waiting.iter().map(Title::as_str).collect();
        lines.push(format!(
            "every plume is idle until you answer the questions on: {}",
            titles.join(", ")
        ));
    }
    lines.join("\n") + "\n"
}

fn reachable_from_anywhere(remote: String) -> RemoteAddress {
    let path = Path::new(&remote);
    if path.is_relative()
        && path.is_dir()
        && let Ok(full) = std::path::absolute(path)
        && let Some(full) = full.to_str()
    {
        return RemoteAddress::new(full);
    }
    RemoteAddress::new(remote)
}

fn setup(args: SpawnArgs) -> (PlumeSetup, Option<RepoSource>) {
    let bringing = match (args.repo, args.remote) {
        (Some(name), Some(remote)) => Some(RepoSource {
            name,
            remote: reachable_from_anywhere(remote),
            checks: Vec::new(),
        }),
        (Some(_) | None, None) | (None, Some(_)) => None,
    };
    let setup = PlumeSetup {
        plume: args.name,
        harness: args.harness,
        model: args.model,
        effort: args.effort,
        tags: args.tags,
        role: Role::Builder,
    };
    (setup, bringing)
}

fn repos_text(roost: &RoostStatus) -> String {
    if roost.repos.is_empty() {
        return "no repos here yet; add one with `plumage repo add NAME REMOTE`\n".to_owned();
    }
    let lines: Vec<String> = roost
        .repos
        .iter()
        .flat_map(|repo| {
            let checks = repo
                .checks
                .iter()
                .map(|check| format!("    check: {check}"));
            std::iter::once(format!(
                "{:<24} {}",
                repo.name.as_str(),
                repo.remote.shown()
            ))
            .chain(checks)
        })
        .collect();
    lines.join("\n") + "\n"
}

async fn repo(roost: &impl RoostControl, command: RepoCommand) -> Result<String, Refused> {
    let refused = Refused::Roost;
    match command {
        RepoCommand::Add {
            name,
            remote,
            anyway,
            near,
        } => {
            let repo = RepoSource {
                name,
                remote: reachable_from_anywhere(remote),
                checks: Vec::new(),
            };
            let near = looked_near(near);
            let missing = roost
                .check_repo(&repo, near.as_deref())
                .await
                .map_err(refused)?;
            if !missing.is_empty() && !anyway {
                return Err(Refused::Missing {
                    repo: repo.name,
                    lines: missing,
                });
            }
            roost.add_repo(&repo).await.map_err(refused)?;
            Ok(format!(
                "{}plumes here take work from {} and can read it\n",
                missing_text(&missing),
                repo.name
            ))
        }
        RepoCommand::Check { name, near } => {
            let status = roost.status().await.map_err(refused)?;
            let repo = status
                .repos
                .into_iter()
                .find(|known| known.name == name)
                .ok_or(Refused::Roost(RoostControlError::UnknownRepo))?;
            let near = looked_near(near);
            let missing = roost
                .check_repo(&repo, near.as_deref())
                .await
                .map_err(refused)?;
            Ok(if missing.is_empty() {
                format!("nothing is missing for work in {name}\n")
            } else {
                format!(
                    "{}work in {name} will get stuck until this is fixed\n",
                    missing_text(&missing)
                )
            })
        }
        RepoCommand::List => Ok(repos_text(&roost.status().await.map_err(refused)?)),
        RepoCommand::Checks { name, checks } => {
            roost
                .set_repo_checks(&name, &checks)
                .await
                .map_err(refused)?;
            Ok(match checks.as_slice() {
                [] => format!("items in {name} that name no checks get none\n"),
                [..] => format!(
                    "items in {name} that name no checks get {} when claimed\n",
                    checks
                        .iter()
                        .map(|check| format!("`{check}`"))
                        .collect::<Vec<_>>()
                        .join(", ")
                ),
            })
        }
        RepoCommand::Remove { name } => {
            roost.remove_repo(&name).await.map_err(refused)?;
            Ok(format!(
                "plumes here take no more work from {name}; its files stay on disk\n"
            ))
        }
    }
}

fn removed_text(name: &PlumeName, removed: &Removed) -> String {
    let (first, notes) = match removed {
        Removed::Gone { notes } => (format!("removed {name}, with its files"), notes),
        Removed::GoesOn { waiting, notes } => {
            let waiting = waiting.as_ref().map(|why| format!("; {why}"));
            let first = format!(
                "{name} is still being removed{}\nthis goes on by itself; `plumage plumes` shows \
                 {name} until it is done",
                waiting.unwrap_or_default()
            );
            (first, notes)
        }
    };
    let notes = notes.iter().map(|note| format!("    note: {note}"));
    let lines: Vec<String> = [first].into_iter().chain(notes).collect();
    lines.join("\n") + "\n"
}

#[derive(Debug, thiserror::Error)]
enum Refused {
    #[error(transparent)]
    Roost(RoostControlError),
    #[error(transparent)]
    Toolchain(ToolchainError),
    #[error(transparent)]
    Identity(IdentityError),
    #[error("{} is not added, because:\n{}add it anyway with `plumage repo add {repo} REMOTE --anyway`", .repo, missing_text(.lines))]
    Missing { repo: RepoName, lines: Vec<String> },
}

fn looked_near(named: Option<PathBuf>) -> Option<PathBuf> {
    named
        .map(|folder| std::path::absolute(&folder).unwrap_or(folder))
        .or_else(here)
}

fn here() -> Option<std::path::PathBuf> {
    std::env::current_dir().into_iter().next()
}

fn missing_text(lines: &[String]) -> String {
    lines.iter().fold(String::new(), |mut text, line| {
        text.push_str("  - ");
        text.push_str(line);
        text.push('\n');
        text
    })
}

fn identity_text(roost: &RoostStatus) -> String {
    let mut lines = vec![match &roost.identity {
        Some(identity) => format!("this roost's identity: {}", identity.words()),
        None => "this roost has no identity of its own; plumes use the machine's git settings"
            .to_owned(),
    }];
    for plume in &roost.plumes {
        lines.push(match &plume.identity {
            Some(chosen) => format!("{:<14} {}", plume.plume.as_str(), chosen.words()),
            None => format!("{:<14} nobody yet", plume.plume.as_str()),
        });
    }
    if roost.plumes.iter().any(|plume| plume.identity.is_none()) {
        lines.push(NO_IDENTITY.to_owned());
    }
    lines.join("\n") + "\n"
}

async fn set_identity(
    roost: &impl RoostControl,
    plume: Option<PlumeName>,
    given: Option<(String, String)>,
    clear: bool,
) -> Result<String, Refused> {
    if given.is_none() && !clear {
        let status = roost.status().await.map_err(Refused::Roost)?;
        return Ok(identity_text(&status));
    }
    let identity = given
        .map(|(name, email)| GitIdentity::parse(&name, &email))
        .transpose()
        .map_err(Refused::Identity)?;
    roost
        .set_identity(plume.as_ref(), identity.as_ref())
        .await
        .map_err(Refused::Roost)?;
    let whose = plume.map_or_else(|| "the roost".to_owned(), |plume| plume.to_string());
    Ok(match identity {
        Some(identity) => format!(
            "commits for {whose} carry {}; sessions that are running keep what they started with\n",
            identity.words()
        ),
        None => format!("{whose} has no identity of its own now\n"),
    })
}

fn toolchain_text(roost: &RoostStatus) -> String {
    let lines: Vec<String> = std::iter::once(roost.toolchain.words())
        .chain(roost.advice.iter().cloned())
        .collect();
    lines.join("\n") + "\n"
}

fn absolute(paths: Vec<PathBuf>) -> Vec<PathBuf> {
    paths
        .into_iter()
        .map(|path| std::path::absolute(&path).unwrap_or(path))
        .collect()
}

async fn set_toolchain(
    roost: &impl RoostControl,
    paths: Vec<PathBuf>,
    variables: &[String],
    clear: bool,
) -> Result<String, Refused> {
    if paths.is_empty() && variables.is_empty() && !clear {
        let status = roost.status().await.map_err(Refused::Roost)?;
        return Ok(toolchain_text(&status));
    }
    let variables = variables
        .iter()
        .map(|text| ToolchainVariable::parse(text))
        .collect::<Result<Vec<_>, _>>()
        .map_err(Refused::Toolchain)?;
    let toolchain = Toolchain::new(absolute(paths))
        .map_err(Refused::Toolchain)?
        .with_variables(variables);
    roost
        .set_toolchain(&toolchain)
        .await
        .map_err(Refused::Roost)?;
    Ok(format!(
        "{}; sessions and checks that are running keep what they started with\n",
        toolchain.words()
    ))
}

fn limit_words(limit: Option<NonZeroU32>) -> String {
    match limit {
        Some(limit) => format!("at most {} at work at once", plumes_words(limit)),
        None => "no limit on how many plumes are at work at once".to_owned(),
    }
}

async fn set_limit(
    roost: &impl RoostControl,
    count: Option<NonZeroU32>,
    none: bool,
) -> Result<String, Refused> {
    if count.is_none() && !none {
        let status = roost.status().await.map_err(Refused::Roost)?;
        return Ok(format!(
            "{}\n{}\n",
            limit_words(status.work_limit),
            resources_words(&status)
        ));
    }
    roost.set_work_limit(count).await.map_err(Refused::Roost)?;
    Ok(limit_changed_words(count))
}

fn resources_words(status: &RoostStatus) -> String {
    match (&status.resource_limit, &status.enforcement) {
        (None, _) => "no limit on how much of the machine all plumes use".to_owned(),
        (Some(limit), None) => format!("all plumes together use at most {limit}"),
        (Some(limit), Some(held)) => {
            format!("all plumes together use at most {limit}, {}", held.words())
        }
    }
}

async fn set_resources(
    roost: &impl RoostControl,
    share: Option<(NonZeroU32, Memory)>,
) -> Result<String, Refused> {
    let limit = share.map(|(cores, memory)| ResourceLimit {
        cores,
        memory_mib: memory.mib,
    });
    let held = roost
        .set_resource_limit(limit)
        .await
        .map_err(Refused::Roost)?;
    Ok(match limit {
        Some(limit) => format!(
            "all plumes together use at most {limit}, {}\n",
            held.words()
        ),
        None => format!(
            "no limit on how much of the machine all plumes use: {}\n",
            held.words()
        ),
    })
}

fn limit_changed_words(count: Option<NonZeroU32>) -> String {
    match count {
        Some(_) => format!(
            "{}; plumes that are at work keep their items, and the others wait for a free place\n",
            limit_words(count)
        ),
        None => format!("{}; every plume takes work\n", limit_words(count)),
    }
}

async fn pausing(roost: &impl RoostControl, name: Option<&PlumeName>) -> Result<String, Refused> {
    let refused = Refused::Roost;
    if let Some(name) = name {
        roost.pause_plume(name).await.map_err(refused)?;
        Ok(format!("{name} is paused; its work is kept\n"))
    } else {
        roost.pause().await.map_err(refused)?;
        Ok("paused; builds stop, the designer goes on answering\n".to_owned())
    }
}

async fn resuming(roost: &impl RoostControl, name: Option<&PlumeName>) -> Result<String, Refused> {
    let refused = Refused::Roost;
    if let Some(name) = name {
        roost.resume_plume(name).await.map_err(refused)?;
        Ok(format!("{name} carries on\n"))
    } else {
        roost.resume().await.map_err(refused)?;
        Ok("every plume carries on\n".to_owned())
    }
}

async fn act(
    roost: &impl RoostControl,
    board: &impl BoardApi,
    command: PlumeCommand,
) -> Result<String, Refused> {
    let refused = Refused::Roost;
    match command {
        PlumeCommand::Spawn(args) => {
            let (setup, bringing) = setup(args);
            roost
                .spawn(&setup, bringing.as_ref())
                .await
                .map_err(refused)?;
            Ok(format!("spawned {}\n", setup.plume))
        }
        PlumeCommand::Repo(command) => repo(roost, command).await,
        PlumeCommand::Plumes => {
            let status = roost.status().await.map_err(refused)?;
            let loaded = BoardActions { api: board }.load().await;
            let (skipping, waiting) = match &loaded {
                Ok(view) => (given_back(view), waiting_for_person(view)),
                Err(_unreachable) => (BTreeMap::new(), Vec::new()),
            };
            let current = now();
            let since = local_midnight(current);
            let costs = BoardActions { api: board }.plume_costs(since).await;
            Ok(match costs {
                Ok(costs) => plumes_text(&status, &skipping, &waiting, Some(&costs), current),
                Err(_unreachable) => plumes_text(&status, &skipping, &waiting, None, current),
            })
        }
        PlumeCommand::Watch { name, .. } => {
            let transcript = roost.watch(&name).await.map_err(refused)?;
            Ok(Following::default().show(&transcript))
        }
        PlumeCommand::Pause { name } => pausing(roost, name.as_ref()).await,
        PlumeCommand::Resume { name } => resuming(roost, name.as_ref()).await,
        PlumeCommand::Retry { name } => {
            roost.retry(&name).await.map_err(refused)?;
            let offered = BoardActions { api: board }.offer_again(&name).await;
            Ok(match offered {
                Ok(items) if items.is_empty() => format!("{name} is trying again\n"),
                Ok(items) => {
                    let names: Vec<String> = items.iter().map(ToString::to_string).collect();
                    format!(
                        "{name} is trying again, and is offered again what it gave back: {}\n",
                        names.join(", ")
                    )
                }
                Err(error) => format!(
                    "{name} is trying again, but what it gave back is not offered to it yet: {}\n",
                    full_reason(&error)
                ),
            })
        }
        PlumeCommand::Remove {
            name,
            delete_unsaved_work,
        } => {
            let unsaved = if delete_unsaved_work {
                UnsavedWork::Delete
            } else {
                UnsavedWork::Keep
            };
            let removed = roost.remove(&name, unsaved).await.map_err(refused)?;
            Ok(removed_text(&name, &removed))
        }
        PlumeCommand::Identity {
            plume,
            name,
            email,
            clear,
        } => set_identity(roost, plume, name.zip(email), clear).await,
        PlumeCommand::Limit {
            count,
            none,
            cores,
            memory,
            unlimited,
        } => match cores.zip(memory) {
            Some((cores, memory)) => set_resources(roost, Some((cores, memory))).await,
            None if unlimited => set_resources(roost, None).await,
            None => set_limit(roost, count, none).await,
        },
        PlumeCommand::Toolchain {
            paths,
            variables,
            clear,
        } => set_toolchain(roost, paths, &variables, clear).await,
    }
}

const WATCH_EVERY: Duration = Duration::from_secs(1);

async fn follow(roost: &impl RoostControl, name: &PlumeName) -> ExitCode {
    eprintln!(
        "watching {name}, read only; nothing typed here reaches it, and Ctrl-C closes this without \
         touching it"
    );
    let mut following = Following::default();
    loop {
        match roost.watch(name).await {
            Ok(transcript) => {
                print!("{}", following.show(&transcript));
                if std::io::stdout().flush().is_err() {
                    return ExitCode::FAILURE;
                }
            }
            Err(error) => {
                eprintln!("plumage: {}", full_reason(&Refused::Roost(error)));
                return ExitCode::FAILURE;
            }
        }
        tokio::time::sleep(WATCH_EVERY).await;
    }
}

pub async fn run(
    roost: &impl RoostControl,
    board: &impl BoardApi,
    command: PlumeCommand,
) -> ExitCode {
    if let PlumeCommand::Watch { name, once: false } = &command {
        return follow(roost, name).await;
    }
    match act(roost, board, command).await {
        Ok(text) => {
            print!("{text}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("plumage: {}", full_reason(&error));
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use plumage_client_app::{
        BoardView, Card, CardState, ChosenIdentity, Doing, GaveUp, GitIdentity, HeldBack,
        IdentitySource, PlumeStatus, RemoteAddress, Removed, RepoSource, RoostControlError,
        RoostStatus, Toolchain, WaitingWork,
    };
    use plumage_kernel::{ItemCost, ItemKind, ItemName, Micros, RepoName, Title, UnixMillis};

    use std::collections::BTreeMap;
    use std::num::NonZeroU32;

    use super::{
        Refused, given_back, identity_text, limit_changed_words, limit_words, local_midnight_in,
        plumes_text, reachable_from_anywhere, removed_text, repo, repos_text, set_limit,
        set_resources,
    };
    use crate::RepoCommand;
    use crate::memory::Memory;
    use plumage_client_testing::FakeRoostControl;

    fn chosen(name: &str, email: &str, source: IdentitySource) -> ChosenIdentity {
        ChosenIdentity {
            identity: GitIdentity::parse(name, email).unwrap(),
            source,
        }
    }

    fn repos() -> Vec<RepoSource> {
        vec![RepoSource {
            name: "plumage".parse().unwrap(),
            remote: RemoteAddress::new("https://kit:s3cret@example.com/plumage.git"),
            checks: vec!["just check".parse().unwrap(), "just test".parse().unwrap()],
        }]
    }

    fn repo_while(doing: &Doing) -> Option<RepoName> {
        match doing {
            Doing::Idle | Doing::Removing { .. } => None,
            Doing::Working { .. }
            | Doing::AwaitingCheck { .. }
            | Doing::Checking { .. }
            | Doing::Merging { .. }
            | Doing::Held { .. }
            | Doing::Faulty { .. }
            | Doing::ClearingUp
            | Doing::LookingForWork
            | Doing::Starting { .. }
            | Doing::Answering { .. }
            | Doing::Paused { .. }
            | Doing::WaitingForUpdate
            | Doing::WaitingForPlace { .. }
            | Doing::Stopped => Some("plumage".parse().unwrap()),
        }
    }

    #[test]
    fn prints_one_line_for_each_plume() {
        let item = || ItemName::parse("token-rotation").unwrap();
        let plume = |name: &str, doing: Doing, notices: &[&str]| PlumeStatus {
            waiting: Vec::new(),
            plume: name.parse().unwrap(),
            harness: "claude".to_owned(),
            repo: repo_while(&doing),
            doing,
            identity: match name {
                "barn" => Some(chosen("Barn", "barn@example.com", IdentitySource::Plume)),
                "snowy" => Some(chosen("Kit", "kit@example.com", IdentitySource::Machine)),
                _ => None,
            },
            notices: notices.iter().map(ToString::to_string).collect(),
        };
        let plumes = vec![
            plume("barn", Doing::Idle, &[]),
            plume("snowy", Doing::Working { item: item() }, &[]),
            plume(
                "tawny",
                Doing::AwaitingCheck { item: item() },
                &["work left on old-item is not in its log: saved on plumage-saved/old-item/1"],
            ),
            plume(
                "horned",
                Doing::Checking {
                    item: item(),
                    check: "just test".parse().unwrap(),
                    number: 2,
                    of: 3,
                },
                &[],
            ),
            plume(
                "pygmy",
                Doing::Held {
                    why: "the git remote cannot be reached or refuses the login, and nothing is \
                          lost: Permission denied (publickey)"
                        .to_owned(),
                    until: UnixMillis::new(41_000),
                },
                &[],
            ),
            plume(
                "eagle",
                Doing::Faulty {
                    why: "its agent never called `whoami` in 2 sessions in a row".to_owned(),
                },
                &[],
            ),
            plume("elf", Doing::Removing { waiting: None }, &[]),
            plume(
                "scops",
                Doing::Removing {
                    waiting: Some("the Plumage server cannot be used: it is away".to_owned()),
                },
                &[],
            ),
        ];
        let running = RoostStatus {
            designer: None,
            paused: None,
            plumes,
            advice: Vec::new(),
            toolchain: Toolchain::new(["/home/kit/.local/share/mise/shims".into()]).unwrap(),
            work_limit: None,
            resource_limit: None,
            enforcement: None,
            disk: None,
            identity: Some(GitIdentity::parse("Roost", "roost@example.com").unwrap()),
            repos: repos(),
        };
        insta::assert_snapshot!(plumes_text(
            &running,
            &BTreeMap::new(),
            &[],
            None,
            UnixMillis::new(1_000)
        ));
        insta::assert_snapshot!(repos_text(&running), @"
        plumage                  https://kit:***@example.com/plumage.git
            check: just check
            check: just test
        ");
    }

    #[test]
    fn says_what_is_missing_and_what_the_workspaces_take_of_what_they_may() {
        let empty = RoostStatus {
            designer: None,
            paused: None,
            plumes: Vec::new(),
            advice: vec!["no harness is here".to_owned()],
            toolchain: Toolchain::default(),
            work_limit: None,
            resource_limit: None,
            enforcement: None,
            disk: None,
            identity: None,
            repos: Vec::new(),
        };
        insta::assert_snapshot!(plumes_text(&empty, &BTreeMap::new(), &[], None, UnixMillis::new(0)), @r"
        no harness is here
        no plumes here yet; add one with `plumage spawn`
        no repos here yet; add one with `plumage repo add NAME REMOTE`
        ");
        insta::assert_snapshot!(repos_text(&empty), @"no repos here yet; add one with `plumage repo add NAME REMOTE`");
        let taking = RoostStatus {
            disk: Some(plumage_client_app::DiskUse {
                used: 3 * 1024 * 1024 * 1024 + 512 * 1024 * 1024,
                in_progress: 1024 * 1024 * 1024,
                limit: 20 * 1024 * 1024 * 1024,
                cleaned_at: Some(UnixMillis::new(1_000)),
            }),
            ..empty.clone()
        };
        let words = plumes_text(
            &taking,
            &BTreeMap::new(),
            &[],
            None,
            UnixMillis::new(601_000),
        );
        assert!(
            words.starts_with(
                "workspaces take 3.5 GiB of the 20.0 GiB they may; build output last removed 10 min ago"
            ),
            "{words}"
        );
        assert!(!words.contains("work in progress alone"), "{words}");

        let crowded = RoostStatus {
            disk: Some(plumage_client_app::DiskUse {
                used: 69 * 1024 * 1024 * 1024,
                in_progress: 21 * 1024 * 1024 * 1024,
                limit: 20 * 1024 * 1024 * 1024,
                cleaned_at: None,
            }),
            ..empty
        };
        let words = plumes_text(
            &crowded,
            &BTreeMap::new(),
            &[],
            None,
            UnixMillis::new(601_000),
        );
        assert!(
            words.contains(
                "no build output removed yet; work in progress alone takes 21.0 GiB, more than they may"
            ),
            "{words}"
        );
    }

    #[test]
    fn shows_what_waits_under_the_plume_that_does_something_else() {
        let status = PlumeStatus {
            waiting: vec![WaitingWork {
                work: "tokens".parse().unwrap(),
                words: "merging tokens: waiting for its checks".to_owned(),
            }],
            plume: "barn".parse().unwrap(),
            harness: "claude".to_owned(),
            repo: Some("plumage".parse().unwrap()),
            doing: Doing::Working {
                item: "paint".parse().unwrap(),
            },
            identity: None,
            notices: Vec::new(),
        };
        let roost = RoostStatus {
            designer: None,
            paused: None,
            plumes: vec![status],
            advice: Vec::new(),
            toolchain: Toolchain::default(),
            work_limit: None,
            resource_limit: None,
            enforcement: None,
            disk: None,
            identity: None,
            repos: Vec::new(),
        };
        let now = UnixMillis::new(0);
        insta::assert_snapshot!(plumes_text(&roost, &BTreeMap::new(), &[], None, now), @"
        no repos here yet; add one with `plumage repo add NAME REMOTE`
        barn           claude       plumage          working on paint
            commits as: nobody yet; `plumage identity` says how to set one
            merging tokens: waiting for its checks
        ");
    }

    #[test]
    fn says_how_many_items_an_idle_plume_gave_back_and_is_skipping() {
        let now = UnixMillis::new(1_000);
        let card = |name: &str| Card {
            name: name.parse().unwrap(),
            title: Title::parse("Rotate plume tokens daily").unwrap(),
            kind: ItemKind::Work,
            level: plumage_kernel::ItemLevel::Standard,
            verifies: None,
            tags: Vec::new(),
            added_at: now,
            state: CardState::Open,
            needs_person: false,
            to_explain: None,
            withdrawn: None,
            waits_on_withdrawn: Vec::new(),
            suspended: None,
            waits_on_suspended: Vec::new(),
            repo_gap: None,
            needs: Vec::new(),
            reworks: None,
            decided_in: None,
            project: None,
            decision: None,
            claimed_before: true,
            picked_up_at: None,
            given_up: vec![GaveUp {
                plume: "wren".parse().unwrap(),
                until: UnixMillis::new(60_000),
            }],
            held_back: vec![HeldBack {
                plume: "kite".parse().unwrap(),
                until: UnixMillis::new(200_000),
                behind: vec!["other".parse().unwrap()],
            }],
            after_merge: None,
            merge_wait: None,
            priority: false,
            design: None,
        };
        let board = BoardView::arrange(now, vec![card("a"), card("b")]);
        let idle = |name: &str| PlumeStatus {
            waiting: Vec::new(),
            plume: name.parse().unwrap(),
            harness: "claude".to_owned(),
            repo: None,
            doing: Doing::Idle,
            identity: None,
            notices: Vec::new(),
        };
        let roost = RoostStatus {
            designer: None,
            paused: None,
            plumes: vec![idle("kite"), idle("wren")],
            advice: Vec::new(),
            toolchain: Toolchain::default(),
            work_limit: None,
            resource_limit: None,
            enforcement: None,
            disk: None,
            identity: None,
            repos: repos(),
        };
        insta::assert_snapshot!(plumes_text(&roost, &given_back(&board), &[], None, now), @r"
        kite           claude       -                idle, waiting for other to end before 2 items that change the same files
            commits as: nobody yet; `plumage identity` says how to set one
        wren           claude       -                idle, skipping 2 items it gave back
            commits as: nobody yet; `plumage identity` says how to set one
        ");
    }

    #[test]
    fn says_the_limit_in_words_that_fit_its_size() {
        let limit = |count| NonZeroU32::new(count);
        assert_eq!(limit_words(limit(1)), "at most 1 plume at work at once");
        assert_eq!(limit_words(limit(3)), "at most 3 plumes at work at once");
        assert_eq!(
            limit_words(None),
            "no limit on how many plumes are at work at once"
        );
        assert_eq!(
            limit_changed_words(limit(2)),
            "at most 2 plumes at work at once; plumes that are at work keep their items, and the others wait for a free place\n"
        );
        assert_eq!(
            limit_changed_words(None),
            "no limit on how many plumes are at work at once; every plume takes work\n"
        );
    }

    #[test]
    fn shows_the_limit_with_the_plumes_only_when_there_is_one() {
        let roost = |work_limit| RoostStatus {
            designer: None,
            paused: None,
            plumes: Vec::new(),
            advice: Vec::new(),
            toolchain: Toolchain::default(),
            work_limit,
            resource_limit: None,
            enforcement: None,
            disk: None,
            identity: None,
            repos: Vec::new(),
        };
        let shown = |work_limit| {
            plumes_text(
                &roost(work_limit),
                &BTreeMap::new(),
                &[],
                None,
                UnixMillis::new(1_000),
            )
        };
        assert!(
            shown(NonZeroU32::new(1))
                .contains("at most 1 plume at work at once; change it with `plumage limit`")
        );
        assert!(!shown(None).contains("plumage limit"));
    }

    #[test]
    fn says_who_each_plume_commits_as_and_how_to_change_it() {
        let plume = |name: &str, identity| PlumeStatus {
            waiting: Vec::new(),
            plume: name.parse().unwrap(),
            harness: "claude".to_owned(),
            repo: None,
            doing: Doing::Idle,
            identity,
            notices: Vec::new(),
        };
        let roost = |plumes, identity| RoostStatus {
            designer: None,
            paused: None,
            plumes,
            advice: Vec::new(),
            toolchain: Toolchain::default(),
            work_limit: None,
            resource_limit: None,
            enforcement: None,
            disk: None,
            identity,
            repos: Vec::new(),
        };
        let own = Some(chosen("Barn", "barn@example.com", IdentitySource::Plume));
        let machine = Some(chosen("Kit", "kit@example.com", IdentitySource::Machine));
        let all = roost(vec![plume("barn", own), plume("snowy", machine)], None);
        insta::assert_snapshot!(identity_text(&all), @r"
        this roost has no identity of its own; plumes use the machine's git settings
        barn           Barn <barn@example.com> (set for this plume)
        snowy          Kit <kit@example.com> (from this machine's git settings)
        ");
        let none = roost(vec![plume("tawny", None)], None);
        let said = identity_text(&none);
        assert!(said.contains("tawny          nobody yet\n"));
        assert!(said.ends_with("`plumage identity --plume PLUME --name NAME --email EMAIL`\n"));
    }

    #[test]
    fn says_that_the_machine_is_paused_even_without_plumes() {
        let since = Some(UnixMillis::new(0));
        let plume = |name: &str, item: Option<&str>, untold: Option<&str>| PlumeStatus {
            waiting: Vec::new(),
            plume: name.parse().unwrap(),
            harness: "claude".to_owned(),
            repo: item.map(|_| "plumage".parse().unwrap()),
            doing: Doing::Paused {
                item: item.map(|item| item.parse().unwrap()),
                untold: untold.map(ToOwned::to_owned),
            },
            identity: None,
            notices: Vec::new(),
        };
        let paused = |plumes| RoostStatus {
            designer: None,
            paused: since,
            plumes,
            advice: Vec::new(),
            toolchain: Toolchain::default(),
            work_limit: None,
            resource_limit: None,
            enforcement: None,
            disk: None,
            identity: None,
            repos: repos(),
        };
        let plumes = vec![
            plume("snowy", None, None),
            plume(
                "tawny",
                Some("token-rotation"),
                Some("the server could not be reached"),
            ),
        ];
        let later = UnixMillis::new(7_200_000);
        insta::assert_snapshot!(plumes_text(&paused(plumes), &BTreeMap::new(), &[], None, later), @r"
        paused since 2 h ago; carry on with `plumage resume`
        snowy          claude       -                paused
            commits as: nobody yet; `plumage identity` says how to set one
        tawny          claude       plumage          paused, keeping token-rotation; its claim could not be looked after: the server could not be reached
            commits as: nobody yet; `plumage identity` says how to set one
        ");
        insta::assert_snapshot!(plumes_text(&paused(Vec::new()), &BTreeMap::new(), &[], None, later), @r"
        paused since 2 h ago; carry on with `plumage resume`
        no plumes here yet; add one with `plumage spawn`
        ");
    }

    #[test]
    fn shows_what_each_plume_spent_today_and_what_reported_nothing() {
        let plume = |name: &str| PlumeStatus {
            waiting: Vec::new(),
            plume: name.parse().unwrap(),
            harness: "claude".to_owned(),
            repo: None,
            doing: Doing::Idle,
            identity: None,
            notices: Vec::new(),
        };
        let roost = RoostStatus {
            designer: None,
            paused: None,
            plumes: vec![plume("finch"), plume("snowy"), plume("wren")],
            advice: Vec::new(),
            toolchain: Toolchain::default(),
            work_limit: None,
            resource_limit: None,
            enforcement: None,
            disk: None,
            identity: None,
            repos: repos(),
        };
        let today = BTreeMap::from([
            (
                "finch".parse().unwrap(),
                ItemCost {
                    priced: Micros(1_050_000),
                    unpriced: 0,
                    not_reported: 0,
                },
            ),
            (
                "wren".parse().unwrap(),
                ItemCost {
                    priced: Micros(3_400_000),
                    unpriced: 0,
                    not_reported: 2,
                },
            ),
        ]);
        let now = UnixMillis::new(0);
        let shown = plumes_text(&roost, &BTreeMap::new(), &[], Some(&today), now);
        assert!(shown.contains("finch"));
        assert!(shown.contains("    today: $1.05\n"));
        assert!(shown.contains("    today: $0.00\n"));
        assert!(shown.contains("    today: $3.40 + 2 not reported\n"));
        let unknown = plumes_text(&roost, &BTreeMap::new(), &[], None, now);
        assert!(!unknown.contains("today"));
    }

    #[test]
    fn names_the_features_waiting_when_every_plume_is_idle() {
        let idle = |name: &str| PlumeStatus {
            waiting: Vec::new(),
            plume: name.parse().unwrap(),
            harness: "claude".to_owned(),
            repo: None,
            doing: Doing::Idle,
            identity: None,
            notices: Vec::new(),
        };
        let roost = RoostStatus {
            designer: None,
            paused: None,
            plumes: vec![idle("kite"), idle("wren")],
            advice: Vec::new(),
            toolchain: Toolchain::default(),
            work_limit: None,
            resource_limit: None,
            enforcement: None,
            disk: None,
            identity: None,
            repos: repos(),
        };
        let waiting = [
            Title::parse("Rotate plume tokens daily").unwrap(),
            Title::parse("Side rail").unwrap(),
        ];
        let shown = plumes_text(&roost, &BTreeMap::new(), &waiting, None, UnixMillis::new(0));
        assert!(shown.contains(
            "every plume is idle until you answer the questions on: Rotate plume tokens daily, Side rail\n"
        ));
    }

    #[test]
    fn local_midnight_follows_the_machines_time_zone() {
        let utc_instant = UnixMillis::new(1_735_693_200_000);
        let west = jiff::tz::TimeZone::fixed(jiff::tz::offset(-5));
        let east = jiff::tz::TimeZone::fixed(jiff::tz::offset(9));
        let utc = jiff::tz::TimeZone::UTC;
        assert_eq!(
            local_midnight_in(utc_instant, west),
            UnixMillis::new(1_735_621_200_000)
        );
        assert_eq!(
            local_midnight_in(utc_instant, east),
            UnixMillis::new(1_735_657_200_000)
        );
        assert_eq!(
            local_midnight_in(utc_instant, utc),
            UnixMillis::new(1_735_689_600_000)
        );
    }

    #[test]
    fn says_what_was_saved_and_whether_the_removal_goes_on() {
        let name = "tawny".parse().unwrap();
        let notes = || vec!["work left on a: saved on plumage-saved/a/1".to_owned()];
        let gone = Removed::Gone { notes: notes() };
        insta::assert_snapshot!(removed_text(&name, &gone), @r"
        removed tawny, with its files
            note: work left on a: saved on plumage-saved/a/1
        ");
        let goes_on = Removed::GoesOn {
            waiting: Some("the Plumage server cannot be used: it is away".to_owned()),
            notes: notes(),
        };
        insta::assert_snapshot!(removed_text(&name, &goes_on), @r"
        tawny is still being removed; the Plumage server cannot be used: it is away
        this goes on by itself; `plumage plumes` shows tawny until it is done
            note: work left on a: saved on plumage-saved/a/1
        ");
    }

    #[test]
    fn a_folder_is_named_in_full_because_the_roost_runs_elsewhere() {
        assert!(
            reachable_from_anywhere("src".to_owned())
                .as_str()
                .starts_with('/')
        );
        let url = "git@example.com:a/b.git";
        assert_eq!(reachable_from_anywhere(url.to_owned()).as_str(), url);
    }

    #[tokio::test]
    async fn sets_and_shows_what_all_plumes_together_may_use() {
        let roost = FakeRoostControl::default();
        let memory: Memory = "8G".parse().unwrap();
        let said = set_resources(&roost, Some((NonZeroU32::new(4).unwrap(), memory)))
            .await
            .unwrap();
        assert_eq!(
            said,
            "all plumes together use at most 4 cores and 8 GiB of memory, held to it by the system, with everything the plumes start\n"
        );
        let shown = set_limit(&roost, None, false).await.unwrap();
        assert!(
            shown.contains("all plumes together use at most 4 cores and 8 GiB of memory"),
            "{shown}"
        );
    }

    #[tokio::test]
    async fn takes_the_limit_on_the_machine_away() {
        let roost = FakeRoostControl::default();
        let said = set_resources(&roost, None).await.unwrap();
        assert_eq!(
            said,
            "no limit on how much of the machine all plumes use: nothing holds the plumes back\n"
        );
        let shown = set_limit(&roost, None, false).await.unwrap();
        assert!(
            shown.contains("no limit on how much of the machine all plumes use"),
            "{shown}"
        );
    }

    fn add(anyway: bool) -> RepoCommand {
        RepoCommand::Add {
            name: RepoName::parse("app").unwrap(),
            remote: "https://gitlab.example.org/team/app.git".to_owned(),
            anyway,
            near: None,
        }
    }

    #[tokio::test]
    async fn a_repo_with_something_missing_is_not_added_and_each_is_said_in_a_line() {
        let roost = FakeRoostControl::default();
        roost.lacks(&["the remote cannot be read", "git-lfs is missing"]);
        let refused = repo(&roost, add(false)).await.unwrap_err();
        let said = refused.to_string();
        assert!(matches!(refused, Refused::Missing { .. }), "{said}");
        assert!(said.contains("  - the remote cannot be read\n"), "{said}");
        assert!(said.contains("  - git-lfs is missing\n"), "{said}");
        assert!(said.contains("--anyway"), "{said}");
        assert_eq!(roost.orders(), ["check_repo"]);
    }

    #[tokio::test]
    async fn the_checkout_named_is_the_one_compared_wherever_the_command_runs() {
        let roost = FakeRoostControl::default();
        let folder = std::path::PathBuf::from("/home/me/app");
        let named = RepoCommand::Add {
            name: RepoName::parse("app").unwrap(),
            remote: "https://gitlab.example.org/team/app.git".to_owned(),
            anyway: false,
            near: Some(folder.clone()),
        };
        repo(&roost, named).await.unwrap();
        let again = RepoCommand::Check {
            name: RepoName::parse("app").unwrap(),
            near: Some(folder.clone()),
        };
        repo(&roost, again).await.unwrap();
        assert_eq!(roost.looked_near(), [Some(folder.clone()), Some(folder)]);
    }

    #[tokio::test]
    async fn a_checkout_named_by_a_relative_path_is_sent_in_full() {
        let roost = FakeRoostControl::default();
        let named = RepoCommand::Check {
            name: RepoName::parse("app").unwrap(),
            near: Some(std::path::PathBuf::from(".")),
        };
        let add = RepoCommand::Add {
            name: RepoName::parse("app").unwrap(),
            remote: "https://gitlab.example.org/team/app.git".to_owned(),
            anyway: false,
            near: Some(std::path::PathBuf::from("sub/app")),
        };
        repo(&roost, add).await.unwrap();
        repo(&roost, named).await.unwrap();
        let here = std::env::current_dir().unwrap();
        assert_eq!(
            roost.looked_near(),
            [Some(here.join("sub/app")), Some(here.join("."))]
        );
    }

    #[tokio::test]
    async fn anyway_adds_it_and_still_says_what_is_missing() {
        let roost = FakeRoostControl::default();
        roost.lacks(&["git-lfs is missing"]);
        let said = repo(&roost, add(true)).await.unwrap();
        assert!(said.contains("  - git-lfs is missing\n"), "{said}");
        assert!(said.contains("take work from app"), "{said}");
        assert_eq!(roost.orders(), ["check_repo", "add_repo"]);
    }

    #[tokio::test]
    async fn a_repo_with_nothing_missing_is_added_and_checked_by_name() {
        let roost = FakeRoostControl::default();
        repo(&roost, add(false)).await.unwrap();
        let said = repo(
            &roost,
            RepoCommand::Check {
                name: RepoName::parse("app").unwrap(),
                near: None,
            },
        )
        .await
        .unwrap();
        assert_eq!(said, "nothing is missing for work in app\n");
        roost.lacks(&["the checkout is 2 commits ahead"]);
        let said = repo(
            &roost,
            RepoCommand::Check {
                name: RepoName::parse("app").unwrap(),
                near: None,
            },
        )
        .await
        .unwrap();
        assert!(
            said.contains("  - the checkout is 2 commits ahead\n"),
            "{said}"
        );
        let unknown = repo(
            &roost,
            RepoCommand::Check {
                name: RepoName::parse("other").unwrap(),
                near: None,
            },
        )
        .await;
        assert!(matches!(
            unknown,
            Err(Refused::Roost(RoostControlError::UnknownRepo))
        ));
    }

    #[test]
    fn says_so_when_nothing_holds_the_plumes_to_the_limit() {
        let held = plumage_client_app::Enforcement::NotEnforced("no cgroups".to_owned());
        assert_eq!(
            held.words(),
            "not held to it, because it cannot be done here: no cgroups"
        );
    }
}
