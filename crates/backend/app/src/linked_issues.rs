use std::collections::BTreeSet;

use plumage_backend_domain::{Item, Task};
use plumage_kernel::{Fault, IdeaHost, IdeaSource, IssueRef};

use crate::{IdeaStore, ItemStore, ItemStoreError, TrackedIssue, Tracker, TrackerError};

/// One issue an item links, as the tracker answered when it was read.
#[derive(Debug)]
pub struct LinkedIssue {
    pub issue: IssueRef,
    pub read: Result<TrackedIssue, TrackerError>,
}

#[derive(Debug, thiserror::Error)]
pub enum ReadLinkedIssuesError {
    #[error("the board is unavailable")]
    Unavailable(#[source] Fault),
}

/// Reads the current text of every issue an item links, for a plume that has just been given it.
/// The decision counts when it is a link to an issue. A verification also gets the issues of the work it
/// verifies, and a rework those of the work it reworks. An issue the tracker cannot give
/// is reported beside the others rather than failing the read. An issue of a repo a project takes
/// its ideas from is never read from the tracker: only the text a person wrote or approved is
/// given, and an issue with no such text is reported as not accessible, so what a stranger wrote or
/// edited never reaches a plume.
pub struct ReadLinkedIssues<'a, S, T> {
    pub store: &'a S,
    pub tracker: &'a T,
}

impl<S: ItemStore + IdeaStore, T: Tracker> ReadLinkedIssues<'_, S, T> {
    pub async fn run(&self, item: &Item) -> Result<Vec<LinkedIssue>, ReadLinkedIssuesError> {
        let mut issues = BTreeSet::new();
        let mut seen = BTreeSet::new();
        let mut next = Some(item.clone());
        while let Some(current) = next.take() {
            if !seen.insert(current.name.clone()) {
                break;
            }
            issues.extend(current.links.issues.iter().cloned());
            issues.extend(
                current
                    .links
                    .decision
                    .iter()
                    .flat_map(|decision| IssueRef::parse(decision.as_str())),
            );
            let origin = match &current.task {
                Task::Verify(work) => Some(work.clone()),
                Task::Work => current.links.reworks.clone(),
            };
            if let Some(origin) = origin {
                next = self
                    .store
                    .get(&origin)
                    .await
                    .map_err(|ItemStoreError::Unavailable(fault)| {
                        ReadLinkedIssuesError::Unavailable(fault)
                    })?
                    .map(|stored| stored.item);
            }
        }
        let mut read = Vec::with_capacity(issues.len());
        let sources: Vec<IdeaSource> = if issues.is_empty() {
            Vec::new()
        } else {
            self.store
                .idea_sources()
                .await
                .map_err(|ItemStoreError::Unavailable(fault)| {
                    ReadLinkedIssuesError::Unavailable(fault)
                })?
                .into_iter()
                .map(|(source, _)| source)
                .collect()
        };
        for issue in issues {
            let outcome = match idea_sources_of(&issue, &sources) {
                Some((found, number)) => self.vouched(&found, number).await?,
                None => self.tracker.read(&issue).await,
            };
            read.push(LinkedIssue {
                issue,
                read: outcome,
            });
        }
        Ok(read)
    }
}

fn idea_sources_of<'a>(
    issue: &IssueRef,
    sources: &'a [IdeaSource],
) -> Option<(Vec<&'a IdeaSource>, u64)> {
    let (found, number): (Vec<&IdeaSource>, u64) = match issue {
        IssueRef::GitHub {
            owner,
            repo,
            number,
        } => (
            sources
                .iter()
                .filter(|source| {
                    source.host == IdeaHost::GitHub
                        && source.owner.as_str().eq_ignore_ascii_case(owner)
                        && source.repo.as_str().eq_ignore_ascii_case(repo)
                })
                .collect(),
            *number,
        ),
        IssueRef::GitLab { project, number } => (
            sources
                .iter()
                .filter(|source| {
                    source.host == IdeaHost::GitLab
                        && format!("{}/{}", source.owner, source.repo).eq_ignore_ascii_case(project)
                })
                .collect(),
            *number,
        ),
        IssueRef::Linear { team, number, .. } => (
            sources
                .iter()
                .filter(|source| {
                    source.host == IdeaHost::Linear
                        && source.owner.as_str().eq_ignore_ascii_case(team)
                })
                .collect(),
            *number,
        ),
    };
    (!found.is_empty()).then_some((found, number))
}

impl<S: ItemStore + IdeaStore, T: Tracker> ReadLinkedIssues<'_, S, T> {
    async fn vouched(
        &self,
        sources: &[&IdeaSource],
        number: u64,
    ) -> Result<Result<TrackedIssue, TrackerError>, ReadLinkedIssuesError> {
        for source in sources {
            let ideas = self.store.ideas(&source.project).await.map_err(
                |ItemStoreError::Unavailable(fault)| ReadLinkedIssuesError::Unavailable(fault),
            )?;
            let text = ideas
                .into_iter()
                .find(|idea| idea.number == number)
                .and_then(|idea| idea.vouched);
            if let Some(text) = text {
                return Ok(Ok(TrackedIssue {
                    title: text.title,
                    body: text.body,
                    state: "open".to_owned(),
                }));
            }
        }
        Ok(Err(TrackerError::NoAccess))
    }
}
