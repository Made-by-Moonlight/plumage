use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use plumage_kernel::UnixMillis;

use crate::{
    BoardActions, BoardApi, Clock, Doing, LoadBoardError, LocalServices, Machine, PlumeStatus,
    QuitPlumageError, RoostControl, RoostControlError, RoostStatus, ServiceManager, age_label,
    full_reason,
};

const LONGEST_LINE: usize = 72;
const TROUBLE_IS_SHOWN_FOR: Duration = Duration::from_mins(1);
const NOT_QUITTING_IS_SHOWN_FOR: Duration = Duration::from_mins(10);

/// What the icon has to tell apart at a glance.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Look {
    Fine,
    /// Something is in a plume's way.
    Problem,
    Paused,
    /// There is no roost to ask, or it has not answered.
    NoRoost,
}

/// What a person can pick from the menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    Pause,
    Resume,
    Open,
    /// Stops all of Plumage on this machine. Plumes are paused or running as a person last left
    /// them, also after the next login, so quitting must not pause them.
    Quit,
    /// Takes the icon away and changes nothing else. Offered only where quitting is not possible.
    Leave,
}

/// The program that shows the whole board on this machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Window {
    App,
    Terminal,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Entry {
    Text(String),
    Choice {
        choice: Choice,
        label: String,
        enabled: bool,
    },
    Line,
}

/// What the icon is drawn from. It has to be drawn again when this changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Face {
    pub look: Look,
    pub at_work: usize,
    /// A person has a question to answer.
    pub is_asking: bool,
}

/// Everything the top bar shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Panel {
    pub look: Look,
    /// How many plumes have an item in hand right now.
    pub at_work: usize,
    /// How many questions wait for a person, as far as the server last said.
    pub questions: usize,
    pub headline: String,
    pub menu: Vec<Entry>,
}

impl Panel {
    pub fn face(&self) -> Face {
        Face {
            look: self.look,
            at_work: self.at_work,
            is_asking: self.questions > 0,
        }
    }
}

/// What is left to do for the program that draws the bar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Next {
    Stay,
    /// Stay, and write this in the log, because the menu shortens it.
    Report(String),
    Open,
    Leave,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Absent {
    NotRunning,
    Silent,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ServerTrouble {
    Unreachable,
    NoBoard,
    OtherVersion,
}

impl ServerTrouble {
    fn words(self) -> &'static str {
        match self {
            Self::Unreachable => "cannot be reached",
            Self::NoBoard => "cannot read its board",
            Self::OtherVersion => "does not fit this version of Plumage",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Busy {
    Pausing,
    Resuming,
}

#[derive(Debug, Default)]
struct Seen {
    roost: Option<Result<RoostStatus, Absent>>,
    server: Option<Result<(), ServerTrouble>>,
    questions: usize,
    window: Option<Window>,
    busy: Option<Busy>,
    trouble: Option<(String, UnixMillis)>,
    is_quitting: bool,
    /// Why Plumage is still here, in lines for the menu. Shown longer than other trouble, because
    /// quitting may take a minute and the person may have looked away.
    did_not_quit: Option<(Vec<String>, UnixMillis)>,
}

/// Plumage in the desktop's top bar. It asks the roost and the board's server separately, so it
/// goes on working while either of them is away.
#[derive(Debug)]
pub struct TopBar<R, B, C, S> {
    roost: R,
    board: B,
    clock: C,
    services: Option<LocalServices<S>>,
    seen: Mutex<Seen>,
}

impl<R: RoostControl, B: BoardApi, C: Clock, S: ServiceManager> TopBar<R, B, C, S> {
    /// Without `services` nothing tells which programs are Plumage's own, so only the icon can go.
    pub fn new(roost: R, board: B, clock: C, services: Option<LocalServices<S>>) -> Self {
        Self {
            roost,
            board,
            clock,
            services,
            seen: Mutex::default(),
        }
    }

    fn seen(&self) -> MutexGuard<'_, Seen> {
        self.seen.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Looks at the roost once. The answer is a line for the log if it came or went.
    pub async fn ask_roost(&self) -> Option<String> {
        let (now, news) = match self.roost.status().await {
            Ok(status) => (Ok(status), "the roost answers".to_owned()),
            Err(error) => {
                let absent = match error {
                    RoostControlError::NotRunning => Absent::NotRunning,
                    RoostControlError::AlreadyHere
                    | RoostControlError::BeingRemoved
                    | RoostControlError::UnknownPlume
                    | RoostControlError::UnknownHarness { .. }
                    | RoostControlError::HarnessMissing(_)
                    | RoostControlError::OtherAddress
                    | RoostControlError::UnknownRepo
                    | RoostControlError::RepoInUse { .. }
                    | RoostControlError::NotRecorded(_)
                    | RoostControlError::NotEnded(_)
                    | RoostControlError::NotSaved(_)
                    | RoostControlError::StillRunning(_)
                    | RoostControlError::ResumedMeanwhile
                    | RoostControlError::Stopping
                    | RoostControlError::Unavailable(_) => Absent::Silent,
                };
                let news = format!("no answer from the roost: {}", full_reason(&error));
                (Err(absent), news)
            }
        };
        let reach = now.as_ref().map(|_| ()).map_err(|absent| *absent);
        let before = self.seen().roost.replace(now);
        let before = before.map(|before| before.map(|_| ()));
        (before != Some(reach)).then_some(news)
    }

    /// Looks at the board's server once. The answer is a line for the log if it came or went.
    pub async fn ask_server(&self) -> Option<String> {
        let (now, news) = match (BoardActions { api: &self.board }).load().await {
            Ok(board) => {
                self.seen().questions = board.waiting.cards.len();
                (Ok(()), "the board's server answers".to_owned())
            }
            Err(error) => {
                let trouble = match error {
                    LoadBoardError::ServerUnreachable(_) => ServerTrouble::Unreachable,
                    LoadBoardError::BoardUnavailable => ServerTrouble::NoBoard,
                    LoadBoardError::ServerMisbehaved(_) => ServerTrouble::OtherVersion,
                };
                let news = format!("no board from the server: {}", full_reason(&error));
                (Err(trouble), news)
            }
        };
        let before = self.seen().server.replace(now);
        (before != Some(now)).then_some(news)
    }

    /// Says what can be opened now. It may be installed or removed at any time.
    pub fn can_open(&self, window: Option<Window>) {
        self.seen().window = window;
    }

    /// Says straight away that a choice is being carried out, so that the menu can show it. Returns
    /// `false` if another one still is; then do not [`carry_out`](Self::carry_out) this one.
    pub fn accept(&self, choice: Choice) -> bool {
        let mut seen = self.seen();
        if seen.is_quitting {
            return false;
        }
        let busy = match choice {
            Choice::Pause => Busy::Pausing,
            Choice::Resume => Busy::Resuming,
            Choice::Quit => {
                seen.is_quitting = true;
                seen.trouble = None;
                seen.did_not_quit = None;
                return true;
            }
            Choice::Open | Choice::Leave => return true,
        };
        if seen.busy.is_some() {
            return false;
        }
        seen.busy = Some(busy);
        seen.trouble = None;
        true
    }

    /// Does what was accepted. Pausing and quitting may take a while. The roost writes down that it
    /// is paused before it ends anything, so quitting need not wait for a pause.
    pub async fn carry_out(&self, choice: Choice) -> Next {
        let done = match choice {
            Choice::Open => return Next::Open,
            Choice::Leave => return Next::Leave,
            Choice::Quit => return self.quit().await,
            Choice::Pause => self.roost.pause().await,
            Choice::Resume => self.roost.resume().await,
        };
        self.ask_roost().await;
        let trouble = done
            .err()
            .map(|error| (full_reason(&error), self.clock.now()));
        let mut seen = self.seen();
        seen.busy = None;
        if !seen.is_quitting {
            seen.trouble = trouble;
        }
        Next::Stay
    }

    async fn quit(&self) -> Next {
        let Some(services) = &self.services else {
            return Next::Leave;
        };
        let machine = Machine {
            roost: &self.roost,
            board: &self.board,
            services,
        };
        let Err(error) = machine.quit().await else {
            return Next::Leave;
        };
        self.ask_roost().await;
        self.ask_server().await;
        let what = format!("Plumage did not quit: {}", full_reason(&error));
        let mut lines = vec![what.clone()];
        match error {
            QuitPlumageError::StillRuns(_) => {
                lines
                    .push("It is not one of its services; stop it where it was started".to_owned());
            }
            QuitPlumageError::NotStopped { .. } => {}
        }
        let mut seen = self.seen();
        seen.is_quitting = false;
        seen.did_not_quit = Some((lines, self.clock.now()));
        Next::Report(what)
    }

    /// Says in the menu why the window could not be opened.
    pub fn could_not_open(&self, why: &str) {
        let now = self.clock.now();
        self.seen().trouble = Some((why.to_owned(), now));
    }

    pub fn panel(&self) -> Panel {
        let now = self.clock.now();
        let seen = self.seen();
        let (look, at_work, mut headline) = overview(seen.roost.as_ref(), now);
        let mut menu = vec![Entry::Text(headline.clone())];
        if let Some(waiting) = waiting_questions(seen.questions) {
            headline = format!("{headline}; {waiting}");
            menu.push(Entry::Text(waiting));
        }
        if let Some(Ok(roost)) = &seen.roost {
            let plumes = roost.plumes.iter();
            menu.extend(plumes.map(|plume| text(&plume_line(plume, now))));
            if !roost.advice.is_empty() {
                menu.push(text("This machine needs setting up: see `plumage plumes`"));
            }
        }
        if let Some((why, since)) = &seen.trouble
            && now.since(*since) < TROUBLE_IS_SHOWN_FOR
        {
            menu.push(text(&format!("That did not work: {why}")));
        }
        let did_not_quit = seen
            .did_not_quit
            .iter()
            .filter(|(_, since)| now.since(*since) < NOT_QUITTING_IS_SHOWN_FOR);
        let did_not_quit: Vec<Entry> = did_not_quit
            .flat_map(|(lines, _)| lines.iter().map(|line| text(line)))
            .collect();
        let can_leave = self.services.is_none() || !did_not_quit.is_empty();
        menu.extend(did_not_quit);
        if seen.is_quitting {
            headline = String::from("Quitting Plumage…");
        }
        menu.push(Entry::Line);
        menu.push(text(&match &seen.server {
            None => "Board server: asking…".to_owned(),
            Some(Ok(())) => "Board server: connected".to_owned(),
            Some(Err(trouble)) => format!("Board server: {}", trouble.words()),
        }));
        menu.push(Entry::Line);
        menu.extend(choices(&seen, self.services.is_some(), can_leave));
        Panel {
            look,
            at_work,
            questions: seen.questions,
            headline,
            menu,
        }
    }
}

fn overview(roost: Option<&Result<RoostStatus, Absent>>, now: UnixMillis) -> (Look, usize, String) {
    let absent = |why: &str| (Look::NoRoost, 0, why.to_owned());
    let roost = match roost {
        None => return absent("Asking the roost…"),
        Some(Err(Absent::NotRunning)) => return absent("The roost is not running"),
        Some(Err(Absent::Silent)) => return absent("The roost does not answer"),
        Some(Ok(roost)) => roost,
    };
    let all = roost.plumes.len();
    let plumes = if all == 1 { "plume" } else { "plumes" };
    if let Some(since) = roost.paused {
        let age = age_label(now, since);
        let headline = if all == 0 {
            format!("Paused for {age}, no plumes on this machine")
        } else {
            format!("{all} {plumes}, paused for {age}")
        };
        return (Look::Paused, 0, headline);
    }
    let doing = || roost.plumes.iter().map(|plume| &plume.doing);
    let at_work = doing().filter(|doing| doing.is_at_work()).count();
    let is_fine = roost.advice.is_empty() && !doing().any(Doing::is_in_trouble);
    let look = if is_fine { Look::Fine } else { Look::Problem };
    let headline = if all == 0 {
        "No plumes on this machine".to_owned()
    } else {
        format!("{at_work} of {all} {plumes} at work")
    };
    (look, at_work, headline)
}

fn waiting_questions(count: usize) -> Option<String> {
    match count {
        0 => None,
        1 => Some("1 question waits for your answer".to_owned()),
        many => Some(format!("{many} questions wait for your answer")),
    }
}

fn plume_line(plume: &PlumeStatus, now: UnixMillis) -> String {
    let notes = match plume.notices.len() {
        0 => String::new(),
        1 => " (1 note)".to_owned(),
        notes => format!(" ({notes} notes)"),
    };
    let doing = plume.doing.short_words(now);
    format!("{}: {doing}{notes}", plume.plume)
}

fn choices(seen: &Seen, can_quit: bool, can_leave: bool) -> Vec<Entry> {
    let entry = |choice, label: &str, enabled: bool| Entry::Choice {
        choice,
        label: label.to_owned(),
        enabled: enabled && !seen.is_quitting,
    };
    let mut choices = Vec::new();
    let mut runs_plumes = false;
    if let Some(Ok(roost)) = &seen.roost {
        runs_plumes = roost.paused.is_none() && !roost.plumes.is_empty();
        choices.push(match seen.busy {
            Some(Busy::Pausing) => entry(Choice::Pause, "Pausing…", false),
            Some(Busy::Resuming) => entry(Choice::Resume, "Resuming…", false),
            None if roost.paused.is_some() => entry(Choice::Resume, "Resume", true),
            None => entry(Choice::Pause, "Pause all plumes", true),
        });
    }
    if let Some(window) = seen.window {
        let label = match window {
            Window::App => "Open Plumage",
            Window::Terminal => "Open Plumage in a terminal",
        };
        choices.push(entry(Choice::Open, label, true));
    }
    if can_quit {
        let label = if seen.is_quitting {
            "Quitting…"
        } else {
            "Quit Plumage"
        };
        choices.push(entry(Choice::Quit, label, true));
    }
    let leave = match (can_quit, runs_plumes) {
        (true, _) => "Quit this icon only",
        (false, true) => "Quit this icon; plumes carry on",
        (false, false) => "Quit this icon",
    };
    if can_leave {
        choices.push(entry(Choice::Leave, leave, true));
    }
    choices
}

fn text(line: &str) -> Entry {
    let line = line.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() <= LONGEST_LINE {
        return Entry::Text(line);
    }
    let start: String = line.chars().take(LONGEST_LINE - 1).collect();
    Entry::Text(format!("{}…", start.trim_end()))
}
