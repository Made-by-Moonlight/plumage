use std::path::PathBuf;
use std::process::{Command, Stdio};

use plumage_client_app::{UpdateNotes, UpdatesView, full_reason};
use plumage_client_control::default_home;
use plumage_client_homebrew::Homebrew;
use plumage_client_records::UpdateFile;

use super::runtime;

pub struct UpdatesDto {
    pub is_on: bool,
    pub last: Option<String>,
    pub restart: Option<String>,
}

pub struct UpdatesFailure {
    pub reason: String,
}

fn failed(reason: String) -> UpdatesFailure {
    UpdatesFailure { reason }
}

pub(super) fn plumage_home() -> Option<PathBuf> {
    let variable = |name: &str| std::env::var_os(name).map(PathBuf::from);
    variable("PLUMAGE_HOME").or_else(|| default_home(variable))
}

fn notes() -> Result<UpdateFile, UpdatesFailure> {
    let home =
        plumage_home().ok_or_else(|| failed("there is no home folder for Plumage".to_owned()))?;
    Ok(UpdateFile::in_home(&home))
}

fn block_on<T>(work: impl Future<Output = T>) -> Result<T, UpdatesFailure> {
    let runtime =
        runtime().map_err(|_unstartable| failed("the app has no async runtime".to_owned()))?;
    Ok(runtime.block_on(work))
}

pub fn updates() -> Result<UpdatesDto, UpdatesFailure> {
    let notes = notes()?;
    let (is_on, last) = block_on(async { (notes.is_on().await, notes.last().await) })?;
    let is_on = is_on.map_err(|error| failed(full_reason(&error)))?;
    let last = last.map_err(|error| failed(full_reason(&error)))?;
    let view = UpdatesView::new(is_on, last.as_ref(), env!("CARGO_PKG_VERSION"));
    let restart = view
        .restart_into
        .filter(|_| Homebrew::of_running_program().is_some())
        .map(|version| UpdatesView::restart_words(&version));
    Ok(UpdatesDto {
        is_on: view.is_on,
        last: view.last,
        restart,
    })
}

pub fn set_updates(is_on: bool) -> Result<(), UpdatesFailure> {
    let notes = notes()?;
    block_on(notes.turn(is_on))?.map_err(|error| failed(full_reason(&error)))
}

pub fn restart_app() -> Result<(), UpdatesFailure> {
    let homebrew = Homebrew::of_running_program()
        .ok_or_else(|| failed("this app was not installed by Homebrew".to_owned()))?;
    Command::new(homebrew.command("plumage-desktop", "plumage-desktop"))
        .args(std::env::args_os().skip(1))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|error| failed(format!("the new version did not start: {error}")))?;
    std::process::exit(0)
}
