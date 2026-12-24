use std::time::Duration;

use plumage_client_api::GrpcBoardApi;
use plumage_client_app::{Clock, LocalServices, Machine, UpdateNotes, Updater, full_reason};
use plumage_client_control::RoostSocket;
use plumage_client_homebrew::{BoardFolder, Homebrew};
use plumage_client_records::UpdateFile;
use plumage_client_systemd::SystemdUnits;

use crate::clock::SystemClock;

const FIRST_LOOK: Duration = Duration::from_mins(2);
const BETWEEN_LOOKS: Duration = Duration::from_hours(1);
const BETWEEN_WAITS: Duration = Duration::from_secs(30);

pub struct Updates {
    pub roost: RoostSocket,
    pub board: GrpcBoardApi,
    pub services: LocalServices<SystemdUnits>,
    pub homebrew: Homebrew,
    pub notes: UpdateFile,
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
        clock.sleep(FIRST_LOOK).await;
        loop {
            match updater.look().await {
                Ok(Some(release)) => {
                    eprintln!(
                        "plumage-tray: Plumage {} is out; it is installed once no session or check runs",
                        release.version
                    );
                    while !updater.is_quiet().await {
                        clock.sleep(BETWEEN_WAITS).await;
                    }
                    if self.notes.is_on().await.unwrap_or(false) {
                        self.install(&updater, &release).await;
                    }
                }
                Ok(None) => {}
                Err(error) => eprintln!("plumage-tray: {}", full_reason(&error)),
            }
            clock.sleep(BETWEEN_LOOKS).await;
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
        eprintln!("plumage-tray: installing Plumage {}", release.version);
        match updater.install(release).await {
            Ok(()) => {
                let words = format!(
                    "Plumage {} is installed and running. Its board was backed up first.",
                    release.version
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
