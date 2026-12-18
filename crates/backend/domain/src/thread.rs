use std::collections::BTreeSet;

use plumage_kernel::{
    Closing, Decision, DecisionId, DraftItem, ItemName, Message, PlumeName, Prose, QuestionId,
    Recorded, Ruling, SentItem, Thread, ThreadId, UnixMillis,
};

use crate::{Brief, DefaultChecks, Item, ItemState, Links, Task};

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{by} closed this thread; reopen it first")]
pub struct Closed {
    pub by: PlumeName,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("this thread has no decision {0}")]
pub struct UnknownDecision(pub DecisionId);

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DraftError {
    #[error(transparent)]
    Closed(#[from] Closed),
    #[error(transparent)]
    UnknownDecision(#[from] UnknownDecision),
    #[error("{0} is on the board already, and its draft cannot change")]
    AlreadySent(ItemName),
    #[error("an item named {0} is on the board already")]
    NameTaken(ItemName),
    #[error("{0} is neither on the board nor drafted in this thread")]
    UnknownNeed(ItemName),
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DiscardError {
    #[error(transparent)]
    Closed(#[from] Closed),
    #[error("{0} is on the board already, and its draft cannot change")]
    AlreadySent(ItemName),
    #[error("this thread has no draft named {0}")]
    NoSuchDraft(ItemName),
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SendError {
    #[error(transparent)]
    Closed(#[from] Closed),
    #[error("this thread has no drafts to send")]
    NothingToSend,
    #[error("an item named {0} is on the board already")]
    NameTaken(ItemName),
    #[error("{0} is neither on the board nor drafted in this thread")]
    UnknownNeed(ItemName),
}

fn open(thread: &Thread) -> Result<(), Closed> {
    match &thread.closed {
        Some(closing) => Err(Closed {
            by: closing.by.clone(),
        }),
        None => Ok(()),
    }
}

pub fn say(thread: &Thread, by: &PlumeName, at: UnixMillis, text: Prose) -> Result<Thread, Closed> {
    open(thread)?;
    let mut said = thread.clone();
    said.messages.push(Message {
        by: by.clone(),
        at,
        text,
    });
    Ok(said)
}

pub fn close(thread: &Thread, by: &PlumeName, at: UnixMillis) -> Thread {
    let closed = thread
        .closed
        .clone()
        .unwrap_or(Closing { by: by.clone(), at });
    Thread {
        closed: Some(closed),
        ..thread.clone()
    }
}

pub fn reopen(thread: &Thread) -> Thread {
    Thread {
        closed: None,
        ..thread.clone()
    }
}

pub fn decide(
    thread: &Thread,
    by: &PlumeName,
    at: UnixMillis,
    ruling: Ruling,
    answers: Option<QuestionId>,
) -> Result<(Thread, Decision), Closed> {
    open(thread)?;
    let decision = Decision {
        id: thread.next_decision(),
        answers,
        first: Recorded {
            by: by.clone(),
            at,
            ruling,
        },
        edits: Vec::new(),
    };
    let mut decided = thread.clone();
    decided.decisions.push(decision.clone());
    Ok((decided, decision))
}

pub fn edit(
    thread: &Thread,
    id: &DecisionId,
    by: &PlumeName,
    at: UnixMillis,
    ruling: Ruling,
) -> Result<(Thread, Decision), UnknownDecision> {
    let mut edited = thread.clone();
    let decision = edited
        .decisions
        .iter_mut()
        .find(|decision| &decision.id == id)
        .ok_or_else(|| UnknownDecision(id.clone()))?;
    *decision = decision.edited(by, at, ruling);
    let decision = decision.clone();
    Ok((edited, decision))
}

fn is_sent(thread: &Thread, name: &ItemName) -> bool {
    thread.sent.iter().any(|sent| &sent.draft.name == name)
}

pub fn draft(
    thread: &Thread,
    draft: DraftItem,
    on_board: &BTreeSet<ItemName>,
) -> Result<Thread, DraftError> {
    open(thread)?;
    if is_sent(thread, &draft.name) {
        return Err(DraftError::AlreadySent(draft.name));
    }
    if on_board.contains(&draft.name) {
        return Err(DraftError::NameTaken(draft.name));
    }
    if thread.decision(&draft.decision).is_none() {
        return Err(UnknownDecision(draft.decision).into());
    }
    let drafted = |name: &ItemName| {
        name != &draft.name && thread.drafts.iter().any(|other| &other.name == name)
    };
    if let Some(unknown) = draft
        .needs
        .iter()
        .find(|need| !drafted(need) && !on_board.contains(*need))
    {
        return Err(DraftError::UnknownNeed(unknown.clone()));
    }
    let mut drafted = thread.clone();
    match drafted.drafts.iter_mut().find(|old| old.name == draft.name) {
        Some(old) => *old = draft,
        None => drafted.drafts.push(draft),
    }
    Ok(drafted)
}

pub fn discard(thread: &Thread, name: &ItemName) -> Result<Thread, DiscardError> {
    open(thread)?;
    if is_sent(thread, name) {
        return Err(DiscardError::AlreadySent(name.clone()));
    }
    let mut discarded = thread.clone();
    let before = discarded.drafts.len();
    discarded.drafts.retain(|draft| &draft.name != name);
    if discarded.drafts.len() == before {
        return Err(DiscardError::NoSuchDraft(name.clone()));
    }
    Ok(discarded)
}

pub fn send(
    thread: &Thread,
    by: &PlumeName,
    at: UnixMillis,
    on_board: &BTreeSet<ItemName>,
    defaults: &DefaultChecks,
) -> Result<(Thread, Vec<Item>), SendError> {
    open(thread)?;
    if thread.drafts.is_empty() {
        return Err(SendError::NothingToSend);
    }
    let batch: BTreeSet<&ItemName> = thread.drafts.iter().map(|draft| &draft.name).collect();
    let mut items = Vec::new();
    for draft in &thread.drafts {
        if on_board.contains(&draft.name) {
            return Err(SendError::NameTaken(draft.name.clone()));
        }
        if let Some(unknown) = draft
            .needs
            .iter()
            .find(|need| !batch.contains(need) && !on_board.contains(*need))
        {
            return Err(SendError::UnknownNeed(unknown.clone()));
        }
        items.push(item_from(thread, draft, at, defaults));
    }
    let mut sent = thread.clone();
    sent.sent
        .extend(sent.drafts.drain(..).map(|draft| SentItem {
            draft,
            by: by.clone(),
            at,
        }));
    Ok((sent, items))
}

fn item_from(thread: &Thread, draft: &DraftItem, at: UnixMillis, defaults: &DefaultChecks) -> Item {
    let tags = if draft.tags.is_empty() {
        thread.tags.clone()
    } else {
        draft.tags.clone()
    };
    let brief = defaults.fill(Brief {
        outcome: Some(draft.outcome.clone()),
        why: draft.why.clone(),
        repo: draft.repo.clone().or_else(|| thread.repo.clone()),
        checks: draft.checks.clone(),
        paths: draft.paths.clone(),
        out_of_scope: draft.out_of_scope.clone(),
        ..Brief::default()
    });
    Item {
        name: draft.name.clone(),
        title: draft.title.clone(),
        task: Task::Work,
        tags,
        brief,
        links: Links {
            needs: draft.needs.clone(),
            decided_in: Some(draft.decision.clone()),
            ..Links::default()
        },
        added_at: at,
        state: ItemState::Open,
        given_up_by: BTreeSet::new(),
        built_by: BTreeSet::new(),
        needs_person: false,
        to_explain: None,
    }
}

pub fn items_from<'i>(thread: &ThreadId, items: &[&'i Item]) -> BTreeSet<&'i ItemName> {
    let mut from: BTreeSet<&ItemName> = items
        .iter()
        .filter(|item| {
            item.links
                .decided_in
                .as_ref()
                .is_some_and(|decision| decision.thread() == thread)
        })
        .map(|item| &item.name)
        .collect();
    loop {
        let before = from.len();
        for item in items {
            let verified = match &item.task {
                Task::Verify(work) => Some(work),
                Task::Work => None,
            };
            if verified
                .into_iter()
                .chain(&item.links.reworks)
                .any(|origin| from.contains(origin))
            {
                from.insert(&item.name);
            }
        }
        if from.len() == before {
            return from;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use plumage_kernel::{
        CheckCommand, DraftItem, ItemName, Line, Outcome, PlumeName, Prose, RepoName, Ruling, Tag,
        Thread, ThreadId, Title, UnixMillis,
    };

    use super::{
        Closed, DiscardError, DraftError, SendError, UnknownDecision, close, decide, discard,
        draft, edit, items_from, reopen, say, send,
    };
    use crate::{DefaultChecks, Item, Links, Task};

    fn name(raw: &str) -> ItemName {
        ItemName::parse(raw).unwrap()
    }

    fn ethan() -> PlumeName {
        PlumeName::parse("ethan").unwrap()
    }

    fn at(millis: i64) -> UnixMillis {
        UnixMillis::new(millis)
    }

    fn ruling(decided: &str) -> Ruling {
        Ruling {
            decided: Line::parse(decided).unwrap(),
            why: Prose::parse("It limits a leak to a day.").unwrap(),
            considered: vec![Line::parse("Hourly").unwrap()],
        }
    }

    fn thread() -> Thread {
        Thread {
            id: ThreadId::parse("tokens").unwrap(),
            title: Title::parse("Tokens").unwrap(),
            tags: [Tag::parse("auth").unwrap()].into(),
            repo: Some(RepoName::parse("plumage").unwrap()),
            started_by: ethan(),
            started_at: at(1),
            messages: Vec::new(),
            decisions: Vec::new(),
            drafts: Vec::new(),
            sent: Vec::new(),
            closed: None,
        }
    }

    fn drafted(raw: &str, thread: &Thread, needs: &[&str]) -> DraftItem {
        DraftItem {
            name: name(raw),
            title: Title::parse("Rotate tokens").unwrap(),
            decision: thread.decisions.last().unwrap().id.clone(),
            tags: BTreeSet::new(),
            outcome: Outcome::parse("No token lives longer than a day.").unwrap(),
            why: None,
            repo: None,
            checks: Vec::new(),
            paths: Vec::new(),
            out_of_scope: Vec::new(),
            needs: needs.iter().map(|raw| name(raw)).collect(),
        }
    }

    #[test]
    fn a_closed_thread_takes_nothing_until_it_is_reopened() {
        let closed = close(&thread(), &ethan(), at(5));
        let later = close(&closed, &PlumeName::parse("barn").unwrap(), at(9));
        assert_eq!(later, closed);
        let refusal = Closed { by: ethan() };
        let text = Prose::parse("Hello").unwrap();
        assert_eq!(
            say(&closed, &ethan(), at(6), text.clone()),
            Err(refusal.clone())
        );
        assert_eq!(
            decide(&closed, &ethan(), at(6), ruling("Daily"), None).map(|(_, d)| d),
            Err(refusal)
        );
        assert_eq!(
            discard(&closed, &name("x")),
            Err(DiscardError::Closed(Closed { by: ethan() }))
        );
        let open = say(&reopen(&closed), &ethan(), at(7), text).unwrap();
        assert_eq!(open.messages.len(), 1);
    }

    #[test]
    fn drafts_are_replaced_by_name_and_need_known_items() {
        let (decided, decision) =
            decide(&thread(), &ethan(), at(2), ruling("Daily"), None).unwrap();
        let board = BTreeSet::from([name("login")]);
        let first = draft(&decided, drafted("rotate", &decided, &["login"]), &board).unwrap();
        let mut renamed = drafted("rotate", &decided, &[]);
        renamed.title = Title::parse("Rotate plume tokens").unwrap();
        let replaced = draft(&first, renamed.clone(), &board).unwrap();
        assert_eq!(replaced.drafts, [renamed]);
        assert_eq!(
            draft(&replaced, drafted("frame", &replaced, &["nowhere"]), &board),
            Err(DraftError::UnknownNeed(name("nowhere")))
        );
        assert_eq!(
            draft(&replaced, drafted("login", &replaced, &[]), &board),
            Err(DraftError::NameTaken(name("login")))
        );
        let mut elsewhere = drafted("frame", &replaced, &["rotate"]);
        elsewhere.decision = decided.next_decision();
        assert_eq!(
            draft(&replaced, elsewhere.clone(), &board),
            Err(DraftError::UnknownDecision(UnknownDecision(
                elsewhere.decision
            )))
        );
        let both = draft(&replaced, drafted("frame", &replaced, &["rotate"]), &board).unwrap();
        assert_eq!(both.drafts.len(), 2);
        assert_eq!(
            discard(&both, &name("nothing")),
            Err(DiscardError::NoSuchDraft(name("nothing")))
        );
        assert_eq!(discard(&both, &name("frame")).unwrap().drafts.len(), 1);
        let (edited, latest) =
            edit(&both, &decision.id, &ethan(), at(4), ruling("Daily!")).unwrap();
        assert_eq!(edited.decision(&decision.id), Some(&latest));
        assert_eq!(
            edit(&both, &both.next_decision(), &ethan(), at(4), ruling("x")).map(|(_, d)| d),
            Err(UnknownDecision(both.next_decision()))
        );
    }

    #[test]
    fn sending_makes_every_draft_an_item_once() {
        let (decided, decision) =
            decide(&thread(), &ethan(), at(2), ruling("Daily"), None).unwrap();
        assert_eq!(
            send(
                &decided,
                &ethan(),
                at(3),
                &BTreeSet::new(),
                &DefaultChecks::default()
            )
            .map(|(t, _)| t),
            Err(SendError::NothingToSend)
        );
        let board = BTreeSet::new();
        let one = draft(&decided, drafted("rotate", &decided, &[]), &board).unwrap();
        let two = draft(&one, drafted("frame", &one, &["rotate"]), &board).unwrap();
        let mut defaults = DefaultChecks::default();
        defaults.add(
            RepoName::parse("plumage").unwrap(),
            CheckCommand::parse("just check").unwrap(),
        );
        let closed = super::close(&two, &ethan(), at(4));
        assert_eq!(
            send(&closed, &ethan(), at(5), &board, &defaults).map(|(t, _)| t),
            Err(SendError::Closed(Closed { by: ethan() }))
        );
        assert_eq!(
            draft(&closed, drafted("more", &closed, &[]), &board),
            Err(DraftError::Closed(Closed { by: ethan() }))
        );
        let (sent, items) = send(&two, &ethan(), at(5), &board, &defaults).unwrap();
        assert_eq!(sent.drafts, []);
        assert_eq!(sent.sent.len(), 2);
        let frame = &items[1];
        assert_eq!(frame.links.decided_in, Some(decision.id.clone()));
        assert_eq!(frame.links.needs, [name("rotate")].into());
        assert_eq!(frame.tags, two.tags);
        assert_eq!(frame.brief.repo, two.repo);
        assert_eq!(frame.brief.checks.len(), 1);
        assert_eq!(
            send(&sent, &ethan(), at(6), &board, &defaults).map(|(t, _)| t),
            Err(SendError::NothingToSend)
        );
        assert_eq!(
            draft(&sent, drafted("rotate", &sent, &[]), &board),
            Err(DraftError::AlreadySent(name("rotate")))
        );
        assert_eq!(
            discard(&sent, &name("rotate")),
            Err(DiscardError::AlreadySent(name("rotate")))
        );
        let taken = BTreeSet::from([name("frame")]);
        assert_eq!(
            send(&two, &ethan(), at(5), &taken, &defaults).map(|(t, _)| t),
            Err(SendError::NameTaken(name("frame")))
        );
        let gone = discard(&two, &name("rotate")).unwrap();
        assert_eq!(
            send(&gone, &ethan(), at(5), &board, &defaults).map(|(t, _)| t),
            Err(SendError::UnknownNeed(name("rotate")))
        );

        let verify = Item {
            task: Task::Verify(name("frame")),
            links: Links::default(),
            ..items[1].clone()
        };
        let verify = Item {
            name: name("verify-frame"),
            ..verify
        };
        let rework = Item {
            name: name("frame-rework-1"),
            links: Links {
                decided_in: None,
                reworks: Some(name("frame")),
                ..Links::default()
            },
            ..items[1].clone()
        };
        let other = Item {
            name: name("other"),
            links: Links::default(),
            ..items[0].clone()
        };
        let all = [&items[0], &items[1], &verify, &rework, &other];
        let from: Vec<&str> = items_from(&two.id, &all)
            .into_iter()
            .map(ItemName::as_str)
            .collect();
        assert_eq!(from, ["frame", "frame-rework-1", "rotate", "verify-frame"]);
    }
}
