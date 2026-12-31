use std::collections::{BTreeMap, BTreeSet};

use plumage_backend_domain::{Backlog, DefaultChecks, Item, Task, take_in, waiting_of};
use plumage_kernel::{
    Fault, Idea, IdeaHost, IdeaLevel, IdeaSource, ItemName, PlumeName, ProjectId, Prose, StepKind,
    Title, Told, TrackerName, Work, WorkId, WorkIdeas, WorkRef, WorkState, WorkWait,
};

use crate::{
    AcceptChatProposal, AcceptChatProposalError, AddWorkWait, AddWorkWaitError, ChatStore,
    ChatWriteError, Clock, IdeaStore, ItemStore, ItemStoreError, MAX_ATTEMPTS, PresenceStore,
    SayInProject, SayInProjectError, SeenIdeas, Tracker, TrackerError, UpdateError, UsageStore,
    WorkWaitStore, signed_designs::signed_off_designs,
};

/// How many ideas the designer has worked out and waiting for the person, and no more, so that
/// specs do not go stale.
pub const MOST_WORKED_OUT_AHEAD: usize = 5;

const MOST_BODY: usize = 3_500;

async fn refused<S: PresenceStore>(store: &S, by: &PlumeName) -> Result<bool, ItemStoreError> {
    let plumes = store.plumes().await?;
    Ok(by.is_acting_for() || plumes.iter().any(|known| &known.plume == by))
}

#[derive(Debug, thiserror::Error)]
pub enum ConnectIdeasError {
    #[error("there is no project with this id")]
    UnknownProject,
    #[error("name at least one person whose issues and labels count")]
    NobodyTrusted,
    #[error("{by} is a designer or a plume; only a person says whose word counts")]
    NotAPerson { by: PlumeName },
    #[error("the board is unavailable")]
    Unavailable(#[source] Fault),
}

/// Names the GitHub repo, GitLab project, or Linear team or project, a project's ideas come from,
/// and the people whose word counts there.
/// Issues open now come in as Keep. Connecting again starts over.
pub struct ConnectIdeas<'a, S, C> {
    pub store: &'a S,
    pub clock: &'a C,
}

impl<S: IdeaStore + PresenceStore, C: Clock> ConnectIdeas<'_, S, C> {
    pub async fn run(
        &self,
        by: &PlumeName,
        project: &ProjectId,
        host: IdeaHost,
        owner: &TrackerName,
        repo: &TrackerName,
        people: &[TrackerName],
    ) -> Result<(), ConnectIdeasError> {
        if refused(self.store, by)
            .await
            .map_err(|ItemStoreError::Unavailable(fault)| ConnectIdeasError::Unavailable(fault))?
        {
            return Err(ConnectIdeasError::NotAPerson { by: by.clone() });
        }
        if people.is_empty() {
            return Err(ConnectIdeasError::NobodyTrusted);
        }
        let mut people = people.to_vec();
        people.sort();
        people.dedup();
        let source = IdeaSource {
            project: project.clone(),
            host,
            owner: owner.clone(),
            repo: repo.clone(),
            people,
            connected_at: self.clock.now(),
        };
        let known =
            self.store.keep_idea_source(&source).await.map_err(
                |ItemStoreError::Unavailable(fault)| ConnectIdeasError::Unavailable(fault),
            )?;
        if known {
            Ok(())
        } else {
            Err(ConnectIdeasError::UnknownProject)
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum DisconnectIdeasError {
    #[error("the project takes no ideas in")]
    NotConnected,
    #[error("{by} is a designer or a plume; only a person stops ideas coming in")]
    NotAPerson { by: PlumeName },
    #[error("the board is unavailable")]
    Unavailable(#[source] Fault),
}

/// Stops a project taking ideas in, and forgets the ones it had.
pub struct DisconnectIdeas<'a, S> {
    pub store: &'a S,
}

impl<S: IdeaStore + PresenceStore> DisconnectIdeas<'_, S> {
    pub async fn run(
        &self,
        by: &PlumeName,
        project: &ProjectId,
    ) -> Result<(), DisconnectIdeasError> {
        if refused(self.store, by)
            .await
            .map_err(|ItemStoreError::Unavailable(fault)| {
                DisconnectIdeasError::Unavailable(fault)
            })?
        {
            return Err(DisconnectIdeasError::NotAPerson { by: by.clone() });
        }
        let was = self.store.drop_idea_source(project).await.map_err(
            |ItemStoreError::Unavailable(fault)| DisconnectIdeasError::Unavailable(fault),
        )?;
        if was {
            Ok(())
        } else {
            Err(DisconnectIdeasError::NotConnected)
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum SetIdeaLevelError {
    #[error("the project has no idea from issue {0}")]
    UnknownIdea(u64),
    #[error("{by} is a designer or a plume; only a person sets how far an idea goes")]
    NotAPerson { by: PlumeName },
    #[error("the idea kept changing; try again")]
    Contended,
    #[error("the board is unavailable")]
    Unavailable(#[source] Fault),
}

/// A person sets how far an idea goes. A label put on later by a person sets it again.
pub struct SetIdeaLevel<'a, S, C> {
    pub store: &'a S,
    pub clock: &'a C,
}

impl<S: IdeaStore + PresenceStore, C: Clock> SetIdeaLevel<'_, S, C> {
    pub async fn run(
        &self,
        by: &PlumeName,
        project: &ProjectId,
        number: u64,
        level: IdeaLevel,
    ) -> Result<(), SetIdeaLevelError> {
        if refused(self.store, by)
            .await
            .map_err(|ItemStoreError::Unavailable(fault)| SetIdeaLevelError::Unavailable(fault))?
        {
            return Err(SetIdeaLevelError::NotAPerson { by: by.clone() });
        }
        for _ in 0..MAX_ATTEMPTS {
            let ideas =
                self.store
                    .ideas(project)
                    .await
                    .map_err(|ItemStoreError::Unavailable(fault)| {
                        SetIdeaLevelError::Unavailable(fault)
                    })?;
            let idea = ideas
                .into_iter()
                .find(|idea| idea.number == number)
                .ok_or(SetIdeaLevelError::UnknownIdea(number))?;
            let next = Idea {
                level,
                level_at: self.clock.now(),
                ..idea.clone()
            };
            match self.store.swap_idea(Some(&idea), &next).await {
                Ok(()) => return Ok(()),
                Err(UpdateError::Stale) => {}
                Err(UpdateError::Unavailable(fault)) => {
                    return Err(SetIdeaLevelError::Unavailable(fault));
                }
            }
        }
        Err(SetIdeaLevelError::Contended)
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ReadIdeasError {
    #[error("there is no project with this id")]
    UnknownProject,
    #[error("the board is unavailable")]
    Unavailable(#[source] Fault),
}

/// Where a project's ideas come from and the ideas it has, by issue number.
pub struct ReadIdeas<'a, S> {
    pub store: &'a S,
}

impl<S: IdeaStore + ChatStore> ReadIdeas<'_, S> {
    pub async fn run(
        &self,
        project: &ProjectId,
    ) -> Result<(Option<IdeaSource>, Vec<Idea>), ReadIdeasError> {
        let unavailable = |ItemStoreError::Unavailable(fault)| ReadIdeasError::Unavailable(fault);
        let projects = self.store.projects().await.map_err(unavailable)?;
        if projects.iter().all(|known| &known.id != project) {
            return Err(ReadIdeasError::UnknownProject);
        }
        let source = self
            .store
            .idea_sources()
            .await
            .map_err(unavailable)?
            .into_iter()
            .map(|(source, _)| source)
            .find(|source| &source.project == project);
        let ideas = self.store.ideas(project).await.map_err(unavailable)?;
        Ok((source, ideas))
    }
}

#[derive(Debug, thiserror::Error)]
pub enum SyncIdeasError {
    #[error("the tracker of the ideas of {project} could not be used")]
    Tracker {
        project: ProjectId,
        #[source]
        error: TrackerError,
    },
    #[error("the board is unavailable")]
    Unavailable(#[source] Fault),
}

fn unavailable(error: ItemStoreError) -> SyncIdeasError {
    match error {
        ItemStoreError::Unavailable(fault) => SyncIdeasError::Unavailable(fault),
    }
}

fn said(error: SayInProjectError) -> SyncIdeasError {
    match error {
        SayInProjectError::Unavailable(fault) => SyncIdeasError::Unavailable(fault),
        error @ (SayInProjectError::UnknownProject
        | SayInProjectError::UnknownWork
        | SayInProjectError::Archived
        | SayInProjectError::TooLongToAnswer(_)) => SyncIdeasError::Unavailable(Fault::new(error)),
    }
}

fn written(error: ChatWriteError) -> Result<(), SyncIdeasError> {
    match error {
        ChatWriteError::AlreadyExists => Ok(()),
        ChatWriteError::Unavailable(fault) => Err(SyncIdeasError::Unavailable(fault)),
        error @ (ChatWriteError::UnknownProject
        | ChatWriteError::UnknownWork
        | ChatWriteError::Changed) => Err(SyncIdeasError::Unavailable(Fault::new(error))),
    }
}

fn work_of(idea: &Idea) -> WorkId {
    WorkId::parse(&format!("idea-{}", idea.number))
        .unwrap_or_else(|_unusable| WorkId::from_title("idea", 1))
}

fn label_of(idea: &Idea, text: &str) -> Result<Title, SyncIdeasError> {
    let own: String = text.chars().take(200).collect();
    Title::parse(&own)
        .or_else(|_blank| Title::parse(&format!("Issue {}", idea.number)))
        .map_err(|error| SyncIdeasError::Unavailable(Fault::new(error)))
}

/// Takes ideas in from the trackers of the projects that name one, and takes each as far as its
/// level allows and no further. Only text a person wrote or approved is ever said to the designer.
/// Asked again with nothing changed, the tracker costs no request. Keep does nothing. Work it out
/// says the idea to the designer, who writes the spec and proposes, then waits for the person. Build
/// it does the same and then takes what the designer proposes, so the work is built and merges by
/// its project's gates. At most five ideas wait worked out at once. The tracker is told only when
/// the work starts, when it needs the person, and when it has merged. The ideas of a suspended
/// project still come in, and are neither said nor taken until it goes on.
pub struct SyncIdeas<'a, S, T, C> {
    pub store: &'a S,
    pub tracker: &'a T,
    pub clock: &'a C,
    pub default_checks: &'a DefaultChecks,
}

impl<S, T, C> SyncIdeas<'_, S, T, C>
where
    S: IdeaStore + ChatStore + ItemStore + UsageStore + WorkWaitStore,
    T: Tracker,
    C: Clock,
{
    pub async fn run(&self) -> Result<(), SyncIdeasError> {
        let mut trouble = None;
        for (source, tag) in self.store.idea_sources().await.map_err(unavailable)? {
            if let Err(error) = self.source(&source, tag.as_deref()).await {
                match error {
                    error @ SyncIdeasError::Tracker { .. } => {
                        trouble.get_or_insert(error);
                    }
                    error @ SyncIdeasError::Unavailable(_) => return Err(error),
                }
            }
        }
        trouble.map_or(Ok(()), Err)
    }

    async fn source(&self, source: &IdeaSource, tag: Option<&str>) -> Result<(), SyncIdeasError> {
        let project = &source.project;
        let projects = self.store.projects().await.map_err(unavailable)?;
        let Some(known) = projects.iter().find(|known| &known.id == project) else {
            self.store
                .drop_idea_source(project)
                .await
                .map_err(unavailable)?;
            return Ok(());
        };
        let mut trouble = None;
        match self.tracker.ideas(source, tag).await {
            Ok(SeenIdeas::Unchanged) => {}
            Ok(SeenIdeas::Fresh { tag, ideas }) => {
                self.take_in(source, &ideas).await?;
                self.store
                    .keep_idea_tag(project, tag.as_deref())
                    .await
                    .map_err(unavailable)?;
            }
            Err(error) => {
                trouble = Some(SyncIdeasError::Tracker {
                    project: project.clone(),
                    error,
                });
            }
        }
        if let Some(error) = self.advance(source, known.suspended.is_some()).await? {
            trouble.get_or_insert(error);
        }
        trouble.map_or(Ok(()), Err)
    }

    async fn take_in(
        &self,
        source: &IdeaSource,
        seen: &[plumage_backend_domain::SeenIdea],
    ) -> Result<(), SyncIdeasError> {
        let kept = self
            .store
            .ideas(&source.project)
            .await
            .map_err(unavailable)?;
        for issue in seen {
            let before = kept.iter().find(|idea| idea.number == issue.number);
            let next = take_in(source, issue, before, &source.project);
            if before == Some(&next) {
                continue;
            }
            match self.store.swap_idea(before, &next).await {
                Ok(()) | Err(UpdateError::Stale) => {}
                Err(UpdateError::Unavailable(fault)) => {
                    return Err(SyncIdeasError::Unavailable(fault));
                }
            }
        }
        Ok(())
    }

    async fn advance(
        &self,
        source: &IdeaSource,
        waits: bool,
    ) -> Result<Option<SyncIdeasError>, SyncIdeasError> {
        let project = &source.project;
        let mut trouble = None;
        let mut ahead = self.worked_out_ahead(project).await?;
        let by = source.people.first().map_or_else(
            || PlumeName::for_person("person"),
            |person| PlumeName::for_person(person.as_str()),
        );
        let ideas = self.store.ideas(project).await.map_err(unavailable)?;
        for idea in ideas {
            if !idea.level.is_worked_out() || idea.told == Told::Closed {
                continue;
            }
            let delivered = if waits {
                Some(idea)
            } else {
                self.deliver(source, idea, &by, &mut ahead).await?
            };
            let Some(mut now) = delivered else {
                continue;
            };
            if !waits {
                self.accept(project, &now, &by).await?;
            }
            if let Some(error) = self.tell(source, &mut now).await? {
                trouble.get_or_insert(error);
            }
        }
        self.link(project).await?;
        Ok(trouble)
    }

    async fn worked_out_ahead(&self, project: &ProjectId) -> Result<usize, SyncIdeasError> {
        let ideas = self.store.ideas(project).await.map_err(unavailable)?;
        let work = self
            .store
            .project_work(project)
            .await
            .map_err(unavailable)?;
        let all = self.store.work_ideas(project).await.map_err(unavailable)?;
        Ok(ideas
            .iter()
            .filter_map(|idea| idea.work.as_ref())
            .filter(|id| {
                let open = work
                    .iter()
                    .any(|found| &found.id == *id && found.state == WorkState::Open);
                let accepted = all.iter().any(|ideas| &ideas.work == *id && took(ideas));
                open && !accepted
            })
            .count())
    }

    async fn deliver(
        &self,
        source: &IdeaSource,
        idea: Idea,
        by: &PlumeName,
        ahead: &mut usize,
    ) -> Result<Option<Idea>, SyncIdeasError> {
        let Some(text) = idea.vouched.clone() else {
            return Ok(Some(idea));
        };
        if idea.held || idea.sent {
            return Ok(Some(idea));
        }
        let project = &source.project;
        let existing = idea.work.is_some();
        if !existing && *ahead >= MOST_WORKED_OUT_AHEAD {
            return Ok(Some(idea));
        }
        let id = idea.work.clone().unwrap_or_else(|| work_of(&idea));
        let work = self
            .store
            .project_work(project)
            .await
            .map_err(unavailable)?;
        let found = work.iter().find(|found| found.id == id);
        if found.is_some_and(|found| found.waiting.is_some())
            || self.standing(project, &id).await?.needs_person
        {
            return Ok(Some(idea));
        }
        if found.is_none() {
            let added = self
                .store
                .add_work(&Work {
                    id: id.clone(),
                    project: project.clone(),
                    label: label_of(&idea, &text.title)?,
                    state: WorkState::Open,
                    waiting: None,
                    archived: false,
                    awaited: None,
                })
                .await;
            if let Err(error) = added {
                written(error)?;
            }
        }
        let with_work = Idea {
            work: Some(id.clone()),
            ..idea.clone()
        };
        if with_work != idea && !self.swap(&idea, &with_work).await? {
            return Ok(None);
        }
        let body: String = text.body.chars().take(MOST_BODY).collect();
        let message = format!(
            "{}\n\n{}\n\n{}",
            source.issue_url(idea.number),
            text.title,
            body
        );
        let message = Prose::lossy(&message.replace("\r\n", "\n").replace('\r', "\n"));
        SayInProject {
            store: self.store,
            clock: self.clock,
        }
        .run(project, Some(&id), by, &message, Vec::new())
        .await
        .map_err(said)?;
        if !existing {
            *ahead = ahead.saturating_add(1);
        }
        let sent = Idea {
            sent: true,
            ..with_work.clone()
        };
        if self.swap(&with_work, &sent).await? {
            Ok(Some(sent))
        } else {
            Ok(None)
        }
    }

    async fn swap(&self, before: &Idea, next: &Idea) -> Result<bool, SyncIdeasError> {
        match self.store.swap_idea(Some(before), next).await {
            Ok(()) => Ok(true),
            Err(UpdateError::Stale) => Ok(false),
            Err(UpdateError::Unavailable(fault)) => Err(SyncIdeasError::Unavailable(fault)),
        }
    }

    async fn accept(
        &self,
        project: &ProjectId,
        idea: &Idea,
        by: &PlumeName,
    ) -> Result<(), SyncIdeasError> {
        let (IdeaLevel::BuildIt, Some(work), false) = (idea.level, &idea.work, idea.held) else {
            return Ok(());
        };
        let all = self.store.work_ideas(project).await.map_err(unavailable)?;
        let Some(ideas) = all.iter().find(|ideas| &ideas.work == work) else {
            return Ok(());
        };
        for proposal in ideas.proposals.iter().filter(|it| it.handled.is_none()) {
            let accepting = AcceptChatProposal {
                store: self.store,
                clock: self.clock,
                default_checks: self.default_checks,
            };
            match accepting.run(project, &proposal.id, by).await {
                Ok(_)
                | Err(
                    AcceptChatProposalError::NotFound
                    | AcceptChatProposalError::AlreadyHandled { .. }
                    | AcceptChatProposalError::NameTaken(_)
                    | AcceptChatProposalError::UnknownNeed(_)
                    | AcceptChatProposalError::NoRepo(_)
                    | AcceptChatProposalError::UnknownWork
                    | AcceptChatProposalError::UnknownProject
                    | AcceptChatProposalError::Contended,
                ) => {}
                Err(AcceptChatProposalError::Unavailable(fault)) => {
                    return Err(SyncIdeasError::Unavailable(fault));
                }
            }
        }
        Ok(())
    }

    async fn tell(
        &self,
        source: &IdeaSource,
        idea: &mut Idea,
    ) -> Result<Option<SyncIdeasError>, SyncIdeasError> {
        let project = &source.project;
        let Some(id) = idea.work.clone() else {
            return Ok(None);
        };
        if !idea.sent && idea.told == Told::Nothing {
            return Ok(None);
        }
        let work = self
            .store
            .project_work(project)
            .await
            .map_err(unavailable)?;
        let ideas = self.store.work_ideas(project).await.map_err(unavailable)?;
        let Some(work) = work.into_iter().find(|found| found.id == id) else {
            return Ok(None);
        };
        let unhandled = ideas
            .iter()
            .find(|ideas| ideas.work == id)
            .is_some_and(|ideas| ideas.proposals.iter().any(|it| it.handled.is_none()));
        let standing = self.standing(project, &id).await?;
        let wanted = if work.state == WorkState::Done || standing.merged {
            Told::Closed
        } else if work.waiting.is_some() || unhandled || standing.needs_person {
            Told::NeedsPerson
        } else {
            Told::Started
        };
        if wanted == idea.told {
            return Ok(None);
        }
        let outcome = match wanted {
            Told::Closed => self.tracker.close(source, idea.number).await,
            Told::Started if idea.told == Told::Nothing => {
                self.tracker
                    .comment(source, idea.number, "Plumage has started on this.")
                    .await
            }
            Told::NeedsPerson => {
                self.tracker
                    .comment(source, idea.number, "Plumage needs you to go on with this.")
                    .await
            }
            Told::Started | Told::Nothing => Ok(()),
        };
        match outcome {
            Ok(()) => {
                let next = Idea {
                    told: wanted,
                    ..idea.clone()
                };
                if self.swap(idea, &next).await? {
                    *idea = next;
                }
                Ok(None)
            }
            Err(error) => Ok(Some(SyncIdeasError::Tracker {
                project: project.clone(),
                error,
            })),
        }
    }

    async fn standing(
        &self,
        project: &ProjectId,
        work: &WorkId,
    ) -> Result<Standing, SyncIdeasError> {
        let sent: Vec<ItemName> = self
            .store
            .work_ideas(project)
            .await
            .map_err(unavailable)?
            .into_iter()
            .filter(|ideas| &ideas.work == work)
            .flat_map(|ideas| ideas.sent)
            .map(|sent| sent.draft.name)
            .collect();
        if sent.is_empty() {
            return Ok(Standing::default());
        }
        let stored = self.store.list().await.map_err(unavailable)?;
        let items: Vec<&Item> = stored.iter().map(|stored| &stored.item).collect();
        let chains = Chains::of(&items);
        let family: Vec<&Item> = items
            .iter()
            .copied()
            .filter(|item| {
                chains
                    .root_of(&item.name)
                    .is_some_and(|root| sent.contains(root))
            })
            .collect();
        let now = self.clock.now();
        let signed = signed_off_designs(self.store, family.iter().copied())
            .await
            .map_err(unavailable)?;
        let needs_person = family
            .iter()
            .any(|item| waiting_of(item, &signed, now) == Some(StepKind::WaitingForPerson));
        let backlog = Backlog::new(items.iter().copied(), now);
        let mut merged = true;
        for root in &sent {
            let mut marked = false;
            for item in family
                .iter()
                .filter(|item| item.task == Task::Work && chains.root_of(&item.name) == Some(root))
            {
                marked = marked
                    || self
                        .store
                        .marked_steps(&item.name)
                        .await
                        .map_err(unavailable)?
                        .iter()
                        .any(|step| step.kind == StepKind::Merged);
            }
            merged = merged && marked && backlog.has_landed(root);
        }
        Ok(Standing {
            needs_person,
            merged,
        })
    }

    async fn link(&self, project: &ProjectId) -> Result<(), SyncIdeasError> {
        let ideas = self.store.ideas(project).await.map_err(unavailable)?;
        for idea in ideas.iter().filter(|idea| !idea.held) {
            let Some(work) = &idea.work else { continue };
            for needed in &idea.blocked_by {
                let Some(needs) = ideas
                    .iter()
                    .find(|other| other.number == *needed)
                    .and_then(|other| other.work.as_ref())
                else {
                    continue;
                };
                let wait = WorkWait {
                    work: WorkRef::new(project, work),
                    needs: WorkRef::new(project, needs),
                };
                match (AddWorkWait { store: self.store }).run(&wait).await {
                    Err(AddWorkWaitError::Unavailable(fault)) => {
                        return Err(SyncIdeasError::Unavailable(fault));
                    }
                    Ok(())
                    | Err(
                        AddWorkWaitError::UnknownWork(_)
                        | AddWorkWaitError::OnItself(_)
                        | AddWorkWaitError::Loop { .. }
                        | AddWorkWaitError::Contended,
                    ) => {}
                }
            }
        }
        Ok(())
    }
}

fn took(ideas: &WorkIdeas) -> bool {
    ideas.proposals.iter().any(|proposal| {
        proposal
            .handled
            .as_ref()
            .is_some_and(|handled| handled.accepted)
    })
}

#[derive(Debug, Default)]
struct Standing {
    needs_person: bool,
    merged: bool,
}

struct Chains<'a> {
    origin: BTreeMap<&'a ItemName, &'a ItemName>,
}

impl<'a> Chains<'a> {
    fn of(items: &[&'a Item]) -> Self {
        let tasks: BTreeMap<&ItemName, &Task> =
            items.iter().map(|item| (&item.name, &item.task)).collect();
        let origin = items
            .iter()
            .filter_map(|item| {
                let origin = match &item.task {
                    Task::Verify(work) => Some(work),
                    Task::Work => item
                        .links
                        .reworks
                        .as_ref()
                        .map(|named| match tasks.get(named) {
                            Some(Task::Verify(work)) => work,
                            Some(Task::Work) | None => named,
                        }),
                }?;
                Some((&item.name, tasks.get_key_value(origin)?.0.to_owned()))
            })
            .collect();
        Self { origin }
    }

    fn root_of(&self, name: &'a ItemName) -> Option<&'a ItemName> {
        let mut seen = BTreeSet::new();
        let mut at = name;
        while seen.insert(at) {
            match self.origin.get(at) {
                Some(next) => at = next,
                None => return Some(at),
            }
        }
        None
    }
}
