use plumage_client_domain::{KnownFact, OpenThread, knowing, standing_line};
use plumage_kernel::RepoName;

use crate::{BrainApi, BrainBriefQuery, OpenWork, ProjectApi, WorkBrief};

const FACTS_ASKED_FOR: usize = 6;

/// What a designer is told besides the chat, worked out without a model: the few brain facts that
/// match the message and the project, and a few lines on how the project stands. Together they
/// never pass `CONTEXT_LIMIT` characters. When the brain or the project cannot be read, that part
/// is left out and the answer goes on without it.
pub struct DesignerContext<'a, B, P> {
    pub brain: &'a B,
    pub projects: &'a P,
}

impl<B: BrainApi, P: ProjectApi> DesignerContext<'_, B, P> {
    pub async fn run(&self, brief: &WorkBrief, repos: &[RepoName]) -> String {
        let facts = self.facts(brief, repos).await;
        let standing = self.standing(brief).await;
        knowing(&facts, &standing)
    }

    async fn facts(&self, brief: &WorkBrief, repos: &[RepoName]) -> Vec<KnownFact> {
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
                .filter(|matched| !matched.entry.retired)
                .map(|matched| KnownFact {
                    name: matched.entry.name.to_string(),
                    text: matched.entry.text.as_str().to_owned(),
                })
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
                standing_line(&threads)
            }
            Err(_) => String::new(),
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
