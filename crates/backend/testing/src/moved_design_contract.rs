use plumage_backend_app::{ChatStore, ItemStore, UsageStore};
use plumage_kernel::{
    ChatMessage, DecisionId, Handled, ItemName, PlumeName, ProjectId, QuestionId, UnixMillis,
    WorkId, WorkIdeas, WorkState,
};

pub use crate::item_store_contract::Breach;
use crate::item_store_contract::{ensure, must};

pub const BEFORE: [&str; 14] = [
    "INSERT INTO projects (id, title, created_at) VALUES ('plumage', 'Plumage', 1)",
    "INSERT INTO chat_work (project, id, position, label, done, archived) \
     VALUES ('plumage', 'tokens', 1, 'Tokens', FALSE, FALSE)",
    "INSERT INTO chat_messages (project, number, work, by_name, at, body) \
     VALUES ('plumage', 1, 'tokens', 'ethan', 3, 'New chat')",
    "INSERT INTO threads (id, title, tags, repo, started_by, started_at, closed_by, closed_at, \
     revision, issues) \
     VALUES ('tokens', 'Token lives', 'auth', NULL, 'ethan', 10, NULL, NULL, 1, ''), \
     ('cache', 'Cache', '', NULL, 'ethan', 20, 'ethan', 99, 1, \
     'https://github.com/acme/widgets/issues/42')",
    "INSERT INTO thread_messages (thread, number, by_name, at, body, designer) \
     VALUES ('tokens', 0, 'ethan', 11, 'Rotate tokens?', FALSE), \
     ('tokens', 1, 'heron', 12, 'Daily, I think.', TRUE), \
     ('cache', 0, 'ethan', 21, 'Cache reads', FALSE)",
    "INSERT INTO decisions (thread, number, answers) \
     VALUES ('tokens', 1, 'rotate-tokens-q1'), ('cache', 1, NULL)",
    "INSERT INTO decision_wordings (thread, decision, number, by_name, at, decided, why, considered) \
     VALUES ('tokens', 1, 0, 'ethan', 13, 'Daily', 'A leak lasts a day.', ''), \
     ('tokens', 1, 1, 'ethan', 14, 'Daily, at midnight', 'Easier to reason about.', 'Hourly'), \
     ('cache', 1, 0, 'ethan', 22, 'LRU', 'Simple.', '')",
    "INSERT INTO proposals (thread, number, by_name, at, handled_by, handled_at, accepted, \
     refused_by, refused_at, refusal, repos) \
     VALUES ('cache', 1, 'heron', 23, 'ethan', 24, TRUE, NULL, NULL, NULL, ''), \
     ('cache', 2, 'heron', 25, NULL, NULL, NULL, 'ethan', 26, 'No repo named.', \
     'widgets git@example.com:acme/widgets.git')",
    "INSERT INTO proposed_threads (thread, proposal, position, title, about, follows) \
     VALUES ('cache', 2, 0, 'Eviction', 'When entries go.', '')",
    "INSERT INTO proposed_drafts (thread, proposal, name, position, title, decision, tags, outcome, \
     why, repo, checks, paths, out_of_scope, needs, reads, issues, priority) \
     VALUES ('cache', 1, 'cache-lru', 0, 'LRU cache', 1, '', 'Reads hit the cache.', NULL, \
     'widgets', '', '', '', '', '', '', FALSE), \
     ('cache', 2, 'cache-evict', 0, 'Evict', 1, '', 'Old entries go.', NULL, NULL, '', '', '', \
     '', '', '', FALSE)",
    "INSERT INTO thread_drafts (thread, name, position, title, decision, tags, outcome, why, repo, \
     checks, paths, out_of_scope, needs, sent_by, sent_at, reads, issues, priority) \
     VALUES ('cache', 'cache-warm', 0, 'Warm the cache', 1, '', 'It starts warm.', NULL, \
     'widgets', '', '', '', '', NULL, NULL, '', '', FALSE), \
     ('cache', 'cache-lru', 1, 'LRU cache', 1, 'perf', 'Reads hit the cache.', NULL, 'widgets', \
     '', '', '', '', 'ethan', 24, '', '', TRUE), \
     ('cache', 'cache-stats', 2, 'Cache stats', 1, '', 'Hits are counted.', NULL, 'widgets', '', \
     '', '', '', 'ethan', 30, '', '', FALSE)",
    "INSERT INTO items (name, title, tags, outcome, added_at, state, revision, decided_in) \
     VALUES ('rotate-tokens', 'Rotate tokens', '', 'They rotate.', 15, 'open', 1, 'tokens-d1'), \
     ('cache-lru', 'LRU cache', 'perf', 'Reads hit the cache.', 24, 'open', 1, 'cache-d1')",
    "INSERT INTO design_usage (thread, plume, session, started_at, harness) \
     VALUES ('cache', 'heron', 's1', 23, 'claude')",
    "INSERT INTO designers (plume, repo, seen_at) VALUES ('heron', 'widgets', 5)",
];

fn valid<T, E: std::fmt::Debug>(result: Result<T, E>) -> Result<T, Breach> {
    must(result, "fixture values are valid")
}

fn texts(messages: &[ChatMessage]) -> Vec<&str> {
    messages
        .iter()
        .map(|message| message.text.as_str())
        .collect()
}

fn ideas_of<'i>(all: &'i [WorkIdeas], work: &WorkId) -> Option<&'i WorkIdeas> {
    all.iter().find(|ideas| &ideas.work == work)
}

pub async fn moves_old_design_into_plumage<S: ChatStore + ItemStore + UsageStore>(
    store: &S,
) -> Result<(), Breach> {
    let plumage = valid(ProjectId::parse("plumage"))?;
    keeps_work_and_messages(store, &plumage).await?;
    keeps_decisions_and_proposals(store, &plumage).await?;
    keeps_items_and_usage(store).await
}

const CHECK: &str = "moves every old design into project plumage as archived work";

async fn keeps_work_and_messages<S: ChatStore>(
    store: &S,
    plumage: &ProjectId,
) -> Result<(), Breach> {
    let check = CHECK;
    let projects = must(ChatStore::projects(store).await, check)?;
    let ids: Vec<&str> = projects.iter().map(|project| project.id.as_str()).collect();
    ensure(ids == ["plumage"], check, &ids)?;

    let tokens = valid(WorkId::parse("tokens"))?;
    let before = valid(WorkId::parse("tokens-before"))?;
    let cache = valid(WorkId::parse("cache"))?;
    let work = must(store.project_work(plumage).await, check)?;
    let listed: Vec<(&str, &str, bool, WorkState)> = work
        .iter()
        .map(|work| {
            (
                work.id.as_str(),
                work.label.as_str(),
                work.archived,
                work.state,
            )
        })
        .collect();
    ensure(
        listed
            == [
                ("tokens", "Tokens", false, WorkState::Open),
                ("tokens-before", "Token lives", true, WorkState::Open),
                ("cache", "Cache", true, WorkState::Done),
            ],
        check,
        &listed,
    )?;

    let kept = must(store.chat_messages(plumage, Some(&tokens)).await, check)?;
    ensure(texts(&kept) == ["New chat"], check, &kept)?;
    let moved = must(store.chat_messages(plumage, Some(&before)).await, check)?;
    ensure(
        texts(&moved) == ["Tags: auth.", "Rotate tokens?", "Daily, I think."],
        check,
        &moved,
    )?;
    let heron = valid(PlumeName::parse("heron"))?;
    ensure(
        moved.get(2).is_some_and(|said| said.by == heron),
        check,
        &moved,
    )?;
    let closed = must(store.chat_messages(plumage, Some(&cache)).await, check)?;
    ensure(
        texts(&closed)
            == [
                "About https://github.com/acme/widgets/issues/42.",
                "Cache reads",
                "Proposed new work \"Eviction\": When entries go.",
                "Proposed adding repos: widgets git@example.com:acme/widgets.git",
                "Could not accept cache-p2: No repo named.",
            ],
        check,
        &closed,
    )
}

async fn keeps_decisions_and_proposals<S: ChatStore>(
    store: &S,
    plumage: &ProjectId,
) -> Result<(), Breach> {
    let check = CHECK;
    let before = valid(WorkId::parse("tokens-before"))?;
    let cache = valid(WorkId::parse("cache"))?;
    let ideas = must(store.work_ideas(plumage).await, check)?;
    let earlier = must(ideas_of(&ideas, &before).ok_or(&ideas), check)?;
    let decided = must(earlier.decisions.first().ok_or(earlier), check)?;
    ensure(
        decided.id == DecisionId::of(&before, 1)
            && decided.answers == Some(valid(QuestionId::parse("rotate-tokens-q1"))?)
            && decided.first.ruling.decided.as_str() == "Daily"
            && decided.ruling().decided.as_str() == "Daily, at midnight"
            && decided.ruling().considered.len() == 1,
        check,
        decided,
    )?;

    let ethan = valid(PlumeName::parse("ethan"))?;
    let handled = |at| Handled {
        by: ethan.clone(),
        at: UnixMillis::new(at),
        accepted: true,
    };
    let sent_from = must(ideas_of(&ideas, &cache).ok_or(&ideas), check)?;
    let proposals: Vec<(String, Vec<&str>, Option<Handled>)> = sent_from
        .proposals
        .iter()
        .map(|proposal| {
            let drafts = proposal.drafts.iter().map(|draft| draft.name.as_str());
            (
                proposal.id.to_string(),
                drafts.collect(),
                proposal.handled.clone(),
            )
        })
        .collect();
    ensure(
        proposals
            == [
                ("cache-p1".to_owned(), vec!["cache-lru"], Some(handled(24))),
                ("cache-p2".to_owned(), vec!["cache-evict"], None),
                (
                    "cache-p3".to_owned(),
                    vec!["cache-stats"],
                    Some(handled(30)),
                ),
                ("cache-p4".to_owned(), vec!["cache-warm"], None),
            ],
        check,
        &proposals,
    )?;
    let sent: Vec<(&str, bool)> = sent_from
        .sent
        .iter()
        .map(|sent| (sent.draft.name.as_str(), sent.draft.priority))
        .collect();
    ensure(
        sent == [("cache-lru", true), ("cache-stats", false)],
        check,
        &sent,
    )
}

async fn keeps_items_and_usage<S: ItemStore + UsageStore>(store: &S) -> Result<(), Breach> {
    let check = CHECK;
    let before = valid(WorkId::parse("tokens-before"))?;
    let cache = valid(WorkId::parse("cache"))?;
    for (item, decision) in [
        ("rotate-tokens", DecisionId::of(&before, 1)),
        ("cache-lru", DecisionId::of(&cache, 1)),
    ] {
        let stored = must(store.get(&valid(ItemName::parse(item))?).await, check)?;
        let decided_in = stored.and_then(|stored| stored.item.links.decided_in);
        ensure(decided_in == Some(decision), check, &decided_in)?;
    }

    let runs = must(store.design_usages(&cache).await, check)?;
    ensure(runs.len() == 1, check, &runs)
}
