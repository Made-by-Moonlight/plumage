use std::cell::RefCell;
use std::sync::Arc;

use dispatch2::DispatchQueue;
use objc2::MainThreadMarker;
use objc2_app_kit::{NSApplication, NSApplicationActivationPolicy};
use plumage_client_app::{Choice, Entry, Panel, full_reason};
use tokio::sync::mpsc::UnboundedSender;
use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder};

use crate::icon::Icons;

#[derive(Debug, thiserror::Error)]
pub enum BarError {
    #[error("the menu bar can only be used from the main thread")]
    NotTheMainThread,
    #[error("the icon could not be put in the menu bar")]
    Icon(#[source] tray_icon::Error),
    #[error("the icon could not be drawn")]
    Picture(#[source] tray_icon::BadIcon),
    #[error("the menu could not be built")]
    Menu(#[source] tray_icon::menu::Error),
}

struct Shown {
    icon: TrayIcon,
    items: Vec<Option<MenuItem>>,
    panel: Panel,
}

thread_local! {
    static SHOWN: RefCell<Option<Shown>> = const { RefCell::new(None) };
}

fn id_of(choice: Choice) -> String {
    let fixed = match choice {
        Choice::Pause => "pause",
        Choice::Resume => "resume",
        Choice::Open => "open",
        Choice::Quit => "quit",
        Choice::Leave => "leave",
        Choice::Retry => "retry",
        Choice::OpenQuestions => "open-questions",
        Choice::MorePulls => "more-pulls",
        Choice::OpenPull(place) => return format!("pull-{place}"),
        Choice::OpenQuestion(place) => return format!("question-{place}"),
    };
    fixed.to_owned()
}

fn choice_of(id: &str) -> Option<Choice> {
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
    if let Some(place) = id.strip_prefix("pull-")
        && let Ok(place) = place.parse()
    {
        return Some(Choice::OpenPull(place));
    }
    if let Some(place) = id.strip_prefix("question-")
        && let Ok(place) = place.parse()
    {
        return Some(Choice::OpenQuestion(place));
    }
    all.into_iter().find(|choice| id_of(*choice) == id)
}

fn label(words: &str) -> String {
    words.replace('&', "&&")
}

fn item(entry: &Entry) -> Option<MenuItem> {
    match entry {
        Entry::Line => None,
        Entry::Text(words) => Some(MenuItem::new(label(words), false, None)),
        Entry::Choice {
            choice,
            label: words,
            enabled,
        } => {
            let id = id_of(*choice);
            Some(MenuItem::with_id(id.as_str(), label(words), *enabled, None))
        }
    }
}

fn build(entries: &[Entry]) -> Result<(Menu, Vec<Option<MenuItem>>), BarError> {
    let menu = Menu::new();
    let items: Vec<Option<MenuItem>> = entries.iter().map(item).collect();
    for item in &items {
        let added = match item {
            Some(item) => menu.append(item),
            None => menu.append(&PredefinedMenuItem::separator()),
        };
        added.map_err(BarError::Menu)?;
    }
    Ok((menu, items))
}

fn picture(icons: &Icons, panel: &Panel) -> Result<Icon, BarError> {
    let drawn = icons.draw(panel.face());
    let (side, pixels) = drawn
        .into_iter()
        .max_by_key(|picture| picture.side)
        .map(|picture| (picture.side, picture.pixels.concat()))
        .unwrap_or_default();
    Icon::from_rgba(pixels, side, side).map_err(BarError::Picture)
}

fn count(panel: &Panel) -> Option<String> {
    panel.face().number()
}

fn has_the_same_shape(before: &[Entry], now: &[Entry]) -> bool {
    let shape = |entry: &Entry| match entry {
        Entry::Line => "line".to_owned(),
        Entry::Text(_) => "text".to_owned(),
        Entry::Choice { choice, .. } => id_of(*choice),
    };
    before.iter().map(shape).eq(now.iter().map(shape))
}

impl Shown {
    fn new(icons: &Icons, panel: Panel) -> Result<Self, BarError> {
        let (menu, items) = build(&panel.menu)?;
        let icon = TrayIconBuilder::new()
            .with_menu(Box::new(menu))
            .with_icon(picture(icons, &panel)?)
            .with_tooltip(&panel.headline)
            .build()
            .map_err(BarError::Icon)?;
        icon.set_title(count(&panel));
        Ok(Self { icon, items, panel })
    }

    fn update(&mut self, icons: &Icons, panel: Panel) -> Result<(), BarError> {
        if self.panel.face() != panel.face() {
            let picture = picture(icons, &panel)?;
            self.icon.set_icon(Some(picture)).map_err(BarError::Icon)?;
            self.icon.set_title(count(&panel));
        }
        self.icon
            .set_tooltip(Some(&panel.headline))
            .map_err(BarError::Icon)?;
        if has_the_same_shape(&self.panel.menu, &panel.menu) {
            for (item, entry) in self.items.iter().zip(&panel.menu) {
                rename(item.as_ref(), entry);
            }
        } else {
            let (menu, items) = build(&panel.menu)?;
            self.icon.set_menu(Some(Box::new(menu)));
            self.items = items;
        }
        self.panel = panel;
        Ok(())
    }
}

fn rename(item: Option<&MenuItem>, entry: &Entry) {
    let Some(item) = item else { return };
    match entry {
        Entry::Line => {}
        Entry::Text(words) => item.set_text(label(words)),
        Entry::Choice {
            label: words,
            enabled,
            ..
        } => {
            item.set_text(label(words));
            item.set_enabled(*enabled);
        }
    }
}

fn show_here(icons: &Icons, panel: Panel) -> Result<(), BarError> {
    SHOWN.with_borrow_mut(|shown| {
        if let Some(shown) = shown {
            return shown.update(icons, panel);
        }
        *shown = Some(Shown::new(icons, panel)?);
        eprintln!("plumage-tray: shown in the menu bar");
        Ok(())
    })
}

pub fn show(icons: &Icons, panel: Panel) {
    let icons = icons.clone();
    DispatchQueue::main().exec_async(move || {
        if let Err(error) = show_here(&icons, panel) {
            eprintln!("plumage-tray: {}", full_reason(&error));
        }
    });
}

pub fn run(choices: UnboundedSender<Choice>) -> Result<(), BarError> {
    let main = MainThreadMarker::new().ok_or(BarError::NotTheMainThread)?;
    MenuEvent::set_event_handler(Some(Arc::new(move |event: MenuEvent| {
        if let Some(choice) = choice_of(event.id().as_ref())
            && choices.send(choice).is_err()
        {
            eprintln!("plumage-tray: a click came too late");
        }
    })));
    let app = NSApplication::sharedApplication(main);
    app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
    app.run();
    eprintln!("plumage-tray: the application's event loop ended");
    Ok(())
}

#[cfg(test)]
mod tests {
    use plumage_client_app::{Choice, Entry};

    use super::{choice_of, has_the_same_shape, id_of};

    #[test]
    fn every_choice_is_found_by_its_id() {
        for choice in [
            Choice::Pause,
            Choice::Resume,
            Choice::Open,
            Choice::Quit,
            Choice::Leave,
            Choice::Retry,
            Choice::OpenQuestions,
            Choice::MorePulls,
            Choice::OpenPull(0),
            Choice::OpenPull(4),
            Choice::OpenQuestion(3),
        ] {
            assert_eq!(choice_of(&id_of(choice)), Some(choice));
        }
        assert_eq!(choice_of("other"), None);
    }

    #[test]
    fn an_open_menu_is_changed_in_place_if_it_keeps_its_shape() {
        let text = |words: &str| Entry::Text(words.to_owned());
        assert!(has_the_same_shape(&[text("a")], &[text("b")]));
        assert!(!has_the_same_shape(&[text("a")], &[Entry::Line]));
        assert!(!has_the_same_shape(&[text("a")], &[]));
    }
}
