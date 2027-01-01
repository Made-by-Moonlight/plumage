use std::collections::{BTreeMap, BTreeSet};

use plumage_backend_domain::{
    Cause, Event, Item, ItemState, Question, SCREEN_PIECE_TAG, Settling, Task, events, has_room,
    kept_on_purpose, open_pieces, settling,
};
use plumage_kernel::{
    AERIE_WAKER, AerieAct, AerieWake, Awaited, ChatMessage, Fault, ItemName, Line, PlumeName,
    Project, ProjectId, Prose, Title, UnixMillis, Verdict, WAKE_DAY, Work, WorkId, WorkState,
};

use crate::{
    AerieStore, AllowItem, AllowItemError, ChatStore, ChatWriteError, Clock, ItemStore,
    ItemStoreError, MAX_ATTEMPTS, RecordAerieAct, RecordAerieActError, UsageStore,
};

#[derive(Debug, thiserror::Error)]
pub enum WakeAerieError {
    #[error("the board is unavailable")]
    Unavailable(#[source] Fault),
}

fn unavailable(error: ItemStoreError) -> WakeAerieError {
    match error {
        ItemStoreError::Unavailable(fault) => WakeAerieError::Unavailable(fault),
    }
}

fn chat_unavailable(error: ChatWriteError) -> WakeAerieError {
    match error {
        ChatWriteError::Unavailable(fault) => WakeAerieError::Unavailable(fault),
        ChatWriteError::UnknownProject
        | ChatWriteError::UnknownWork
        | ChatWriteError::AlreadyExists
        | ChatWriteError::Changed => WakeAerieError::Unavailable(Fault::new(error)),
    }
}

fn day_millis() -> i64 {
    i64::try_from(WAKE_DAY.as_millis()).unwrap_or(i64::MAX)
}

/// What one look at the boards did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Woke {
    /// Sessions of Aerie that were asked for, one for each item whose events went together.
    pub sessions: usize,
    /// Events a rule settled, so that no model was needed.
    pub settled: usize,
}

/// Looks at every project by rule, with no model, and finds what needs a decision: a plume's
/// question, work that waits on withdrawn work, and work plumes gave up again and again.
///
/// What a rule can settle it settles: work that was given up gets one more try first. For the rest,
/// it asks for one fresh session of Aerie in a thread of its own that holds only that item, its last
/// verdict or question and what is wrong with it. Events on the same item go into one thread.
/// Each event is kept by its key, so it never wakes Aerie twice, and nothing a person turned off
/// for the project, or beyond the day's limit that the project allows, is done: a question then
/// stays with the person, as it did before.
///
/// Whatever Aerie did itself is not an event, and every settled or woken event is kept as an act
/// that a person can read.
pub struct WakeAerie<'a, S, C> {
    pub store: &'a S,
    pub clock: &'a C,
}

impl<S: AerieStore + ChatStore + ItemStore + UsageStore, C: Clock> WakeAerie<'_, S, C> {
    pub async fn run(&self) -> Result<Woke, WakeAerieError> {
        let now = self.clock.now();
        let stored = self.store.list().await.map_err(unavailable)?;
        let items: Vec<&Item> = stored.iter().map(|one| &one.item).collect();
        let mut by_project: BTreeMap<ProjectId, Vec<Event>> = BTreeMap::new();
        let landed = self
            .store
            .landed_pictures(UnixMillis::new(now.get() - day_millis()))
            .await
            .map_err(unavailable)?;
        for event in events(items.iter().copied(), &landed, now) {
            by_project
                .entry(event.project.clone())
                .or_default()
                .push(event);
        }
        let projects = ChatStore::projects(self.store).await.map_err(unavailable)?;
        let mut woke = Woke::default();
        for project in projects
            .iter()
            .filter(|project| project.suspended.is_none())
        {
            let Some(found) = by_project.remove(&project.id) else {
                continue;
            };
            self.look_at(project, found, &items, &mut woke).await?;
        }
        Ok(woke)
    }

    async fn look_at(
        &self,
        project: &Project,
        found: Vec<Event>,
        items: &[&Item],
        woke: &mut Woke,
    ) -> Result<(), WakeAerieError> {
        let now = self.clock.now();
        let switches = self
            .store
            .aerie_switches(&project.id)
            .await
            .map_err(unavailable)?;
        let limit = self
            .store
            .aerie_limit(&project.id)
            .await
            .map_err(unavailable)?;
        let mut kept = self
            .store
            .aerie_wakes(&project.id)
            .await
            .map_err(unavailable)?;
        let mut known: BTreeSet<String> = kept.iter().map(|wake| wake.key.clone()).collect();
        let mut grouped: BTreeMap<ItemName, Vec<Event>> = BTreeMap::new();
        for event in found {
            if !switches.allows(event.kind()) || known.contains(&event.key()) {
                continue;
            }
            grouped.entry(event.item.clone()).or_default().push(event);
        }
        for (name, group) in grouped {
            let Some(item) = items.iter().find(|one| one.name == name) else {
                continue;
            };
            let (retried, asked) = self.rules(project, &group, &known, woke).await?;
            known.extend(retried);
            if asked.is_empty() || !has_room(&kept, now, limit) {
                continue;
            }
            let session = self.wake(project, item, asked, items).await?;
            if let Some(session) = session {
                woke.sessions += 1;
                kept.push(session.0);
                known.extend(session.1);
            }
        }
        Ok(())
    }

    async fn rules(
        &self,
        project: &Project,
        group: &[Event],
        known: &BTreeSet<String>,
        woke: &mut Woke,
    ) -> Result<(Vec<String>, Vec<Event>), WakeAerieError> {
        let mut retried = Vec::new();
        let mut asked = Vec::new();
        for event in group {
            match settling(event, known) {
                Settling::Wake => asked.push(event.clone()),
                Settling::AllowAgain => {
                    let Some(retry) = event.retry_key() else {
                        continue;
                    };
                    let tried = AerieWake {
                        key: retry.clone(),
                        at: self.clock.now(),
                        session: false,
                    };
                    let first = self
                        .store
                        .keep_aerie_wake(&project.id, &tried)
                        .await
                        .map_err(unavailable)?;
                    if !first {
                        continue;
                    }
                    retried.push(retry);
                    let did = "Let the work go on once more";
                    let why = "A rule tries stuck work once before Aerie is woken";
                    if self.record(&project.id, event, did, why).await? {
                        self.allow(&event.item).await?;
                        woke.settled += 1;
                    }
                }
            }
        }
        Ok((retried, asked))
    }

    async fn allow(&self, item: &ItemName) -> Result<(), WakeAerieError> {
        let allowing = AllowItem {
            store: self.store,
            clock: self.clock,
        };
        match allowing.run(item).await {
            Ok(_)
            | Err(
                AllowItemError::NotFound
                | AllowItemError::AwaitsAnswer { .. }
                | AllowItemError::NothingNew { .. }
                | AllowItemError::Contended,
            ) => Ok(()),
            Err(AllowItemError::Unavailable(fault)) => Err(WakeAerieError::Unavailable(fault)),
        }
    }

    async fn record(
        &self,
        project: &ProjectId,
        event: &Event,
        did: &str,
        why: &str,
    ) -> Result<bool, WakeAerieError> {
        let act = AerieAct {
            kind: event.kind(),
            at: self.clock.now(),
            woken_by: line(&event.says()),
            did: line(did),
            why: line(why),
        };
        match (RecordAerieAct { store: self.store })
            .run(project, &act)
            .await
        {
            Ok(()) => Ok(true),
            Err(RecordAerieActError::TurnedOff(_) | RecordAerieActError::UnknownProject) => {
                Ok(false)
            }
            Err(RecordAerieActError::Unavailable(fault)) => Err(WakeAerieError::Unavailable(fault)),
        }
    }

    async fn wake(
        &self,
        project: &Project,
        item: &Item,
        group: Vec<Event>,
        items: &[&Item],
    ) -> Result<Option<(AerieWake, Vec<String>)>, WakeAerieError> {
        let at = self.clock.now();
        let mut woken = Vec::new();
        for (index, event) in group.iter().enumerate() {
            let wake = AerieWake {
                key: event.key(),
                at,
                session: index == 0,
            };
            if self
                .store
                .keep_aerie_wake(&project.id, &wake)
                .await
                .map_err(unavailable)?
            {
                woken.push(event.clone());
            }
        }
        let mut allowed = Vec::new();
        for event in woken {
            let did = format!("Woke a session of Aerie to look at {}", item.name);
            let why = "Nothing a rule can settle, so Aerie answers from the spec, the decisions and the verdict, or asks the person";
            if self.record(&project.id, &event, &did, why).await? {
                allowed.push(event);
            }
        }
        let Some(first) = allowed.first() else {
            return Ok(None);
        };
        let session = AerieWake {
            key: first.key(),
            at,
            session: true,
        };
        let text = self.text(project, item, &allowed, items).await?;
        self.file(&project.id, item, &text).await?;
        let keys = allowed.iter().map(Event::key).collect();
        Ok(Some((session, keys)))
    }

    async fn text(
        &self,
        project: &Project,
        item: &Item,
        group: &[Event],
        items: &[&Item],
    ) -> Result<Prose, WakeAerieError> {
        let screens: Vec<String> = group
            .iter()
            .flat_map(|event| match &event.cause {
                Cause::ScreensChanged { screens } => screens.clone(),
                Cause::Asked { .. } | Cause::BehindWithdrawn { .. } | Cause::Faulted { .. } => {
                    Vec::new()
                }
            })
            .collect();
        let words = screens_words(project, item, &screens, items);
        if group
            .iter()
            .all(|event| matches!(event.cause, Cause::ScreensChanged { .. }))
        {
            return Ok(Prose::lossy(&words));
        }
        let mut parts = vec![format!(
            "Aerie, look at {} ({}).\n",
            item.name,
            item.title.as_str()
        )];
        if let Some(outcome) = &item.brief.outcome {
            parts.push(format!("Its outcome: {outcome}\n"));
        }
        for event in group {
            parts.push("\n".to_owned());
            match &event.cause {
                Cause::Asked { question } => {
                    let asked = self.store.question(question).await.map_err(unavailable)?;
                    parts.push(question_words(asked.as_ref()));
                }
                Cause::BehindWithdrawn { withdrawn } => {
                    let names: Vec<&str> = withdrawn.iter().map(ItemName::as_str).collect();
                    parts.push(format!(
                        "It waits on work that was withdrawn, so nothing lets it go on: {}.\n",
                        names.join(", ")
                    ));
                }
                Cause::ScreensChanged { .. } => parts.push(words.clone()),
                Cause::Faulted { .. } => {
                    let by: Vec<&str> = item.given_up_by.keys().map(PlumeName::as_str).collect();
                    parts.push(format!(
                        "Plumes gave it up again and again, even after one more try: {}.\n",
                        by.join(", ")
                    ));
                }
            }
        }
        if let Some((verdict, said)) = self.last_verdict(item).await? {
            parts.push(format!(
                "\nIts last verdict was {}: {said}\n",
                verdict.as_str()
            ));
        }
        parts.push(
            "\nSettle it from the spec, the decisions and the verdict, with `plumage answer`, \
             `plumage allow`, `plumage edit` or `plumage add`. Ask the person, in one line in \
             this thread, instead of settling it when the answer would change what is built, \
             spend more than the project allows, delete something, or set aside a merge gate or \
             a decision. Say in your answer that you are an agent.\n"
                .to_owned(),
        );
        Ok(Prose::lossy(&parts.concat()))
    }

    async fn last_verdict(&self, item: &Item) -> Result<Option<(Verdict, Prose)>, WakeAerieError> {
        let listed = self.store.list().await.map_err(unavailable)?;
        let mine = [Some(&item.name), item.links.reworks.as_ref()];
        let mut checks: Vec<&Item> = listed
            .iter()
            .map(|stored| &stored.item)
            .filter(|check| matches!(&check.task, Task::Verify(work) if mine.contains(&Some(work))))
            .collect();
        checks.sort_by_key(|check| match &check.state {
            ItemState::Done(done) => done.at,
            ItemState::Open | ItemState::Waiting(_) | ItemState::Claimed(_) => check.added_at,
        });
        for check in checks.into_iter().rev() {
            let ItemState::Done(done) = &check.state else {
                continue;
            };
            let Some(verdict) = done.verdict else {
                continue;
            };
            let detail = self.store.detail(&check.name).await.map_err(unavailable)?;
            if let Some(result) = detail.and_then(|detail| detail.result) {
                return Ok(Some((verdict, result.summary)));
            }
        }
        Ok(None)
    }

    async fn file(
        &self,
        project: &ProjectId,
        item: &Item,
        text: &Prose,
    ) -> Result<(), WakeAerieError> {
        let at = self.clock.now();
        let label = Title::parse(&format!("Aerie looks at {}", item.name))
            .map_err(|error| WakeAerieError::Unavailable(Fault::new(error)))?;
        let by = PlumeName::parse(AERIE_WAKER)
            .map_err(|error| WakeAerieError::Unavailable(Fault::new(error)))?;
        for number in 1..=u32::try_from(MAX_ATTEMPTS).unwrap_or(u32::MAX) {
            let id = WorkId::from_title(label.as_str(), number);
            let work = Work {
                id: id.clone(),
                project: project.clone(),
                label: label.clone(),
                state: WorkState::Open,
                waiting: None,
                archived: false,
                awaited: Some(Awaited {
                    asked_at: at,
                    hold: None,
                }),
            };
            match self.store.add_work(&work).await {
                Ok(()) => {
                    let message = ChatMessage {
                        work: id,
                        by,
                        at,
                        text: text.clone(),
                        images: Vec::new(),
                        told: None,
                    };
                    return self
                        .store
                        .file_message(project, &message)
                        .await
                        .map_err(chat_unavailable);
                }
                Err(ChatWriteError::AlreadyExists) => {}
                Err(error) => return Err(chat_unavailable(error)),
            }
        }
        Err(chat_unavailable(ChatWriteError::AlreadyExists))
    }
}

fn screens_words(project: &Project, item: &Item, screens: &[String], items: &[&Item]) -> String {
    let mut parts = vec![format!(
        "Aerie, look at the screens of {} ({}). It is the newest work that changed these screens \
         on the default branch: {}.\n\n\
         Look only at those screens: open the kept picture of each, in the repo it worked in, \
         beside the design's picture of the same screen, in the design repo's `pictures` folder, \
         and read nothing else about it.\n",
        item.name,
        item.title.as_str(),
        screens.join(", "),
    )];
    let kept = kept_on_purpose(items, item, screens);
    if !kept.is_empty() {
        parts.push("\nKept on purpose, so it is no difference. Never file it:\n".to_owned());
        parts.extend(kept.iter().map(|line| format!("- {line}\n")));
    }
    parts.push(
        "\nRead what the project decided about each screen with `plumage find`, and leave out \
         whatever a decision keeps on purpose.\n"
            .to_owned(),
    );
    let open = open_pieces(items, &project.id, screens);
    if open.is_empty() {
        parts.push(format!(
            "\nIf they differ, put what differs on the board as one piece for all of its \
             screens, with `plumage add`, tagged `{SCREEN_PIECE_TAG}`, reading the same repos, \
             its outcome that every screen matches its design and its why listing each \
             difference, one line each. If they match, add nothing.\n",
        ));
    } else {
        let names: Vec<&str> = open.iter().map(ItemName::as_str).collect();
        parts.push(format!(
            "\nA piece about these screens is open already: {}. Never add a second one. Add \
             only what it is missing to that piece, with `plumage edit`, or add nothing.\n",
            names.join(", "),
        ));
    }
    parts.push(
        "\nSay in your answer that you are an agent and what you saw, in one line for each \
         screen.\n"
            .to_owned(),
    );
    parts.concat()
}

fn question_words(question: Option<&Question>) -> String {
    let Some(question) = question else {
        return "A plume asked a person a question that cannot be read now.\n".to_owned();
    };
    let statement = question.statement();
    format!(
        "{} asked a person {}: {}\nWhy it matters: {}\nWhat it found: {}\n",
        question.asked_by(),
        question.id,
        statement.question,
        statement.why_it_matters,
        statement.facts,
    )
}

fn line(raw: &str) -> Line {
    let cut: String = raw.chars().take(200).collect();
    Line::parse(&cut).unwrap_or_else(|_unfit| Line::unknown())
}
