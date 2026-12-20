use std::path::PathBuf;
use std::sync::Arc;

use plumage_kernel::{RepoName, Thread, ThreadId};

use super::keeper::{Keeper, Rest, Session, run_report};
use super::session::{Ending, PROMPT, permissions};
use super::signal::{First, race};
use super::trouble::Trouble;
use crate::{
    Admittance as _, AgentDoor as _, AgentSession, Clock as _, Doing, HarnessSession as _, Place,
    ReadingOrder, Replies as _, Reply, RepoSource, RoostPorts, Seat, SessionLaunch, Standing,
    StartSessionError, Workspaces as _, full_reason,
};

impl<P: RoostPorts> Keeper<P> {
    /// A designer writes one reply at a time, in a thread whose design agent waits for one. Its
    /// agent reads a fresh checkout of the latest default branch of the repo the thread hints at,
    /// or else the roost's first, and any other repo of the roost it asks for. All of them are
    /// thrown away afterwards.
    pub(super) async fn design(&mut self) -> Result<Rest, Trouble> {
        let setup = self.ledger.record().setup;
        let ledger = Arc::clone(&self.ledger);
        let repos = self.repos();
        let Some(first) = repos.first().cloned() else {
            let wait = self.ask.step();
            ledger.show(Doing::Held {
                why: "this roost has no repo to read; add one with `plumage repo add NAME REMOTE`"
                    .to_owned(),
                until: self.ports.clock().now().plus(wait),
            });
            return Ok(Rest::For(wait));
        };
        let names: Vec<RepoName> = repos.iter().map(|one| one.name.clone()).collect();
        let assignee = setup.assignee(names);
        let taking = self.ports.board().take_reply(&assignee);
        let Some(taken) = ledger.asks.unless_halted(taking).await else {
            return Ok(Rest::No);
        };
        let Some(thread) = taken.map_err(|error| Trouble::server(&error))? else {
            self.retry.reset();
            ledger.show(Doing::Idle);
            return Ok(Rest::For(self.ask.step()));
        };
        self.ask.reset();
        let own = thread.repo.as_ref();
        let repo = own
            .and_then(|own| repos.iter().find(|one| one.name == *own).cloned())
            .unwrap_or(first);
        let order = ReadingOrder {
            plume: setup.plume.clone(),
            repo: repo.clone(),
        };
        let place = Place {
            plume: setup.plume.clone(),
            repo: repo.name.clone(),
        };
        let opened = self.ports.workspaces().open_reading(&order).await;
        let replied = match opened {
            Ok(folder) => self.write_reply(&thread, folder, repo).await,
            Err(error) => Err(error.into()),
        };
        let closed = self.ports.workspaces().close_checkout(&place).await;
        let unread = self.ports.workspaces().close_reads(&place).await;
        self.let_go_of_reply(&thread.id).await;
        closed?;
        unread?;
        replied
    }

    /// Renews the plume's hold on the thread's reply. False if it is no longer the plume's.
    pub(super) async fn keep_reply(&self, thread: &ThreadId) -> bool {
        let plume = self.ledger.record().setup.plume;
        let kept = self.ports.board().keep_reply(thread, &plume, false).await;
        match kept {
            Ok(thread) => thread
                .awaited
                .and_then(|awaited| awaited.hold)
                .is_some_and(|hold| hold.by == plume),
            Err(_) => true,
        }
    }

    async fn let_go_of_reply(&self, thread: &ThreadId) {
        let plume = self.ledger.record().setup.plume;
        let letting_go = self.ports.board().keep_reply(thread, &plume, true);
        drop(self.ledger.asks.unless_halted(letting_go).await);
    }

    async fn write_reply(
        &mut self,
        thread: &Thread,
        folder: PathBuf,
        repo: RepoSource,
    ) -> Result<Rest, Trouble> {
        let setup = self.ledger.record().setup;
        let mut definitions = self.ports.definitions().iter();
        let Some(harness) = definitions.find(|known| known.name == setup.harness) else {
            let why = format!("this roost knows no harness called {}", setup.harness);
            return self.give_up_on_plume(why);
        };
        let seat = Seat {
            craft: setup.craft(),
            plume: setup.plume,
            tags: setup.tags,
            repo,
            repos: self.repos(),
        };
        let (board, workspaces) = (self.ports.board().clone(), self.ports.workspaces().clone());
        let session =
            AgentSession::replying(board, workspaces, seat, folder.clone(), thread.id.clone());
        let admitted = self.ports.door().admit(session)?;
        let launch = SessionLaunch {
            harness: harness.clone(),
            workspace: folder,
            mcp_servers: vec![admitted.mcp_server().clone()],
            instructions: String::new(),
            model: setup.model,
            mode: None,
            permissions: permissions(),
            resume: None,
            toolchain: self.toolchain(),
            builds: false,
            identity: self.identity()?,
        };
        let ledger = Arc::clone(&self.ledger);
        ledger.show(Doing::Replying {
            thread: thread.id.clone(),
        });
        let started_at = self.ports.clock().now();
        let running = match self.launch(&launch).await {
            Some(Ok(running)) => running,
            Some(Err(error)) => {
                ledger.clear_away().await?;
                return Err(match error {
                    StartSessionError::NotRecorded(error) => error.into(),
                    error @ (StartSessionError::BadWorkspace(_)
                    | StartSessionError::CannotLaunch { .. }
                    | StartSessionError::Exited { .. }
                    | StartSessionError::TimedOut
                    | StartSessionError::Missing(_)
                    | StartSessionError::LoginRequired(_)
                    | StartSessionError::CannotResume
                    | StartSessionError::ModelRefused { .. }
                    | StartSessionError::ModeRefused { .. }
                    | StartSessionError::Refused(_)
                    | StartSessionError::Misbehaved(_)) => Trouble::harness(&error),
                });
            }
            None => return ledger.clear_away().await.map(|()| Rest::UntilAsked),
        };
        self.replying = Some(thread.id.clone());
        let following = self.follow(&running, &admitted, PROMPT);
        let ending = ledger.asks.unless_halted(following).await;
        self.replying = None;
        self.note_design_run(&thread.id, run_report(&running, &launch, started_at));
        let stopped = if ending.is_none() {
            running.stop_now().await
        } else {
            running.stop().await
        };
        drop(running);
        stopped?;
        ledger.clear_away().await?;
        if ending.is_none() && ledger.asks.paused() {
            self.show_paused(None);
        }
        let handed_back = race(admitted.end(), ledger.asks.stop_asked()).await;
        match (ending, handed_back) {
            (_, First::Left(None) | First::Right(())) | (None, First::Left(Some(_))) => {
                Ok(Rest::UntilAsked)
            }
            (Some(ending), First::Left(Some(session))) => {
                self.replied(thread, ending, &session).await
            }
        }
    }

    /// Decides what a designer's session that ended means. A reply that was not written is let
    /// go of, so that the next try, here or on another roost, starts afresh.
    async fn replied(
        &mut self,
        thread: &Thread,
        ending: Ending,
        session: &Session<P>,
    ) -> Result<Rest, Trouble> {
        let limits = self.ports.pace().clone();
        let why = match session.standing() {
            Standing::Replied { .. } => {
                self.retry.reset();
                self.ledger.change(|record| {
                    record.tally.unfinished = 0;
                    record.tally.never_asked = 0;
                })?;
                return Ok(Rest::No);
            }
            Standing::NoWork | Standing::ClaimLost { .. } => return Ok(Rest::For(self.ask.step())),
            Standing::NothingAsked => return self.never_asked(ending, limits.never_asked),
            Standing::Unanswered { why }
            | Standing::Designing {
                unheard: Some(why), ..
            } => {
                return Err(Trouble::Server(why));
            }
            Standing::Designing { unheard: None, .. } => unwritten_because(&ending),
            Standing::Working { .. }
            | Standing::Submitted { .. }
            | Standing::Judged { .. }
            | Standing::GaveUp { .. }
            | Standing::Asked { .. }
            | Standing::WorkspaceFailed { .. }
            | Standing::RemoteUnreachable { .. } => return Ok(Rest::No),
        };
        self.ledger.change(|record| record.tally.unfinished += 1)?;
        let times = self.ledger.record().tally.unfinished;
        if times < limits.unfinished {
            return Err(Trouble::Harness(format!(
                "a reply in design thread {} {why}",
                thread.id
            )));
        }
        let plume = self.ledger.record().setup.plume;
        let text = format!(
            "I tried {times} times to answer and stopped: the last session {why}. Write again in \
             this thread to have a designer try once more."
        );
        let reply = Reply {
            text: text.parse().map_err(|error| Trouble::harness(&error))?,
            ruling: None,
            drafts: Vec::new(),
            threads: Vec::new(),
            repos: Vec::new(),
        };
        let written = self.ports.board().reply(&thread.id, &plume, &reply).await;
        written.map_err(|error| Trouble::server(&error))?;
        self.ledger.change(|record| record.tally.unfinished = 0)?;
        Ok(Rest::No)
    }
}

fn unwritten_because(ending: &Ending) -> String {
    match ending {
        Ending::Turn(last_words) if last_words.is_empty() => {
            "ended without replying and said nothing".to_owned()
        }
        Ending::Turn(last_words) => format!("ended without replying: {last_words:?}"),
        Ending::Failed(why) => format!("broke off: {why}"),
        Ending::UsageLimited(said) => format!("reached the harness's usage limit: {said}"),
        Ending::LoggedOut(needed) => format!("needs a login: {}", full_reason(needed)),
        Ending::Lingered | Ending::RanTooLong => "ran for too long".to_owned(),
        Ending::Quiet => "went quiet".to_owned(),
        Ending::ClaimLost => "lost the reply to another plume".to_owned(),
    }
}
