use plumage_client_app::{Face, Look, Panel};
use tokio::sync::watch;
use zbus::object_server::SignalEmitter;
use zbus::{ObjectPath, interface};

use super::MENU_PATH;
use crate::icon::{Counting, Icons, Picture};

type Pixmap = (i32, i32, Vec<u8>);

pub struct StatusNotifierItem {
    icons: Icons,
    panels: watch::Receiver<Panel>,
    category: &'static str,
    id: &'static str,
    title: &'static str,
    no_name: &'static str,
    no_window: i32,
    opens_a_menu: bool,
    menu: ObjectPath<'static>,
}

pub fn status(face: Face) -> &'static str {
    if face.is_asking {
        return "NeedsAttention";
    }
    match face.look {
        Look::Fine | Look::Paused | Look::NoRoost => "Active",
        Look::Problem => "NeedsAttention",
    }
}

fn pixmap(picture: &Picture) -> Pixmap {
    let side = i32::try_from(picture.side).unwrap_or_default();
    let in_network_order = picture
        .pixels
        .iter()
        .flat_map(|[red, green, blue, alpha]| [*alpha, *red, *green, *blue]);
    (side, side, in_network_order.collect())
}

impl StatusNotifierItem {
    pub fn new(icons: Icons, panels: watch::Receiver<Panel>) -> Self {
        Self {
            icons,
            panels,
            category: "ApplicationStatus",
            id: "plumage",
            title: "Plumage",
            no_name: "",
            no_window: 0,
            opens_a_menu: true,
            menu: ObjectPath::from_static_str_unchecked(MENU_PATH),
        }
    }

    fn pixmaps(&self) -> Vec<Pixmap> {
        let panel = self.panels.borrow();
        let drawn = self.icons.draw(panel.face(), Counting::ON_THIS_SYSTEM);
        drawn.iter().map(pixmap).collect()
    }
}

#[interface(name = "org.kde.StatusNotifierItem")]
impl StatusNotifierItem {
    #[zbus(property)]
    fn category(&self) -> &'static str {
        self.category
    }

    #[zbus(property)]
    fn id(&self) -> &'static str {
        self.id
    }

    #[zbus(property)]
    fn title(&self) -> &'static str {
        self.title
    }

    #[zbus(property)]
    fn status(&self) -> &'static str {
        status(self.panels.borrow().face())
    }

    #[zbus(property)]
    fn window_id(&self) -> i32 {
        self.no_window
    }

    #[zbus(property)]
    fn icon_name(&self) -> &'static str {
        self.no_name
    }

    #[zbus(property)]
    fn icon_pixmap(&self) -> Vec<Pixmap> {
        self.pixmaps()
    }

    #[zbus(property)]
    fn overlay_icon_name(&self) -> &'static str {
        self.no_name
    }

    #[zbus(property)]
    fn attention_icon_name(&self) -> &'static str {
        self.no_name
    }

    #[zbus(property)]
    fn attention_icon_pixmap(&self) -> Vec<Pixmap> {
        self.pixmaps()
    }

    #[zbus(property)]
    fn attention_movie_name(&self) -> &'static str {
        self.no_name
    }

    #[zbus(property)]
    fn tool_tip(&self) -> (&'static str, Vec<Pixmap>, &'static str, String) {
        let headline = self.panels.borrow().headline.clone();
        (self.no_name, Vec::new(), self.title, headline)
    }

    #[zbus(property)]
    fn item_is_menu(&self) -> bool {
        self.opens_a_menu
    }

    #[zbus(property)]
    fn menu(&self) -> ObjectPath<'static> {
        self.menu.clone()
    }

    #[zbus(signal)]
    pub async fn new_icon(emitter: &SignalEmitter<'_>) -> zbus::Result<()>;

    #[zbus(signal)]
    pub async fn new_tool_tip(emitter: &SignalEmitter<'_>) -> zbus::Result<()>;

    #[zbus(signal)]
    pub async fn new_status(emitter: &SignalEmitter<'_>, status: &str) -> zbus::Result<()>;
}
