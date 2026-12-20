use plumage_kernel::{ItemName, PlumeName, RepoName};

use crate::{
    BoardActions, BoardApi, CardState, Footprint, ItemDetail, Overlap, Place, Weight, Workspaces,
    overlap,
};

/// Another plume's item that is being worked on and changes some of the same files.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Crossing {
    pub item: ItemName,
    pub plume: PlumeName,
    pub overlap: Overlap,
}

impl Crossing {
    pub fn is_heavy(&self) -> bool {
        self.overlap.weight == Weight::Heavy
    }

    /// What to tell the plume that works on the other item, so that it can choose.
    pub fn words(&self) -> String {
        format!(
            "{} ({} holds it) changes {}",
            self.item,
            self.plume,
            self.overlap.files.join(", ")
        )
    }
}

pub fn declared(detail: &ItemDetail) -> Footprint {
    Footprint::declared(detail.brief.paths.iter().map(plumage_kernel::Line::as_str))
}

/// The items other plumes hold that overlap the files this plume's builder item names and has
/// changed so far. None for a verification, which changes nothing.
pub async fn around<B: BoardApi, W: Workspaces>(
    board: &B,
    workspaces: &W,
    place: &Place,
    item: &ItemDetail,
) -> Vec<Crossing> {
    if item.card.verifies.is_some() {
        return Vec::new();
    }
    let touched = match workspaces.reach(place, None).await {
        Ok(reach) => Footprint::of_files(reach.own),
        Err(_unreadable) => Footprint::default(),
    };
    let mine = declared(item).with(&touched);
    crossings(board, workspaces, &place.plume, &place.repo, &mine).await
}

/// The items other plumes hold in this repo that overlap `mine`, the heaviest first. What a plume
/// has changed on this machine is read with git; for a plume on another machine, and for what it
/// has not touched yet, the paths its item names stand in. Nothing here asks a model, and
/// whatever cannot be read counts as no overlap, so work is never held up by the looking.
pub async fn crossings<B: BoardApi, W: Workspaces>(
    board: &B,
    workspaces: &W,
    me: &PlumeName,
    repo: &RepoName,
    mine: &Footprint,
) -> Vec<Crossing> {
    if mine.is_empty() {
        return Vec::new();
    }
    let actions = BoardActions { api: board };
    let Ok(view) = actions.load().await else {
        return Vec::new();
    };
    let mut found = Vec::new();
    for card in view.columns.into_iter().flat_map(|column| column.cards) {
        let CardState::Claimed { plume, .. } = &card.state else {
            continue;
        };
        if plume == me || card.verifies.is_some() {
            continue;
        }
        let Ok(detail) = actions.show(&card.name).await else {
            continue;
        };
        if detail.brief.repo.as_ref() != Some(repo) {
            continue;
        }
        let place = Place {
            plume: plume.clone(),
            repo: repo.clone(),
        };
        let touched = match workspaces.reach(&place, None).await {
            Ok(reach) => Footprint::of_files(reach.own),
            Err(_unreadable) => Footprint::default(),
        };
        let theirs = declared(&detail).with(&touched);
        if let Some(overlap) = overlap(mine, &theirs) {
            found.push(Crossing {
                item: card.name,
                plume: plume.clone(),
                overlap,
            });
        }
    }
    found.sort_by(|a, b| {
        b.overlap
            .files
            .len()
            .cmp(&a.overlap.files.len())
            .then_with(|| a.item.cmp(&b.item))
    });
    found
}
