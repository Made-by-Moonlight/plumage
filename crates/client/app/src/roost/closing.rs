use std::collections::BTreeMap;

use plumage_client_domain::{Card, CardState};
use plumage_kernel::{BranchName, ItemName, Remark};

use super::keeper::Keeper;
use super::pulling::opened;
use super::trouble::Trouble;
use crate::{Forge as _, PullState, RepoSource, RoostPorts};

impl<P: RoostPorts> Keeper<P> {
    /// Closes the open pull requests of work that was withdrawn, and of every attempt a merged
    /// rework replaces. Each item is looked at until its pull request has settled, and branches
    /// are left as they are.
    pub(super) async fn close_pulls_after_a_merge(&mut self) -> Result<(), Trouble> {
        let cards = self
            .board()
            .cards()
            .await
            .map_err(|error| Trouble::server(&error))?;
        self.close_pulls_of_withdrawn_and_replaced(&cards).await
    }

    pub(super) async fn close_pulls_of_withdrawn_and_replaced(
        &mut self,
        cards: &[Card],
    ) -> Result<(), Trouble> {
        let by_name: BTreeMap<&ItemName, &Card> =
            cards.iter().map(|card| (&card.name, card)).collect();
        let closed = Remark::pull_request_closed();
        for card in cards {
            if self.pulls_swept.contains(&card.name) {
                continue;
            }
            match &card.withdrawn {
                Some(withdrawal) if withdrawal.reason == closed => {}
                Some(_) => self.close_withdrawn(&card.name).await?,
                None if replaces_another(card) => self.close_replaced(card, &by_name).await?,
                None => {}
            }
        }
        Ok(())
    }

    async fn close_withdrawn(&mut self, work: &ItemName) -> Result<(), Trouble> {
        let Some(source) = self.source_of(work).await? else {
            return Ok(());
        };
        let comment = format!("Plumage closed this pull request because {work} was withdrawn.");
        self.close_pull(&source, work, &comment).await?;
        self.pulls_swept.insert(work.clone());
        Ok(())
    }

    async fn close_replaced(
        &mut self,
        rework: &Card,
        by_name: &BTreeMap<&ItemName, &Card>,
    ) -> Result<(), Trouble> {
        let Some(source) = self.source_of(&rework.name).await? else {
            return Ok(());
        };
        let state = self
            .ports
            .forge()
            .pull_state(&source, &BranchName::for_item(&rework.name))
            .await
            .map_err(opened)?;
        match state {
            PullState::Open | PullState::Missing => return Ok(()),
            PullState::Closed => {}
            PullState::Merged => {
                let comment = format!(
                    "Plumage closed this pull request because {} replaces it and was merged.",
                    rework.name
                );
                let mut attempt = rework.reworks.clone();
                let mut seen = vec![rework.name.clone()];
                while let Some(named) = attempt {
                    let replaced = work_judged_by(&named, by_name);
                    if seen.contains(&replaced) {
                        break;
                    }
                    self.close_pull(&source, &replaced, &comment).await?;
                    attempt = by_name.get(&replaced).and_then(|card| card.reworks.clone());
                    seen.push(replaced);
                }
            }
        }
        self.pulls_swept.insert(rework.name.clone());
        Ok(())
    }

    /// Whether a later version of the work has had its pull request merged, so that a closed
    /// pull request of this one was Plumage's doing and not a person giving up.
    pub(super) async fn replaced_by_a_merged_version(
        &self,
        work: &ItemName,
        cards: &[Card],
    ) -> Result<bool, Trouble> {
        for later in later_versions(work, cards) {
            if later.merge_wait.is_some()
                || later.withdrawn.is_some()
                || !matches!(later.state, CardState::Done { .. })
            {
                continue;
            }
            let Some(source) = self.source_of(&later.name).await? else {
                continue;
            };
            let state = self
                .ports
                .forge()
                .pull_state(&source, &BranchName::for_item(&later.name))
                .await
                .map_err(opened)?;
            if state == PullState::Merged {
                return Ok(true);
            }
        }
        Ok(false)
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

    async fn source_of(&self, work: &ItemName) -> Result<Option<RepoSource>, Trouble> {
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
    card.reworks.is_some()
        && card.merge_wait.is_none()
        && matches!(card.state, CardState::Done { .. })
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
