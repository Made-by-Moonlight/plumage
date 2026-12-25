#[cfg(test)]
mod updates {
    use std::fs::{self, Permissions};
    use std::os::unix::fs::{PermissionsExt, symlink};
    use std::path::{Path, PathBuf};
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    use plumage_client_app::{
        BoardBackup, Clock, InstallUpdateError, LocalServices, Machine, Packages, Program, Release,
        UpdateOutcome, Updater,
    };
    use plumage_client_homebrew::{BoardFolder, Homebrew};
    use plumage_client_testing::{FakeBoardApi, FakeRoostControl, FakeServices, FakeUpdateNotes};
    use plumage_kernel::UnixMillis;
    use tempfile::TempDir;

    struct Wall;

    impl Clock for Wall {
        fn now(&self) -> UnixMillis {
            let since = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
            UnixMillis::new(i64::try_from(since.as_millis()).unwrap())
        }

        async fn sleep(&self, duration: Duration) {
            tokio::time::sleep(duration).await;
        }
    }

    const BREW: &str = r#"#!/bin/sh
here=$(cd "$(dirname "$0")/.." && pwd)
echo "$*" >> "$here/asked"
echo "$1 ${XDG_CONFIG_HOME-unset}" >> "$here/config"
case $1 in
  update) exit 0 ;;
  outdated)
    echo '{"formulae":[{"name":"plumage","installed_versions":["0.8.2"],"current_version":"0.9.0","pinned":false}],"casks":[]}'
    exit 1 ;;
  upgrade)
    for package in plumage plumage-server; do
      mkdir -p "$here/Cellar/$package/0.9.0/bin"
      for program in $(ls "$here/Cellar/$package/0.8.2/bin"); do
        if [ -e "$here/breaks-$program" ]; then
          printf '#!/bin/sh\necho "%s: error while loading shared libraries" >&2\nexit 127\n' "$program" > "$here/Cellar/$package/0.9.0/bin/$program"
        else
          printf '#!/bin/sh\necho "%s 0.9.0"\n' "$program" > "$here/Cellar/$package/0.9.0/bin/$program"
        fi
        chmod +x "$here/Cellar/$package/0.9.0/bin/$program"
      done
      ln -sfn "../Cellar/$package/0.9.0" "$here/opt/$package"
    done
    echo "changed by 0.9.0" >> "$here/var/plumage-server/plumage.db" ;;
  unlink) exit 0 ;;
  link)
    only=$(ls "$here/Cellar/$3")
    ln -sfn "../Cellar/$3/$only" "$here/opt/$3" ;;
  *) echo "Error: Unknown command: $1" >&2; exit 1 ;;
esac
"#;

    struct Prefix {
        folder: TempDir,
        homebrew: Homebrew,
    }

    fn script(path: &Path, text: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
        fs::set_permissions(path, Permissions::from_mode(0o755)).unwrap();
    }

    fn prefix() -> Prefix {
        let folder = tempfile::tempdir().unwrap();
        let at = |path: &str| folder.path().join(path);
        script(&at("bin/brew"), BREW);
        fs::create_dir_all(at("opt")).unwrap();
        for (package, programs) in [
            (
                "plumage",
                ["plumage", "plumage-roost", "plumage-relay"].as_slice(),
            ),
            ("plumage-server", ["plumage-server"].as_slice()),
        ] {
            for program in programs {
                let file = at(&format!("Cellar/{package}/0.8.2/bin/{program}"));
                script(&file, &format!("#!/bin/sh\necho \"{program} 0.8.2\"\n"));
            }
            let opt = at(&format!("opt/{package}"));
            symlink(format!("../Cellar/{package}/0.8.2"), opt).unwrap();
        }
        fs::create_dir_all(at("var/plumage-server")).unwrap();
        fs::write(
            at("var/plumage-server/plumage.db"),
            "fix-login\nadd-search\n",
        )
        .unwrap();
        let program = at("Cellar/plumage/0.8.2/bin/plumage-roost");
        let homebrew = Homebrew::of_program(&program).unwrap();
        Prefix { folder, homebrew }
    }

    impl Prefix {
        fn at(&self, path: &str) -> PathBuf {
            self.folder.path().join(path)
        }

        fn board(&self) -> String {
            fs::read_to_string(self.at("var/plumage-server/plumage.db")).unwrap()
        }

        fn uses(&self, package: &str) -> PathBuf {
            fs::read_link(self.at(&format!("opt/{package}"))).unwrap()
        }

        async fn update(&self) -> (Result<(), InstallUpdateError>, FakeUpdateNotes) {
            let (roost, board) = (FakeRoostControl::default(), FakeBoardApi::default());
            let services = LocalServices {
                manager: FakeServices::running(&roost, &board),
                server_is_here: true,
            };
            let notes = FakeUpdateNotes::default();
            let backup = BoardFolder::of(&self.homebrew);
            let updater = Updater {
                machine: Machine {
                    roost: &roost,
                    board: &board,
                    services: &services,
                },
                packages: &self.homebrew,
                backup: &backup,
                notes: &notes,
                clock: &Wall,
                running: "0.8.2",
            };
            let release = updater.look().await.unwrap().unwrap();
            assert_eq!(release.version, "0.9.0");
            let installed = updater.install(&release).await;
            let orders = services.manager.orders();
            assert_eq!(
                orders[..2],
                [("stop", Program::Roost), ("stop", Program::Server)]
            );
            (installed, notes)
        }
    }

    #[tokio::test]
    async fn a_new_server_that_does_not_run_leaves_the_old_version_and_its_board() {
        let prefix = prefix();
        fs::write(prefix.at("breaks-plumage-server"), "").unwrap();
        let (installed, notes) = prefix.update().await;
        let error = installed.unwrap_err();
        assert_eq!(
            error.to_string(),
            "Plumage 0.9.0 did not come up, so 0.8.2 is back with the board as it was: \
             plumage-server does not run: plumage-server: error while loading shared libraries"
        );
        assert!(matches!(error, InstallUpdateError::RolledBack { .. }));
        for package in ["plumage", "plumage-server"] {
            assert_eq!(
                prefix.uses(package),
                PathBuf::from(format!("../Cellar/{package}/0.8.2"))
            );
            assert!(!prefix.at(&format!("Cellar/{package}/0.9.0")).exists());
        }
        let old = std::process::Command::new(prefix.at("opt/plumage-server/bin/plumage-server"))
            .arg("--version")
            .output()
            .unwrap();
        assert_eq!(
            String::from_utf8_lossy(&old.stdout),
            "plumage-server 0.8.2\n"
        );
        assert_eq!(prefix.board(), "fix-login\nadd-search\n");
        let aside = fs::read_to_string(prefix.at("var/plumage-server.failed/plumage.db"));
        assert_eq!(aside.unwrap(), "fix-login\nadd-search\nchanged by 0.9.0\n");
        assert!(matches!(
            notes.last_outcome(),
            Some(UpdateOutcome::RolledBack { kept, .. }) if kept == "0.8.2"
        ));
    }

    #[tokio::test]
    async fn installs_a_release_that_runs_and_keeps_the_board_s_backup() {
        let prefix = prefix();
        let (installed, _) = prefix.update().await;
        installed.unwrap();
        assert_eq!(
            prefix.uses("plumage"),
            PathBuf::from("../Cellar/plumage/0.9.0")
        );
        assert_eq!(prefix.board(), "fix-login\nadd-search\nchanged by 0.9.0\n");
        let backup = fs::read_to_string(prefix.at("var/plumage-server.backup/plumage.db"));
        assert_eq!(backup.unwrap(), "fix-login\nadd-search\n");
        let from = fs::read_to_string(prefix.at("var/plumage-server.backup/BACKED-UP-FROM"));
        assert_eq!(from.unwrap(), "0.8.2\n");
        let asked = fs::read_to_string(prefix.at("asked")).unwrap();
        let upgrade = "upgrade --formula plumage-server plumage";
        assert_eq!(
            asked.lines().collect::<Vec<_>>(),
            [
                "update --quiet",
                "outdated --formula --json=v2 plumage-server plumage",
                upgrade
            ]
        );
        assert_eq!(
            prefix
                .homebrew
                .command("plumage-desktop", "plumage-desktop"),
            prefix.at("opt/plumage-desktop/bin/plumage-desktop")
        );
    }

    #[tokio::test]
    async fn says_what_homebrew_refused() {
        let prefix = prefix();
        let release = Release {
            version: "0.9.0".to_owned(),
        };
        fs::remove_file(prefix.at("bin/brew")).unwrap();
        script(
            &prefix.at("bin/brew"),
            "#!/bin/sh\necho 'Warning: x' >&2\necho 'Error: plumage: no bottle' >&2\nexit 1\n",
        );
        let refused = prefix.homebrew.install(&release).await.unwrap_err();
        assert_eq!(refused.to_string(), "Error: plumage: no bottle");
        assert!(Homebrew::of_program(&prefix.at("bin/brew")).is_none());
        let elsewhere = tempfile::tempdir().unwrap();
        let nowhere = BoardFolder::new(elsewhere.path().join("none"));
        assert_eq!(nowhere.back_up("0.8.2").await.unwrap(), None);
    }

    async fn config_seen(
        trust_in: &[&str],
        set_to: Option<&str>,
    ) -> (Vec<String>, PathBuf, Prefix) {
        let mut prefix = prefix();
        let home = tempfile::tempdir().unwrap().keep();
        for folder in trust_in {
            fs::create_dir_all(home.join(folder)).unwrap();
            fs::write(home.join(folder).join("trust.json"), "{}").unwrap();
        }
        fs::write(prefix.at("breaks-plumage-server"), "").unwrap();
        prefix.homebrew = prefix
            .homebrew
            .clone()
            .in_environment(Some(home.clone()), set_to.map(Into::into));
        let (installed, _) = prefix.update().await;
        assert!(installed.is_err());
        let seen = fs::read_to_string(prefix.at("config")).unwrap();
        (seen.lines().map(ToOwned::to_owned).collect(), home, prefix)
    }

    #[tokio::test]
    async fn brew_reads_the_config_folder_where_the_person_trusted_the_tap() {
        let (seen, home, _prefix) = config_seen(&[".config/homebrew"], None).await;
        let config = format!("{}", home.join(".config").display());
        let commands: Vec<_> = seen
            .iter()
            .map(|line| line.split_once(' ').unwrap())
            .collect();
        for command in ["update", "outdated", "upgrade", "unlink", "link"] {
            assert!(commands.contains(&(command, config.as_str())), "{command}");
        }
        assert!(commands.iter().all(|(_, folder)| *folder == config));
    }

    #[tokio::test]
    async fn brew_is_left_alone_when_the_config_folder_is_already_known() {
        let cases = [
            (vec![".config/homebrew", ".homebrew"], None),
            (vec![], None),
            (vec![".homebrew"], None),
            (vec![".config/homebrew"], Some("/elsewhere")),
        ];
        for (trust_in, set_to) in cases {
            let (seen, _home, prefix) = config_seen(&trust_in, set_to).await;
            let expected = set_to.unwrap_or("unset");
            assert!(
                seen.iter()
                    .all(|line| line.ends_with(&format!(" {expected}"))),
                "{trust_in:?} {set_to:?} {seen:?}"
            );
            let asked = fs::read_to_string(prefix.at("asked")).unwrap();
            assert!(!asked.contains("trust"));
        }
    }
}
