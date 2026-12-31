use std::collections::{BTreeMap, BTreeSet};

use plumage_client_domain::{AerieView, Card, Home, ItemDetail, Thread, UnderWay};
use plumage_kernel::{
    DesignWait, Fault, ItemKind, MergeGates, ProjectId, Spec, SpecCause, UnixMillis,
};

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
/// project they belong to. Features of no project are grouped last.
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
        let gates = self.gates(&homes, &snapshot.cards).await;
        let rewrites = self.rewrites(&snapshot.cards).await;
        let mut shown = UnderWay::of(
            &snapshot.cards,
            &details,
            &homes,
            &unsigned,
            &gates,
            &rewrites,
            snapshot.now,
        );
        for project in &mut shown.projects {
            let Some(home) = &project.home else {
                continue;
            };
            if let Ok(kept) = self.projects.read_aerie(&home.id).await {
                project.aerie = Some(AerieView::of(&kept.switches, &kept.acts, snapshot.now));
            }
            if project.features.is_empty() {
                project.planned = self.planned(&home.id).await;
            }
        }
        Ok(shown)
    }

    async fn planned(&self, project: &ProjectId) -> Option<usize> {
        let read = match self.projects.read_ideas(project).await {
            Ok(read) => read,
            Err(_unread) => return None,
        };
        if read.source.is_none() {
            return Some(0);
        }
        Some(
            read.ideas
                .iter()
                .filter(|idea| !idea.held && !idea.title.is_empty())
                .count(),
        )
    }

    async fn rewrites(&self, cards: &[Card]) -> BTreeMap<Thread, Vec<UnixMillis>> {
        let threads: BTreeSet<Thread> = cards.iter().filter_map(Thread::of).collect();
        let mut rewrites = BTreeMap::new();
        for thread in threads {
            if let Ok(spec) = self.projects.read_spec(&thread.project, &thread.work).await {
                rewrites.insert(thread, spec_changed_at(&spec));
            }
        }
        rewrites
    }

    async fn gates(
        &self,
        homes: &BTreeMap<ProjectId, Home>,
        cards: &[Card],
    ) -> BTreeMap<ProjectId, MergeGates> {
        let used: BTreeSet<&ProjectId> = cards
            .iter()
            .filter_map(|card| card.project.as_ref())
            .collect();
        let mut gates = BTreeMap::new();
        for id in homes.keys().filter(|id| used.contains(id)) {
            if let Ok(kept) = self.projects.merge_gates(id).await {
                gates.insert(id.clone(), kept.gates);
            }
        }
        gates
    }

    pub(crate) async fn homes(&self) -> (BTreeMap<ProjectId, Home>, BTreeMap<DesignWait, u32>) {
        let mut homes = BTreeMap::new();
        let mut unsigned = BTreeMap::new();
        if let Ok(listed) = self.projects.list_projects(true).await {
            for open in listed.projects {
                for version in open.open.iter().flat_map(|work| &work.awaiting_sign_off) {
                    unsigned.insert(
                        DesignWait {
                            project: open.project.id.clone(),
                            name: version.name.clone(),
                        },
                        version.version,
                    );
                }
                homes.insert(
                    open.project.id.clone(),
                    Home {
                        id: open.project.id.clone(),
                        title: open.project.title.as_str().to_owned(),
                        suspended_at: open.project.suspended.as_ref().map(|held| held.at),
                    },
                );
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

fn spec_changed_at(spec: &Spec) -> Vec<UnixMillis> {
    spec.lines
        .iter()
        .flat_map(|line| {
            let added = match line.first.cause {
                SpecCause::Agreed(_) => None,
                SpecCause::Answered(_) | SpecCause::FailedCheck(_) => Some(line.first.at),
            };
            added
                .into_iter()
                .chain(line.rewrites.iter().map(|wording| wording.at))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use plumage_kernel::{
        DecisionId, ItemName, Line, PlumeName, QuestionId, Spec, SpecCause, SpecLine, SpecLineId,
        SpecWording, UnixMillis, WorkId,
    };

    use super::spec_changed_at;

    fn wording(at: i64, text: &str, cause: SpecCause) -> SpecWording {
        SpecWording {
            by: PlumeName::parse("kite").unwrap(),
            at: UnixMillis::new(at),
            text: Line::parse(text).unwrap(),
            cause,
        }
    }

    fn spec(lines: Vec<SpecLine>) -> Spec {
        Spec {
            lines,
            answers: Vec::new(),
            built_differently: Vec::new(),
        }
    }

    #[test]
    fn the_first_agreed_wording_is_no_change() {
        let work = WorkId::parse("tokens").unwrap();
        let line = SpecLine {
            id: SpecLineId::of(&work, 1),
            first: wording(
                10,
                "Tokens live a day.",
                SpecCause::Agreed(DecisionId::of(&work, 1)),
            ),
            rewrites: Vec::new(),
        };
        assert_eq!(spec_changed_at(&spec(vec![line])), Vec::<UnixMillis>::new());
    }

    #[test]
    fn a_line_added_by_an_answer_or_a_failed_check_is_a_change() {
        let work = WorkId::parse("tokens").unwrap();
        let item = ItemName::parse("tokens").unwrap();
        let answered = SpecLine {
            id: SpecLineId::of(&work, 1),
            first: wording(
                20,
                "Rotate at midnight.",
                SpecCause::Answered(QuestionId::of(&item, 1)),
            ),
            rewrites: Vec::new(),
        };
        let failed = SpecLine {
            id: SpecLineId::of(&work, 2),
            first: wording(30, "Refuse stale tokens.", SpecCause::FailedCheck(item)),
            rewrites: Vec::new(),
        };
        assert_eq!(
            spec_changed_at(&spec(vec![answered, failed])),
            vec![UnixMillis::new(20), UnixMillis::new(30)]
        );
    }

    #[test]
    fn a_rewrite_is_a_change_beside_the_agreed_first_wording() {
        let work = WorkId::parse("tokens").unwrap();
        let line = SpecLine {
            id: SpecLineId::of(&work, 1),
            first: wording(
                10,
                "Tokens live a day.",
                SpecCause::Agreed(DecisionId::of(&work, 1)),
            ),
            rewrites: vec![wording(
                40,
                "Tokens live an hour.",
                SpecCause::Agreed(DecisionId::of(&work, 2)),
            )],
        };
        assert_eq!(
            spec_changed_at(&spec(vec![line])),
            vec![UnixMillis::new(40)]
        );
    }
}
