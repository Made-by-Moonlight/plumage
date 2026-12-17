use std::collections::HashMap;
use std::os::unix::net::UnixStream;

use plumage_client_app::{Choice, Entry, Look, Panel};

use tokio::sync::{mpsc, watch};
use zbus::connection::Builder;
use zbus::fdo::PropertiesProxy;
use zbus::{Connection, Guid, OwnedVariant, proxy};

use super::item::status;
use super::menu::changed_in_place;
use super::{MENU_PATH, Shown, serve};
use crate::icon::Icons;

type Layout = (i32, HashMap<String, OwnedVariant>, Vec<OwnedVariant>);

#[proxy(
    interface = "com.canonical.dbusmenu",
    default_service = "org.example.Unused",
    default_path = "/MenuBar"
)]
trait DbusMenu {
    fn get_layout(&self, parent: i32, depth: i32, names: &[&str]) -> zbus::Result<(u32, Layout)>;
    fn get_property(&self, id: i32, name: &str) -> zbus::Result<OwnedVariant>;
    fn event(&self, id: i32, event: &str, data: OwnedVariant, time: u32) -> zbus::Result<()>;
}

fn panel(headline: &str, can_pause: bool) -> Panel {
    Panel {
        look: Look::Problem,
        at_work: 1,
        questions: 0,
        headline: headline.to_owned(),
        menu: vec![
            Entry::Text(headline.to_owned()),
            Entry::Line,
            Entry::Choice {
                choice: Choice::Pause,
                label: "Pause all_plumes".to_owned(),
                enabled: can_pause,
            },
        ],
    }
}

struct Desktop {
    connection: Connection,
    shown: Shown,
    panels: watch::Sender<Panel>,
    choices: mpsc::UnboundedReceiver<Choice>,
}

async fn desktop(first: Panel) -> Desktop {
    let (ours, theirs) = UnixStream::pair().unwrap();
    let (panels, seen) = watch::channel(first);
    let (choose, choices) = mpsc::unbounded_channel();
    let icons = Icons::load().unwrap();
    let served = Builder::unix_stream(ours).server(Guid::generate()).p2p();
    let (shown, connection) = tokio::join!(
        serve(served, &icons, &seen, &choose),
        Builder::unix_stream(theirs).p2p().build()
    );
    Desktop {
        connection: connection.unwrap(),
        shown: shown.unwrap(),
        panels,
        choices,
    }
}

#[tokio::test]
async fn the_desktop_reads_the_menu_and_clicks_in_it() {
    let mut desktop = desktop(panel("1 of 2 plumes at work", true)).await;
    let menu = DbusMenuProxy::new(&desktop.connection).await.unwrap();
    let (revision, (root, _, children)) = menu.get_layout(0, -1, &[]).await.unwrap();
    assert_eq!((revision, root, children.len()), (1, 0, 3));
    let label = menu.get_property(1, "label").await.unwrap();
    assert_eq!(String::try_from(label).unwrap(), "Pause all__plumes");

    let click = |id| menu.event(id, "clicked", OwnedVariant::from(0), 0);
    click(1).await.unwrap();
    assert_eq!(desktop.choices.recv().await, Some(Choice::Pause));
    click(100).await.unwrap();
    assert!(click(7).await.is_err());
    assert!(desktop.choices.try_recv().is_err());

    let next = Panel {
        menu: vec![Entry::Line],
        ..panel("No plumes on this machine", true)
    };
    desktop.panels.send(next.clone()).unwrap();
    desktop.shown.update(next).await.unwrap();
    let (revision, (_, _, children)) = menu.get_layout(0, -1, &[]).await.unwrap();
    assert_eq!((revision, children.len()), (2, 1));
}

#[tokio::test]
async fn the_desktop_reads_the_icon_and_finds_the_menu() {
    let desktop = desktop(panel("1 of 2 plumes at work", true)).await;
    let item = PropertiesProxy::builder(&desktop.connection)
        .destination("org.example.Unused")
        .path("/StatusNotifierItem")
        .build()
        .await
        .unwrap();
    let interface = "org.kde.StatusNotifierItem".try_into().unwrap();
    let all = item.get_all(interface).await.unwrap();
    let words = |name: &str| String::try_from(all[name].clone()).unwrap();
    assert_eq!(words("Status"), "NeedsAttention");
    assert_eq!(words("Title"), "Plumage");
    let path = zbus::OwnedObjectPath::try_from(all["Menu"].clone()).unwrap();
    assert_eq!(path.as_str(), MENU_PATH);
    let pixmaps = Vec::<(i32, i32, Vec<u8>)>::try_from(all["IconPixmap"].clone()).unwrap();
    let sizes: Vec<_> = pixmaps
        .iter()
        .map(|(w, h, bytes)| (*w, *h, bytes.len()))
        .collect();
    assert_eq!(sizes, [(24, 24, 24 * 24 * 4), (48, 48, 48 * 48 * 4)]);
}

#[test]
fn a_waiting_question_needs_attention_whatever_the_plumes_do() {
    let face = |questions| {
        let panel = Panel {
            look: Look::Fine,
            questions,
            ..panel("1 of 2 plumes at work", true)
        };
        panel.face()
    };
    assert_eq!(status(face(0)), "Active");
    assert_eq!(status(face(2)), "NeedsAttention");
}

#[test]
fn an_open_menu_is_changed_in_place_if_it_keeps_its_shape() {
    let before = panel("1 of 2 plumes at work", true).menu;
    let now = panel("2 of 2 plumes at work", true).menu;
    let changed = changed_in_place(&before, &now).unwrap();
    assert_eq!(changed.len(), 1);
    assert_eq!(changed[0].0, 100);
    assert_eq!(changed_in_place(&before, &before), Some(Vec::new()));
    assert_eq!(changed_in_place(&before, &now[..2]), None);
}
