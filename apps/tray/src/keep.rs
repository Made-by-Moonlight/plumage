use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use plumage_client_app::{
    BoardApi, Choice, Clock, Next, Panel, ProjectApi, RoostControl, ServiceManager, TopBar,
};
use plumage_kernel::QuestionId;
use tokio::sync::mpsc::UnboundedReceiver;
use tokio::task::JoinSet;
use tokio::time::sleep;

use crate::open::{Opener, Surroundings};

const BETWEEN_LOOKS_AT_THE_ROOST: Duration = Duration::from_secs(2);
const BETWEEN_LOOKS_AT_THE_SERVER: Duration = Duration::from_secs(15);

struct Screen<R, B, P, C, M, S> {
    bar: TopBar<R, B, P, C, M>,
    surroundings: Surroundings,
    show: S,
    shown: Mutex<Option<Panel>>,
}

impl<R, B, P, C, M, S> Screen<R, B, P, C, M, S>
where
    R: RoostControl,
    B: BoardApi,
    P: ProjectApi,
    C: Clock,
    M: ServiceManager,
    S: Fn(Panel),
{
    fn refresh(&self) {
        let mut shown = self.shown.lock().unwrap_or_else(PoisonError::into_inner);
        let panel = self.bar.panel();
        if shown.as_ref() != Some(&panel) {
            *shown = Some(panel.clone());
            (self.show)(panel);
        }
    }

    async fn watch_the_roost(&self) -> Next {
        loop {
            log(self.bar.ask_roost().await);
            self.refresh();
            sleep(BETWEEN_LOOKS_AT_THE_ROOST).await;
        }
    }

    async fn watch_the_server(&self) -> Next {
        loop {
            let opener = self.surroundings.opener();
            self.bar.can_open(opener.map(|opener| opener.window));
            log(self.bar.ask_server().await);
            self.refresh();
            sleep(BETWEEN_LOOKS_AT_THE_SERVER).await;
        }
    }

    async fn carry_out(&self, choice: Choice) -> Next {
        let next = self.bar.carry_out(choice).await;
        self.refresh();
        next
    }

    async fn open_pull(&self, address: &str) -> Next {
        let Some(opener) = self.surroundings.browser(address) else {
            let why = "there is no browser opener, xdg-open or open, to show the pull request";
            eprintln!("plumage-tray: {why}");
            self.bar.could_not_open(why);
            self.refresh();
            return Next::Stay;
        };
        if let Err(error) = opener.open().await {
            eprintln!("plumage-tray: {error}");
            self.bar.could_not_open(&error.to_string());
            self.refresh();
        }
        Next::Stay
    }

    async fn open_question(&self, id: &QuestionId) -> Next {
        self.open(|opener| opener.on_question(id)).await
    }

    async fn open(&self, narrow: impl FnOnce(Opener) -> Opener) -> Next {
        let opener = self.surroundings.opener().map(narrow);
        if let Some(opener) = opener
            && let Err(error) = opener.open().await
        {
            eprintln!("plumage-tray: {error}");
            self.bar.could_not_open(&error.to_string());
            self.refresh();
        }
        Next::Stay
    }
}

fn log(news: Option<String>) {
    if let Some(news) = news {
        eprintln!("plumage-tray: {news}");
    }
}

pub async fn keep<R, B, P, C, M>(
    bar: TopBar<R, B, P, C, M>,
    surroundings: Surroundings,
    mut choices: UnboundedReceiver<Choice>,
    show: impl Fn(Panel) + Send + Sync + 'static,
) where
    R: RoostControl + 'static,
    B: BoardApi + 'static,
    P: ProjectApi + 'static,
    C: Clock + 'static,
    M: ServiceManager + 'static,
{
    let screen = Arc::new(Screen {
        bar,
        surroundings,
        show,
        shown: Mutex::new(None),
    });
    screen.refresh();
    let mut doing = JoinSet::new();
    let here = Arc::clone(&screen);
    doing.spawn(async move { here.watch_the_roost().await });
    let here = Arc::clone(&screen);
    doing.spawn(async move { here.watch_the_server().await });
    loop {
        tokio::select! {
            choice = choices.recv() => {
                let Some(choice) = choice else {
                    eprintln!("plumage-tray: leaving, nothing can send a choice any more");
                    return;
                };
                if screen.bar.accept(choice) {
                    screen.refresh();
                    let here = Arc::clone(&screen);
                    doing.spawn(async move { here.carry_out(choice).await });
                }
            }
            Some(done) = doing.join_next() => match done {
                Ok(Next::Stay) => {}
                Ok(Next::Report(line)) => log(Some(line)),
                Ok(Next::Leave) => {
                    eprintln!("plumage-tray: leaving, as asked");
                    return;
                }
                Ok(Next::Open) => {
                    let here = Arc::clone(&screen);
                    doing.spawn(async move { here.open(|opener| opener).await });
                }
                Ok(Next::OpenQuestions) => {
                    let here = Arc::clone(&screen);
                    doing.spawn(async move { here.open(Opener::on_questions).await });
                }
                Ok(Next::OpenQuestion(id)) => {
                    let here = Arc::clone(&screen);
                    doing.spawn(async move { here.open_question(&id).await });
                }
                Ok(Next::OpenPull(address)) => {
                    let here = Arc::clone(&screen);
                    doing.spawn(async move { here.open_pull(&address).await });
                }
                Err(error) => {
                    eprintln!("plumage-tray: a task failed: {error}");
                    return;
                }
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use plumage_client_app::{
        Choice, Doing, LocalServices, Look, PlumeStatus, Program, ServiceError, TopBar,
    };
    use plumage_client_testing::{
        FakeBoardApi, FakeClock, FakeProjectApi, FakeRoostControl, FakeServices,
    };
    use tokio::sync::mpsc;
    use tokio::time::timeout;

    use super::keep;
    use crate::clock::SystemClock;
    use crate::open::Surroundings;

    #[tokio::test]
    async fn shows_what_a_choice_changed_and_ends_when_told_to_quit() {
        let roost = FakeRoostControl::with(vec![PlumeStatus {
            waiting: Vec::new(),
            plume: "tawny".parse().unwrap(),
            harness: "claude".to_owned(),
            repo: None,
            doing: Doing::LookingForWork,
            identity: None,
            notices: Vec::new(),
        }]);
        let board = FakeBoardApi::default();
        let projects = FakeProjectApi::new(&FakeClock::default(), Duration::from_secs(60));
        let manager = FakeServices::running(&roost, &board);
        let services = LocalServices {
            manager: manager.clone(),
            server_is_here: true,
        };
        let bar = TopBar::new(
            roost.clone(),
            board,
            projects,
            SystemClock,
            "the server".to_owned(),
            Some(services),
            "0.0.0",
        );
        let (choose, choices) = mpsc::unbounded_channel();
        let (show, mut shown) = mpsc::unbounded_channel();
        let kept = tokio::spawn(keep(bar, Surroundings::default(), choices, move |panel| {
            drop(show.send(panel));
        }));
        let mut wait_for = async |look| {
            while shown.recv().await.unwrap().look != look {}
        };
        let all = async {
            wait_for(Look::NoRoost).await;
            wait_for(Look::Fine).await;
            choose.send(Choice::Pause).unwrap();
            wait_for(Look::Paused).await;
            manager.refuse_next(ServiceError::Refused("no".to_owned()));
            choose.send(Choice::Quit).unwrap();
            while manager.orders().is_empty() {
                tokio::task::yield_now().await;
            }
            choose.send(Choice::Resume).unwrap();
            wait_for(Look::Fine).await;
            choose.send(Choice::Quit).unwrap();
            kept.await.unwrap();
        };
        timeout(Duration::from_mins(1), all).await.unwrap();
        assert_eq!(roost.orders(), ["pause", "resume"]);
        let stop = |program| ("stop", program);
        assert_eq!(
            manager.orders(),
            [Program::Roost, Program::Roost, Program::Server].map(stop)
        );
    }
}
