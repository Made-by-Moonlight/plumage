use std::collections::BTreeMap;

use plumage_client_domain::{Card, CardState};
use plumage_kernel::{BranchName, ItemName, Remark};

use super::keeper::Desk;
use super::pulling::opened;
use super::trouble::Trouble;
use crate::{Forge as _, PullState, RepoSource, RoostPorts};

struct Replaced<'a> {
    rework: &'a Card,
    source: RepoSource,
    attempts: Vec<ItemName>,
}

impl<P: RoostPorts> Desk<P> {
    /// Closes the open pull requests of work that was withdrawn, and of every attempt a merged
    /// rework replaces. Each item is looked at until its pull request has settled, and branches
    /// are left as they are.
    pub(super) async fn close_pulls_after_a_merge(&self) -> Result<(), Trouble> {
        let cards = self
            .board()
            .cards()
            .await
            .map_err(|error| Trouble::server(&error))?;
        self.close_pulls_of_withdrawn_and_replaced(&cards).await
    }

    /// Where their pull requests stand is asked of the roost's watch, all at once, so pull requests
    /// that settled before are not asked about again.
    pub(super) async fn close_pulls_of_withdrawn_and_replaced(
        &self,
        cards: &[Card],
    ) -> Result<(), Trouble> {
        let by_name: BTreeMap<&ItemName, &Card> =
            cards.iter().map(|card| (&card.name, card)).collect();
        let closed = Remark::pull_request_closed();
        let mut asks: Vec<(RepoSource, BranchName)> = Vec::new();
        let mut withdrawn: Vec<(&ItemName, RepoSource)> = Vec::new();
        let mut replaced: Vec<Replaced<'_>> = Vec::new();
        for card in cards {
            if self.signs().pulls_swept.contains(&card.name) {
                continue;
            }
            match &card.withdrawn {
                Some(withdrawal) if withdrawal.reason == closed => {}
                Some(_) => {
                    let branch = BranchName::for_item(&card.name);
                    if self.settled_source(&branch).is_some() {
                        self.signs().pulls_swept.insert(card.name.clone());
                        continue;
                    }
                    if let Some(source) = self.source_of(&card.name).await? {
                        asks.push((source.clone(), branch));
                        withdrawn.push((&card.name, source));
                    }
                }
                None if replaces_another(card) => {
                    let Some(source) = self.source_of(&card.name).await? else {
                        continue;
                    };
                    let attempts = attempts_replaced_by(card, &by_name);
                    asks.push((source.clone(), BranchName::for_item(&card.name)));
                    for attempt in &attempts {
                        asks.push((source.clone(), BranchName::for_item(attempt)));
                    }
                    replaced.push(Replaced {
                        rework: card,
                        source,
                        attempts,
                    });
                }
                None => {}
            }
        }
        if asks.is_empty() {
            return Ok(());
        }
        let looks = self.pull_looks(&asks).await?;
        let state_of = |source: &RepoSource, work: &ItemName| {
            looks
                .get(&(source.name.clone(), BranchName::for_item(work)))
                .map(|look| look.state)
        };
        for (work, source) in withdrawn {
            let Some(state) = state_of(&source, work) else {
                continue;
            };
            if state == PullState::Open {
                let comment = format!("Plumage closed this because {work} was withdrawn.");
                self.close_pull(&source, work, &comment).await?;
            }
            self.signs().pulls_swept.insert(work.clone());
        }
        for one in replaced {
            let rework = &one.rework.name;
            match state_of(&one.source, rework) {
                None | Some(PullState::Open | PullState::Missing) => continue,
                Some(PullState::Closed) => {}
                Some(PullState::Merged) => {
                    let comment =
                        format!("Plumage closed this because {rework} replaces it and was merged.");
                    for attempt in &one.attempts {
                        match state_of(&one.source, attempt) {
                            Some(PullState::Open) | None => {
                                self.close_pull(&one.source, attempt, &comment).await?;
                            }
                            Some(PullState::Merged | PullState::Closed | PullState::Missing) => {}
                        }
                        self.merge_settled(attempt).await?;
                    }
                }
            }
            self.signs().pulls_swept.insert(rework.clone());
        }
        Ok(())
    }

    /// Whether a later version of the work has had its pull request merged, so that a closed
    /// pull request of this one was Plumage's doing and not a person giving up.
    pub(super) async fn replaced_by_a_merged_version(
        &self,
        work: &ItemName,
        cards: &[Card],
    ) -> Result<bool, Trouble> {
        let mut asks: Vec<(RepoSource, BranchName)> = Vec::new();
        for later in later_versions(work, cards) {
            if later.withdrawn.is_some() || !matches!(later.state, CardState::Done { .. }) {
                continue;
            }
            if let Some(source) = self.source_of(&later.name).await? {
                asks.push((source, BranchName::for_item(&later.name)));
            }
        }
        if asks.is_empty() {
            return Ok(false);
        }
        let looks = self.pull_looks(&asks).await?;
        Ok(looks.values().any(|look| look.state == PullState::Merged))
    }

    async fn close_pull(
        &self,
        source: &RepoSource,
        work: &ItemName,
        comment: &str,
    ) -> Result<(), Trouble> {
        self.ports
            .forge()
            .close(source, &BranchName::for_item(work), comment)
            .await
            .map_err(opened)
    }

    pub(super) async fn source_of(&self, work: &ItemName) -> Result<Option<RepoSource>, Trouble> {
        let item = self.read(work).await?;
        let Some(repo) = item.brief.repo else {
            return Ok(None);
        };
        let Ok(source) = self.source(&repo) else {
            return Ok(None);
        };
        Ok(Some(source))
    }
}

fn replaces_another(card: &Card) -> bool {
    card.reworks.is_some() && matches!(card.state, CardState::Done { .. })
}

fn attempts_replaced_by(rework: &Card, by_name: &BTreeMap<&ItemName, &Card>) -> Vec<ItemName> {
    let mut attempt = rework.reworks.clone();
    let mut seen = vec![rework.name.clone()];
    let mut replaced = Vec::new();
    while let Some(named) = attempt {
        let judged = work_judged_by(&named, by_name);
        if seen.contains(&judged) {
            break;
        }
        attempt = by_name.get(&judged).and_then(|card| card.reworks.clone());
        seen.push(judged.clone());
        replaced.push(judged);
    }
    replaced
}

fn work_judged_by(named: &ItemName, by_name: &BTreeMap<&ItemName, &Card>) -> ItemName {
    by_name
        .get(named)
        .and_then(|card| card.verifies.clone())
        .unwrap_or_else(|| named.clone())
}

fn later_versions<'a>(work: &ItemName, cards: &'a [Card]) -> Vec<&'a Card> {
    let mut judging: Vec<&ItemName> = vec![work];
    judging.extend(
        cards
            .iter()
            .filter(|card| card.verifies.as_ref() == Some(work))
            .map(|card| &card.name),
    );
    let mut later: Vec<&Card> = Vec::new();
    let mut grew = true;
    while grew {
        grew = false;
        for card in cards {
            let follows = card
                .reworks
                .as_ref()
                .is_some_and(|before| judging.contains(&before));
            if follows && !later.iter().any(|seen| seen.name == card.name) {
                later.push(card);
                judging.push(&card.name);
                judging.extend(
                    cards
                        .iter()
                        .filter(|check| check.verifies.as_ref() == Some(&card.name))
                        .map(|check| &check.name),
                );
                grew = true;
            }
        }
    }
    later
}
