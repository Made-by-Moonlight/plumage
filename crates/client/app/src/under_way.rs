use std::collections::BTreeMap;

use plumage_client_domain::{Home, ItemDetail, UnderWay};
use plumage_kernel::{DesignWait, Fault, ItemKind, MergeGates, ProjectId, UnixMillis, WorkId};

use crate::atlas::{Trouble, board_trouble};
use crate::{BoardApi, BoardApiError, ProjectApi};

/// Loading what is under way failed.
#[derive(Debug, thiserror::Error)]
pub enum LoadUnderWayError {
    #[error("could not reach the server")]
    ServerUnreachable(#[source] Fault),
    #[error("the server cannot reach its board")]
    BoardUnavailable,
    #[error("the server answered in a way this client does not understand")]
    ServerMisbehaved(#[source] Option<Fault>),
}

/// The Work screen's Under way view: the board's features as one timeline each, grouped under the
/// project whose chat they came from. Features whose project is not known are grouped last.
pub struct UnderWayActions<'a, B, P> {
    pub board: &'a B,
    pub projects: &'a P,
}

impl<B: BoardApi, P: ProjectApi> UnderWayActions<'_, B, P> {
    pub async fn load(&self) -> Result<UnderWay, LoadUnderWayError> {
        let snapshot = self.board.snapshot().await.map_err(failed)?;
        let mut details: Vec<ItemDetail> = Vec::new();
        for card in &snapshot.cards {
            if card.kind != ItemKind::Work || card.reworks.is_some() {
                continue;
            }
            match self.board.detail(&card.name).await {
                Ok(detail) => details.push(detail),
                Err(BoardApiError::NotFound) => {}
                Err(error) => return Err(failed(error)),
            }
        }
        let (homes, unsigned) = self.homes().await;
        let gates = self.gates(&homes).await;
        let rewrites = self.rewrites(&homes).await;
        Ok(UnderWay::of(
            &snapshot.cards,
            &details,
            &homes,
            &unsigned,
            &gates,
            &rewrites,
            snapshot.now,
        ))
    }

    async fn rewrites(&self, homes: &BTreeMap<WorkId, Home>) -> BTreeMap<WorkId, Vec<UnixMillis>> {
        let mut rewrites = BTreeMap::new();
        for (work, home) in homes {
            if let Ok(spec) = self.projects.read_spec(&home.id, work).await {
                let at = spec
                    .lines
                    .iter()
                    .flat_map(|line| line.rewrites.iter().map(|wording| wording.at))
                    .collect();
                rewrites.insert(work.clone(), at);
            }
        }
        rewrites
    }

    async fn gates(&self, homes: &BTreeMap<WorkId, Home>) -> BTreeMap<ProjectId, MergeGates> {
        let mut gates = BTreeMap::new();
        for home in homes.values() {
            if gates.contains_key(&home.id) {
                continue;
            }
            if let Ok(kept) = self.projects.merge_gates(&home.id).await {
                gates.insert(home.id.clone(), kept.gates);
            }
        }
        gates
    }

    async fn homes(&self) -> (BTreeMap<WorkId, Home>, BTreeMap<DesignWait, u32>) {
        let mut homes = BTreeMap::new();
        let mut unsigned = BTreeMap::new();
        if let Ok(listed) = self.projects.list_projects(true).await {
            for open in listed.projects {
                for work in open.open {
                    for version in &work.awaiting_sign_off {
                        unsigned.insert(
                            DesignWait {
                                project: open.project.id.clone(),
                                name: version.name.clone(),
                            },
                            version.version,
                        );
                    }
                    homes.insert(
                        work.work.id,
                        Home {
                            id: open.project.id.clone(),
                            title: open.project.title.as_str().to_owned(),
                        },
                    );
                }
            }
        }
        (homes, unsigned)
    }
}

fn failed(error: BoardApiError) -> LoadUnderWayError {
    match board_trouble(error) {
        Trouble::Unreachable(fault) => LoadUnderWayError::ServerUnreachable(fault),
        Trouble::Unavailable => LoadUnderWayError::BoardUnavailable,
        Trouble::Misbehaved(fault) => LoadUnderWayError::ServerMisbehaved(fault),
    }
}
