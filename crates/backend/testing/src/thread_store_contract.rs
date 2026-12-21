use std::collections::BTreeSet;

use plumage_backend_app::{
    Change, ItemStore, Revision, StoredThread, ThreadChange, ThreadStore, UpdateError,
};
use plumage_backend_domain::{Brief, Item, Links, Task};
use plumage_kernel::{
    Awaited, CheckCommand, Closing, Decision, DecisionId, DesignerSeen, DraftItem, Handled,
    ItemName, Line, Message, Outcome, PlumeName, Proposal, ProposalId, ProposedRepo,
    ProposedThread, Prose, QuestionId, Recorded, Refusal, ReplyHold, RepoName, Ruling, SentItem,
    Tag, Thread, ThreadId, ThreadKind, Title, UnixMillis,
};

pub use crate::item_store_contract::Breach;
use crate::item_store_contract::{both, ensure, issue_refs, must};

fn valid<T, E: std::fmt::Debug>(result: Result<T, E>) -> Result<T, Breach> {
    must(result, "fixture values are valid")
}

fn plume(raw: &str) -> Result<PlumeName, Breach> {
    valid(PlumeName::parse(raw))
}

fn line(raw: &str) -> Result<Line, Breach> {
    valid(Line::parse(raw))
}

fn ruling(decided: &str) -> Result<Ruling, Breach> {
    Ok(Ruling {
        decided: line(decided)?,
        why: valid(Prose::parse(
            "A leaked token works for a day at most.\n\nNo work stops.",
        ))?,
        considered: vec![line("Rotate hourly")?, line("Keep tokens, add revocation")?],
    })
}

fn draft(name: &str, decision: &DecisionId) -> Result<DraftItem, Breach> {
    Ok(DraftItem {
        name: valid(ItemName::parse(name))?,
        title: valid(Title::parse("Rotate plume tokens daily"))?,
        decision: decision.clone(),
        tags: [valid(Tag::parse("auth"))?, valid(Tag::parse("sessions"))?].into(),
        outcome: valid(Outcome::parse("No token lives longer than a day."))?,
        why: Some(valid(Prose::parse("Tokens leak.\nShort lives limit it."))?),
        repo: Some(valid(RepoName::parse("made-by-moonlight/plumage"))?),
        checks: vec![
            valid(CheckCommand::parse("just check"))?,
            valid(CheckCommand::parse("just test && echo 'fine'"))?,
        ],
        paths: vec![line("crates/auth src")?, line("docs/auth.md")?],
        out_of_scope: vec![line("The login page")?],
        reads: [
            valid(RepoName::parse("made-by-moonlight/design"))?,
            valid(RepoName::parse("docs"))?,
        ]
        .into(),
        needs: [valid(ItemName::parse("alpha"))?].into(),
        issues: issue_refs()?,
        priority: true,
    })
}

fn started(id: &str) -> Result<Thread, Breach> {
    Ok(Thread {
        id: valid(ThreadId::parse(id))?,
        title: valid(Title::parse("Plume identity at scale"))?,
        tags: BTreeSet::new(),
        repo: None,
        reads: std::collections::BTreeSet::default(),
        started_by: plume("ethan")?,
        started_at: UnixMillis::new(10),
        messages: Vec::new(),
        decisions: Vec::new(),
        drafts: Vec::new(),
        sent: Vec::new(),
        closed: None,
        design_agent: false,
        awaited: None,
        proposals: Vec::new(),
        untitled: false,
        kind: ThreadKind::Feature,
        follows: BTreeSet::new(),
        opened_for: None,
        issues: std::collections::BTreeSet::default(),
    })
}

fn full(thread: &Thread) -> Result<Thread, Breach> {
    let first = DecisionId::of(&thread.id, 1);
    let second = DecisionId::of(&thread.id, 2);
    let decided = Decision {
        id: first.clone(),
        answers: None,
        first: Recorded {
            by: plume("ethan")?,
            at: UnixMillis::new(12),
            ruling: ruling("Rotate plume tokens daily")?,
        },
        edits: Vec::new(),
    }
    .edited(
        &plume("barn")?,
        UnixMillis::new(14),
        ruling("Rotate daily, over the live connection")?,
    );
    let answered = Decision {
        id: second,
        answers: Some(QuestionId::of(&valid(ItemName::parse("rejoin"))?, 2)),
        first: Recorded {
            by: plume("barn")?,
            at: UnixMillis::new(15),
            ruling: Ruling {
                considered: Vec::new(),
                ..ruling("Keep a rotated token on rejoin")?
            },
        },
        edits: Vec::new(),
    };
    let sent = SentItem {
        draft: draft("token-rotation", &first)?,
        by: plume("ethan")?,
        at: UnixMillis::new(16),
    };
    let lean = lean_draft(&first)?;
    Ok(Thread {
        issues: issue_refs()?,
        tags: [valid(Tag::parse("auth"))?].into(),
        repo: Some(valid(RepoName::parse("made-by-moonlight/plumage"))?),
        messages: said()?,
        decisions: vec![decided, answered],
        drafts: vec![draft("token-renewal", &first)?, lean],
        sent: vec![sent],
        closed: Some(Closing {
            by: plume("barn")?,
            at: UnixMillis::new(20),
        }),
        design_agent: true,
        untitled: true,
        opened_for: Some(valid(ItemName::parse("fix-login"))?),
        kind: ThreadKind::BigPicture,
        follows: [
            valid(DecisionId::parse("big-picture-d2"))?,
            valid(DecisionId::parse("sandboxing-d1"))?,
        ]
        .into(),
        awaited: Some(Awaited {
            asked_at: UnixMillis::new(17),
            hold: Some(ReplyHold {
                by: plume("tawny")?,
                since: UnixMillis::new(18),
                until: UnixMillis::new(78),
            }),
        }),
        proposals: vec![
            Proposal {
                id: ProposalId::of(&thread.id, 1),
                by: plume("tawny")?,
                at: UnixMillis::new(11),
                ruling: Some(ruling("Rotate weekly")?),
                drafts: vec![draft("token-renewal", &DecisionId::of(&thread.id, 3))?],
                threads: splits(&first)?,
                repos: proposed_repos()?,
                handled: Some(Handled {
                    by: plume("ethan")?,
                    at: UnixMillis::new(13),
                    accepted: false,
                }),
                refused: None,
            },
            Proposal {
                id: ProposalId::of(&thread.id, 2),
                by: plume("tawny")?,
                at: UnixMillis::new(19),
                ruling: None,
                drafts: vec![lean_draft(&first)?, draft("token-audit", &first)?],
                threads: Vec::new(),
                repos: Vec::new(),
                handled: None,
                refused: Some(Refusal {
                    by: plume("ethan")?,
                    at: UnixMillis::new(20),
                    reason: valid(Prose::parse("token-audit names no checks;\nname them"))?,
                }),
            },
        ],
        ..thread.clone()
    })
}

fn proposed_repos() -> Result<Vec<ProposedRepo>, Breach> {
    Ok(vec![
        ProposedRepo {
            name: valid(RepoName::parse("billing"))?,
            remote: valid(Line::parse("git@example.com:acme/billing.git"))?,
        },
        ProposedRepo {
            name: valid(RepoName::parse("ledger"))?,
            remote: valid(Line::parse("https://example.com/a b/ledger"))?,
        },
    ])
}

fn said() -> Result<Vec<Message>, Breach> {
    Ok(vec![
        Message {
            by: plume("ethan")?,
            at: UnixMillis::new(11),
            text: valid(Prose::parse("Plumes keep one token for life.\n\nA risk?"))?,
            designer: false,
        },
        Message {
            by: plume("tawny")?,
            at: UnixMillis::new(11),
            text: valid(Prose::parse("Yes \u{1f989} \"quoted\" \\ back"))?,
            designer: true,
        },
    ])
}

fn splits(decision: &DecisionId) -> Result<Vec<ProposedThread>, Breach> {
    Ok(vec![
        ProposedThread {
            title: valid(Title::parse("Token rotation"))?,
            about: valid(Prose::parse("How tokens rotate.\nAnd when."))?,
            follows: [decision.clone()].into(),
        },
        ProposedThread {
            title: valid(Title::parse("Token audit"))?,
            about: valid(Prose::parse("Who sees old tokens."))?,
            follows: BTreeSet::new(),
        },
    ])
}

fn lean_draft(decision: &DecisionId) -> Result<DraftItem, Breach> {
    Ok(DraftItem {
        tags: BTreeSet::new(),
        why: None,
        repo: None,
        checks: Vec::new(),
        paths: Vec::new(),
        out_of_scope: Vec::new(),
        needs: BTreeSet::new(),
        ..draft("renewal-frame", decision)?
    })
}

async fn read<S: ThreadStore>(
    store: &S,
    id: &ThreadId,
    check: &'static str,
) -> Result<StoredThread, Breach> {
    must(store.thread(id).await, check)?.ok_or(Breach {
        check,
        detail: format!("thread {id} missing"),
    })
}

async fn write<S: ThreadStore>(
    store: &S,
    thread: &Thread,
    expected: Option<Revision>,
    items: &[Change],
) -> Result<(), UpdateError> {
    let change = ThreadChange {
        thread: thread.clone(),
        expected,
    };
    store.write_thread(&change, items).await
}

fn item(raw: &str, decision: &DecisionId) -> Result<Item, Breach> {
    let item = Item::new(
        valid(ItemName::parse(raw))?,
        valid(Title::parse("Rotate plume tokens daily"))?,
        Task::Work,
        BTreeSet::new(),
        Brief {
            outcome: Some(valid(Outcome::parse("Tokens rotate daily."))?),
            ..Brief::default()
        },
        Links {
            decided_in: Some(decision.clone()),
            ..Links::default()
        },
        UnixMillis::new(16),
    );
    valid(item)
}

async fn keeps_threads<S: ThreadStore>(store: &S) -> Result<Thread, Breach> {
    let missing = must(
        store.thread(&valid(ThreadId::parse("missing"))?).await,
        "has no missing thread",
    )?;
    ensure(missing.is_none(), "has no missing thread", &missing)?;

    let thread = started("plume-identity")?;
    let check = "keeps a new thread";
    must(write(store, &thread, None, &[]).await, check)?;
    let stored = read(store, &thread.id, check).await?;
    ensure(
        stored
            == StoredThread {
                thread: thread.clone(),
                revision: Revision::FIRST,
            },
        check,
        &stored,
    )?;

    let again = write(store, &thread, None, &[]).await;
    ensure(
        matches!(again, Err(UpdateError::Stale)),
        "refuses a new thread whose id is taken",
        &again,
    )?;

    let check = "keeps everything said, decided and drafted in a thread";
    let full = full(&thread)?;
    must(write(store, &full, Some(Revision::FIRST), &[]).await, check)?;
    let stored = read(store, &thread.id, check).await?;
    ensure(stored.thread == full, check, &stored)?;
    ensure(
        stored.revision == Revision::FIRST.next(),
        check,
        stored.revision,
    )?;

    let stale = write(store, &full, Some(Revision::FIRST), &[]).await;
    ensure(
        matches!(stale, Err(UpdateError::Stale)),
        "refuses a thread at an old revision",
        &stale,
    )?;

    let check = "puts new drafts in the place of the stored ones";
    let mut redrafted = full.clone();
    redrafted.drafts.remove(0);
    if let Some(lean) = redrafted.drafts.first_mut() {
        lean.title = valid(Title::parse("Renew tokens over the connection"))?;
    }
    redrafted.closed = None;
    redrafted.awaited = None;
    if let Some(proposal) = redrafted.proposals.last_mut() {
        proposal.handled = Some(Handled {
            by: plume("ethan")?,
            at: UnixMillis::new(21),
            accepted: true,
        });
        proposal.refused = None;
    }
    must(
        write(store, &redrafted, Some(Revision::FIRST.next()), &[]).await,
        check,
    )?;
    let stored = read(store, &thread.id, check).await?;
    ensure(stored.thread == redrafted, check, &stored)?;
    Ok(redrafted)
}

async fn writes_items_with_threads<S: ThreadStore + ItemStore>(
    store: &S,
    thread: &Thread,
) -> Result<(), Breach> {
    let at = read(store, &thread.id, "fixture read").await?.revision;
    let decision = DecisionId::of(&thread.id, 1);
    let mut sent = thread.clone();
    let lean = sent.drafts.remove(0);
    sent.sent.push(SentItem {
        draft: lean,
        by: plume("ethan")?,
        at: UnixMillis::new(30),
    });
    let new_item = Change::to(item("renewal-frame", &decision)?, None);
    let gone = Change::to(item("never-added", &decision)?, Some(Revision::FIRST));

    let check = "writes neither the thread nor items when one change cannot be made";
    let refused = write(store, &sent, Some(at), &[new_item.clone(), gone]).await;
    ensure(matches!(refused, Err(UpdateError::Stale)), check, &refused)?;
    let stored = read(store, &thread.id, check).await?;
    ensure(
        stored.revision == at && &stored.thread == thread,
        check,
        &stored,
    )?;
    let absent = must(store.get(&new_item.item.name).await, check)?;
    ensure(absent.is_none(), check, &absent)?;

    let refused = write(
        store,
        &sent,
        Some(at.next()),
        std::slice::from_ref(&new_item),
    )
    .await;
    ensure(matches!(refused, Err(UpdateError::Stale)), check, &refused)?;
    let absent = must(store.get(&new_item.item.name).await, check)?;
    ensure(absent.is_none(), check, &absent)?;

    let check = "two who send one thread at once do it once";
    let outcomes = both(
        write(store, &sent, Some(at), std::slice::from_ref(&new_item)),
        write(store, &sent, Some(at), std::slice::from_ref(&new_item)),
    )
    .await;
    ensure(
        matches!(
            outcomes,
            (Ok(()), Err(UpdateError::Stale)) | (Err(UpdateError::Stale), Ok(()))
        ),
        check,
        &outcomes,
    )?;
    let stored = read(store, &thread.id, check).await?;
    ensure(
        stored.thread == sent && stored.revision == at.next(),
        check,
        &stored,
    )?;
    let added = must(store.get(&new_item.item.name).await, check)?;
    ensure(
        added.is_some_and(|added| added.item == new_item.item && added.revision == Revision::FIRST),
        check,
        &new_item.item,
    )
}

async fn lists_threads<S: ThreadStore>(store: &S) -> Result<(), Breach> {
    let check = "lists every thread by id";
    must(write(store, &started("another")?, None, &[]).await, check)?;
    let listed = must(store.threads().await, check)?;
    let ids: Vec<&str> = listed
        .iter()
        .map(|stored| stored.thread.id.as_str())
        .collect();
    ensure(ids == ["another", "plume-identity"], check, &ids)
}

async fn notes_designers<S: ThreadStore>(store: &S) -> Result<(), Breach> {
    let check = "keeps the last sighting of each designer in each repo, ordered by name and repo";
    let seen = |name: &str, repo: &str, at: i64| -> Result<DesignerSeen, Breach> {
        Ok(DesignerSeen {
            plume: plume(name)?,
            repo: valid(RepoName::parse(repo))?,
            at: UnixMillis::new(at),
        })
    };
    for sighting in [
        seen("tawny", "plumage", 5)?,
        seen("barn", "plumage", 6)?,
        seen("tawny", "design", 7)?,
        seen("tawny", "plumage", 9)?,
    ] {
        must(store.seen_designer(&sighting).await, check)?;
    }
    let designers = must(store.designers().await, check)?;
    ensure(
        designers
            == [
                seen("barn", "plumage", 6)?,
                seen("tawny", "design", 7)?,
                seen("tawny", "plumage", 9)?,
            ],
        check,
        &designers,
    )
}

pub async fn reads_designers_from_before_repos<S: ThreadStore>(store: &S) -> Result<(), Breach> {
    let check = "keeps designers noted before repos, and notes them in more repos";
    let seen = |repo: &str, at: i64| -> Result<DesignerSeen, Breach> {
        Ok(DesignerSeen {
            plume: plume("tawny")?,
            repo: valid(RepoName::parse(repo))?,
            at: UnixMillis::new(at),
        })
    };
    must(store.seen_designer(&seen("design", 8)?).await, check)?;
    let designers = must(store.designers().await, check)?;
    ensure(
        designers == [seen("design", 8)?, seen("plumage", 5)?],
        check,
        &designers,
    )
}

pub async fn run<S: ThreadStore + ItemStore>(store: &S) -> Result<(), Breach> {
    let thread = keeps_threads(store).await?;
    writes_items_with_threads(store, &thread).await?;
    notes_designers(store).await?;
    lists_threads(store).await
}
