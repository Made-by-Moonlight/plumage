use plumage_client_domain::{
    BoardWork, Card, ItemDetail, KnownFact, OpenThread, WaitingOnPerson, family_names, knowing,
    standing_line,
};
use plumage_kernel::{BrainEntry, RepoName};

use crate::{BoardApi, BrainApi, BrainBriefQuery, OpenWork, ProjectApi, WorkBrief};

const FACTS_ASKED_FOR: usize = 6;

/// What a designer is told besides the chat, worked out without a model: the few brain facts that
/// match the message and the project, and a few lines on how the project stands. Together they
/// never pass `CONTEXT_LIMIT` characters. When the brain or the project cannot be read, that part
/// is left out and the answer goes on without it.
pub struct DesignerContext<'a, B, P> {
    pub brain: &'a B,
    pub projects: &'a P,
}

/// What a designer is told, and the brain entries it was told of, which its session keeps so that
/// a fact it writes under one of their names replaces that entry.
pub struct DesignerKnows {
    pub text: String,
    pub seen: Vec<BrainEntry>,
}

impl<B: BrainApi + BoardApi, P: ProjectApi> DesignerContext<'_, B, P> {
    pub async fn run(&self, brief: &WorkBrief, repos: &[RepoName]) -> DesignerKnows {
        let seen = self.entries(brief, repos).await;
        let facts: Vec<KnownFact> = seen
            .iter()
            .map(|entry| KnownFact {
                name: entry.name.to_string(),
                text: entry.text.as_str().to_owned(),
            })
            .collect();
        let standing = self.standing(brief).await;
        DesignerKnows {
            text: knowing(&facts, &standing),
            seen,
        }
    }

    /// What waits on the person about each item of the thread: its question, approval or work
    /// builders gave back, with what the builders handed over. Left out when the board cannot be
    /// read.
    pub async fn waiting(&self, brief: &WorkBrief) -> Vec<WaitingOnPerson> {
        let Ok(snapshot) = self.brain.snapshot().await else {
            return Vec::new();
        };
        let mut waiting = Vec::new();
        for item in &brief.items {
            let mut details: Vec<ItemDetail> = Vec::new();
            for member in family_names(&snapshot.cards, &item.name) {
                if let Ok(detail) = self.brain.detail(&member).await {
                    details.push(detail);
                }
            }
            let Some(top) = details.iter().find(|detail| detail.card.name == item.name) else {
                continue;
            };
            let members: Vec<&ItemDetail> = details.iter().collect();
            if let Some(found) = WaitingOnPerson::of(top, &members) {
                waiting.push(found);
            }
        }
        waiting
    }

    async fn entries(&self, brief: &WorkBrief, repos: &[RepoName]) -> Vec<BrainEntry> {
        let mut parts = vec![
            brief.project.title.as_str().to_owned(),
            brief.work.label.as_str().to_owned(),
        ];
        if let Some(last) = brief.messages.last() {
            parts.push(last.text.as_str().to_owned());
        }
        let query = BrainBriefQuery {
            repos: repos.to_vec(),
            paths: Vec::new(),
            tags: Vec::new(),
            text: parts.join("\n"),
            limit: FACTS_ASKED_FOR,
        };
        match self.brain.brief_brain(&query).await {
            Ok(found) => found
                .entries
                .into_iter()
                .map(|matched| matched.entry)
                .filter(|entry| !entry.retired)
                .collect(),
            Err(_) => Vec::new(),
        }
    }

    async fn standing(&self, brief: &WorkBrief) -> String {
        match self
            .projects
            .read_project(&brief.project.id, None, false)
            .await
        {
            Ok(view) => {
                let threads: Vec<OpenThread> = view
                    .open
                    .iter()
                    .filter(|open| !open.work.id.is_unfiled())
                    .map(|open| thread_of(open, view.now))
                    .collect();
                standing_line(&threads, &self.board_work(&brief.project.id).await)
            }
            Err(_) => String::new(),
        }
    }

    async fn board_work(&self, project: &plumage_kernel::ProjectId) -> Vec<BoardWork> {
        match self.brain.snapshot().await {
            Ok(snapshot) => snapshot
                .cards
                .iter()
                .filter(|card: &&Card| card.project.as_ref() == Some(project))
                .filter_map(BoardWork::of)
                .collect(),
            Err(_) => Vec::new(),
        }
    }
}

fn thread_of(open: &OpenWork, now: plumage_kernel::UnixMillis) -> OpenThread {
    let unanswered_for_ms = match (&open.work.awaited, &open.designer) {
        (Some(awaited), None) => {
            Some(i64::try_from(now.since(awaited.asked_at).as_millis()).unwrap_or(i64::MAX))
        }
        (Some(_), Some(_)) | (None, _) => None,
    };
    OpenThread {
        title: open.work.label.as_str().to_owned(),
        waits_for_person: open.work.waiting.is_some() || !open.asked.is_empty(),
        unanswered_for_ms,
    }
}
