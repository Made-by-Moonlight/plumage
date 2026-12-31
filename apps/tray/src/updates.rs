use std::time::Duration;

use plumage_client_api::GrpcBoardApi;
use plumage_client_app::{
    Clock, LocalServices, Machine, REACH_LOOK, RoostControl, UpdateWatch, Updater, full_reason,
    look_for_missed,
};
use plumage_client_control::RoostSocket;
use plumage_client_github::GithubReleases;
use plumage_client_homebrew::{BoardFolder, Homebrew};
use plumage_client_records::UpdateFile;
use plumage_client_systemd::SystemdUnits;

use crate::clock::SystemClock;

const FIRST_LOOK: Duration = Duration::from_mins(2);
const BETWEEN_LOOKS: Duration = Duration::from_hours(1);

type UpdaterOf<'a> = Updater<
    'a,
    RoostSocket,
    GrpcBoardApi,
    SystemdUnits,
    Homebrew,
    BoardFolder,
    UpdateFile,
    SystemClock,
>;

pub struct Updates {
    pub roost: RoostSocket,
    pub board: GrpcBoardApi,
    pub services: LocalServices<SystemdUnits>,
    pub homebrew: Homebrew,
    pub releases: GithubReleases,
    pub notes: UpdateFile,
    pub watch: UpdateWatch,
}

async fn tell(title: &str, words: &str) {
    eprintln!("plumage-tray: {title}: {words}");
    #[cfg(target_os = "linux")]
    crate::linux::tell(title, words).await;
}

impl Updates {
    pub async fn keep_up(self) {
        let clock = SystemClock;
        let backup = BoardFolder::of(&self.homebrew);
        let updater = Updater {
            machine: Machine {
                roost: &self.roost,
                board: &self.board,
                services: &self.services,
            },
            packages: &self.homebrew,
            backup: &backup,
            notes: &self.notes,
            clock: &clock,
            running: env!("CARGO_PKG_VERSION"),
        };
        drop(updater.machine.roost.set_intake_closed(false).await);
        drop(updater.machine.roost.set_design_closed(false).await);
        clock.sleep(FIRST_LOOK).await;
        let mut until_look = Duration::ZERO;
        loop {
            if until_look.is_zero() {
                self.look(&updater).await;
                until_look = BETWEEN_LOOKS;
            }
            self.check_reach(&clock).await;
            clock.sleep(REACH_LOOK).await;
            until_look = until_look.saturating_sub(REACH_LOOK);
        }
    }

    async fn look(&self, updater: &UpdaterOf<'_>) {
        match updater.look().await {
            Ok(Some(release)) => {
                self.watch.looked(true);
                eprintln!(
                    "plumage-tray: Plumage {} is out; it is installed once no session or check runs",
                    release.version
                );
                self.install(updater, &release).await;
            }
            Ok(None) => self.watch.looked(true),
            Err(error) => {
                self.watch.looked(false);
                eprintln!("plumage-tray: {}", full_reason(&error));
            }
        }
    }

    async fn check_reach(&self, clock: &SystemClock) {
        match look_for_missed(&self.homebrew, &self.releases, clock).await {
            Ok(missed) => {
                let said = self.watch.reached(missed.clone());
                if said && let Some(missed) = missed {
                    eprintln!("plumage-tray: {}", missed.words());
                }
            }
            Err(error) => {
                self.watch.unknown();
                eprintln!("plumage-tray: {}", full_reason(&error));
            }
        }
    }

    async fn install(
        &self,
        updater: &Updater<
            '_,
            RoostSocket,
            GrpcBoardApi,
            SystemdUnits,
            Homebrew,
            BoardFolder,
            UpdateFile,
            SystemClock,
        >,
        release: &plumage_client_app::Release,
    ) {
        let Some(installed) = updater.install_in_turn(release).await else {
            return;
        };
        match installed {
            Ok(installed) => {
                if let Some(error) = &installed.clean_up {
                    eprintln!(
                        "plumage-tray: older versions were not removed: {}",
                        full_reason(error)
                    );
                }
                let words = format!(
                    "Plumage {} is installed and running. Its board was backed up first.",
                    installed.release.version
                );
                tell("Plumage was updated", &words).await;
                if !updater.restart_icon().await {
                    eprintln!("plumage-tray: the icon shows its new version once it starts again");
                }
            }
            Err(error) => tell("Plumage was not updated", &full_reason(&error)).await,
        }
    }
}
