mod command;
mod pages;
#[cfg(test)]
mod tests;

use std::path::PathBuf;

use plumage_backend_app::{
    Author, Brain, BrainStore, BrainStoreError, Clock, Edit, Freshness, Overlap, Written,
};
use plumage_backend_domain::{Entry, settle};
use plumage_kernel::{EntryName, UnixMillis};
use tokio::sync::Mutex;

use crate::command::{Git, Outcome, Trouble};

const MOST_ATTEMPTS: usize = 5;
const SYNCED_AT: &str = "plumage-synced-at";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitBrainPlace {
    pub dir: PathBuf,
    pub remote: String,
    pub branch: String,
}

#[derive(Debug)]
pub struct GitBrain<C> {
    place: GitBrainPlace,
    clock: C,
    git: Git,
    working: Mutex<()>,
}

impl<C: Clock> GitBrain<C> {
    pub fn new(place: GitBrainPlace, clock: C) -> Self {
        Self {
            git: Git::new(place.dir.clone()),
            place,
            clock,
            working: Mutex::new(()),
        }
    }

    fn synced_file(&self) -> PathBuf {
        self.place.dir.join(".git").join(SYNCED_AT)
    }

    async fn freshness(&self) -> Freshness {
        match tokio::fs::read_to_string(self.synced_file()).await {
            Ok(text) => text.trim().parse().map_or(Freshness::NeverSynced, |at| {
                Freshness::Synced(UnixMillis::new(at))
            }),
            Err(_) => Freshness::NeverSynced,
        }
    }

    async fn reached_remote(&self) -> Result<Freshness, BrainStoreError> {
        let now = self.clock.now();
        let file = self.synced_file();
        tokio::fs::write(&file, now.get().to_string())
            .await
            .map_err(|error| Trouble::io("record the sync in", &file, error).unavailable())?;
        Ok(Freshness::Synced(now))
    }

    async fn cloned(&self) -> bool {
        tokio::fs::try_exists(self.place.dir.join(".git"))
            .await
            .unwrap_or(false)
    }

    async fn bring_up_to_date(&self) -> Result<Freshness, BrainStoreError> {
        if !self.cloned().await {
            self.git.clone_from(&self.place).await?;
            return self.reached_remote().await;
        }
        self.git.fetch(&self.place).await?;
        if self.git.head().await? != self.git.fetched().await? {
            self.git.reset_to_fetched().await?;
        }
        self.reached_remote().await
    }

    async fn publish(
        &self,
        name: &EntryName,
        entry: &Entry,
        author: &Author,
    ) -> Result<Outcome, BrainStoreError> {
        let file = pages::path_of(&self.place.dir, name);
        pages::store(&self.place.dir, name, entry).await?;
        self.git.add(&file).await?;
        if !self.git.has_staged_changes().await? {
            return Ok(Outcome::Pushed);
        }
        self.git.commit(&message(name, author), author).await?;
        self.git.push(&self.place).await
    }

    async fn write_now(&self, edit: &Edit) -> Result<Written, BrainStoreError> {
        let _working = self.working.lock().await;
        self.bring_up_to_date().await?;
        for _ in 0..MOST_ATTEMPTS {
            let before = self.git.head().await?;
            let current = pages::page(&self.place.dir, &edit.name)
                .await?
                .and_then(Result::ok);
            let settled = settle(edit.base.as_ref(), &edit.entry, current.as_ref());
            match self
                .publish(&edit.name, &settled.entry, &edit.author)
                .await?
            {
                Outcome::Pushed => {
                    let overlap = (!settled.overlaps.is_empty()).then(|| Overlap {
                        name: edit.name.clone(),
                        fields: settled.overlaps,
                    });
                    return Ok(Written {
                        entry: settled.entry,
                        overlap,
                    });
                }
                Outcome::Rejected => {
                    self.git.reset_to(&before).await?;
                    self.bring_up_to_date().await?;
                }
            }
        }
        Err(Trouble::KeptBeingRejected.unavailable())
    }
}

fn message(name: &EntryName, author: &Author) -> String {
    format!(
        "Write {name}\n\nPlume: {}\nItem: {}\nModel: {}\n",
        author.plume, author.item, author.model
    )
}

impl<C: Clock> BrainStore for GitBrain<C> {
    async fn brain(&self) -> Result<Brain, BrainStoreError> {
        Ok(Brain {
            entries: pages::pages(&self.place.dir).await?,
            freshness: self.freshness().await,
        })
    }

    async fn sync(&self) -> Result<Freshness, BrainStoreError> {
        let _working = self.working.lock().await;
        self.bring_up_to_date().await
    }

    async fn write(&self, edit: &Edit) -> Result<Written, BrainStoreError> {
        self.write_now(edit).await
    }
}
