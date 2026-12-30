use std::collections::BTreeMap;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use plumage_kernel::{ItemName, Title, UnixMillis};

use crate::{
    BoardActions, BoardApi, Clock, Doing, LoadBoardError, LocalServices, Machine, PlumeStatus,
    QuitPlumageError, RoostControl, RoostControlError, RoostStatus, ServiceManager, UpdateWatch,
    age_label, full_reason, plumes_words,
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
    /// Opens the app on the question that waited longest.
    OpenQuestions,
    /// Asks the board's server again, now.
    Retry,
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
    /// Open the app on the question that waited longest.
    OpenQuestions,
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
    waiting: Vec<Title>,
    unmerged: Vec<Title>,
    titles: BTreeMap<ItemName, Title>,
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
    server: String,
    services: Option<LocalServices<S>>,
    version: String,
    updates: UpdateWatch,
    seen: Mutex<Seen>,
}

impl<R: RoostControl, B: BoardApi, C: Clock, S: ServiceManager> TopBar<R, B, C, S> {
    /// `server` is how the board's server is named in the menu. Without `services` nothing tells
    /// which programs are Plumage's own, so only the icon can go. The menu names `version` as the
    /// one running, so that a person sees an update arrive.
    pub fn new(
        roost: R,
        board: B,
        clock: C,
        server: String,
        services: Option<LocalServices<S>>,
        version: &str,
    ) -> Self {
        Self {
            roost,
            board,
            clock,
            server,
            services,
            version: version.to_owned(),
            updates: UpdateWatch::default(),
            seen: Mutex::default(),
        }
    }

    /// Where whatever looks for updates says how its looks went, so that the menu can tell.
    pub fn update_watch(&self) -> UpdateWatch {
        self.updates.clone()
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
                    | RoostControlError::RoostPaused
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
                let mut seen = self.seen();
                seen.waiting = board
                    .waiting
                    .cards
                    .iter()
                    .filter(|card| card.merge_wait.is_none())
                    .map(|card| card.title.clone())
                    .collect();
                seen.unmerged = board
                    .waiting
                    .cards
                    .iter()
                    .filter(|card| card.merge_wait.is_some())
                    .map(|card| card.title.clone())
                    .collect();
                let everything = board
                    .waiting
                    .cards
                    .iter()
                    .chain(board.columns.iter().flat_map(|column| &column.cards));
                seen.titles = everything
                    .map(|card| (card.name.clone(), card.title.clone()))
                    .collect();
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
            Choice::Open | Choice::OpenQuestions | Choice::Retry | Choice::Leave => return true,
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
            Choice::OpenQuestions => return Next::OpenQuestions,
            Choice::Leave => return Next::Leave,
            Choice::Retry => {
                self.ask_server().await;
                self.ask_roost().await;
                return Next::Stay;
            }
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
        let (look, at_work, mood) = overview(&seen);
        let mut headline = headline(mood, &seen, now);
        let mut menu = vec![Entry::Text(headline.clone())];
        let mut plume_count = 0;
        if let Some(Ok(roost)) = &seen.roost {
            plume_count = roost.plumes.len();
            menu.extend(self.beneath_headline(mood, roost, &seen));
            if matches!(
                mood,
                Mood::Busy | Mood::NeedsYou | Mood::Paused | Mood::Unreachable
            ) {
                if !roost.plumes.is_empty() {
                    menu.push(text("On this computer"));
                }
                let paused = mood == Mood::Paused;
                let all_idle = roost
                    .plumes
                    .iter()
                    .all(|plume| matches!(plume.doing, Doing::Idle));
                let lines = roost
                    .plumes
                    .iter()
                    .filter(|plume| all_idle || !matches!(plume.doing, Doing::Idle))
                    .map(|plume| plume_line(plume, paused, now, &seen))
                    .fold(Vec::<String>::new(), |mut lines, line| {
                        if !lines.contains(&line) {
                            lines.push(line);
                        }
                        lines
                    });
                menu.extend(lines.iter().map(|line| text(line)));
            }
            if !roost.advice.is_empty() {
                menu.push(text("This machine needs setting up: see `plumage plumes`"));
            }
        }
        if let Some((why, since)) = &seen.trouble
            && now.since(*since) < TROUBLE_IS_SHOWN_FOR
        {
            menu.push(text(&format!("That did not work: {why}")));
        }
        menu.extend(self.updates.line().map(|line| text(&line)));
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
        if mood == Mood::Away {
            menu.push(Entry::Line);
            menu.push(text(&match &seen.server {
                None => "Board server: asking…".to_owned(),
                Some(Ok(())) => "Board server: connected".to_owned(),
                Some(Err(trouble)) => format!("Board server: {}", trouble.words()),
            }));
        }
        menu.push(Entry::Line);
        menu.push(text(&format!("Plumage {}", self.version)));
        let ways = Ways {
            mood,
            plumes: plume_count,
            can_quit: self.services.is_some(),
            can_leave,
        };
        menu.extend(choices(&seen, ways));
        Panel {
            look,
            at_work,
            questions: seen.waiting.len() + seen.unmerged.len(),
            headline,
            menu,
        }
    }

    fn beneath_headline(&self, mood: Mood, roost: &RoostStatus, seen: &Seen) -> Vec<Entry> {
        let server = &self.server;
        let mut lines = Vec::new();
        match mood {
            Mood::Away => {}
            Mood::Unreachable => {
                lines.push(text(&format!("Retrying {server}")));
                if let Some(words) = keeps_its_work(roost) {
                    lines.push(text(&words));
                }
            }
            Mood::Empty => {
                lines.push(text("Plumage running, nothing here"));
            }
            Mood::Paused | Mood::Busy | Mood::NeedsYou => {
                match &seen.server {
                    None => {}
                    Some(Ok(())) => lines.push(text(&format!("Connected to {server}"))),
                    Some(Err(trouble)) => {
                        lines.push(text(&format!("{server} {}", trouble.words())));
                    }
                }
                if mood == Mood::Paused {
                    lines.push(text(
                        "Your plumes keep their claims and will pick up where they stopped.",
                    ));
                }
                if let Some(unmerged) = waiting_merges(&seen.unmerged) {
                    lines.push(text(&unmerged));
                }
                if let Some(waiting) = waiting_questions(&seen.waiting) {
                    lines.push(match seen.window {
                        Some(Window::App) => Entry::Choice {
                            choice: Choice::OpenQuestions,
                            label: waiting,
                            enabled: !seen.is_quitting,
                        },
                        Some(Window::Terminal) | None => text(&waiting),
                    });
                }
            }
        }
        lines
    }
}

/// Which of the design's states the menu is in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mood {
    /// There is no roost to ask, or it has not answered.
    Away,
    Paused,
    Unreachable,
    Empty,
    /// Plumes are at work, or waiting to be.
    Busy,
    /// As `Busy`, and a person has a question to answer.
    NeedsYou,
}

fn overview(seen: &Seen) -> (Look, usize, Mood) {
    let roost = match &seen.roost {
        None | Some(Err(_)) => return (Look::NoRoost, 0, Mood::Away),
        Some(Ok(roost)) => roost,
    };
    if roost.paused.is_some() {
        return (Look::Paused, 0, Mood::Paused);
    }
    let doing = || roost.plumes.iter().map(|plume| &plume.doing);
    let at_work = doing().filter(|doing| doing.is_at_work()).count();
    let is_fine = roost.advice.is_empty() && !doing().any(Doing::is_in_trouble);
    let look = if is_fine { Look::Fine } else { Look::Problem };
    let mood = if seen.server == Some(Err(ServerTrouble::Unreachable)) {
        Mood::Unreachable
    } else if roost.plumes.is_empty() {
        Mood::Empty
    } else {
        Mood::Busy
    };
    let mood = if mood == Mood::Busy && !(seen.waiting.is_empty() && seen.unmerged.is_empty()) {
        Mood::NeedsYou
    } else {
        mood
    };
    (look, at_work, mood)
}

fn headline(mood: Mood, seen: &Seen, now: UnixMillis) -> String {
    match (mood, &seen.roost) {
        (Mood::Away, None) => "Asking the roost…".to_owned(),
        (Mood::Away, Some(Err(Absent::NotRunning))) => "The roost is not running".to_owned(),
        (Mood::Away, _) => "The roost does not answer".to_owned(),
        (
            Mood::Paused,
            Some(Ok(RoostStatus {
                paused: Some(since),
                ..
            })),
        ) => {
            format!("Paused for {}", age_label(now, *since))
        }
        (Mood::Unreachable, _) => "Server unreachable".to_owned(),
        (Mood::Paused | Mood::Empty | Mood::Busy | Mood::NeedsYou, _) => "Plumage".to_owned(),
    }
}

fn keeps_its_work(roost: &RoostStatus) -> Option<String> {
    let all = roost.plumes.len();
    let is_stuck = roost
        .plumes
        .iter()
        .any(|plume| matches!(plume.doing, Doing::Faulty { .. }));
    if all == 0 || is_stuck {
        return None;
    }
    Some(if all == 1 {
        "Your 1 plume keeps its work and sends it when the server is back.".to_owned()
    } else {
        format!("Your {all} plumes keep their work and send it when the server is back.")
    })
}

fn waiting_merges(unmerged: &[Title]) -> Option<String> {
    let names: Vec<&str> = unmerged.iter().map(Title::as_str).collect();
    match names.as_slice() {
        [] => None,
        [one] => Some(format!("Waiting for you to merge: {one}")),
        [first, second] => Some(format!("Waiting for you to merge: {first}, {second}")),
        [first, second, rest @ ..] => Some(format!(
            "Waiting for you to merge: {first}, {second} and {} more",
            rest.len()
        )),
    }
}

fn waiting_questions(waiting: &[Title]) -> Option<String> {
    let names: Vec<&str> = waiting.iter().map(Title::as_str).collect();
    match names.as_slice() {
        [] => None,
        [one] => Some(format!("Waiting for your answer: {one}")),
        [first, second] => Some(format!("Waiting for your answer: {first}, {second}")),
        [first, second, rest @ ..] => Some(format!(
            "Waiting for your answer: {first}, {second} and {} more",
            rest.len()
        )),
    }
}

fn plume_line(plume: &PlumeStatus, is_paused: bool, now: UnixMillis, seen: &Seen) -> String {
    let feature = |item: &ItemName| match seen.titles.get(item) {
        Some(title) => title.as_str().to_owned(),
        None => item.to_string(),
    };
    if is_paused {
        return match &plume.doing {
            Doing::Paused {
                item: Some(item), ..
            } => format!("Paused, keeping: {}", feature(item)),
            Doing::Paused { item: None, .. }
            | Doing::ClearingUp
            | Doing::LookingForWork
            | Doing::Idle
            | Doing::Starting { .. }
            | Doing::Working { .. }
            | Doing::Answering { .. }
            | Doing::AwaitingCheck { .. }
            | Doing::Checking { .. }
            | Doing::Merging { .. }
            | Doing::WaitingForUpdate
            | Doing::WaitingForPlace { .. }
            | Doing::Held { .. }
            | Doing::Faulty { .. }
            | Doing::Removing { .. }
            | Doing::Stopped => "Paused, nothing in hand".to_owned(),
        };
    }
    match &plume.doing {
        Doing::ClearingUp => "Ending an earlier session".to_owned(),
        Doing::Starting { item } | Doing::Working { item } => {
            format!("{}: being built", feature(item))
        }
        Doing::Answering { .. } => "A reply in the design chat is being written".to_owned(),
        Doing::AwaitingCheck { item } | Doing::Checking { item, .. } => {
            format!("{}: being checked", feature(item))
        }
        Doing::Merging { work } => format!("{}: being merged", feature(work)),
        Doing::LookingForWork => "Looking for work".to_owned(),
        Doing::Idle => idle_line(&seen.waiting),
        Doing::WaitingForUpdate => "An update is waiting to be installed".to_owned(),
        Doing::WaitingForPlace { limit } => {
            format!("Waiting for a free place, {} at most", plumes_words(*limit))
        }
        Doing::Held { until, .. } => {
            format!("Nothing started, next try in {}", age_label(*until, now))
        }
        Doing::Faulty { why } => format!("Stuck until you step in: {why}"),
        Doing::Paused {
            item: Some(item), ..
        } => format!("Paused, keeping: {}", feature(item)),
        Doing::Paused { item: None, .. } => "Paused, nothing in hand".to_owned(),
        Doing::Removing { .. } => "Being removed".to_owned(),
        Doing::Stopped => "Stopped".to_owned(),
    }
}

fn idle_line(waiting: &[Title]) -> String {
    if waiting.is_empty() {
        "Nothing is being built: no work is ready".to_owned()
    } else {
        "Nothing is being built until you answer the waiting questions".to_owned()
    }
}

#[derive(Debug, Clone, Copy)]
struct Ways {
    mood: Mood,
    plumes: usize,
    can_quit: bool,
    can_leave: bool,
}

fn choices(seen: &Seen, ways: Ways) -> Vec<Entry> {
    let entry = |choice, label: &str, enabled: bool| Entry::Choice {
        choice,
        label: label.to_owned(),
        enabled: enabled && !seen.is_quitting,
    };
    let Ways {
        mood,
        plumes,
        can_quit,
        can_leave,
    } = ways;
    let mut choices = Vec::new();
    match (mood, seen.busy) {
        (Mood::Away | Mood::Empty, _) => {}
        (Mood::Unreachable, _) => choices.push(entry(Choice::Retry, "Retry now", true)),
        (Mood::Busy | Mood::NeedsYou | Mood::Paused, Some(Busy::Pausing)) => {
            choices.push(entry(Choice::Pause, "Pausing…", false));
        }
        (Mood::Busy | Mood::NeedsYou | Mood::Paused, Some(Busy::Resuming)) => {
            choices.push(entry(Choice::Resume, "Resuming…", false));
        }
        (Mood::Paused, None) => choices.push(entry(Choice::Resume, "Resume", true)),
        (Mood::Busy | Mood::NeedsYou, None) => {
            let label = format!("Pause all {plumes} on this computer");
            choices.push(entry(Choice::Pause, &label, true));
        }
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
    let runs_plumes = matches!(mood, Mood::Busy | Mood::NeedsYou);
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
