use std::collections::HashSet;
use std::sync::atomic::{AtomicU32, Ordering};

use plumage_client_app::{Choice, Entry, Panel};
use tokio::sync::{mpsc, watch};
use zbus::object_server::SignalEmitter;
use zbus::{OwnedVariant, Structure, Variant, fdo, interface};

use super::Properties;

const ROOT: i32 = 0;
const FIRST_LINE: i32 = 100;
const PULLS: i32 = 1000;
const QUESTIONS: i32 = 2000;

type Layout = (i32, Properties, Vec<Variant<'static>>);
type Event = (i32, String, OwnedVariant, u32);

pub struct Menu {
    panels: watch::Receiver<Panel>,
    choices: mpsc::UnboundedSender<Choice>,
    revision: AtomicU32,
    version: u32,
    text_direction: &'static str,
    status: &'static str,
    icon_folders: Vec<String>,
}

fn id_of(choice: Choice) -> i32 {
    match choice {
        Choice::Pause => 1,
        Choice::Resume => 2,
        Choice::Open => 3,
        Choice::Quit => 4,
        Choice::Leave => 5,
        Choice::Retry => 6,
        Choice::OpenQuestions => 7,
        Choice::MorePulls => 8,
        Choice::OpenPull(place) => PULLS + i32::try_from(place).unwrap_or(0),
        Choice::OpenQuestion(place) => QUESTIONS + i32::try_from(place).unwrap_or(0),
    }
}

fn choice_of(id: i32) -> Option<Choice> {
    let all = [
        Choice::Pause,
        Choice::Resume,
        Choice::Open,
        Choice::Quit,
        Choice::Leave,
        Choice::Retry,
        Choice::OpenQuestions,
        Choice::MorePulls,
    ];
    let place = |first: i32| usize::try_from(id - first).unwrap_or_default();
    match id {
        PULLS..QUESTIONS => Some(Choice::OpenPull(place(PULLS))),
        QUESTIONS.. => Some(Choice::OpenQuestion(place(QUESTIONS))),
        _ => all.into_iter().find(|choice| id_of(*choice) == id),
    }
}

fn numbered(menu: &[Entry]) -> impl Iterator<Item = (i32, &Entry)> {
    (FIRST_LINE..).zip(menu).map(|(line, entry)| match entry {
        Entry::Choice { choice, .. } => (id_of(*choice), entry),
        Entry::Text(_) | Entry::Line => (line, entry),
    })
}

fn properties(entry: &Entry) -> Properties {
    let label = |words: &str| Variant::from(words.replace('_', "__"));
    match entry {
        Entry::Line => Properties::from([("type", Variant::from("separator"))]),
        Entry::Text(words) => {
            Properties::from([("label", label(words)), ("enabled", Variant::from(false))])
        }
        Entry::Choice {
            label: words,
            enabled,
            ..
        } => Properties::from([
            ("label", label(words)),
            ("enabled", Variant::from(*enabled)),
        ]),
    }
}

pub fn changed_in_place(before: &[Entry], now: &[Entry]) -> Option<Vec<(i32, Properties)>> {
    let is_line = |entry: &Entry| *entry == Entry::Line;
    let shape = |menu| numbered(menu).map(move |(id, entry)| (id, is_line(entry)));
    if !shape(before).eq(shape(now)) {
        return None;
    }
    let pairs = before.iter().zip(numbered(now));
    let changed = pairs.filter(|(before, (_, now))| before != now);
    Some(
        changed
            .map(|(_, (id, now))| (id, properties(now)))
            .collect(),
    )
}

impl Menu {
    pub fn new(panels: watch::Receiver<Panel>, choices: mpsc::UnboundedSender<Choice>) -> Self {
        Self {
            panels,
            choices,
            revision: AtomicU32::new(1),
            version: 3,
            text_direction: "ltr",
            status: "normal",
            icon_folders: Vec::new(),
        }
    }

    pub fn next_revision(&self) -> u32 {
        self.revision.fetch_add(1, Ordering::SeqCst) + 1
    }

    fn properties_of(&self, id: i32) -> Option<Properties> {
        if id == ROOT {
            let submenu = ("children-display", Variant::from("submenu"));
            return Some(Properties::from([submenu]));
        }
        let panel = self.panels.borrow();
        let mut entries = numbered(&panel.menu);
        entries
            .find(|(known, _)| *known == id)
            .map(|(_, entry)| properties(entry))
    }

    fn knows(&self, (id, event, _, _): &Event) -> bool {
        let is_shown = self.properties_of(*id).is_some();
        if is_shown
            && event == "clicked"
            && let Some(choice) = choice_of(*id)
            && self.choices.send(choice).is_err()
        {
            eprintln!("plumage-tray: a click came too late");
        }
        is_shown
    }
}

fn only(names: &HashSet<String>, mut properties: Properties) -> Properties {
    if !names.is_empty() {
        properties.retain(|name, _| names.contains(*name));
    }
    properties
}

fn unknown(id: i32) -> fdo::Error {
    fdo::Error::InvalidArgs(format!("there is no menu entry {id}"))
}

#[interface(name = "com.canonical.dbusmenu", spawn = false)]
impl Menu {
    fn get_layout(
        &self,
        parent_id: i32,
        recursion_depth: i32,
        property_names: Vec<String>,
    ) -> fdo::Result<(u32, Layout)> {
        let own = self
            .properties_of(parent_id)
            .ok_or_else(|| unknown(parent_id))?;
        let names = property_names.into_iter().collect();
        let mut children = Vec::new();
        if parent_id == ROOT && recursion_depth != 0 {
            let panel = self.panels.borrow();
            children.extend(numbered(&panel.menu).map(|(id, entry)| {
                let nothing_below = Vec::<Variant<'static>>::new();
                Variant::from(Structure::from((
                    id,
                    only(&names, properties(entry)),
                    nothing_below,
                )))
            }));
        }
        let revision = self.revision.load(Ordering::SeqCst);
        Ok((revision, (parent_id, own, children)))
    }

    fn get_group_properties(
        &self,
        ids: Vec<i32>,
        property_names: Vec<String>,
    ) -> Vec<(i32, Properties)> {
        let names = property_names.into_iter().collect();
        let ids = if ids.is_empty() {
            let panel = self.panels.borrow();
            numbered(&panel.menu).map(|(id, _)| id).collect()
        } else {
            ids
        };
        ids.into_iter()
            .filter_map(|id| Some((id, only(&names, self.properties_of(id)?))))
            .collect()
    }

    fn get_property(&self, id: i32, name: &str) -> fdo::Result<Variant<'static>> {
        let mut properties = self.properties_of(id).ok_or_else(|| unknown(id))?;
        properties
            .remove(name)
            .ok_or_else(|| fdo::Error::InvalidArgs(format!("entry {id} has no {name}")))
    }

    fn event(
        &self,
        id: i32,
        event_id: String,
        data: OwnedVariant,
        timestamp: u32,
    ) -> fdo::Result<()> {
        let event = (id, event_id, data, timestamp);
        self.knows(&event).then_some(()).ok_or_else(|| unknown(id))
    }

    fn event_group(&self, events: Vec<Event>) -> Vec<i32> {
        let unknown = events.into_iter().filter(|event| !self.knows(event));
        unknown.map(|(id, _, _, _)| id).collect()
    }

    fn about_to_show(&self, id: i32) -> fdo::Result<bool> {
        let is_outdated = false;
        self.properties_of(id)
            .map(|_| is_outdated)
            .ok_or_else(|| unknown(id))
    }

    fn about_to_show_group(&self, ids: Vec<i32>) -> (Vec<i32>, Vec<i32>) {
        let unknown = ids
            .into_iter()
            .filter(|id| self.properties_of(*id).is_none());
        (Vec::new(), unknown.collect())
    }

    #[zbus(property)]
    fn version(&self) -> u32 {
        self.version
    }

    #[zbus(property)]
    fn text_direction(&self) -> &'static str {
        self.text_direction
    }

    #[zbus(property)]
    fn status(&self) -> &'static str {
        self.status
    }

    #[zbus(property)]
    fn icon_theme_path(&self) -> Vec<String> {
        self.icon_folders.clone()
    }

    #[zbus(signal)]
    pub async fn items_properties_updated(
        emitter: &SignalEmitter<'_>,
        updated: Vec<(i32, Properties)>,
        removed: Vec<(i32, Vec<String>)>,
    ) -> zbus::Result<()>;

    #[zbus(signal)]
    pub async fn layout_updated(
        emitter: &SignalEmitter<'_>,
        revision: u32,
        parent: i32,
    ) -> zbus::Result<()>;
}
