use std::sync::{Arc, Mutex, PoisonError};

use plumage_kernel::{PlumeName, RepoName, UnixMillis};

use super::pace::Backoff;
use super::roster::Known;
use super::signal::{Asks, Order, race};
use super::sweeping::tidy;
use crate::repo_check::missing_in;
use crate::{
    Clock as _, Freshness, Place, Reading, ReadingOrder, RemoteAddress, RepoProblem, RoostPorts,
    Workspaces as _,
};

const WATCHER: &str = "remote-watch";

struct Try {
    remote: RemoteAddress,
    due: UnixMillis,
    waits: Backoff,
}

/// Looks after the remotes plumes were refused by, whether or not any plume is idle: each one is
/// tried again after a growing wait, and taken off the roost's list of cut-off remotes once it
/// answers. Nothing else takes one off. It also looks at every repo of the roost, at the longest
/// wait between tries, or on a growing wait from the first to that longest one while a remote
/// cannot be reached at all. It keeps what is missing in each so that a repo that stopped being
/// usable is said once in the roost's advice and gone from it when it is usable again. Run it
/// beside the keepers.
pub struct Watcher<P: RoostPorts> {
    ports: Arc<P>,
    known: Arc<Mutex<Known<P>>>,
    asks: Arc<Asks>,
    tries: Vec<Try>,
    next_look_at_repos: UnixMillis,
    look_waits: Backoff,
    next_sweep: UnixMillis,
}

impl<P: RoostPorts> Watcher<P> {
    pub(super) fn new(ports: Arc<P>, known: Arc<Mutex<Known<P>>>, asks: Arc<Asks>) -> Self {
        let look_waits = Backoff::new(ports.pace().retry);
        Self {
            ports,
            known,
            asks,
            tries: Vec::new(),
            next_look_at_repos: UnixMillis::new(0),
            look_waits,
            next_sweep: UnixMillis::new(0),
        }
    }

    /// Returns when the roost is stopped.
    pub async fn run(mut self) {
        let look = self.ports.pace().ask.0;
        while self.asks.order() != Order::Stop {
            self.try_the_due().await;
            self.look_at_repos().await;
            self.sweep_when_due().await;
            let asked = self.asks.anything_asked(Order::Run);
            race(self.ports.clock().sleep(look), asked).await;
        }
    }

    async fn try_the_due(&mut self) {
        let now = self.ports.clock().now();
        self.follow_the_roost(now);
        let due: Vec<RemoteAddress> = self
            .tries
            .iter()
            .filter(|one| one.due <= now)
            .map(|one| one.remote.clone())
            .collect();
        for remote in due {
            let answered = self.answers(&remote).await;
            let mut known = self.known.lock().unwrap_or_else(PoisonError::into_inner);
            if answered {
                known.reached(&remote);
                self.tries.retain(|one| one.remote != remote);
            } else if let Some(one) = self.tries.iter_mut().find(|one| one.remote == remote) {
                one.due = now.plus(one.waits.step());
            }
        }
    }

    async fn sweep_when_due(&mut self) {
        let now = self.ports.clock().now();
        if now < self.next_sweep {
            return;
        }
        self.next_sweep = now.plus(self.ports.pace().disk.sweep_every);
        drop(tidy(&*self.ports, &self.known, None).await);
    }

    async fn look_at_repos(&mut self) {
        let now = self.ports.clock().now();
        if now < self.next_look_at_repos {
            return;
        }
        let repos = {
            let mut known = self.known.lock().unwrap_or_else(PoisonError::into_inner);
            let kept: Vec<RepoName> = known.repos.iter().map(|one| one.name.clone()).collect();
            known.unusable.retain(|name, _| kept.contains(name));
            known.repos.clone()
        };
        let mut waiting_for_network = false;
        for repo in repos {
            let Ok(found) = missing_in(&*self.ports, &repo, None).await else {
                continue;
            };
            waiting_for_network |= found.iter().any(RepoProblem::is_no_connection);
            let mut known = self.known.lock().unwrap_or_else(PoisonError::into_inner);
            if found.is_empty() {
                known.unusable.remove(&repo.name);
            } else {
                known.unusable.insert(repo.name.clone(), found);
            }
        }
        self.next_look_at_repos = if waiting_for_network {
            now.plus(self.look_waits.step())
        } else {
            self.look_waits.reset();
            now.plus(self.ports.pace().retry.1)
        };
    }

    fn follow_the_roost(&mut self, now: UnixMillis) {
        let known = self.known.lock().unwrap_or_else(PoisonError::into_inner);
        self.tries.retain(|one| known.cut_off.contains(&one.remote));
        for remote in &known.cut_off {
            if !self.tries.iter().any(|one| one.remote == *remote) {
                let mut waits = Backoff::new(self.ports.pace().retry);
                let due = now.plus(waits.step());
                self.tries.push(Try {
                    remote: remote.clone(),
                    due,
                    waits,
                });
            }
        }
    }

    async fn answers(&self, remote: &RemoteAddress) -> bool {
        let source = {
            let known = self.known.lock().unwrap_or_else(PoisonError::into_inner);
            known
                .repos
                .iter()
                .find(|one| one.remote == *remote)
                .cloned()
        };
        let Some(repo) = source else {
            return true;
        };
        let Ok(plume) = PlumeName::parse(WATCHER) else {
            return false;
        };
        let place = Place {
            plume: plume.clone(),
            repo: repo.name.clone(),
        };
        let opened = self
            .ports
            .workspaces()
            .open_reading(&ReadingOrder {
                plume,
                repo,
                pictures: Vec::new(),
            })
            .await;
        drop(self.ports.workspaces().close_checkout(&place).await);
        drop(self.ports.workspaces().close_reads(&place).await);
        matches!(
            opened,
            Ok(Reading {
                freshness: Freshness::Latest,
                ..
            })
        )
    }
}
