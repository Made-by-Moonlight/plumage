use std::path::Path;
use std::process::ExitCode;
use std::time::{SystemTime, UNIX_EPOCH};

use plumage_client_app::{
    PlumeSetup, RemoteAddress, RepoSource, RoostControl, RoostControlError, RoostStatus, age_label,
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

fn plumes_text(roost: &RoostStatus, now: UnixMillis) -> String {
    let paused = roost.paused.map(|since| {
        format!(
            "paused since {} ago; carry on with `plumage resume`",
            age_label(now, since)
        )
    });
    let mut lines: Vec<String> = paused.into_iter().collect();
    if roost.plumes.is_empty() {
        lines.push("no plumes here yet; add one with `plumage spawn`".to_owned());
    }
    for plume in &roost.plumes {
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
        PlumeCommand::Plumes => Ok(plumes_text(&roost.status().await?, now())),
        PlumeCommand::Pause => {
            roost.pause().await?;
            Ok("paused; nothing is running\n".to_owned())
        }
        PlumeCommand::Resume => {
            roost.resume().await?;
            Ok("every plume carries on\n".to_owned())
        }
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
    use plumage_client_app::{Doing, PlumeStatus, RoostStatus};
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
        ];
        let running = RoostStatus {
            paused: None,
            plumes,
        };
        insta::assert_snapshot!(plumes_text(&running, UnixMillis::new(1_000)));
        let empty = RoostStatus {
            paused: None,
            plumes: Vec::new(),
        };
        insta::assert_snapshot!(plumes_text(&empty, UnixMillis::new(0)), @"no plumes here yet; add one with `plumage spawn`");
    }

    #[test]
    fn says_that_the_machine_is_paused_even_without_plumes() {
        let since = Some(UnixMillis::new(0));
        let plume = |name: &str, item: Option<&str>, untold: Option<&str>| PlumeStatus {
            plume: name.parse().unwrap(),
            harness: "claude".to_owned(),
            repo: "plumage".parse().unwrap(),
            doing: Doing::Paused {
                item: item.map(|item| item.parse().unwrap()),
                untold: untold.map(ToOwned::to_owned),
            },
            notices: Vec::new(),
        };
        let paused = |plumes| RoostStatus {
            paused: since,
            plumes,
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
        insta::assert_snapshot!(plumes_text(&paused(plumes), later), @r"
        paused since 2 h ago; carry on with `plumage resume`
        snowy          claude       plumage          paused
        tawny          claude       plumage          paused, keeping token-rotation; its claim could not be looked after: the server could not be reached
        ");
        insta::assert_snapshot!(plumes_text(&paused(Vec::new()), later), @r"
        paused since 2 h ago; carry on with `plumage resume`
        no plumes here yet; add one with `plumage spawn`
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
}
