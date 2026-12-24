use std::collections::{BTreeMap, BTreeSet};

use plumage_kernel::{
    Awaited, Closing, Decision, DecisionId, DraftItem, DraftLabels, Handled, ItemLevel, ItemName,
    Message, PlumeName, Proposal, ProposalId, ProposedRepo, ProposedThread, Prose, QuestionId,
    Recorded, Refusal, ReplyHold, Ruling, SentItem, Tag, Thread, ThreadFiling, ThreadId,
    ThreadKind, Title, UnixMillis,
};

use crate::brevity::{TooLong, reply_fits};
use crate::{Brief, DefaultChecks, Item, ItemState, Lease, Links, Task};

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{by} answers in this thread as its designer, so it may only propose")]
pub struct OnlyProposes {
    pub by: PlumeName,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DecideError {
    #[error(transparent)]
    Closed(#[from] Closed),
    #[error(transparent)]
    OnlyProposes(#[from] OnlyProposes),
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum EditError {
    #[error(transparent)]
    UnknownDecision(#[from] UnknownDecision),
    #[error(transparent)]
    OnlyProposes(#[from] OnlyProposes),
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ReplyError {
    #[error(transparent)]
    Closed(#[from] Closed),
    #[error("nobody waits for a reply in this thread")]
    NotAwaited,
    #[error("the reply is not held by anyone; take it first")]
    NotHeld,
    #[error("{by} writes this reply")]
    HeldByOther { by: PlumeName },
    #[error(transparent)]
    UnknownDecision(#[from] UnknownDecision),
    #[error("an item named {0} is on the board already")]
    NameTaken(ItemName),
    #[error("{0} is proposed twice")]
    DraftedTwice(ItemName),
    #[error("{0} is neither on the board nor drafted in this thread")]
    UnknownNeed(ItemName),
    #[error(
        "{0} names no repo; name the one repo it changes, from those the roost holds, or propose \
         adding the repo it lives in"
    )]
    NoRepo(ItemName),
    #[error(transparent)]
    BigPicture(#[from] BigPicture),
    #[error("the reply is too long: {0}")]
    TooLong(#[from] TooLong),
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("the big-picture thread drafts no work; start a feature thread that follows its decisions")]
pub struct BigPicture;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ProposalError {
    #[error(transparent)]
    Closed(#[from] Closed),
    #[error(transparent)]
    OnlyProposes(#[from] OnlyProposes),
    #[error("this thread has no proposal {0}")]
    NoSuchProposal(ProposalId),
    #[error("{by} already took or put aside this proposal")]
    AlreadyHandled { by: PlumeName, accepted: bool },
    #[error("an item named {0} is on the board already")]
    NameTaken(ItemName),
    #[error("{0} is neither on the board nor proposed with it")]
    UnknownNeed(ItemName),
    #[error(
        "{0} names no repo; name the one repo it changes, from those the roost holds, or propose \
         adding the repo it lives in"
    )]
    NoRepo(ItemName),
    #[error("it replaces drafts of other decisions: {}", replaced_words(.0))]
    Replaces(Vec<Replaced>),
}

fn replaced_words(replaced: &[Replaced]) -> String {
    let named: Vec<String> = replaced
        .iter()
        .map(|it| format!("{} ({})", it.name, it.decision))
        .collect();
    named.join(", ")
}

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
    #[error(transparent)]
    BigPicture(#[from] BigPicture),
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
    #[error(transparent)]
    OnlyProposes(#[from] OnlyProposes),
    #[error("this thread has no drafts to send")]
    NothingToSend,
    #[error("an item named {0} is on the board already")]
    NameTaken(ItemName),
    #[error("{0} is neither on the board nor drafted in this thread")]
    UnknownNeed(ItemName),
    #[error("{0} names no repo; name the one repo it changes")]
    NoRepo(ItemName),
}

fn open(thread: &Thread) -> Result<(), Closed> {
    match &thread.closed {
        Some(closing) => Err(Closed {
            by: closing.by.clone(),
        }),
        None => Ok(()),
    }
}

fn not_designer(thread: &Thread, by: &PlumeName) -> Result<(), OnlyProposes> {
    if thread.designers().contains(by) {
        return Err(OnlyProposes { by: by.clone() });
    }
    Ok(())
}

pub fn say(thread: &Thread, by: &PlumeName, at: UnixMillis, text: Prose) -> Result<Thread, Closed> {
    open(thread)?;
    let mut said = thread.clone();
    said.messages.push(Message {
        by: by.clone(),
        at,
        text,
        designer: false,
    });
    if said.design_agent && !thread.designers().contains(by) {
        said.awaited = Some(Awaited {
            asked_at: at,
            hold: thread
                .awaited
                .as_ref()
                .and_then(|awaited| awaited.hold.clone()),
        });
    }
    Ok(said)
}

pub fn switch(thread: &Thread, on: bool) -> Result<Thread, Closed> {
    open(thread)?;
    let unanswered = thread
        .messages
        .last()
        .filter(|last| !last.designer)
        .map(|last| Awaited {
            asked_at: last.at,
            hold: None,
        });
    Ok(Thread {
        design_agent: on,
        awaited: if on {
            thread.awaited.clone().or(unanswered)
        } else {
            None
        },
        ..thread.clone()
    })
}

fn wants_reply(thread: &Thread) -> Option<&Awaited> {
    if thread.closed.is_some() || !thread.design_agent {
        return None;
    }
    thread.awaited.as_ref()
}

fn holder(thread: &Thread) -> Option<&PlumeName> {
    let hold = wants_reply(thread)?.hold.as_ref()?;
    Some(&hold.by)
}

pub fn take_reply(
    threads: &[Thread],
    plume: &PlumeName,
    now: UnixMillis,
    lease: &Lease,
) -> Option<Thread> {
    let held = threads.iter().find(|thread| holder(thread) == Some(plume));
    let free = || {
        threads
            .iter()
            .filter_map(|thread| Some((wants_reply(thread)?, thread)))
            .filter(|(awaited, _)| awaited.hold.as_ref().is_none_or(|hold| hold.until <= now))
            .min_by_key(|(awaited, thread)| (awaited.asked_at, &thread.id))
            .map(|(_, thread)| thread)
    };
    let thread = held.or_else(free)?;
    let mut taken = thread.clone();
    let since = match holder(thread) {
        Some(by) if by == plume => thread.awaited.as_ref()?.hold.as_ref()?.since,
        Some(_) | None => now,
    };
    let awaited = taken.awaited.as_mut()?;
    awaited.hold = Some(ReplyHold {
        by: plume.clone(),
        since,
        until: now.plus(lease.ttl),
    });
    Some(taken)
}

fn own_hold<'t>(thread: &'t Thread, plume: &PlumeName) -> Result<&'t ReplyHold, ReplyError> {
    open(thread)?;
    let awaited = wants_reply(thread).ok_or(ReplyError::NotAwaited)?;
    match &awaited.hold {
        Some(hold) if &hold.by == plume => Ok(hold),
        Some(hold) => Err(ReplyError::HeldByOther {
            by: hold.by.clone(),
        }),
        None => Err(ReplyError::NotHeld),
    }
}

pub fn keep_reply(
    thread: &Thread,
    plume: &PlumeName,
    now: UnixMillis,
    lease: &Lease,
    let_go: bool,
) -> Result<Thread, ReplyError> {
    let hold = own_hold(thread, plume)?;
    let kept = (!let_go).then(|| ReplyHold {
        until: now.plus(lease.ttl),
        ..hold.clone()
    });
    let mut changed = thread.clone();
    if let Some(awaited) = changed.awaited.as_mut() {
        awaited.hold = kept;
    }
    Ok(changed)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Proposed {
    pub ruling: Option<Ruling>,
    pub drafts: Vec<DraftItem>,
    pub threads: Vec<ProposedThread>,
    pub repos: Vec<ProposedRepo>,
}

pub fn big_picture_id(number: u32) -> ThreadId {
    ThreadId::from_title("big picture", number)
}

pub fn big_picture(id: ThreadId, by: &PlumeName, at: UnixMillis) -> Thread {
    Thread {
        opened_for: None,
        id,
        title: Title::from_words("The big picture"),
        tags: BTreeSet::new(),
        repo: None,
        reads: BTreeSet::new(),
        started_by: by.clone(),
        started_at: at,
        messages: Vec::new(),
        decisions: Vec::new(),
        drafts: Vec::new(),
        sent: Vec::new(),
        closed: None,
        design_agent: true,
        awaited: None,
        proposals: Vec::new(),
        untitled: false,
        kind: ThreadKind::BigPicture,
        follows: BTreeSet::new(),
        issues: BTreeSet::new(),
    }
}

pub fn reply(
    thread: &Thread,
    plume: &PlumeName,
    at: UnixMillis,
    text: Prose,
    proposed: Option<Proposed>,
    on_board: &BTreeSet<ItemName>,
) -> Result<Thread, ReplyError> {
    let hold = own_hold(thread, plume)?.clone();
    reply_fits(thread, &text)?;
    let mut replied = thread.clone();
    replied.messages.push(Message {
        by: plume.clone(),
        at,
        text,
        designer: true,
    });
    let worth_keeping = |it: &Proposed| {
        it.ruling.is_some()
            || !it.drafts.is_empty()
            || !it.threads.is_empty()
            || !it.repos.is_empty()
    };
    if let Some(proposal) = proposed.filter(worth_keeping) {
        if thread.kind == ThreadKind::BigPicture && !proposal.drafts.is_empty() {
            return Err(BigPicture.into());
        }
        let drafts = proposed_drafts(thread, &proposal, on_board)?;
        let known = |id: &DecisionId| thread.decision(id).is_some();
        let unknown = proposal
            .threads
            .iter()
            .flat_map(|split| &split.follows)
            .find(|id| !known(id));
        if let Some(unknown) = unknown {
            return Err(UnknownDecision(unknown.clone()).into());
        }
        replied.proposals.push(Proposal {
            id: thread.next_proposal(),
            by: plume.clone(),
            at,
            ruling: proposal.ruling,
            drafts,
            threads: proposal.threads,
            repos: proposal.repos,
            handled: None,
            refused: None,
        });
    }
    replied.awaited = thread
        .awaited
        .as_ref()
        .filter(|awaited| awaited.asked_at > hold.since)
        .map(|awaited| Awaited {
            asked_at: awaited.asked_at,
            hold: None,
        });
    Ok(replied)
}

fn proposed_drafts(
    thread: &Thread,
    proposal: &Proposed,
    on_board: &BTreeSet<ItemName>,
) -> Result<Vec<DraftItem>, ReplyError> {
    let mut names = BTreeSet::new();
    let mut drafts = Vec::new();
    for draft in &proposal.drafts {
        if on_board.contains(&draft.name) || is_sent(thread, &draft.name) {
            return Err(ReplyError::NameTaken(draft.name.clone()));
        }
        if !names.insert(&draft.name) {
            return Err(ReplyError::DraftedTwice(draft.name.clone()));
        }
        if draft.repo.is_none() {
            return Err(ReplyError::NoRepo(draft.name.clone()));
        }
        let decision = match proposal.ruling {
            Some(_) => thread.next_decision(),
            None if thread.decision(&draft.decision).is_some() => draft.decision.clone(),
            None => return Err(UnknownDecision(draft.decision.clone()).into()),
        };
        drafts.push(DraftItem {
            decision,
            ..draft.clone()
        });
    }
    for draft in &drafts {
        let known = |need: &&ItemName| {
            names.contains(need)
                || on_board.contains(*need)
                || thread.drafts.iter().any(|other| &other.name == *need)
        };
        if let Some(unknown) = draft.needs.iter().find(|need| !known(need)) {
            return Err(ReplyError::UnknownNeed(unknown.clone()));
        }
    }
    Ok(drafts)
}

fn unhandled<'t>(
    thread: &'t Thread,
    id: &ProposalId,
    by: &PlumeName,
) -> Result<&'t Proposal, ProposalError> {
    open(thread)?;
    not_designer(thread, by)?;
    let proposal = thread
        .proposal(id)
        .ok_or_else(|| ProposalError::NoSuchProposal(id.clone()))?;
    match &proposal.handled {
        Some(handled) => Err(ProposalError::AlreadyHandled {
            by: handled.by.clone(),
            accepted: handled.accepted,
        }),
        None => Ok(proposal),
    }
}

fn handle(thread: &mut Thread, id: &ProposalId, handled: Handled) {
    if let Some(proposal) = thread.proposals.iter_mut().find(|it| &it.id == id) {
        proposal.handled = Some(handled);
    }
}

pub struct Acceptance<'a> {
    pub by: &'a PlumeName,
    pub at: UnixMillis,
    pub edited: Option<Ruling>,
    pub on_board: &'a BTreeSet<ItemName>,
    pub defaults: &'a DefaultChecks,
    pub replaces: bool,
    pub labels: &'a [DraftLabels],
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Replaced {
    pub name: ItemName,
    pub decision: DecisionId,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Accepted {
    pub thread: Thread,
    pub decision: Option<Decision>,
    pub items: Vec<Item>,
}

pub fn accept(
    thread: &Thread,
    id: &ProposalId,
    acceptance: &Acceptance<'_>,
) -> Result<Accepted, ProposalError> {
    let Acceptance {
        by,
        at,
        on_board,
        defaults,
        ..
    } = *acceptance;
    let proposal = unhandled(thread, id, by)?.clone();
    let mut accepted = thread.clone();
    let mut decision = None;
    if let Some(proposed) = &proposal.ruling {
        let ruling = acceptance
            .edited
            .clone()
            .unwrap_or_else(|| proposed.clone());
        let (decided, recorded) = match decide(thread, by, at, ruling, None) {
            Ok(done) => done,
            Err(DecideError::Closed(closed)) => return Err(closed.into()),
            Err(DecideError::OnlyProposes(only)) => return Err(only.into()),
        };
        accepted = decided;
        decision = Some(recorded);
    }
    if let Some(recorded) = &decision
        && let Some(stored) = accepted.proposals.iter_mut().find(|it| &it.id == id)
    {
        for split in &mut stored.threads {
            split.follows.insert(recorded.id.clone());
        }
    }
    let drafts: Vec<DraftItem> = proposal
        .drafts
        .iter()
        .map(|draft| {
            let filed = acceptance
                .labels
                .iter()
                .find_map(|labels| labels.on(draft))
                .unwrap_or_else(|| draft.clone());
            DraftItem {
                decision: decision
                    .as_ref()
                    .map_or_else(|| draft.decision.clone(), |it| it.id.clone()),
                ..filed
            }
        })
        .collect();
    let replaced = replaced_by(thread, &drafts);
    if !replaced.is_empty() && !acceptance.replaces {
        return Err(ProposalError::Replaces(replaced));
    }
    let items = proposed_items(&accepted, &drafts, at, on_board, defaults)?;
    accepted
        .drafts
        .retain(|old| !drafts.iter().any(|draft| draft.name == old.name));
    accepted
        .sent
        .extend(drafts.into_iter().map(|draft| SentItem {
            draft,
            by: by.clone(),
            at,
        }));
    let handled = Handled {
        by: by.clone(),
        at,
        accepted: true,
    };
    handle(&mut accepted, id, handled);
    if let Some(stored) = accepted.proposals.iter_mut().find(|it| &it.id == id) {
        stored.refused = None;
    }
    Ok(Accepted {
        thread: accepted,
        decision,
        items,
    })
}

fn replaced_by(thread: &Thread, drafts: &[DraftItem]) -> Vec<Replaced> {
    thread
        .drafts
        .iter()
        .filter(|old| {
            drafts
                .iter()
                .any(|draft| draft.name == old.name && draft.decision != old.decision)
        })
        .map(|old| Replaced {
            name: old.name.clone(),
            decision: old.decision.clone(),
        })
        .collect()
}

fn proposed_items(
    thread: &Thread,
    drafts: &[DraftItem],
    at: UnixMillis,
    on_board: &BTreeSet<ItemName>,
    defaults: &DefaultChecks,
) -> Result<Vec<Item>, ProposalError> {
    let proposed: BTreeSet<&ItemName> = drafts.iter().map(|draft| &draft.name).collect();
    let mut items = Vec::new();
    for draft in drafts {
        if on_board.contains(&draft.name) || is_sent(thread, &draft.name) {
            return Err(ProposalError::NameTaken(draft.name.clone()));
        }
        let known = |need: &&ItemName| proposed.contains(need) || on_board.contains(*need);
        if let Some(unknown) = draft.needs.iter().find(|need| !known(need)) {
            return Err(ProposalError::UnknownNeed(unknown.clone()));
        }
        if draft.repo.is_none() {
            return Err(ProposalError::NoRepo(draft.name.clone()));
        }
        let item = item_from(thread, draft, at, defaults);
        items.push(item);
    }
    Ok(items)
}

pub fn refuse(thread: &Thread, id: &ProposalId, refusal: Refusal) -> Thread {
    let at = refusal.at;
    let mut refused = thread.clone();
    if let Some(stored) = refused.proposals.iter_mut().find(|it| &it.id == id) {
        stored.refused = Some(refusal);
    }
    if refused.design_agent && refused.awaited.is_none() {
        refused.awaited = Some(Awaited {
            asked_at: at,
            hold: None,
        });
    }
    refused
}

pub fn discard_proposal(
    thread: &Thread,
    id: &ProposalId,
    by: &PlumeName,
    at: UnixMillis,
) -> Result<Thread, ProposalError> {
    unhandled(thread, id, by)?;
    let mut discarded = thread.clone();
    let handled = Handled {
        by: by.clone(),
        at,
        accepted: false,
    };
    handle(&mut discarded, id, handled);
    Ok(discarded)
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

pub fn file(thread: &Thread, filing: &ThreadFiling) -> Result<Thread, Closed> {
    open(thread)?;
    Ok(filing.applied_to(thread))
}

pub fn opened_for(id: ThreadId, item: &Item, by: &PlumeName, at: UnixMillis) -> Thread {
    Thread {
        id,
        title: item.title.clone(),
        tags: item.tags.clone(),
        repo: item.brief.repo.clone(),
        reads: item.brief.reads.clone(),
        started_by: by.clone(),
        started_at: at,
        messages: Vec::new(),
        decisions: Vec::new(),
        drafts: Vec::new(),
        sent: Vec::new(),
        closed: None,
        design_agent: true,
        awaited: Some(Awaited {
            asked_at: at,
            hold: None,
        }),
        proposals: Vec::new(),
        untitled: false,
        kind: ThreadKind::Feature,
        follows: BTreeSet::new(),
        opened_for: Some(item.name.clone()),
        issues: item.links.issues.clone(),
    }
}

pub fn asked_in(thread: &Thread, at: UnixMillis) -> Thread {
    let mut asked = reopen(thread);
    if asked.design_agent && asked.awaited.is_none() {
        asked.awaited = Some(Awaited {
            asked_at: at,
            hold: None,
        });
    }
    asked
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
) -> Result<(Thread, Decision), DecideError> {
    open(thread)?;
    not_designer(thread, by)?;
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
) -> Result<(Thread, Decision), EditError> {
    not_designer(thread, by)?;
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
    if thread.kind == ThreadKind::BigPicture {
        return Err(BigPicture.into());
    }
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
    not_designer(thread, by)?;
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
        if draft.repo.is_none() {
            return Err(SendError::NoRepo(draft.name.clone()));
        }
        let item = item_from(thread, draft, at, defaults);
        items.push(item);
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
    item_from_draft(&thread.tags, draft, at, defaults)
}

pub(crate) fn item_from_draft(
    fallback_tags: &BTreeSet<Tag>,
    draft: &DraftItem,
    at: UnixMillis,
    defaults: &DefaultChecks,
) -> Item {
    let tags = if draft.tags.is_empty() {
        fallback_tags.clone()
    } else {
        draft.tags.clone()
    };
    let brief = defaults.fill(Brief {
        outcome: Some(draft.outcome.clone()),
        why: draft.why.clone(),
        repo: draft.repo.clone(),
        checks: draft.checks.clone(),
        paths: draft.paths.clone(),
        out_of_scope: draft.out_of_scope.clone(),
        reads: draft.reads.clone(),
        ..Brief::default()
    });
    Item {
        name: draft.name.clone(),
        title: draft.title.clone(),
        task: Task::Work,
        level: ItemLevel::default(),
        priority: draft.priority,
        tags,
        brief,
        links: Links {
            needs: draft.needs.clone(),
            decided_in: Some(draft.decision.clone()),
            issues: draft.issues.clone(),
            ..Links::default()
        },
        added_at: at,
        state: ItemState::Open,
        given_up_by: BTreeMap::new(),
        built_by: BTreeSet::new(),
        needs_person: false,
        to_explain: None,
        withdrawn: None,
        claimed_before: false,
        first_claimed_at: None,
        worked: std::time::Duration::ZERO,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DesignShare<'i> {
    Sole(&'i ItemName),
    Shared(Vec<&'i ItemName>),
    Nobody,
}

pub fn design_share<'i>(thread: &Thread, items: &[&'i Item]) -> DesignShare<'i> {
    if let Some(asked) = &thread.opened_for {
        return items
            .iter()
            .find(|item| &item.name == asked)
            .map_or(DesignShare::Nobody, |item| DesignShare::Sole(&item.name));
    }
    let mut sent: Vec<&'i ItemName> = items
        .iter()
        .filter(|item| {
            let decision = item.links.decided_in.as_ref();
            decision.is_some_and(|decision| decision.thread() == &thread.id)
        })
        .map(|item| &item.name)
        .collect();
    sent.sort();
    match sent.as_slice() {
        [] => DesignShare::Nobody,
        [only] => DesignShare::Sole(only),
        _ => DesignShare::Shared(sent),
    }
}

pub fn items_from<'i>(thread: &Thread, items: &[&'i Item]) -> BTreeSet<&'i ItemName> {
    let mut from: BTreeSet<&ItemName> = items
        .iter()
        .filter(|item| {
            let decided_here = item
                .links
                .decided_in
                .as_ref()
                .is_some_and(|decision| decision.thread() == &thread.id);
            decided_here || thread.opened_for.as_ref() == Some(&item.name)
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
        CheckCommand, DraftItem, DraftLabels, ItemName, Line, Outcome, PlumeName, Proposal,
        ProposedRepo, ProposedThread, Prose, Refusal, RepoName, Ruling, Tag, Thread, ThreadFiling,
        ThreadId, Title, UnixMillis,
    };

    use super::{
        Acceptance, BigPicture, Closed, DecideError, DesignShare, DiscardError, DraftError,
        EditError, OnlyProposes, ProposalError, Proposed, Replaced, ReplyError, SendError,
        UnknownDecision, accept, asked_in, big_picture, big_picture_id, close, decide,
        design_share, discard, discard_proposal, draft, edit, items_from, keep_reply, opened_for,
        refuse, reopen, reply, say, send, switch, take_reply,
    };
    use crate::{DefaultChecks, Item, Lease, Links, SHORT_REPLY, Task, TooLong};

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
            opened_for: None,
            id: ThreadId::parse("tokens").unwrap(),
            title: Title::parse("Tokens").unwrap(),
            tags: [Tag::parse("auth").unwrap()].into(),
            repo: Some(RepoName::parse("plumage").unwrap()),
            reads: BTreeSet::default(),
            started_by: ethan(),
            started_at: at(1),
            messages: Vec::new(),
            decisions: Vec::new(),
            drafts: Vec::new(),
            sent: Vec::new(),
            closed: None,
            design_agent: false,
            awaited: None,
            proposals: Vec::new(),
            untitled: false,
            kind: plumage_kernel::ThreadKind::Feature,
            follows: std::collections::BTreeSet::new(),
            issues: BTreeSet::new(),
        }
    }

    fn reads(repos: BTreeSet<RepoName>) -> ThreadFiling {
        ThreadFiling {
            reads: Some(repos),
            ..ThreadFiling::default()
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
            repo: Some(repo()),
            checks: Vec::new(),
            paths: Vec::new(),
            out_of_scope: Vec::new(),
            reads: BTreeSet::new(),
            needs: needs.iter().map(|raw| name(raw)).collect(),
            issues: linked_issues(),
            priority: false,
        }
    }

    fn linked_issues() -> BTreeSet<plumage_kernel::IssueRef> {
        [plumage_kernel::IssueRef::parse("https://github.com/acme/widgets/issues/42").unwrap()]
            .into()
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
            Err(DecideError::Closed(refusal))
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
            Err(EditError::UnknownDecision(UnknownDecision(
                both.next_decision()
            )))
        );
    }

    #[test]
    fn drafts_read_only_the_repos_they_name() {
        let design = RepoName::parse("design").unwrap();
        let notes = RepoName::parse("notes").unwrap();
        let reading = super::file(&thread(), &reads([design.clone()].into())).unwrap();
        assert_eq!(reading.reads, [design.clone()].into());
        let closed = close(&reading, &ethan(), at(2));
        assert_eq!(
            super::file(&closed, &reads(BTreeSet::new())),
            Err(Closed { by: ethan() })
        );
        let (decided, _) = decide(&reading, &ethan(), at(2), ruling("Daily"), None).unwrap();
        let board = BTreeSet::new();
        let checked = |raw| DraftItem {
            checks: vec![CheckCommand::parse("just check").unwrap()],
            ..drafted(raw, &decided, &[])
        };
        let plain = draft(&decided, checked("plain"), &board).unwrap();
        let own = DraftItem {
            reads: [notes.clone()].into(),
            ..checked("own")
        };
        let both = draft(&plain, own, &board).unwrap();
        let defaults = DefaultChecks::default();
        let (_, items) = send(&both, &ethan(), at(3), &board, &defaults).unwrap();
        assert_eq!(items[0].brief.reads, BTreeSet::new());
        assert_eq!(items[1].brief.reads, [notes].into());
        assert_ne!(reading.reads, BTreeSet::new());
    }

    #[test]
    fn a_draft_with_no_checks_is_sent_and_one_with_no_repo_is_not() {
        let (decided, _) = decide(&thread(), &ethan(), at(2), ruling("Daily"), None).unwrap();
        let board = BTreeSet::new();
        let bare = draft(&decided, drafted("bare", &decided, &[]), &board).unwrap();
        let (_, items) = send(&bare, &ethan(), at(3), &board, &DefaultChecks::default()).unwrap();
        assert_eq!(items[0].brief.checks, Vec::new());
        let unfiled = DraftItem {
            repo: None,
            ..drafted("unfiled", &decided, &[])
        };
        let nowhere = draft(&decided, unfiled, &board).unwrap();
        assert_eq!(nowhere.repo, Some(repo()));
        assert_eq!(
            send(&nowhere, &ethan(), at(3), &board, &DefaultChecks::default()).map(|(t, _)| t),
            Err(SendError::NoRepo(name("unfiled")))
        );
    }

    #[test]
    fn a_priority_draft_is_sent_as_a_priority_item() {
        let (decided, _) = decide(&thread(), &ethan(), at(2), ruling("Daily"), None).unwrap();
        let board = BTreeSet::new();
        let urgent = DraftItem {
            priority: true,
            ..drafted("urgent", &decided, &[])
        };
        let one = draft(&decided, urgent, &board).unwrap();
        let both = draft(&one, drafted("plain", &one, &[]), &board).unwrap();
        let (_, items) = send(&both, &ethan(), at(3), &board, &DefaultChecks::default()).unwrap();
        let priorities: Vec<_> = items
            .iter()
            .map(|item| (item.name.as_str(), item.priority))
            .collect();
        assert_eq!(priorities, [("urgent", true), ("plain", false)]);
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
        let frame = DraftItem {
            reads: [RepoName::parse("design").unwrap()].into(),
            ..drafted("frame", &one, &["rotate"])
        };
        let two = draft(&one, frame, &board).unwrap();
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
        assert_eq!(frame.links.issues, linked_issues());
        assert_eq!(frame.tags, two.tags);
        assert_eq!(frame.brief.repo, two.repo);
        assert_eq!(
            frame.brief.reads,
            [RepoName::parse("design").unwrap()].into()
        );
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
        let from: Vec<&str> = items_from(&two, &all)
            .into_iter()
            .map(ItemName::as_str)
            .collect();
        assert_eq!(from, ["frame", "frame-rework-1", "rotate", "verify-frame"]);
    }

    #[test]
    fn a_thread_that_sent_several_items_shares_its_design_and_one_that_sent_one_gives_it_whole() {
        let board = BTreeSet::new();
        let defaults = DefaultChecks::default();
        let (decided, _) = decide(&thread(), &ethan(), at(2), ruling("Daily"), None).unwrap();
        let first = DraftItem {
            checks: vec![CheckCommand::parse("just check").unwrap()],
            ..drafted("rotate", &decided, &[])
        };
        let second = DraftItem {
            checks: vec![CheckCommand::parse("just check").unwrap()],
            ..drafted("frame", &decided, &[])
        };
        let both = draft(&decided, first.clone(), &board).unwrap();
        let both = draft(&both, second, &board).unwrap();
        let (two, items) = send(&both, &ethan(), at(3), &board, &defaults).unwrap();
        let (rotate, frame) = (&items[0], &items[1]);
        let other = Item {
            name: name("other"),
            links: Links::default(),
            ..rotate.clone()
        };
        let all = [rotate, frame, &other];
        let mut sent = vec![&rotate.name, &frame.name];
        sent.sort();
        assert_eq!(design_share(&two, &all), DesignShare::Shared(sent));
        assert_eq!(
            design_share(&two, &[rotate, &other]),
            DesignShare::Sole(&rotate.name)
        );
        assert_eq!(design_share(&two, &[&other]), DesignShare::Nobody);
    }

    #[test]
    fn a_question_about_an_item_from_no_thread_opens_one_named_after_it() {
        let board = BTreeSet::new();
        let defaults = DefaultChecks::default();
        let (decided, _) = decide(&thread(), &ethan(), at(2), ruling("Daily"), None).unwrap();
        let checked = DraftItem {
            checks: vec![CheckCommand::parse("just check").unwrap()],
            ..drafted("lonely", &decided, &[])
        };
        let drafted_once = draft(&decided, checked, &board).unwrap();
        let (_, items) = send(&drafted_once, &ethan(), at(3), &board, &defaults).unwrap();
        let lonely = Item {
            links: Links::default(),
            ..items[0].clone()
        };
        let id = ThreadId::from_title(lonely.title.as_str(), 1);
        let opened = opened_for(id.clone(), &lonely, &barn(), at(9));
        assert_eq!(opened.title, lonely.title);
        assert_eq!(opened.repo, lonely.brief.repo);
        assert_eq!(opened.started_by, barn());
        assert!(opened.design_agent && opened.awaited.is_some());
        let rework = Item {
            name: name("lonely-rework-1"),
            links: Links {
                reworks: Some(name("lonely")),
                ..Links::default()
            },
            ..lonely.clone()
        };
        let all = [&lonely, &rework];
        let from: Vec<&str> = items_from(&opened, &all)
            .into_iter()
            .map(ItemName::as_str)
            .collect();
        assert_eq!(from, ["lonely", "lonely-rework-1"]);

        let quiet = Thread {
            design_agent: true,
            awaited: None,
            ..close(&thread(), &ethan(), at(4))
        };
        let asked = asked_in(&quiet, at(10));
        assert_eq!(asked.closed, None);
        assert_eq!(asked.awaited.map(|awaited| awaited.asked_at), Some(at(10)));
        let off = Thread {
            design_agent: false,
            ..thread()
        };
        assert_eq!(asked_in(&off, at(10)).awaited, None);
    }

    fn barn() -> PlumeName {
        PlumeName::parse("barn").unwrap()
    }

    fn lease() -> Lease {
        Lease {
            ttl: std::time::Duration::from_secs(60),
        }
    }

    fn repo() -> RepoName {
        RepoName::parse("plumage").unwrap()
    }

    fn asked() -> Thread {
        let on = switch(&thread(), true).unwrap();
        say(
            &on,
            &ethan(),
            at(10),
            Prose::parse("How should tokens rotate?").unwrap(),
        )
        .unwrap()
    }

    #[test]
    fn a_reply_is_awaited_only_while_the_designer_is_on_whatever_repo_it_hints_at() {
        let off = say(&thread(), &ethan(), at(2), Prose::parse("Hi").unwrap()).unwrap();
        assert_eq!(off.awaited, None);
        assert_eq!(
            take_reply(std::slice::from_ref(&off), &barn(), at(3), &lease()),
            None
        );
        let on = switch(&off, true).unwrap();
        assert_eq!(on.awaited.as_ref().map(|it| it.asked_at), Some(at(2)));
        assert_eq!(switch(&on, false).unwrap().awaited, None);
        let elsewhere = Thread {
            repo: Some(RepoName::parse("other").unwrap()),
            ..on.clone()
        };
        let taken = take_reply(&[elsewhere], &barn(), at(3), &lease()).unwrap();
        assert_eq!(taken.repo, Some(RepoName::parse("other").unwrap()));
        assert_eq!(
            switch(&close(&on, &ethan(), at(4)), true),
            Err(Closed { by: ethan() })
        );
    }

    #[test]
    fn a_long_reply_is_refused_unless_the_person_asked_for_detail() {
        let board = BTreeSet::new();
        let long = || Prose::parse(&"word ".repeat(300)).unwrap();
        let on = switch(&thread(), true).unwrap();
        let asked = say(&on, &ethan(), at(2), Prose::parse("Which?").unwrap()).unwrap();
        let held = take_reply(&[asked], &barn(), at(3), &lease()).unwrap();
        assert_eq!(
            reply(&held, &barn(), at(4), long(), None, &board),
            Err(ReplyError::TooLong(TooLong { max: SHORT_REPLY }))
        );
        let pressed = say(&on, &ethan(), at(2), Prose::parse("More detail?").unwrap()).unwrap();
        let held = take_reply(&[pressed], &barn(), at(3), &lease()).unwrap();
        assert!(reply(&held, &barn(), at(4), long(), None, &board).is_ok());
    }

    #[test]
    fn one_designer_holds_a_reply_until_it_lapses() {
        let waiting = asked();
        let held = take_reply(&[waiting], &barn(), at(11), &lease()).unwrap();
        let holding = held.awaited.as_ref().unwrap().hold.clone().unwrap();
        assert_eq!((holding.by.clone(), holding.since), (barn(), at(11)));
        let closed = close(&held, &ethan(), at(12));
        let text = Prose::parse("Too late.").unwrap();
        assert_eq!(
            reply(&closed, &barn(), at(13), text, None, &BTreeSet::new()),
            Err(ReplyError::Closed(Closed { by: ethan() }))
        );
        let tawny = PlumeName::parse("tawny").unwrap();
        assert_eq!(
            take_reply(std::slice::from_ref(&held), &tawny, at(12), &lease()),
            None
        );
        assert_eq!(
            keep_reply(&held, &tawny, at(12), &lease(), false),
            Err(ReplyError::HeldByOther { by: barn() })
        );
        let again = take_reply(std::slice::from_ref(&held), &barn(), at(20), &lease()).unwrap();
        assert_eq!(again.awaited.unwrap().hold.unwrap().since, at(11));
        let lapsed = holding.until.plus(std::time::Duration::from_secs(1));
        assert!(take_reply(std::slice::from_ref(&held), &tawny, lapsed, &lease()).is_some());
        let free = keep_reply(&held, &barn(), at(13), &lease(), true).unwrap();
        assert_eq!(
            keep_reply(&free, &barn(), at(14), &lease(), false),
            Err(ReplyError::NotHeld)
        );
        assert_eq!(
            keep_reply(&thread(), &barn(), at(14), &lease(), false),
            Err(ReplyError::NotAwaited)
        );
    }

    fn proposed_in_reply() -> (Thread, Proposal, BTreeSet<ItemName>) {
        let held = take_reply(&[asked()], &barn(), at(11), &lease()).unwrap();
        let (held, _) = decide(&held, &ethan(), at(12), ruling("Daily"), None).unwrap();
        let board = BTreeSet::from([name("login")]);
        let proposed = Proposed {
            ruling: Some(ruling("Daily, at midnight")),
            drafts: vec![drafted("rotate", &held, &["login"])],
            threads: Vec::new(),
            repos: Vec::new(),
        };
        let text = Prose::parse("Rotate daily; here is the work.").unwrap();
        let replied = reply(&held, &barn(), at(13), text, Some(proposed), &board).unwrap();
        let proposal = replied.proposals[0].clone();
        (replied, proposal, board)
    }

    fn checked() -> DefaultChecks {
        let mut defaults = DefaultChecks::default();
        defaults.add(
            RepoName::parse("plumage").unwrap(),
            CheckCommand::parse("just check").unwrap(),
        );
        defaults
    }

    fn accepting<'a>(
        by: &'a PlumeName,
        on_board: &'a BTreeSet<ItemName>,
        defaults: &'a DefaultChecks,
    ) -> Acceptance<'a> {
        Acceptance {
            by,
            at: at(15),
            edited: None,
            on_board,
            defaults,
            replaces: false,
            labels: &[],
        }
    }

    #[test]
    fn accepting_a_proposal_puts_its_work_on_the_board() {
        let (replied, proposal, board) = proposed_in_reply();
        let edited = ruling("Daily, at noon");
        let (person, defaults) = (ethan(), checked());
        let taken = accept(
            &replied,
            &proposal.id,
            &Acceptance {
                edited: Some(edited.clone()),
                ..accepting(&person, &board, &defaults)
            },
        )
        .unwrap();
        let decision = taken.decision.unwrap();
        assert_eq!(
            (decision.first.by.clone(), decision.ruling()),
            (ethan(), &edited)
        );
        assert_eq!(taken.items.len(), 1);
        assert_eq!(taken.items[0].links.decided_in, Some(decision.id.clone()));
        assert_eq!(taken.thread.drafts, [] as [DraftItem; 0]);
        assert_eq!(taken.thread.sent[0].draft.decision, decision.id);
        let design = RepoName::parse("design").unwrap();
        let labels = [DraftLabels {
            name: name("rotate"),
            tags: [Tag::parse("security").unwrap()].into(),
            repo: Some(design.clone()),
            reads: [RepoName::parse("notes").unwrap()].into(),
        }];
        let mut on_design = checked();
        on_design.add(design.clone(), CheckCommand::parse("just test").unwrap());
        let filed = accept(
            &replied,
            &proposal.id,
            &Acceptance {
                labels: &labels,
                ..accepting(&person, &board, &on_design)
            },
        )
        .unwrap();
        assert_eq!(filed.items[0].brief.repo, Some(design));
        assert_eq!(filed.items[0].tags, labels[0].tags);
        assert_eq!(filed.items[0].brief.reads, labels[0].reads);
        assert_eq!(filed.thread.sent[0].draft.tags, labels[0].tags);
        assert_eq!(
            accept(
                &taken.thread,
                &proposal.id,
                &accepting(&person, &board, &defaults)
            )
            .map(|it| it.thread),
            Err(ProposalError::AlreadyHandled {
                by: ethan(),
                accepted: true
            })
        );
        let missing = taken.thread.next_proposal();
        assert_eq!(
            discard_proposal(&taken.thread, &missing, &ethan(), at(16)),
            Err(ProposalError::NoSuchProposal(missing))
        );
        let put_aside = discard_proposal(&replied, &proposal.id, &ethan(), at(16)).unwrap();
        assert_eq!(put_aside.drafts, [] as [DraftItem; 0]);
        assert_eq!(
            discard_proposal(
                &close(&put_aside, &ethan(), at(17)),
                &proposal.id,
                &ethan(),
                at(18)
            ),
            Err(ProposalError::Closed(Closed { by: ethan() }))
        );
        assert_eq!(put_aside.last_active(), at(16));
    }

    #[test]
    fn a_proposal_whose_work_cannot_go_is_not_accepted() {
        let (replied, proposal, board) = proposed_in_reply();
        let (person, defaults) = (ethan(), checked());
        let taken_board = BTreeSet::from([name("login"), name("rotate")]);
        let empty = BTreeSet::new();
        for (on_board, defaults, refusal) in [
            (
                &taken_board,
                &defaults,
                ProposalError::NameTaken(name("rotate")),
            ),
            (&empty, &defaults, ProposalError::UnknownNeed(name("login"))),
        ] {
            assert_eq!(
                accept(
                    &replied,
                    &proposal.id,
                    &accepting(&person, on_board, defaults)
                )
                .map(|it| it.thread),
                Err(refusal)
            );
        }
        let unfiled = [DraftLabels {
            name: name("rotate"),
            tags: BTreeSet::new(),
            repo: None,
            reads: BTreeSet::new(),
        }];
        assert_eq!(
            accept(
                &replied,
                &proposal.id,
                &Acceptance {
                    labels: &unfiled,
                    ..accepting(&person, &board, &defaults)
                },
            )
            .map(|it| it.thread),
            Err(ProposalError::NoRepo(name("rotate")))
        );
        let reason = Prose::parse("rotate names no checks").unwrap();
        let refusal = Refusal {
            by: ethan(),
            at: at(15),
            reason,
        };
        let quiet = Thread {
            design_agent: false,
            ..replied.clone()
        };
        let unasked = refuse(&quiet, &proposal.id, refusal.clone());
        assert_eq!(unasked.awaited, None);
        let refused = refuse(&replied, &proposal.id, refusal.clone());
        assert_eq!(
            refused.proposal(&proposal.id).unwrap().refused,
            Some(refusal.clone())
        );
        let asked = refuse(&replied, &proposal.id, refusal);
        assert_eq!(asked.awaited.map(|it| it.asked_at), Some(at(15)));
        let taken = accept(
            &refused,
            &proposal.id,
            &accepting(&person, &board, &defaults),
        );
        let thread = taken.unwrap().thread;
        assert_eq!(thread.proposal(&proposal.id).unwrap().refused, None);
    }

    #[test]
    fn accepting_over_drafts_of_another_decision_asks_first() {
        let (replied, proposal, board) = proposed_in_reply();
        let earlier = replied.decisions[0].id.clone();
        let hand_written = draft(&replied, drafted("rotate", &replied, &[]), &board).unwrap();
        let (person, defaults) = (ethan(), checked());
        assert_eq!(
            accept(
                &hand_written,
                &proposal.id,
                &accepting(&person, &board, &defaults)
            )
            .map(|it| it.thread),
            Err(ProposalError::Replaces(vec![Replaced {
                name: name("rotate"),
                decision: earlier,
            }]))
        );
        let refusal = ProposalError::Replaces(vec![Replaced {
            name: name("rotate"),
            decision: replied.decisions[0].id.clone(),
        }]);
        assert_eq!(
            refusal.to_string(),
            "it replaces drafts of other decisions: rotate (tokens-d1)"
        );
        let taken = accept(
            &hand_written,
            &proposal.id,
            &Acceptance {
                replaces: true,
                ..accepting(&person, &board, &defaults)
            },
        )
        .unwrap();
        assert_eq!(taken.thread.drafts, [] as [DraftItem; 0]);
        assert_eq!(taken.thread.sent.len(), 1);
        assert_eq!(taken.items[0].name, name("rotate"));
    }

    #[test]
    fn the_big_picture_proposes_decisions_and_feature_threads_but_no_drafts() {
        let started = big_picture(big_picture_id(1), &ethan(), at(1));
        assert_eq!(started.id.as_str(), "big-picture");
        let on = say(&started, &ethan(), at(10), Prose::parse("How?").unwrap()).unwrap();
        let held = take_reply(&[on], &barn(), at(11), &lease()).unwrap();
        let (held, _) = decide(&held, &ethan(), at(12), ruling("Workers"), None).unwrap();
        let board = BTreeSet::new();
        let rotate = drafted("rotate", &held, &[]);
        assert_eq!(
            draft(&held, rotate.clone(), &board),
            Err(DraftError::BigPicture(BigPicture))
        );
        let text = || Prose::parse("Two features.").unwrap();
        let drafting = Proposed {
            ruling: None,
            drafts: vec![rotate],
            threads: Vec::new(),
            repos: Vec::new(),
        };
        assert_eq!(
            reply(&held, &barn(), at(13), text(), Some(drafting), &board),
            Err(ReplyError::BigPicture(BigPicture))
        );
        let first = held.decisions[0].id.clone();
        let splitting = Proposed {
            ruling: Some(ruling("Tokens apart")),
            drafts: Vec::new(),
            threads: vec![ProposedThread {
                title: Title::parse("Token rotation").unwrap(),
                about: Prose::parse("How tokens rotate.").unwrap(),
                follows: [first.clone()].into(),
            }],
            repos: Vec::new(),
        };
        let replied = reply(&held, &barn(), at(13), text(), Some(splitting), &board).unwrap();
        let id = replied.proposals[0].id.clone();
        let (person, defaults) = (ethan(), DefaultChecks::default());
        let accepted = accept(&replied, &id, &accepting(&person, &board, &defaults))
            .unwrap()
            .thread;
        let recorded = accepted.decisions[1].id.clone();
        let stored = accepted.proposal(&id).unwrap();
        assert_eq!(stored.threads[0].follows, [first, recorded].into());
    }

    #[test]
    fn a_designer_names_the_repo_of_every_draft() {
        let held = take_reply(&[asked()], &barn(), at(11), &lease()).unwrap();
        let (held, _) = decide(&held, &ethan(), at(12), ruling("Daily"), None).unwrap();
        let unfiled = DraftItem {
            repo: None,
            ..drafted("rotate", &held, &[])
        };
        let proposed = Proposed {
            ruling: Some(ruling("Daily")),
            drafts: vec![unfiled],
            threads: Vec::new(),
            repos: Vec::new(),
        };
        let text = Prose::parse("Rotate daily.").unwrap();
        assert_eq!(
            reply(
                &held,
                &barn(),
                at(12),
                text,
                Some(proposed),
                &BTreeSet::new()
            ),
            Err(ReplyError::NoRepo(name("rotate")))
        );
    }

    #[test]
    fn a_designer_only_proposes() {
        let held = take_reply(&[asked()], &barn(), at(11), &lease()).unwrap();
        let (with_decision, _) = decide(&held, &ethan(), at(12), ruling("Daily"), None).unwrap();
        let held = with_decision;
        let board = BTreeSet::from([name("login")]);
        let text = || Prose::parse("Rotate daily; here is the work.").unwrap();
        let proposing = |drafts: Vec<DraftItem>, with_ruling: bool| {
            Some(Proposed {
                ruling: with_ruling.then(|| ruling("Daily, at midnight")),
                drafts,
                threads: Vec::new(),
                repos: Vec::new(),
            })
        };
        let rotate = drafted("rotate", &held, &["login"]);
        for (drafts, with_ruling, refusal) in [
            (
                vec![drafted("login", &held, &[])],
                true,
                ReplyError::NameTaken(name("login")),
            ),
            (
                vec![rotate.clone(), rotate.clone()],
                true,
                ReplyError::DraftedTwice(name("rotate")),
            ),
            (
                vec![drafted("frame", &held, &["nowhere"])],
                true,
                ReplyError::UnknownNeed(name("nowhere")),
            ),
            (
                vec![DraftItem {
                    decision: held.next_decision(),
                    ..rotate.clone()
                }],
                false,
                ReplyError::UnknownDecision(UnknownDecision(held.next_decision())),
            ),
        ] {
            assert_eq!(
                reply(
                    &held,
                    &barn(),
                    at(13),
                    text(),
                    proposing(drafts, with_ruling),
                    &board
                ),
                Err(refusal)
            );
        }
        let replied = reply(
            &held,
            &barn(),
            at(13),
            text(),
            proposing(vec![rotate.clone()], true),
            &board,
        )
        .unwrap();
        assert_eq!(replied.awaited, None);
        assert_eq!(replied.decisions.len(), 1);
        assert_eq!(replied.drafts, [] as [plumage_kernel::DraftItem; 0]);
        let proposal = replied.proposals[0].clone();
        assert_eq!(proposal.drafts[0].decision, held.next_decision());
        assert_eq!(
            reply(&replied, &barn(), at(14), text(), None, &board),
            Err(ReplyError::NotAwaited)
        );
        let only = OnlyProposes { by: barn() };
        assert_eq!(
            decide(&replied, &barn(), at(14), ruling("x"), None).map(|(_, d)| d),
            Err(DecideError::OnlyProposes(only.clone()))
        );
        assert_eq!(
            edit(
                &replied,
                &held.decisions[0].id,
                &barn(),
                at(14),
                ruling("x")
            )
            .map(|(_, d)| d),
            Err(EditError::OnlyProposes(only.clone()))
        );
        let (designer, defaults) = (barn(), DefaultChecks::default());
        assert_eq!(
            accept(
                &replied,
                &proposal.id,
                &accepting(&designer, &board, &defaults)
            )
            .map(|it| it.thread),
            Err(ProposalError::OnlyProposes(only.clone()))
        );
        let drafted = draft(&replied, drafted("frame", &replied, &[]), &board).unwrap();
        assert_eq!(
            send(&drafted, &barn(), at(14), &board, &DefaultChecks::default()).map(|(t, _)| t),
            Err(SendError::OnlyProposes(only))
        );
    }

    #[test]
    fn a_designer_proposes_adding_a_repo_the_roost_does_not_hold() {
        let held = take_reply(&[asked()], &barn(), at(11), &lease()).unwrap();
        let elsewhere = ProposedRepo {
            name: RepoName::parse("billing").unwrap(),
            remote: Line::parse("git@example.com:acme/billing.git").unwrap(),
        };
        let proposing = Proposed {
            ruling: None,
            drafts: Vec::new(),
            threads: Vec::new(),
            repos: vec![elsewhere.clone()],
        };
        let text = Prose::parse("The invoices live in billing, which this roost lacks.").unwrap();
        let board = BTreeSet::new();
        let replied = reply(&held, &barn(), at(12), text, Some(proposing), &board).unwrap();
        let proposal = replied.proposals[0].clone();
        assert_eq!(proposal.repos, [elsewhere]);
        let (person, defaults) = (ethan(), DefaultChecks::default());
        let taken = accept(
            &replied,
            &proposal.id,
            &accepting(&person, &board, &defaults),
        )
        .unwrap();
        assert_eq!(taken.items, []);
        assert!(
            taken
                .thread
                .proposal(&proposal.id)
                .unwrap()
                .handled
                .is_some()
        );
    }

    #[test]
    fn a_person_who_writes_meanwhile_is_answered_next() {
        let held = take_reply(&[asked()], &barn(), at(11), &lease()).unwrap();
        let more = say(
            &held,
            &ethan(),
            at(12),
            Prose::parse("Also: tests?").unwrap(),
        )
        .unwrap();
        assert_eq!(
            more.awaited.as_ref().unwrap().hold.as_ref().unwrap().by,
            barn()
        );
        let replied = reply(
            &more,
            &barn(),
            at(13),
            Prose::parse("Daily.").unwrap(),
            None,
            &BTreeSet::new(),
        )
        .unwrap();
        let next = replied.awaited.unwrap();
        assert_eq!((next.asked_at, next.hold), (at(12), None));
        assert_eq!(replied.proposals, []);
    }
}
