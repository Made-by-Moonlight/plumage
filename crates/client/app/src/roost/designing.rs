use std::sync::Arc;

use plumage_kernel::{Line, PlumeName, ProjectId, Prose, RepoName, WorkId};

use super::keeper::{Keeper, Rest, Session, run_report};
use super::session::{Ending, PROMPT, permissions};
use super::signal::{First, race};
use super::trouble::Trouble;
use crate::check::CheckRunner as _;
use crate::workspace::pictures_of;
use crate::{
    Admittance as _, AgentDoor as _, AgentSession, Assignee, Clock as _, CommandAccess,
    DesignerContext, DesignerKnows, Doing, Freshness, HarnessSession as _, Place, ProjectApi as _,
    ProjectApiError, Proposing, Reading, ReadingOrder, RepoSource, RoostPorts, Seat, SessionLaunch,
    Standing, WaitingOnPerson, WorkBrief, Workspaces as _, full_reason,
};

impl<P: RoostPorts> Keeper<P> {
    /// A designer writes one answer at a time, in the chat of a piece of work that waits for one.
    /// Its agent reads a fresh checkout of the latest default branch of the roost's first repo,
    /// and any other repo of the roost it asks for. All of them are thrown away afterwards.
    pub(super) async fn design(&mut self) -> Result<Rest, Trouble> {
        let setup = self.ledger.record().setup;
        let ledger = Arc::clone(&self.ledger);
        let repos = self.repos();
        if ledger.asks.design_closed() {
            ledger.show(Doing::WaitingForUpdate);
            return Ok(Rest::UntilAsked);
        }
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
        let Some(taken) = self.take_subject(&assignee).await else {
            return Ok(Rest::No);
        };
        let Some(brief) = taken? else {
            self.draw_previews().await;
            ledger.show(Doing::Idle);
            self.retry.reset();
            return Ok(Rest::For(self.ask.step()));
        };
        self.ask.reset();
        let repo = first;
        let order = ReadingOrder {
            plume: setup.plume.clone(),
            repo: repo.clone(),
            pictures: pictures_of(&brief.messages),
        };
        let place = Place {
            plume: setup.plume.clone(),
            repo: repo.name.clone(),
        };
        let opened = self.ports.workspaces().open_reading(&order).await;
        let replied = match opened {
            Ok(reading) => self.write_reply(&brief, reading, repo).await,
            Err(error) => Err(error.into()),
        };
        let closed = self.ports.workspaces().close_checkout(&place).await;
        let unread = self.ports.workspaces().close_reads(&place).await;
        self.let_go_of_chat(&brief.project.id, &brief.work.id).await;
        closed?;
        unread?;
        replied
    }

    /// The chat work that waits longest, whose answer the plume writes now. `None` if the roost
    /// is halted.
    async fn take_subject(
        &self,
        assignee: &Assignee,
    ) -> Option<Result<Option<WorkBrief>, Trouble>> {
        let taking = self.ports.projects().take_chat_reply(assignee);
        let taken = self.ledger.asks.unless_halted(taking).await?;
        Some(taken.map_err(|error| Trouble::server(&error)))
    }

    /// Renews the plume's hold on the work's chat reply. False if it is no longer the plume's.
    pub(super) async fn keep_chat(&self, project: &ProjectId, work: &WorkId) -> bool {
        let plume = self.ledger.record().setup.plume;
        let kept = self
            .ports
            .projects()
            .keep_chat_reply(project, work, &plume, false)
            .await;
        !matches!(kept, Err(ProjectApiError::NotHeld { .. }))
    }

    async fn let_go_of_chat(&self, project: &ProjectId, work: &WorkId) {
        let plume = self.ledger.record().setup.plume;
        let letting_go = self
            .ports
            .projects()
            .keep_chat_reply(project, work, &plume, true);
        drop(self.ledger.asks.unless_halted(letting_go).await);
    }

    async fn known_for(&self, brief: &WorkBrief, repos: &[RepoName]) -> DesignerKnows {
        if brief.woken_by_rule() {
            return DesignerKnows {
                text: String::new(),
                seen: Vec::new(),
            };
        }
        DesignerContext {
            brain: self.ports.board(),
            projects: self.ports.projects(),
        }
        .run(brief, repos)
        .await
    }

    async fn waiting_for(&self, brief: &WorkBrief) -> Vec<WaitingOnPerson> {
        if brief.woken_by_rule() {
            return Vec::new();
        }
        DesignerContext {
            brain: self.ports.board(),
            projects: self.ports.projects(),
        }
        .waiting(brief)
        .await
    }

    async fn write_reply(
        &mut self,
        brief: &WorkBrief,
        reading: Reading,
        repo: RepoSource,
    ) -> Result<Rest, Trouble> {
        let Reading {
            path: folder,
            freshness,
        } = reading;
        let setup = self.ledger.record().setup;
        let mut definitions = self.ports.definitions().iter();
        let Some(harness) = definitions.find(|known| known.name == setup.harness) else {
            let why = format!("this roost knows no harness called {}", setup.harness);
            return self.give_up_on_plume(why);
        };
        let model = match setup.model.as_deref().map(Line::parse) {
            Some(Ok(line)) => Some(line),
            Some(Err(_)) | None => None,
        };
        let seat = Seat {
            craft: setup.craft(),
            plume: setup.plume.clone(),
            tags: setup.tags,
            repo: repo.clone(),
            repos: self.repos(),
            model,
        };
        let (board, workspaces) = (self.ports.board().clone(), self.ports.workspaces().clone());
        let names: Vec<RepoName> = self.repos().iter().map(|one| one.name.clone()).collect();
        let known = self.known_for(brief, &names).await;
        let waiting = self.waiting_for(brief).await;
        let session =
            AgentSession::chatting(board, workspaces, seat, folder.clone(), brief.clone())
                .knowing(known.text)
                .waiting_on_person(waiting)
                .seeing(known.seen)
                .reading(freshness.clone())
                .checking_with(self.ports.checks().programs(&self.toolchain()));
        let admitted = self.ports.door().admit(session)?;
        let reads = self.reads_folder_of(&repo.name).await?;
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
            command: self.ports.command().map(|command| CommandAccess {
                command: command.clone(),
                designer: setup.plume.clone(),
                asked_by: asker(brief, &setup.plume),
            }),
            mirrors: vec![reads],
        };
        let ledger = Arc::clone(&self.ledger);
        if freshness != Freshness::Latest {
            self.known().cut_off_from(repo.remote.clone());
        }
        ledger.show(Doing::Answering {
            work: brief.work.id.clone(),
        });
        let started_at = self.ports.clock().now();
        let running = match self.launch(&launch).await {
            Some(Ok(running)) => running,
            Some(Err(error)) => {
                ledger.clear_away().await?;
                return Err(Trouble::from(error));
            }
            None => return ledger.clear_away().await.map(|()| Rest::UntilAsked),
        };
        self.chatting = Some((brief.project.id.clone(), brief.work.id.clone()));
        let following = self.follow(&running, &admitted, PROMPT);
        let ending = ledger.asks.unless_halted(following).await;
        self.chatting = None;
        let ended_at = self.ports.clock().now();
        let run = run_report(&running, &launch, started_at, ended_at);
        self.note_design_run(&brief.work.id, run);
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
                self.answered(brief, ending, &session).await
            }
        }
    }

    /// Decides what a designer's session in a work's chat that ended means. An answer that was
    /// not written is let go of, so that the next try, here or on another roost, starts afresh.
    async fn answered(
        &mut self,
        brief: &WorkBrief,
        ending: Ending,
        session: &Session<P>,
    ) -> Result<Rest, Trouble> {
        let limits = self.ports.pace().clone();
        let plume = self.ledger.record().setup.plume;
        let why = match session.standing() {
            Standing::Answered {
                work,
                text,
                filing,
                proposing,
                settling,
            } => {
                let projects = self.ports.projects();
                let carried = Proposing {
                    settling: settling.map(|settled| *settled),
                    ..*proposing
                };
                let mut written = projects
                    .answer_chat_reply(
                        &brief.project.id,
                        &work,
                        &plume,
                        &text,
                        filing.as_ref(),
                        &carried,
                    )
                    .await;
                if let Err(ProjectApiError::NotSettled(why)) = &written {
                    let unsettled = Prose::unsettled(&text, why);
                    let unsettling = Proposing {
                        settling: None,
                        ..carried.clone()
                    };
                    written = projects
                        .answer_chat_reply(
                            &brief.project.id,
                            &work,
                            &plume,
                            &unsettled,
                            filing.as_ref(),
                            &unsettling,
                        )
                        .await;
                }
                return match written {
                    Ok(_) => {
                        self.retry.reset();
                        self.ledger.change(|record| {
                            record.tally.unfinished = 0;
                            record.tally.never_asked = 0;
                        })?;
                        Ok(Rest::No)
                    }
                    Err(ProjectApiError::NotHeld { .. }) => Ok(Rest::For(self.ask.step())),
                    Err(error) => Err(Trouble::server(&error)),
                };
            }
            Standing::NoWork | Standing::ClaimLost { .. } => return Ok(Rest::For(self.ask.step())),
            Standing::NothingAsked => return self.never_asked(ending, limits.never_asked),
            Standing::Unanswered { why } => return Err(Trouble::Server(why)),
            Standing::Chatting { .. } => unwritten_because(&ending),
            Standing::Working { .. }
            | Standing::Submitted { .. }
            | Standing::Judged { .. }
            | Standing::GaveUp { .. }
            | Standing::Asked { .. }
            | Standing::Split { .. }
            | Standing::WorkspaceFailed { .. }
            | Standing::RemoteUnreachable { .. } => return Ok(Rest::No),
        };
        self.ledger.change(|record| record.tally.unfinished += 1)?;
        let times = self.ledger.record().tally.unfinished;
        if times < limits.unfinished {
            return Err(Trouble::Harness(format!(
                "an answer in the chat of {} {why}",
                brief.work.id
            )));
        }
        let text = format!(
            "I tried {times} times to answer and stopped: the last session {why}. Write again in \
             this work to have a designer try once more."
        );
        let text = text.parse().map_err(|error| Trouble::harness(&error))?;
        let written = self
            .ports
            .projects()
            .answer_chat_reply(
                &brief.project.id,
                &brief.work.id,
                &plume,
                &text,
                None,
                &Proposing::default(),
            )
            .await;
        written.map_err(|error| Trouble::server(&error))?;
        self.ledger.change(|record| record.tally.unfinished = 0)?;
        Ok(Rest::No)
    }
}

fn asker(brief: &WorkBrief, designer: &PlumeName) -> Option<PlumeName> {
    let last = brief.messages.last()?;
    (last.by != *designer).then(|| last.by.clone())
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
        Ending::Suspended => "ended because the project was suspended".to_owned(),
    }
}
