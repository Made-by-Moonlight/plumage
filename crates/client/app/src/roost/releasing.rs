use std::time::Duration;

use plumage_kernel::{CommitId, ItemName, ProjectId, Prose, UnixMillis, WorkId};

use super::keeper::Desk;
use crate::{
    Clock as _, Forge as _, ProjectApi as _, ProjectApiError, ReadCiError, ReleaseState,
    RepoSource, RoostPorts,
};

/// How long after a merge a release run is looked for, and a failed one is watched for being
/// started again.
const RELEASE_WATCH: Duration = Duration::from_hours(6);

/// How long after a merge a repo may show no release run before it is taken to have no release
/// workflow, and is not asked again.
const RELEASE_APPEARS: Duration = Duration::from_mins(20);

/// A merge whose release run is looked at until it ends well, or is told.
#[derive(Debug, Clone)]
pub(super) struct Landed {
    pub work: ItemName,
    pub source: RepoSource,
    pub commit: CommitId,
    pub since: UnixMillis,
    pub told_failed: bool,
}

enum Watch {
    Keep,
    Told,
    Done,
}

impl<P: RoostPorts> Desk<P> {
    /// Starts looking at the release run of the commit that work landed as.
    pub(super) fn watch_release(&self, work: &ItemName, source: &RepoSource, landed: &CommitId) {
        let since = self.ports.clock().now();
        let mut signs = self.signs();
        if signs.landed.iter().any(|known| &known.commit == landed) {
            return;
        }
        signs.landed.push(Landed {
            work: work.clone(),
            source: source.clone(),
            commit: landed.clone(),
            since,
            told_failed: false,
        });
    }

    /// Tells the project's chat, once, of a release run of a merged commit that failed, and again
    /// when that run was started again and passed. Nothing is said for a repo that has no release
    /// workflow. Nothing here stops the plume: what could not be read or said is tried again.
    pub(super) async fn look_at_releases(&self) {
        let now = self.ports.clock().now();
        let watched = {
            let mut signs = self.signs();
            if signs.landed.is_empty()
                || signs
                    .releases_looked_at
                    .is_some_and(|looked| now < looked.plus(self.ports.pace().pull_poll))
            {
                return;
            }
            signs.releases_looked_at = Some(now);
            std::mem::take(&mut signs.landed)
        };
        let mut kept = Vec::new();
        for mut landed in watched {
            match self.watch(&mut landed, now).await {
                Watch::Keep => kept.push(landed),
                Watch::Told => {
                    landed.told_failed = true;
                    kept.push(landed);
                }
                Watch::Done => {}
            }
        }
        self.signs().landed.extend(kept);
    }

    async fn watch(&self, landed: &mut Landed, now: UnixMillis) -> Watch {
        let run = match self
            .ports
            .forge()
            .release_at(&landed.source, &landed.commit)
            .await
        {
            Ok(Some(run)) => run,
            Ok(None) if now < landed.since.plus(RELEASE_APPEARS) => return Watch::Keep,
            Ok(None) => return Watch::Done,
            Err(
                ReadCiError::UnknownCommit(_)
                | ReadCiError::ForgeUnreachable(_)
                | ReadCiError::OutOfAllowance(_)
                | ReadCiError::Unavailable(_),
            ) => return Watch::Keep,
        };
        let expired = now >= landed.since.plus(RELEASE_WATCH);
        match run.state {
            ReleaseState::Running if expired => Watch::Done,
            ReleaseState::Running => Watch::Keep,
            ReleaseState::Failed if landed.told_failed => Self::until(expired),
            ReleaseState::Failed => {
                let said = format!(
                    "{} is merged, but its release failed, so no version came out: {}",
                    landed.work, run.url
                );
                match self.say_about(&landed.work, &said).await {
                    Said::Yes => Self::told_until(expired),
                    Said::Later => Watch::Keep,
                    Said::NowhereToSay => Watch::Done,
                }
            }
            ReleaseState::Passed if landed.told_failed => {
                let said = format!(
                    "The release of {} that failed was run again and passed, so it is put \
                     right: {}",
                    landed.work, run.url
                );
                match self.say_about(&landed.work, &said).await {
                    Said::Later => Watch::Keep,
                    Said::Yes | Said::NowhereToSay => Watch::Done,
                }
            }
            ReleaseState::Passed => Watch::Done,
        }
    }

    fn until(expired: bool) -> Watch {
        if expired { Watch::Done } else { Watch::Keep }
    }

    fn told_until(expired: bool) -> Watch {
        if expired { Watch::Done } else { Watch::Told }
    }

    async fn say_about(&self, work: &ItemName, said: &str) -> Said {
        let found = match self.thread_of(work).await {
            Ok(Some(found)) => found,
            Ok(None) => return Said::NowhereToSay,
            Err(_) => return Said::Later,
        };
        let by = self.ledger.record().setup.plume;
        let said = self
            .ports
            .projects()
            .say_in_project(&found.0, Some(&found.1), &by, &Prose::lossy(said), &[])
            .await;
        match said {
            Ok(_) => Said::Yes,
            Err(_) => Said::Later,
        }
    }

    /// The project and thread whose chat sent the work to the board.
    async fn thread_of(
        &self,
        work: &ItemName,
    ) -> Result<Option<(ProjectId, WorkId)>, ProjectApiError> {
        let projects = self.ports.projects();
        let listed = projects.list_projects(true).await?;
        for open in listed.projects {
            let id = open.project.id;
            let view = projects.read_project(&id, None, true).await?;
            let sent = view
                .ideas
                .iter()
                .find(|ideas| ideas.sent.iter().any(|item| &item.draft.name == work));
            if let Some(ideas) = sent {
                return Ok(Some((id, ideas.work.clone())));
            }
        }
        Ok(None)
    }
}

enum Said {
    Yes,
    Later,
    NowhereToSay,
}
