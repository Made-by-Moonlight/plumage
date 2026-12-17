mod item;
mod menu;

use std::collections::HashMap;
use std::time::Duration;

use futures_util::StreamExt;
use plumage_client_app::{Choice, Panel};
use tokio::sync::{mpsc, watch};
use tokio::time::sleep;
use zbus::connection::{Builder, Connection};
use zbus::fdo::DBusProxy;
use zbus::object_server::InterfaceRef;
use zbus::proxy;

use crate::icon::Icons;
use item::StatusNotifierItem;
use menu::Menu;

const WATCHER: &str = "org.kde.StatusNotifierWatcher";
const ITEM_PATH: &str = "/StatusNotifierItem";
const MENU_PATH: &str = "/MenuBar";
const NOTIFICATIONS: &str = "org.freedesktop.Notifications";
const NOTIFICATIONS_PATH: &str = "/org/freedesktop/Notifications";
const BEFORE_CONNECTING_AGAIN: Duration = Duration::from_secs(5);

#[proxy(
    interface = "org.kde.StatusNotifierWatcher",
    default_service = "org.kde.StatusNotifierWatcher",
    default_path = "/StatusNotifierWatcher"
)]
trait StatusNotifierWatcher {
    fn register_status_notifier_item(&self, service: &str) -> zbus::Result<()>;
}

#[derive(Debug, thiserror::Error)]
enum BusError {
    #[error("there is no session bus to reach the desktop's bar with: {0}")]
    NotConnected(zbus::Error),
    #[error("the session bus did not answer as it should: {0}")]
    Broken(zbus::Error),
    #[error("the session bus is gone")]
    Gone,
}

pub async fn show_in_the_bar(
    icons: Icons,
    mut panels: watch::Receiver<Panel>,
    choices: mpsc::UnboundedSender<Choice>,
) {
    let mut last = String::new();
    loop {
        let builder = Builder::session();
        let error = match serve(builder, &icons, &panels, &choices).await {
            Ok(shown) => {
                last.clear();
                shown.follow(&mut panels).await
            }
            Err(error) => BusError::NotConnected(error),
        };
        let words = error.to_string();
        if words != last {
            eprintln!("plumage-tray: {words}; trying again until it works");
            last = words;
        }
        sleep(BEFORE_CONNECTING_AGAIN).await;
    }
}

pub async fn tell(title: &str, words: &str) {
    let told = async {
        let (new, no_icon, shown_as_long_as_usual) = (0_u32, "", -1_i32);
        let no_buttons: [&str; 0] = [];
        let hints = Properties::new();
        let notice = (
            "Plumage",
            new,
            no_icon,
            title,
            words,
            no_buttons.as_slice(),
            hints,
            shown_as_long_as_usual,
        );
        let connection = Connection::session().await?;
        connection
            .call_method(
                Some(NOTIFICATIONS),
                NOTIFICATIONS_PATH,
                Some(NOTIFICATIONS),
                "Notify",
                &notice,
            )
            .await
    };
    if let Err(error) = told.await {
        eprintln!("plumage-tray: the desktop could not be told either: {error}");
    }
}

struct Shown {
    connection: Connection,
    item: InterfaceRef<StatusNotifierItem>,
    menu: InterfaceRef<Menu>,
    current: Panel,
}

async fn serve(
    builder: Builder<'_>,
    icons: &Icons,
    panels: &watch::Receiver<Panel>,
    choices: &mpsc::UnboundedSender<Choice>,
) -> zbus::Result<Shown> {
    let current = panels.borrow().clone();
    let item = StatusNotifierItem::new(icons.clone(), panels.clone());
    let connection = builder
        .serve_at(ITEM_PATH, item)
        .serve_at(MENU_PATH, Menu::new(panels.clone(), choices.clone()))
        .build()
        .await?;
    let objects = connection.object_server();
    Ok(Shown {
        item: objects.interface(ITEM_PATH).await?,
        menu: objects.interface(MENU_PATH).await?,
        connection,
        current,
    })
}

impl Shown {
    async fn follow(mut self, panels: &mut watch::Receiver<Panel>) -> BusError {
        let gone = async {
            let dbus = DBusProxy::new(&self.connection).await?;
            let only = [(0, WATCHER)];
            dbus.receive_name_owner_changed_with_args(&only).await
        };
        let mut owners = match gone.await {
            Ok(owners) => owners,
            Err(error) => return BusError::Broken(error),
        };
        self.register().await;
        loop {
            let done = tokio::select! {
                change = owners.next() => {
                    let Some(change) = change else { return BusError::Gone };
                    match change.args() {
                        Ok(args) if args.new_owner().is_some() => self.register().await,
                        Ok(_) => eprintln!("plumage-tray: the desktop's bar is gone; waiting for it"),
                        Err(error) => return BusError::Broken(error),
                    }
                    Ok(())
                }
                changed = panels.changed() => {
                    if changed.is_err() {
                        return BusError::Gone;
                    }
                    let panel = panels.borrow_and_update().clone();
                    self.update(panel).await
                }
            };
            if let Err(error) = done {
                return BusError::Broken(error);
            }
        }
    }

    async fn register(&self) {
        let Some(name) = self.connection.unique_name() else {
            return;
        };
        let registered = async {
            let watcher = StatusNotifierWatcherProxy::new(&self.connection).await?;
            watcher.register_status_notifier_item(name.as_str()).await
        };
        match registered.await {
            Ok(()) => eprintln!("plumage-tray: shown in the desktop's bar"),
            Err(error) => eprintln!(
                "plumage-tray: no desktop bar takes icons yet, so it waits for one: {error}"
            ),
        }
    }

    async fn update(&mut self, panel: Panel) -> zbus::Result<()> {
        let before = std::mem::replace(&mut self.current, panel);
        let now = &self.current;
        let item = self.item.signal_emitter();
        if before.face() != now.face() {
            StatusNotifierItem::new_icon(item).await?;
            let status = item::status(now.face());
            if item::status(before.face()) != status {
                StatusNotifierItem::new_status(item, status).await?;
            }
        }
        if before.headline != now.headline {
            StatusNotifierItem::new_tool_tip(item).await?;
        }
        if before.menu == now.menu {
            return Ok(());
        }
        let menu = self.menu.signal_emitter();
        if let Some(changed) = menu::changed_in_place(&before.menu, &now.menu) {
            return Menu::items_properties_updated(menu, changed, Vec::new()).await;
        }
        let revision = self.menu.get().await.next_revision();
        Menu::layout_updated(menu, revision, 0).await
    }
}

type Properties = HashMap<&'static str, zbus::Variant<'static>>;

#[cfg(test)]
mod tests;
