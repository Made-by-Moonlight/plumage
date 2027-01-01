use std::collections::BTreeSet;
use std::future::Future;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use plumage_client_app::{
    Accepted, Archival, Assignee, Clock as _, IdeaSourceView, IdeaView, OpenWork, OtherWork,
    ProjectAerie, ProjectApi, ProjectApiError, ProjectGates, ProjectIdeas, ProjectList,
    ProjectOpen, ProjectView, Proposing, Suspended, WorkBrief,
};
use plumage_kernel::{
    AerieAct, AerieKind, AerieSwitches, Awaited, BuiltDifferently, ChatFiling, ChatImage,
    ChatMessage, ChatProposal, Decision, DecisionId, DesignPreview, DesignVersion, DraftItem,
    Fault, GateChange, GateRecord, Handled, IdeaHost, IdeaLevel, ItemName, KeptDesign, Line,
    MOST_AERIE_ACTS, MergeGates, NamedWork, PlumeName, Previewed, Project, ProjectId, ProposalId,
    Prose, Recorded, ReplyHold, SentItem, Settlement, Settling, SignOff, Spec, SpecCause, SpecLine,
    SpecLineId, SpecWording, Suspension, Title, ToldBuilder, TrackerName, Work, WorkId, WorkIdeas,
    WorkRef, WorkState, WorkWait, WorkWaits,
};

use crate::FakeClock;

#[derive(Debug)]
struct State {
    clock: FakeClock,
    lease: Duration,
    projects: Vec<Project>,
    work: Vec<Work>,
    messages: Vec<(ProjectId, ChatMessage)>,
    ideas: Vec<(ProjectId, WorkIdeas)>,
    designs: Vec<(ProjectId, KeptDesign)>,
    previews: Vec<(ProjectId, DesignPreview)>,
    sign_offs: Vec<(ProjectId, SignOff)>,
    specs: Vec<(ProjectId, SpecLine)>,
    built: Vec<(ProjectId, BuiltDifferently)>,
    gates: Vec<(ProjectId, MergeGates)>,
    gate_changes: Vec<(ProjectId, GateRecord)>,
    aerie_off: Vec<(ProjectId, AerieKind)>,
    aerie_limits: Vec<(ProjectId, u32)>,
    aerie_acts: Vec<(ProjectId, AerieAct)>,
    item_projects: Vec<(ItemName, ProjectId)>,
    held_for_approval: Vec<ItemName>,
    waits: Vec<WorkWait>,
    idea_sources: Vec<(ProjectId, IdeaSourceView)>,
    idea_views: Vec<(ProjectId, IdeaView)>,
    settled: Vec<(ProjectId, WorkId, Settling)>,
    unsettled_because: Option<String>,
}

impl State {
    fn project(&self, id: &ProjectId) -> Result<&Project, ProjectApiError> {
        self.projects
            .iter()
            .find(|project| &project.id == id)
            .ok_or(ProjectApiError::UnknownProject)
    }

    fn project_mut(&mut self, id: &ProjectId) -> Result<&mut Project, ProjectApiError> {
        self.projects
            .iter_mut()
            .find(|project| &project.id == id)
            .ok_or(ProjectApiError::UnknownProject)
    }

    fn confirm_cause(
        &self,
        project: &ProjectId,
        work: &WorkId,
        cause: &SpecCause,
    ) -> Result<(), ProjectApiError> {
        let SpecCause::Agreed(decision) = cause else {
            return Ok(());
        };
        let agreed = self.ideas.iter().any(|(of, ideas)| {
            of == project
                && &ideas.work == work
                && ideas.decisions.iter().any(|known| &known.id == decision)
        });
        if agreed {
            Ok(())
        } else {
            Err(ProjectApiError::InvalidFields(vec!["cause".to_owned()]))
        }
    }

    fn known_feature(&self, feature: &WorkRef) -> Result<(), ProjectApiError> {
        self.project(&feature.project)?;
        self.work
            .iter()
            .any(|work| work.project == feature.project && work.id == feature.work)
            .then_some(())
            .ok_or(ProjectApiError::UnknownWork)
    }

    fn named_feature(&self, feature: &WorkRef) -> NamedWork {
        let label = self
            .work
            .iter()
            .find(|work| work.project == feature.project && work.id == feature.work)
            .map_or_else(
                || feature.work.to_string(),
                |work| work.label.as_str().to_owned(),
            );
        NamedWork {
            work: feature.clone(),
            label,
        }
    }

    fn work_mut(&mut self, project: &ProjectId, id: &WorkId) -> Result<&mut Work, ProjectApiError> {
        self.project(project)?;
        self.work
            .iter_mut()
            .find(|work| &work.project == project && &work.id == id)
            .ok_or(ProjectApiError::UnknownWork)
    }

    fn file(
        &mut self,
        project: &ProjectId,
        unfiled: &WorkId,
        filing: &ChatFiling,
    ) -> Result<WorkId, ProjectApiError> {
        let moved = self.work_mut(project, unfiled)?.awaited.clone();
        let ChatFiling::New(label) = filing;
        let into = (1..=u32::MAX)
            .map(|number| WorkId::from_title(label.as_str(), number))
            .find(|id| {
                self.work
                    .iter()
                    .all(|found| &found.project != project || &found.id != id)
            })
            .ok_or_else(|| ProjectApiError::InvalidFields(vec!["file_under".to_owned()]))?;
        self.work.push(Work {
            id: into.clone(),
            project: project.clone(),
            label: label.clone(),
            state: WorkState::Open,
            waiting: None,
            archived: false,
            awaited: moved,
        });
        for (owner, message) in &mut self.messages {
            if owner == project && &message.work == unfiled {
                message.work = into.clone();
            }
        }
        self.work
            .retain(|work| !(&work.project == project && &work.id == unfiled));
        Ok(into)
    }

    fn ideas_of(&self, project: &ProjectId, work: &WorkId) -> WorkIdeas {
        self.ideas
            .iter()
            .find(|(owner, ideas)| owner == project && &ideas.work == work)
            .map_or_else(|| WorkIdeas::none(work), |(_, ideas)| ideas.clone())
    }

    fn keep_ideas(&mut self, project: &ProjectId, kept: WorkIdeas) {
        let held = self
            .ideas
            .iter_mut()
            .find(|(owner, ideas)| owner == project && ideas.work == kept.work);
        match held {
            Some((_, ideas)) => *ideas = kept,
            None => self.ideas.push((project.clone(), kept)),
        }
    }

    fn proposed(
        &self,
        project: &ProjectId,
        id: &ProposalId,
    ) -> Result<(WorkId, WorkIdeas, ChatProposal), ProjectApiError> {
        let work = id.work().clone();
        self.project(project)?;
        let known = self
            .work
            .iter()
            .any(|held| &held.project == project && held.id == work);
        if !known {
            return Err(ProjectApiError::UnknownWork);
        }
        let ideas = self.ideas_of(project, &work);
        let proposal = ideas
            .proposal(id)
            .cloned()
            .ok_or(ProjectApiError::ProposalNotFound)?;
        Ok((work, ideas, proposal))
    }

    fn open_of(
        &self,
        project: &ProjectId,
        archived: bool,
        now: plumage_kernel::UnixMillis,
    ) -> Vec<OpenWork> {
        self.work
            .iter()
            .filter(|work| {
                &work.project == project
                    && work.state == WorkState::Open
                    && (archived || !work.archived)
            })
            .map(|work| {
                let thread: Vec<&ChatMessage> = self
                    .messages
                    .iter()
                    .filter(|(owner, message)| owner == project && message.work == work.id)
                    .map(|(_, message)| message)
                    .collect();
                let replies = thread.len().saturating_sub(1);
                OpenWork {
                    work: work.clone(),
                    asked: Vec::new(),
                    replies: u32::try_from(replies).unwrap_or(u32::MAX),
                    latest_reply: thread.last().filter(|_| replies > 0).copied().cloned(),
                    designer: work
                        .awaited
                        .as_ref()
                        .and_then(|awaited| awaited.hold.as_ref())
                        .filter(|hold| now < hold.until)
                        .map(|hold| hold.by.clone()),
                    awaiting_sign_off: Vec::new(),
                }
            })
            .collect()
    }

    fn brief(&self, project: &ProjectId, id: &WorkId) -> Result<WorkBrief, ProjectApiError> {
        let found = self.project(project)?;
        let work = self
            .work
            .iter()
            .find(|work| &work.project == project && &work.id == id)
            .ok_or(ProjectApiError::UnknownWork)?;
        Ok(WorkBrief {
            project: found.clone(),
            work: work.clone(),
            decisions: self.ideas_of(project, id).decisions,
            messages: self
                .messages
                .iter()
                .filter(|(owner, message)| owner == project && &message.work == id)
                .map(|(_, message)| message.clone())
                .collect(),
            items: Vec::new(),
            questions: Vec::new(),
            others: self
                .work
                .iter()
                .filter(|other| {
                    &other.project == project
                        && &other.id != id
                        && other.state == WorkState::Open
                        && !other.archived
                })
                .map(|other| OtherWork {
                    id: other.id.clone(),
                    label: other.label.clone(),
                })
                .collect(),
        })
    }

    fn waiting_since(
        work: &Work,
        plume: &PlumeName,
        now: plumage_kernel::UnixMillis,
    ) -> Option<(plumage_kernel::UnixMillis, bool)> {
        if work.archived || work.state == WorkState::Done {
            return None;
        }
        let awaited = work.awaited.as_ref()?;
        match &awaited.hold {
            Some(hold) if &hold.by == plume => Some((awaited.asked_at, true)),
            Some(hold) if hold.until > now => None,
            Some(_) | None => Some((awaited.asked_at, false)),
        }
    }
}

#[derive(Debug, Clone)]
pub struct FakeProjectApi(Arc<Mutex<State>>);

impl FakeProjectApi {
    pub fn new(clock: &FakeClock, lease: Duration) -> Self {
        Self(Arc::new(Mutex::new(State {
            clock: clock.clone(),
            lease,
            projects: Vec::new(),
            work: Vec::new(),
            messages: Vec::new(),
            ideas: Vec::new(),
            designs: Vec::new(),
            previews: Vec::new(),
            sign_offs: Vec::new(),
            specs: Vec::new(),
            built: Vec::new(),
            gates: Vec::new(),
            gate_changes: Vec::new(),
            aerie_off: Vec::new(),
            aerie_limits: Vec::new(),
            aerie_acts: Vec::new(),
            item_projects: Vec::new(),
            held_for_approval: Vec::new(),
            waits: Vec::new(),
            idea_sources: Vec::new(),
            idea_views: Vec::new(),
            settled: Vec::new(),
            unsettled_because: None,
        })))
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn add_idea(&self, project: &ProjectId, idea: IdeaView) {
        self.state().idea_views.push((project.clone(), idea));
    }

    pub fn hold_for_approval(&self, item: &ItemName) {
        self.state().held_for_approval.push(item.clone());
    }

    pub fn item_sent_by(&self, item: &ItemName, project: &ProjectId) {
        self.state()
            .item_projects
            .push((item.clone(), project.clone()));
    }

    pub fn item_sent_from(
        &self,
        project: &ProjectId,
        work: &WorkId,
        item: &ItemName,
    ) -> Result<(), ProjectApiError> {
        fn bad(error: impl std::error::Error + Send + Sync + 'static) -> ProjectApiError {
            ProjectApiError::BadResponse(Fault::new(error))
        }
        let mut state = self.state();
        state.item_projects.push((item.clone(), project.clone()));
        if state.work_mut(project, work).is_err() {
            state.work.push(Work {
                id: work.clone(),
                project: project.clone(),
                label: Title::parse("A thread").map_err(bad)?,
                state: WorkState::Open,
                waiting: None,
                archived: false,
                awaited: None,
            });
        }
        let mut ideas = state
            .ideas
            .iter()
            .find(|(owner, ideas)| owner == project && &ideas.work == work)
            .map_or_else(|| WorkIdeas::none(work), |(_, ideas)| ideas.clone());
        let at = state.clock.now();
        ideas.sent.push(SentItem {
            draft: DraftItem {
                name: item.clone(),
                title: Title::parse("A sent item").map_err(bad)?,
                decision: DecisionId::parse(&format!("{work}-d1")).map_err(bad)?,
                tags: BTreeSet::new(),
                outcome: "It is done.".parse().map_err(bad)?,
                why: None,
                repo: None,
                checks: Vec::new(),
                paths: Vec::new(),
                out_of_scope: Vec::new(),
                judge: Vec::new(),
                reads: BTreeSet::new(),
                needs: BTreeSet::new(),
                issues: BTreeSet::new(),
                priority: false,
            },
            by: PlumeName::parse("tawny").map_err(bad)?,
            at,
        });
        state.keep_ideas(project, ideas);
        Ok(())
    }

    pub fn start(&self, project: Project) {
        self.state().projects.push(project);
    }

    fn gates_of(state: &State, project: &ProjectId) -> MergeGates {
        state
            .gates
            .iter()
            .find(|(of, _)| of == project)
            .map_or_else(MergeGates::standard, |(_, gates)| gates.clone())
    }

    fn aerie_switches(state: &State, project: &ProjectId) -> AerieSwitches {
        AerieSwitches::turned_off(
            state
                .aerie_off
                .iter()
                .filter(|(of, _)| of == project)
                .map(|(_, kind)| *kind),
        )
    }

    fn gates_view(state: &State, project: &ProjectId) -> ProjectGates {
        ProjectGates {
            gates: Self::gates_of(state, project),
            changes: state
                .gate_changes
                .iter()
                .filter(|(of, _)| of == project)
                .map(|(_, record)| record.clone())
                .collect(),
        }
    }

    #[must_use]
    pub fn with_project(self, project: Project) -> Self {
        self.state().projects.push(project);
        self
    }

    pub fn settled(&self) -> Vec<(ProjectId, WorkId, Settling)> {
        self.state().settled.clone()
    }

    pub fn refuse_settling(&self, why: &str) {
        self.state().unsettled_because = Some(why.to_owned());
    }

    #[must_use]
    pub fn with_work(self, work: Work) -> Self {
        self.state().work.push(work);
        self
    }

    pub fn add_design(&self, project: &ProjectId, name: &Line, html: &str, by: &PlumeName) {
        let mut state = self.state();
        let before = state
            .designs
            .iter()
            .filter(|(of, kept)| of == project && &kept.version.name == name)
            .count();
        let version = DesignVersion {
            name: name.clone(),
            version: u32::try_from(before).map_or(u32::MAX, |count| count.saturating_add(1)),
            by: by.clone(),
            at: state.clock.now(),
        };
        state.designs.push((
            project.clone(),
            KeptDesign {
                version,
                html: html.to_owned(),
            },
        ));
    }

    pub fn previews(&self, project: &ProjectId) -> Vec<DesignPreview> {
        self.state()
            .previews
            .iter()
            .filter(|(of, _)| of == project)
            .map(|(_, kept)| kept.clone())
            .collect()
    }

    pub fn work(&self, project: &ProjectId, id: &WorkId) -> Option<Work> {
        self.state()
            .work
            .iter()
            .find(|work| &work.project == project && &work.id == id)
            .cloned()
    }
}

impl FakeProjectApi {
    fn read_project_now(
        &self,
        project: &ProjectId,
        only: Option<&WorkId>,
        archived: bool,
    ) -> Result<ProjectView, ProjectApiError> {
        let state = self.state();
        let found = state.project(project)?.clone();
        if let Some(id) = only
            && state
                .open_of(project, true, state.clock.now())
                .iter()
                .all(|open| &open.work.id != id)
        {
            return Err(ProjectApiError::UnknownWork);
        }
        Ok(ProjectView {
            now: state.clock.now(),
            project: found,
            open: state.open_of(project, archived, state.clock.now()),
            messages: state
                .messages
                .iter()
                .filter(|(owner, message)| {
                    owner == project && only.is_none_or(|id| &message.work == id)
                })
                .map(|(_, message)| message.clone())
                .collect(),
            ideas: state
                .ideas
                .iter()
                .filter(|(owner, ideas)| {
                    owner == project && only.is_none_or(|id| &ideas.work == id)
                })
                .map(|(_, ideas)| ideas.clone())
                .collect(),
        })
    }

    fn say_in_project_now(
        &self,
        project: &ProjectId,
        work: Option<&WorkId>,
        by: &PlumeName,
        text: &Prose,
        images: &[ChatImage],
    ) -> Result<ChatMessage, ProjectApiError> {
        let mut state = self.state();
        let at = state.clock.now();
        let work = &if let Some(work) = work {
            work.clone()
        } else {
            state.project(project)?;
            let id = WorkId::unfiled(at);
            state.work.push(Work {
                id: id.clone(),
                project: project.clone(),
                label: Title::parse("Not filed yet")
                    .map_err(|error| ProjectApiError::BadResponse(Fault::new(error)))?,
                state: WorkState::Open,
                waiting: None,
                archived: false,
                awaited: None,
            });
            id
        };
        let found = state.work_mut(project, work)?;
        if found.state == WorkState::Open {
            found.awaited = Some(Awaited {
                asked_at: at,
                hold: found
                    .awaited
                    .as_ref()
                    .and_then(|awaited| awaited.hold.clone()),
            });
        }
        let message = ChatMessage {
            work: work.clone(),
            by: by.clone(),
            at,
            text: text.clone(),
            images: images.to_vec(),
            told: None,
        };
        state.messages.push((project.clone(), message.clone()));
        Ok(message)
    }

    fn list_projects_now(&self, archived: bool) -> ProjectList {
        let state = self.state();
        let mut projects: Vec<ProjectOpen> = state
            .projects
            .iter()
            .map(|project| ProjectOpen {
                project: project.clone(),
                open: state.open_of(&project.id, archived, state.clock.now()),
            })
            .collect();
        projects.sort_by(|a, b| a.project.id.cmp(&b.project.id));
        ProjectList {
            now: state.clock.now(),
            projects,
        }
    }

    fn archive_work_now(
        &self,
        project: &ProjectId,
        work: &[WorkId],
    ) -> Result<Archival, ProjectApiError> {
        let mut state = self.state();
        for id in work {
            state.work_mut(project, id)?;
        }
        for id in work {
            state.work_mut(project, id)?.archived = true;
        }
        Ok(Archival::Done)
    }

    fn restore_work_now(
        &self,
        project: &ProjectId,
        work: &[WorkId],
    ) -> Result<(), ProjectApiError> {
        let mut state = self.state();
        for id in work {
            state.work_mut(project, id)?;
        }
        for id in work {
            state.work_mut(project, id)?.archived = false;
        }
        Ok(())
    }

    fn start_project_now(&self, title: &Title) -> Result<Project, ProjectApiError> {
        let mut state = self.state();
        let id = ProjectId::parse(&title.as_str().to_lowercase().replace(' ', "-"))
            .map_err(|_error| ProjectApiError::InvalidFields(vec!["title".to_owned()]))?;
        let project = Project {
            id,
            title: title.clone(),
            created_at: state.clock.now(),
            suspended: None,
        };
        state.projects.push(project.clone());
        Ok(project)
    }

    fn remove_work_now(&self, project: &ProjectId, work: &WorkId) -> Result<(), ProjectApiError> {
        let mut state = self.state();
        state.work_mut(project, work)?;
        state
            .work
            .retain(|found| !(&found.project == project && &found.id == work));
        state
            .messages
            .retain(|(owner, message)| !(owner == project && &message.work == work));
        state
            .specs
            .retain(|(owner, line)| !(owner == project && line.id.work() == work));
        state
            .built
            .retain(|(owner, note)| !(owner == project && note.line.work() == work));
        Ok(())
    }

    fn join_work_now(
        &self,
        project: &ProjectId,
        from: &WorkId,
        into: &WorkId,
    ) -> Result<(), ProjectApiError> {
        let mut state = self.state();
        state.work_mut(project, from)?;
        state.work_mut(project, into)?;
        if from == into {
            return Err(ProjectApiError::InvalidFields(vec!["into".to_owned()]));
        }
        state.waits = WorkWait::joined(&state.waits, project, from, into)
            .map_err(|error| ProjectApiError::WorkWaitLoop(error.to_string()))?;
        state
            .work
            .retain(|found| !(&found.project == project && &found.id == from));
        for (owner, message) in &mut state.messages {
            if owner == project && &message.work == from {
                message.work.clone_from(into);
            }
        }
        let moved = state
            .ideas
            .iter()
            .position(|(owner, ideas)| owner == project && &ideas.work == from)
            .map(|index| state.ideas.remove(index).1);
        if let Some(moved) = moved {
            match state
                .ideas
                .iter_mut()
                .find(|(owner, ideas)| owner == project && &ideas.work == into)
            {
                Some((_, kept)) => {
                    let own = std::mem::replace(kept, WorkIdeas::none(into));
                    *kept = own.joined(moved);
                }
                None => state
                    .ideas
                    .push((project.clone(), WorkIdeas::none(into).joined(moved))),
            }
        }
        Ok(())
    }

    fn remove_project_now(&self, project: &ProjectId) -> Result<(), ProjectApiError> {
        let mut state = self.state();
        state.project(project)?;
        state.projects.retain(|found| &found.id != project);
        state.work.retain(|found| &found.project != project);
        state.messages.retain(|(owner, _)| owner != project);
        state.specs.retain(|(owner, _)| owner != project);
        state.built.retain(|(owner, _)| owner != project);
        Ok(())
    }

    fn take_chat_reply_now(&self, plume: &PlumeName) -> Result<Option<WorkBrief>, ProjectApiError> {
        let mut state = self.state();
        let now = state.clock.now();
        let until = now.plus(state.lease);
        let taken = state
            .work
            .iter()
            .enumerate()
            .filter_map(|(index, work)| {
                let (asked_at, own) = State::waiting_since(work, plume, now)?;
                Some((!own, asked_at, work.project.clone(), work.id.clone(), index))
            })
            .min();
        let Some((_, _, project, id, index)) = taken else {
            return Ok(None);
        };
        if let Some(awaited) = state
            .work
            .get_mut(index)
            .and_then(|found| found.awaited.as_mut())
        {
            let since = match &awaited.hold {
                Some(hold) if &hold.by == plume => hold.since,
                Some(_) | None => now,
            };
            awaited.hold = Some(ReplyHold {
                by: plume.clone(),
                since,
                until,
            });
        }
        state.brief(&project, &id).map(Some)
    }

    fn keep_chat_reply_now(
        &self,
        project: &ProjectId,
        work: &WorkId,
        plume: &PlumeName,
        let_go: bool,
    ) -> Result<(), ProjectApiError> {
        let mut state = self.state();
        let until = state.clock.now().plus(state.lease);
        let found = state.work_mut(project, work)?;
        let awaited = held_by(found, plume)?;
        match (&mut awaited.hold, let_go) {
            (hold @ Some(_), true) => *hold = None,
            (Some(hold), false) => hold.until = until,
            (None, true | false) => {}
        }
        Ok(())
    }

    fn answer_chat_reply_now(
        &self,
        project: &ProjectId,
        work: &WorkId,
        plume: &PlumeName,
        text: &Prose,
        filing: Option<&ChatFiling>,
        proposing: &Proposing,
        settling: Option<&Settling>,
    ) -> Result<ChatMessage, ProjectApiError> {
        let mut state = self.state();
        let at = state.clock.now();
        held_by(state.work_mut(project, work)?, plume)?;
        if let (Some(_), Some(why)) = (settling, &state.unsettled_because) {
            return Err(ProjectApiError::NotSettled(why.clone()));
        }
        let work = &match filing {
            Some(filing) => state.file(project, work, filing)?,
            None => work.clone(),
        };
        if proposing.ruling.is_some() || !proposing.drafts.is_empty() {
            let mut ideas = state.ideas_of(project, work);
            let id = ideas.next_proposal();
            let bound = ideas.next_decision();
            let mut names = BTreeSet::new();
            for draft in &proposing.drafts {
                if draft.repo.is_none() {
                    return Err(ProjectApiError::ProposalRefused(format!(
                        "draft {} names no repo",
                        draft.name
                    )));
                }
                if !names.insert(draft.name.clone()) {
                    return Err(ProjectApiError::ProposalRefused(format!(
                        "draft {} appears twice",
                        draft.name
                    )));
                }
                let known = ideas
                    .decisions
                    .iter()
                    .any(|decision| decision.id == draft.decision);
                if proposing.ruling.is_none() && !known {
                    return Err(ProjectApiError::ProposalRefused(format!(
                        "draft {} carries out an unknown decision",
                        draft.name
                    )));
                }
            }
            let drafts = proposing
                .drafts
                .iter()
                .map(|draft| DraftItem {
                    decision: if proposing.ruling.is_some() {
                        bound.clone()
                    } else {
                        draft.decision.clone()
                    },
                    ..draft.clone()
                })
                .collect();
            ideas.proposals.push(ChatProposal {
                id,
                by: plume.clone(),
                at,
                ruling: proposing.ruling.clone(),
                drafts,
                handled: None,
            });
            state.keep_ideas(project, ideas);
        }
        let found = state.work_mut(project, work)?;
        let awaited = held_by(found, plume)?;
        let since = awaited.hold.as_ref().map_or(at, |hold| hold.since);
        if awaited.asked_at <= since {
            found.awaited = None;
        } else {
            awaited.hold = None;
        }
        let message = ChatMessage {
            work: work.clone(),
            by: plume.clone(),
            at,
            text: text.clone(),
            images: Vec::new(),
            told: settling.map(|settling| ToldBuilder {
                decided: settling.decided.clone(),
                told: settling.told.clone(),
            }),
        };
        if let Some(settling) = settling {
            state
                .settled
                .push((project.clone(), work.clone(), settling.clone()));
        }
        state.messages.push((project.clone(), message.clone()));
        Ok(message)
    }

    fn accept_chat_proposal_now(
        &self,
        project: &ProjectId,
        id: &ProposalId,
        by: &PlumeName,
    ) -> Result<Accepted, ProjectApiError> {
        let mut state = self.state();
        let at = state.clock.now();
        let (_, mut ideas, proposal) = state.proposed(project, id)?;
        match proposal.handled {
            Some(Handled {
                by: ref earlier,
                accepted: true,
                ..
            }) if earlier == by => {
                return Ok(Accepted {
                    decision: None,
                    items: Vec::new(),
                });
            }
            Some(Handled {
                by: earlier,
                accepted,
                ..
            }) => {
                return Err(ProjectApiError::ProposalHandled {
                    by: earlier,
                    accepted,
                });
            }
            None => {}
        }
        let decision = proposal.ruling.as_ref().map(|ruling| Decision {
            id: ideas.next_decision(),
            answers: None,
            first: Recorded {
                by: by.clone(),
                at,
                ruling: ruling.clone(),
            },
            edits: Vec::new(),
        });
        let carried_out: Vec<DraftItem> = proposal
            .drafts
            .iter()
            .map(|draft| DraftItem {
                decision: decision
                    .as_ref()
                    .map_or_else(|| draft.decision.clone(), |it| it.id.clone()),
                ..draft.clone()
            })
            .collect();
        let items = carried_out.iter().map(|draft| draft.name.clone()).collect();
        ideas.decisions.extend(decision.clone());
        ideas
            .sent
            .extend(carried_out.into_iter().map(|draft| SentItem {
                draft,
                by: by.clone(),
                at,
            }));
        mark_handled(&mut ideas, id, by, at, true);
        state.keep_ideas(project, ideas);
        Ok(Accepted { decision, items })
    }

    fn discard_chat_proposal_now(
        &self,
        project: &ProjectId,
        id: &ProposalId,
        by: &PlumeName,
    ) -> Result<(), ProjectApiError> {
        let mut state = self.state();
        let at = state.clock.now();
        let (_, mut ideas, proposal) = state.proposed(project, id)?;
        match proposal.handled {
            Some(Handled {
                by: ref earlier,
                accepted: false,
                ..
            }) if earlier == by => return Ok(()),
            Some(Handled {
                by: earlier,
                accepted,
                ..
            }) => {
                return Err(ProjectApiError::ProposalHandled {
                    by: earlier,
                    accepted,
                });
            }
            None => {}
        }
        mark_handled(&mut ideas, id, by, at, false);
        state.keep_ideas(project, ideas);
        Ok(())
    }

    fn read_work_brief_now(
        &self,
        project: &ProjectId,
        work: &WorkId,
    ) -> Result<WorkBrief, ProjectApiError> {
        self.state().brief(project, work)
    }
}

impl ProjectApi for FakeProjectApi {
    fn read_project(
        &self,
        project: &ProjectId,
        only: Option<&WorkId>,
        archived: bool,
    ) -> impl Future<Output = Result<ProjectView, ProjectApiError>> + Send {
        std::future::ready(self.read_project_now(project, only, archived))
    }

    fn say_in_project(
        &self,
        project: &ProjectId,
        work: Option<&WorkId>,
        by: &PlumeName,
        text: &Prose,
        images: &[ChatImage],
    ) -> impl Future<Output = Result<ChatMessage, ProjectApiError>> + Send {
        std::future::ready(self.say_in_project_now(project, work, by, text, images))
    }

    fn list_projects(
        &self,
        archived: bool,
    ) -> impl Future<Output = Result<ProjectList, ProjectApiError>> + Send {
        std::future::ready(Ok(self.list_projects_now(archived)))
    }

    fn archive_work(
        &self,
        project: &ProjectId,
        work: &[WorkId],
        _anyway: bool,
    ) -> impl Future<Output = Result<Archival, ProjectApiError>> + Send {
        std::future::ready(self.archive_work_now(project, work))
    }

    fn restore_work(
        &self,
        project: &ProjectId,
        work: &[WorkId],
    ) -> impl Future<Output = Result<(), ProjectApiError>> + Send {
        std::future::ready(self.restore_work_now(project, work))
    }

    fn start_project(
        &self,
        title: &Title,
    ) -> impl Future<Output = Result<Project, ProjectApiError>> + Send {
        std::future::ready(self.start_project_now(title))
    }

    fn remove_work(
        &self,
        project: &ProjectId,
        work: &WorkId,
    ) -> impl Future<Output = Result<(), ProjectApiError>> + Send {
        std::future::ready(self.remove_work_now(project, work))
    }

    fn join_work(
        &self,
        project: &ProjectId,
        from: &WorkId,
        into: &WorkId,
    ) -> impl Future<Output = Result<(), ProjectApiError>> + Send {
        std::future::ready(self.join_work_now(project, from, into))
    }

    fn remove_project(
        &self,
        project: &ProjectId,
    ) -> impl Future<Output = Result<(), ProjectApiError>> + Send {
        std::future::ready(self.remove_project_now(project))
    }

    fn take_chat_reply(
        &self,
        designer: &Assignee,
    ) -> impl Future<Output = Result<Option<WorkBrief>, ProjectApiError>> + Send {
        std::future::ready(self.take_chat_reply_now(&designer.plume))
    }

    fn keep_chat_reply(
        &self,
        project: &ProjectId,
        work: &WorkId,
        plume: &PlumeName,
        let_go: bool,
    ) -> impl Future<Output = Result<(), ProjectApiError>> + Send {
        std::future::ready(self.keep_chat_reply_now(project, work, plume, let_go))
    }

    fn answer_chat_reply(
        &self,
        project: &ProjectId,
        work: &WorkId,
        plume: &PlumeName,
        text: &Prose,
        filing: Option<&ChatFiling>,
        proposing: &Proposing,
        settling: Option<&Settling>,
    ) -> impl Future<Output = Result<ChatMessage, ProjectApiError>> + Send {
        std::future::ready(
            self.answer_chat_reply_now(project, work, plume, text, filing, proposing, settling),
        )
    }

    fn accept_chat_proposal(
        &self,
        project: &ProjectId,
        id: &ProposalId,
        by: &PlumeName,
    ) -> impl Future<Output = Result<Accepted, ProjectApiError>> + Send {
        std::future::ready(self.accept_chat_proposal_now(project, id, by))
    }

    fn discard_chat_proposal(
        &self,
        project: &ProjectId,
        id: &ProposalId,
        by: &PlumeName,
    ) -> impl Future<Output = Result<(), ProjectApiError>> + Send {
        std::future::ready(self.discard_chat_proposal_now(project, id, by))
    }

    fn read_work_brief(
        &self,
        project: &ProjectId,
        work: &WorkId,
    ) -> impl Future<Output = Result<WorkBrief, ProjectApiError>> + Send {
        std::future::ready(self.read_work_brief_now(project, work))
    }

    fn list_designs(
        &self,
        project: &ProjectId,
    ) -> impl Future<Output = Result<Vec<DesignVersion>, ProjectApiError>> + Send {
        let state = self.state();
        std::future::ready(state.project(project).map(|_| {
            state
                .designs
                .iter()
                .filter(|(of, _)| of == project)
                .map(|(_, kept)| kept.version.clone())
                .collect()
        }))
    }

    fn read_design(
        &self,
        project: &ProjectId,
        name: &Line,
        version: u32,
    ) -> impl Future<Output = Result<KeptDesign, ProjectApiError>> + Send {
        let state = self.state();
        std::future::ready(state.project(project).and_then(|_| {
            state
                .designs
                .iter()
                .find(|(of, kept)| {
                    of == project && &kept.version.name == name && kept.version.version == version
                })
                .map(|(_, kept)| kept.clone())
                .ok_or_else(|| ProjectApiError::InvalidFields(vec!["name".to_owned()]))
        }))
    }

    fn list_previewed(
        &self,
        project: &ProjectId,
    ) -> impl Future<Output = Result<Vec<Previewed>, ProjectApiError>> + Send {
        let state = self.state();
        std::future::ready(state.project(project).map(|_| {
            state
                .previews
                .iter()
                .filter(|(of, _)| of == project)
                .map(|(_, kept)| Previewed {
                    name: kept.name.clone(),
                    version: kept.version,
                })
                .collect()
        }))
    }

    fn read_design_preview(
        &self,
        project: &ProjectId,
        name: &Line,
        version: u32,
    ) -> impl Future<Output = Result<DesignPreview, ProjectApiError>> + Send {
        let state = self.state();
        std::future::ready(state.project(project).and_then(|_| {
            state
                .previews
                .iter()
                .find(|(of, held)| of == project && &held.name == name && held.version == version)
                .map(|(_, held)| held.clone())
                .ok_or_else(|| ProjectApiError::InvalidFields(vec!["name".to_owned()]))
        }))
    }

    fn keep_design_preview(
        &self,
        project: &ProjectId,
        preview: &DesignPreview,
    ) -> impl Future<Output = Result<(), ProjectApiError>> + Send {
        let mut state = self.state();
        let known = state.designs.iter().any(|(of, kept)| {
            of == project
                && kept.version.name == preview.name
                && kept.version.version == preview.version
        });
        let kept = state.project(project).and_then(|_| {
            if known {
                Ok(())
            } else {
                Err(ProjectApiError::InvalidFields(vec!["preview".to_owned()]))
            }
        });
        if kept.is_ok() {
            state.previews.retain(|(of, held)| {
                !(of == project && held.name == preview.name && held.version == preview.version)
            });
            state.previews.push((project.clone(), preview.clone()));
        }
        std::future::ready(kept)
    }

    fn sign_off_design(
        &self,
        project: &ProjectId,
        name: &Line,
        version: Option<u32>,
        by: &PlumeName,
    ) -> impl Future<Output = Result<SignOff, ProjectApiError>> + Send {
        let mut state = self.state();
        let signed = state.project(project).and_then(|_| {
            if by.is_acting_for() {
                return Err(ProjectApiError::NotAPerson { by: by.clone() });
            }
            let found = state
                .designs
                .iter()
                .filter(|(of, kept)| {
                    of == project
                        && &kept.version.name == name
                        && version.is_none_or(|wanted| kept.version.version == wanted)
                })
                .map(|(_, kept)| kept.version.version)
                .max()
                .ok_or_else(|| ProjectApiError::InvalidFields(vec!["name".to_owned()]))?;
            Ok(SignOff {
                name: name.clone(),
                version: found,
                by: by.clone(),
                at: state.clock.now(),
            })
        });
        if let Ok(sign_off) = &signed {
            state
                .sign_offs
                .retain(|(of, held)| !(of == project && &held.name == name));
            state.sign_offs.push((project.clone(), sign_off.clone()));
        }
        std::future::ready(signed)
    }

    fn write_spec_line(
        &self,
        project: &ProjectId,
        work: &WorkId,
        by: &PlumeName,
        text: &Line,
        cause: &SpecCause,
    ) -> impl Future<Output = Result<SpecLine, ProjectApiError>> + Send {
        let mut state = self.state();
        let written = state.work_mut(project, work).map(|_| ()).and_then(|()| {
            state.confirm_cause(project, work, cause)?;
            let number = state
                .specs
                .iter()
                .filter(|(of, line)| of == project && line.id.work() == work)
                .map(|(_, line)| line.id.number())
                .max()
                .unwrap_or(0)
                .saturating_add(1);
            Ok(SpecLine {
                id: SpecLineId::of(work, number),
                first: SpecWording {
                    by: by.clone(),
                    at: state.clock.now(),
                    text: text.clone(),
                    cause: cause.clone(),
                },
                rewrites: Vec::new(),
            })
        });
        if let Ok(line) = &written {
            state.specs.push((project.clone(), line.clone()));
        }
        std::future::ready(written)
    }

    fn rewrite_spec_line(
        &self,
        project: &ProjectId,
        line: &SpecLineId,
        by: &PlumeName,
        text: &Line,
        cause: &SpecCause,
    ) -> impl Future<Output = Result<SpecLine, ProjectApiError>> + Send {
        let mut state = self.state();
        let now = state.clock.now();
        let rewritten = state.project(project).map(|_| ()).and_then(|()| {
            state.confirm_cause(project, line.work(), cause)?;
            let held = state
                .specs
                .iter_mut()
                .find(|(of, held)| of == project && &held.id == line)
                .map(|(_, held)| held)
                .ok_or_else(|| ProjectApiError::InvalidFields(vec!["line".to_owned()]))?;
            let wording = SpecWording {
                by: by.clone(),
                at: now,
                text: text.clone(),
                cause: cause.clone(),
            };
            *held = held
                .rewritten(wording)
                .map_err(|_same| ProjectApiError::InvalidFields(vec!["text".to_owned()]))?;
            Ok(held.clone())
        });
        std::future::ready(rewritten)
    }

    fn read_spec(
        &self,
        project: &ProjectId,
        work: &WorkId,
    ) -> impl Future<Output = Result<Spec, ProjectApiError>> + Send {
        let mut state = self.state();
        let read = state.work_mut(project, work).map(|_| ()).map(|()| {
            let mut lines: Vec<SpecLine> = state
                .specs
                .iter()
                .filter(|(of, line)| of == project && line.id.work() == work)
                .map(|(_, line)| line.clone())
                .collect();
            lines.sort_by_key(|line| line.id.number());
            Spec {
                lines,
                answers: Vec::new(),
                built_differently: state
                    .built
                    .iter()
                    .filter(|(of, note)| of == project && note.line.work() == work)
                    .map(|(_, note)| note.clone())
                    .collect(),
            }
        });
        std::future::ready(read)
    }

    fn report_built_differently(
        &self,
        project: &ProjectId,
        item: &ItemName,
        by: &PlumeName,
        line: &SpecLineId,
        how: &Line,
        settled: &Settlement,
    ) -> impl Future<Output = Result<BuiltDifferently, ProjectApiError>> + Send {
        let mut state = self.state();
        let now = state.clock.now();
        let kept = state
            .work_mut(project, line.work())
            .map(|_| ())
            .and_then(|()| {
                if !state
                    .specs
                    .iter()
                    .any(|(of, held)| of == project && &held.id == line)
                {
                    return Err(ProjectApiError::InvalidFields(vec!["line".to_owned()]));
                }
                if let Settlement::Agreed(decision) = settled {
                    state.confirm_cause(
                        project,
                        line.work(),
                        &SpecCause::Agreed(decision.clone()),
                    )?;
                }
                Ok(BuiltDifferently {
                    line: line.clone(),
                    item: item.clone(),
                    by: by.clone(),
                    at: now,
                    how: how.clone(),
                    settled: settled.clone(),
                })
            });
        let kept = kept.map(|note| {
            let taken = state
                .built
                .iter()
                .find(|(of, held)| {
                    of == project && held.line == note.line && held.item == note.item
                })
                .map(|(_, held)| held.clone());
            taken.unwrap_or_else(|| {
                state.built.push((project.clone(), note.clone()));
                note
            })
        });
        std::future::ready(kept)
    }

    fn list_sign_offs(
        &self,
        project: &ProjectId,
    ) -> impl Future<Output = Result<Vec<SignOff>, ProjectApiError>> + Send {
        let state = self.state();
        std::future::ready(state.project(project).map(|_| {
            let mut found: Vec<SignOff> = state
                .sign_offs
                .iter()
                .filter(|(of, _)| of == project)
                .map(|(_, held)| held.clone())
                .collect();
            found.sort_by(|a, b| a.name.as_str().cmp(b.name.as_str()));
            found
        }))
    }

    fn add_work_wait(
        &self,
        wait: &WorkWait,
    ) -> impl Future<Output = Result<(), ProjectApiError>> + Send {
        let mut state = self.state();
        let added = state.known_feature(&wait.work).and_then(|()| {
            state.known_feature(&wait.needs)?;
            if state.waits.contains(wait) {
                return Ok(());
            }
            wait.allowed_beside(&state.waits)
                .map_err(|error| ProjectApiError::WorkWaitLoop(error.to_string()))?;
            state.waits.push(wait.clone());
            Ok(())
        });
        std::future::ready(added)
    }

    fn remove_work_wait(
        &self,
        wait: &WorkWait,
    ) -> impl Future<Output = Result<(), ProjectApiError>> + Send {
        let mut state = self.state();
        let before = state.waits.len();
        state.waits.retain(|kept| kept != wait);
        let removed = if state.waits.len() < before {
            Ok(())
        } else {
            Err(ProjectApiError::InvalidFields(vec!["needs".to_owned()]))
        };
        std::future::ready(removed)
    }

    fn connect_ideas(
        &self,
        by: &PlumeName,
        project: &ProjectId,
        host: IdeaHost,
        owner: &TrackerName,
        repo: &TrackerName,
        people: &[TrackerName],
    ) -> impl Future<Output = Result<(), ProjectApiError>> + Send {
        let mut state = self.state();
        let connected = state.project(project).map(drop).and_then(|()| {
            if by.is_acting_for() {
                Err(ProjectApiError::NotAPerson { by: by.clone() })
            } else if people.is_empty() {
                Err(ProjectApiError::InvalidFields(vec!["people".to_owned()]))
            } else {
                Ok(())
            }
        });
        if connected.is_ok() {
            let source = IdeaSourceView {
                host,
                owner: owner.clone(),
                repo: repo.clone(),
                people: people.to_vec(),
                connected_at: state.clock.now(),
            };
            state.idea_sources.retain(|(of, _)| of != project);
            state.idea_views.retain(|(of, _)| of != project);
            state.idea_sources.push((project.clone(), source));
        }
        std::future::ready(connected)
    }

    fn disconnect_ideas(
        &self,
        by: &PlumeName,
        project: &ProjectId,
    ) -> impl Future<Output = Result<(), ProjectApiError>> + Send {
        let mut state = self.state();
        let before = state.idea_sources.len();
        let done = if by.is_acting_for() {
            Err(ProjectApiError::NotAPerson { by: by.clone() })
        } else {
            state.idea_sources.retain(|(of, _)| of != project);
            state.idea_views.retain(|(of, _)| of != project);
            if state.idea_sources.len() < before {
                Ok(())
            } else {
                Err(ProjectApiError::InvalidFields(vec!["project".to_owned()]))
            }
        };
        std::future::ready(done)
    }

    fn set_idea_level(
        &self,
        by: &PlumeName,
        project: &ProjectId,
        number: u64,
        level: IdeaLevel,
    ) -> impl Future<Output = Result<(), ProjectApiError>> + Send {
        let mut state = self.state();
        let done = if by.is_acting_for() {
            Err(ProjectApiError::NotAPerson { by: by.clone() })
        } else {
            state
                .idea_views
                .iter_mut()
                .find(|(of, idea)| of == project && idea.number == number)
                .map(|(_, idea)| idea.level = level)
                .ok_or_else(|| ProjectApiError::InvalidFields(vec!["number".to_owned()]))
        };
        std::future::ready(done)
    }

    fn read_ideas(
        &self,
        project: &ProjectId,
    ) -> impl Future<Output = Result<ProjectIdeas, ProjectApiError>> + Send {
        let state = self.state();
        let read = state.project(project).map(|_| ProjectIdeas {
            source: state
                .idea_sources
                .iter()
                .find(|(of, _)| of == project)
                .map(|(_, source)| source.clone()),
            ideas: state
                .idea_views
                .iter()
                .filter(|(of, _)| of == project)
                .map(|(_, idea)| idea.clone())
                .collect(),
        });
        std::future::ready(read)
    }

    fn read_work_waits(
        &self,
        feature: &WorkRef,
    ) -> impl Future<Output = Result<WorkWaits, ProjectApiError>> + Send {
        let state = self.state();
        let read = state.known_feature(feature).map(|()| {
            let mut held = state.waits.clone();
            held.sort();
            let mut waits = WorkWaits::default();
            for link in &held {
                if &link.work == feature {
                    waits.needs.push(state.named_feature(&link.needs));
                }
                if &link.needs == feature {
                    waits.needed_by.push(state.named_feature(&link.work));
                }
            }
            waits
        });
        std::future::ready(read)
    }

    fn merge_gates(
        &self,
        project: &ProjectId,
    ) -> impl Future<Output = Result<ProjectGates, ProjectApiError>> + Send {
        let state = self.state();
        std::future::ready(
            state
                .project(project)
                .map(|_| Self::gates_view(&state, project)),
        )
    }

    fn change_merge_gates(
        &self,
        project: &ProjectId,
        change: GateChange,
        by: &PlumeName,
    ) -> impl Future<Output = Result<ProjectGates, ProjectApiError>> + Send {
        let mut state = self.state();
        let changed = state.project(project).and_then(|_| {
            Self::gates_of(&state, project)
                .changed(change.clone())
                .map_err(|_refused| ProjectApiError::InvalidFields(vec!["gate".to_owned()]))
        });
        let done = changed.map(|gates| {
            let record = GateRecord::of(&change, by.clone(), state.clock.now());
            state.gates.retain(|(of, _)| of != project);
            state.gates.push((project.clone(), gates));
            state.gate_changes.push((project.clone(), record));
            Self::gates_view(&state, project)
        });
        std::future::ready(done)
    }

    fn suspend_project(
        &self,
        project: &ProjectId,
        by: &PlumeName,
        ends_sessions: bool,
    ) -> impl Future<Output = Result<Suspended, ProjectApiError>> + Send {
        let mut state = self.state();
        let at = state.clock.now();
        let done = state.project_mut(project).map(|project| {
            let began = project.suspended.is_none();
            let suspension = project.suspended.get_or_insert_with(|| Suspension {
                by: by.clone(),
                at,
                ends_sessions,
            });
            suspension.ends_sessions |= ends_sessions;
            Suspended {
                suspension: suspension.clone(),
                began,
            }
        });
        std::future::ready(done)
    }

    fn unsuspend_project(
        &self,
        project: &ProjectId,
        _by: &PlumeName,
    ) -> impl Future<Output = Result<Option<Suspension>, ProjectApiError>> + Send {
        let mut state = self.state();
        let ended = state
            .project_mut(project)
            .map(|project| project.suspended.take());
        std::future::ready(ended)
    }

    fn read_aerie(
        &self,
        project: &ProjectId,
    ) -> impl Future<Output = Result<ProjectAerie, ProjectApiError>> + Send {
        let state = self.state();
        std::future::ready(state.project(project).map(|_| {
            ProjectAerie {
                switches: Self::aerie_switches(&state, project),
                acts: state
                    .aerie_acts
                    .iter()
                    .rev()
                    .filter(|(of, _)| of == project)
                    .map(|(_, act)| act.clone())
                    .take(MOST_AERIE_ACTS)
                    .collect(),
            }
        }))
    }

    fn set_aerie_allowed(
        &self,
        project: &ProjectId,
        kind: AerieKind,
        allowed: bool,
        by: &PlumeName,
    ) -> impl Future<Output = Result<AerieSwitches, ProjectApiError>> + Send {
        let mut state = self.state();
        let known = state.project(project).map(|_| ());
        let done = known.and_then(|()| {
            if by.is_acting_for() {
                return Err(ProjectApiError::NotAPerson { by: by.clone() });
            }
            state
                .aerie_off
                .retain(|(of, turned)| !(of == project && *turned == kind));
            if !allowed {
                state.aerie_off.push((project.clone(), kind));
            }
            Ok(Self::aerie_switches(&state, project))
        });
        std::future::ready(done)
    }

    fn set_aerie_limit(
        &self,
        project: &ProjectId,
        wakes_a_day: u32,
        by: &PlumeName,
    ) -> impl Future<Output = Result<u32, ProjectApiError>> + Send {
        let mut state = self.state();
        let known = state.project(project).map(|_| ());
        let done = known.and_then(|()| {
            if by.is_acting_for() {
                return Err(ProjectApiError::NotAPerson { by: by.clone() });
            }
            state.aerie_limits.retain(|(of, _)| of != project);
            state.aerie_limits.push((project.clone(), wakes_a_day));
            Ok(wakes_a_day)
        });
        std::future::ready(done)
    }

    fn record_aerie_act(
        &self,
        project: &ProjectId,
        act: &AerieAct,
    ) -> impl Future<Output = Result<(), ProjectApiError>> + Send {
        let mut state = self.state();
        let known = state.project(project).map(|_| ());
        let done = known.and_then(|()| {
            if Self::aerie_switches(&state, project).allows(act.kind) {
                state.aerie_acts.push((project.clone(), act.clone()));
                Ok(())
            } else {
                Err(ProjectApiError::AerieTurnedOff { kind: act.kind })
            }
        });
        std::future::ready(done)
    }

    fn item_merge_gates(
        &self,
        item: &ItemName,
    ) -> impl Future<Output = Result<MergeGates, ProjectApiError>> + Send {
        let state = self.state();
        let gates = state
            .item_projects
            .iter()
            .find(|(sent, _)| sent == item)
            .map_or_else(MergeGates::standard, |(_, project)| {
                Self::gates_of(&state, project)
            });
        let gates = if state.held_for_approval.contains(item) {
            gates.holding_everything()
        } else {
            gates
        };
        std::future::ready(Ok(gates))
    }
}

fn mark_handled(
    ideas: &mut WorkIdeas,
    id: &ProposalId,
    by: &PlumeName,
    at: plumage_kernel::UnixMillis,
    accepted: bool,
) {
    for proposal in &mut ideas.proposals {
        if &proposal.id == id {
            proposal.handled = Some(Handled {
                by: by.clone(),
                at,
                accepted,
            });
        }
    }
}

fn held_by<'w>(work: &'w mut Work, plume: &PlumeName) -> Result<&'w mut Awaited, ProjectApiError> {
    let by = work
        .awaited
        .as_ref()
        .and_then(|awaited| awaited.hold.as_ref())
        .map(|hold| hold.by.clone());
    match (by, work.awaited.as_mut()) {
        (Some(holder), Some(awaited)) if &holder == plume => Ok(awaited),
        (holder, _) => Err(ProjectApiError::NotHeld { by: holder }),
    }
}
