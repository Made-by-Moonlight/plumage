use std::io;
use std::process::ExitCode;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::Duration;

use plumage_client_api::GrpcBoardApi;
use plumage_client_app::BoardActions;
use plumage_client_app::BoardView;
use plumage_client_app::{BoardApi, BoardApiError, BoardChanges};
use ratatui::crossterm::event::{self, Event, KeyCode, KeyEventKind};
use tokio::runtime::Runtime;

use crate::commands::report;
use crate::view::{self, Screen, Status};

const TICK: Duration = Duration::from_millis(200);

fn listen(runtime: &Runtime, api: &GrpcBoardApi) -> Receiver<Result<(), BoardApiError>> {
    let (sender, receiver) = mpsc::channel();
    let mut changes = api.watch();
    runtime.spawn(async move { while sender.send(changes.next().await).is_ok() {} });
    receiver
}

pub fn run(runtime: &Runtime, api: &GrpcBoardApi, server: &str) -> ExitCode {
    let mut terminal = ratatui::init();
    let outcome = event_loop(&mut terminal, runtime, api, server);
    ratatui::restore();
    match outcome {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("plumage: the terminal failed: {error}");
            ExitCode::FAILURE
        }
    }
}

fn event_loop(
    terminal: &mut ratatui::DefaultTerminal,
    runtime: &Runtime,
    api: &GrpcBoardApi,
    server: &str,
) -> io::Result<()> {
    let actions = BoardActions { api };
    let mut board: Option<BoardView> = None;
    let mut status = Status::Loading;
    let changes = listen(runtime, api);
    let mut reload = false;
    loop {
        loop {
            match changes.try_recv() {
                Ok(Ok(())) => reload = true,
                Ok(Err(error)) => status = Status::Failed(report(&error)),
                Err(TryRecvError::Empty | TryRecvError::Disconnected) => break,
            }
        }
        if reload {
            match runtime.block_on(actions.load()) {
                Ok(view) => {
                    board = Some(view);
                    status = Status::Loaded;
                }
                Err(error) => status = Status::Failed(report(&error)),
            }
            reload = false;
        }
        terminal.draw(|frame| {
            view::draw(
                frame,
                &Screen {
                    server,
                    board: board.as_ref(),
                    status: match &status {
                        Status::Loading => Status::Loading,
                        Status::Loaded => Status::Loaded,
                        Status::Failed(message) => Status::Failed(message.clone()),
                    },
                },
            );
        })?;
        if event::poll(TICK)?
            && let Event::Key(key) = event::read()?
            && key.kind == KeyEventKind::Press
        {
            if matches!(key.code, KeyCode::Char('q') | KeyCode::Esc) {
                return Ok(());
            }
            if key.code == KeyCode::Char('r') {
                reload = true;
            }
        }
    }
}
