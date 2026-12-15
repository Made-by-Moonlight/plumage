use std::path::Path;
use std::process::ExitCode;
use std::time::{SystemTime, UNIX_EPOCH};

use plumage_client_app::{
    PlumeSetup, PlumeStatus, RemoteAddress, RepoSource, RoostControl, RoostControlError,
    full_reason,
};
use plumage_kernel::UnixMillis;

use crate::{PlumeCommand, SpawnArgs};

fn now() -> UnixMillis {
    let since = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    UnixMillis::new(i64::try_from(since.as_millis()).unwrap_or(i64::MAX))
}

fn plumes_text(plumes: &[PlumeStatus], now: UnixMillis) -> String {
    if plumes.is_empty() {
        return "no plumes here yet; add one with `plumage spawn`\n".to_owned();
    }
    let mut lines: Vec<String> = Vec::new();
    for plume in plumes {
        lines.push(format!(
            "{:<14} {:<12} {:<16} {}",
            plume.plume.as_str(),
            plume.harness,
            plume.repo.as_str(),
            plume.doing.words(now)
        ));
        let notices = plume.notices.iter();
        lines.extend(notices.map(|notice| format!("    note: {notice}")));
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

fn setup(args: SpawnArgs) -> PlumeSetup {
    PlumeSetup {
        plume: args.name,
        harness: args.harness,
        model: args.model,
        repo: RepoSource {
            name: args.repo,
            remote: reachable_from_anywhere(args.remote),
        },
        tags: args.tags,
    }
}

async fn act(
    roost: &impl RoostControl,
    command: PlumeCommand,
) -> Result<String, RoostControlError> {
    match command {
        PlumeCommand::Spawn(args) => {
            let setup = setup(args);
            roost.spawn(&setup).await?;
            Ok(format!("spawned {}\n", setup.plume))
        }
        PlumeCommand::Plumes => Ok(plumes_text(&roost.plumes().await?, now())),
        PlumeCommand::Retry { name } => {
            roost.retry(&name).await?;
            Ok(format!("{name} is trying again\n"))
        }
        PlumeCommand::Remove { name } => {
            roost.remove(&name).await?;
            Ok(format!(
                "removed {name}; its workspace is still on the disk, and an item it held goes \
                 back to the board by itself\n"
            ))
        }
    }
}

pub async fn run(roost: &impl RoostControl, command: PlumeCommand) -> ExitCode {
    match act(roost, command).await {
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
    use plumage_client_app::{Doing, PlumeStatus};
    use plumage_kernel::{ItemName, UnixMillis};

    use super::{plumes_text, reachable_from_anywhere};

    #[test]
    fn prints_one_line_for_each_plume() {
        let item = || ItemName::parse("token-rotation").unwrap();
        let plume = |name: &str, doing, notices: &[&str]| PlumeStatus {
            plume: name.parse().unwrap(),
            harness: "claude".to_owned(),
            repo: "plumage".parse().unwrap(),
            doing,
            notices: notices.iter().map(ToString::to_string).collect(),
        };
        let plumes = [
            plume("barn", Doing::Idle, &[]),
            plume("snowy", Doing::Working { item: item() }, &[]),
            plume(
                "tawny",
                Doing::AwaitingCheck { item: item() },
                &["work left on old-item is not in its log: saved on plumage-saved/old-item/1"],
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
        ];
        insta::assert_snapshot!(plumes_text(&plumes, UnixMillis::new(1_000)));
        insta::assert_snapshot!(plumes_text(&[], UnixMillis::new(0)), @"no plumes here yet; add one with `plumage spawn`");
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
}
