use std::collections::BTreeSet;

use crate::{
    CheckCommand, DecisionId, IssueRef, ItemName, Line, Outcome, PlumeName, ProposalId, Prose,
    QuestionId, RepoName, Tag, ThreadId, Title, UnixMillis,
};

/// Something said in a design thread. A person writes under their login name; a plume, such as a
/// design agent, under its own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Message {
    pub by: PlumeName,
    pub at: UnixMillis,
    pub text: Prose,
    /// Written by a plume as the thread's designer, which only proposes, not by a person.
    pub designer: bool,
}

/// A designer plume writing a reply, until it lets go or its hold lapses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReplyHold {
    pub by: PlumeName,
    pub since: UnixMillis,
    pub until: UnixMillis,
}

/// A thread waits for its designer to answer what a person wrote.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Awaited {
    /// When the person wrote what is to be answered. Writing again moves it on.
    pub asked_at: UnixMillis,
    pub hold: Option<ReplyHold>,
}

/// Who took a proposal or put it aside, and when.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Handled {
    pub by: PlumeName,
    pub at: UnixMillis,
    pub accepted: bool,
}

/// Why a person could not accept a proposal: its work could not go on the board, so nothing of it
/// was taken. The designer sees it and can propose again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal {
    pub by: PlumeName,
    pub at: UnixMillis,
    pub reason: Prose,
}

/// What a designer suggests. None of it counts until a person accepts it: the decision is then
/// recorded under the person's name, and the drafts go on the board, linked to it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Proposal {
    pub id: ProposalId,
    pub by: PlumeName,
    pub at: UnixMillis,
    /// A decision to record. When there is one, every draft carries it out, and is given its id
    /// once it is recorded.
    pub ruling: Option<Ruling>,
    /// Work to draft. Without a ruling, each names a decision the thread has.
    pub drafts: Vec<DraftItem>,
    /// Feature threads to split the conversation into, started once a person accepts.
    pub threads: Vec<ProposedThread>,
    /// Repos the roost does not hold that the work lives in. Accepting it is how a person has
    /// them added; nothing clones them before that.
    pub repos: Vec<ProposedRepo>,
    pub handled: Option<Handled>,
    /// The last time a person tried to accept it and its work could not go. Cleared once accepted.
    pub refused: Option<Refusal>,
}

/// A feature thread a designer proposes to split out of a conversation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProposedThread {
    pub title: Title,
    /// What it is to work out, said first in it by the person who accepts.
    pub about: Prose,
    /// Decisions it follows from. With a ruling in the proposal, it follows that one too.
    pub follows: BTreeSet<DecisionId>,
}

/// A repo a designer found the work in that the roost does not hold, to be added once a person
/// accepts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProposedRepo {
    pub name: RepoName,
    /// Where it is cloned from, as `plumage repo add` takes it.
    pub remote: Line,
}

/// What a thread is for.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ThreadKind {
    /// One feature, worked out until its drafts are sent to the board.
    #[default]
    Feature,
    /// The standing place for the design as a whole. It records decisions and starts feature
    /// threads, and sends nothing to the board itself.
    BigPicture,
}

/// A designer plume that asked for replies to write, and when it last did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DesignerSeen {
    pub plume: PlumeName,
    pub repo: RepoName,
    pub at: UnixMillis,
}

/// What was decided, why, and what else was considered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ruling {
    pub decided: Line,
    pub why: Prose,
    /// The other ways that were weighed and not taken.
    pub considered: Vec<Line>,
}

/// One wording of a decision, as somebody wrote it down.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recorded {
    pub by: PlumeName,
    pub at: UnixMillis,
    pub ruling: Ruling,
}

/// A decision of a design thread. An edit is added after the first wording and never takes it
/// away, so anyone can see what it said before.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Decision {
    pub id: DecisionId,
    /// The question of a plume that this decision answered, if it came from one.
    pub answers: Option<QuestionId>,
    pub first: Recorded,
    /// Oldest first. The last one is what holds now.
    pub edits: Vec<Recorded>,
}

impl Decision {
    /// The wording that holds now.
    pub fn latest(&self) -> &Recorded {
        self.edits.last().unwrap_or(&self.first)
    }

    pub fn ruling(&self) -> &Ruling {
        &self.latest().ruling
    }

    /// Every wording, oldest first. The first one is how it was recorded.
    pub fn wordings(&self) -> impl Iterator<Item = &Recorded> {
        std::iter::once(&self.first).chain(&self.edits)
    }

    #[must_use]
    pub fn edited(&self, by: &PlumeName, at: UnixMillis, ruling: Ruling) -> Decision {
        let mut decision = self.clone();
        decision.edits.push(Recorded {
            by: by.clone(),
            at,
            ruling,
        });
        decision
    }
}

/// A work item drafted in a thread, with everything it needs on the board but the verification,
/// which Plumage adds itself once the work passes its checks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DraftItem {
    /// What the item is called on the board.
    pub name: ItemName,
    pub title: Title,
    /// The decision it carries out.
    pub decision: DecisionId,
    /// Left empty, the item gets the thread's tags.
    pub tags: BTreeSet<Tag>,
    pub outcome: Outcome,
    pub why: Option<Prose>,
    /// The one repo the item changes. A designer must name it; nothing defaults it from the
    /// thread.
    pub repo: Option<RepoName>,
    /// Left empty, the repo's default checks apply, as for any item.
    pub checks: Vec<CheckCommand>,
    pub paths: Vec<Line>,
    pub out_of_scope: Vec<Line>,
    /// Other repos to read beside the item's own, checked out apart from its work.
    pub reads: BTreeSet<RepoName>,
    /// Items, or other drafts of the thread, to finish first.
    pub needs: BTreeSet<ItemName>,
    /// Tracker issues the work is about, which stay the source of truth for what is asked.
    pub issues: BTreeSet<IssueRef>,
    /// Whether the item is taken before others once sent.
    pub priority: bool,
}

/// How a person files one proposed draft before accepting it: its tags, repo and the repos it
/// reads take the place of those the designer proposed. The item keeps them once on the board.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DraftLabels {
    /// The proposed draft it changes.
    pub name: ItemName,
    /// Left empty, the item gets the thread's tags.
    pub tags: BTreeSet<Tag>,
    /// Left out, the draft has no repo and cannot go on the board.
    pub repo: Option<RepoName>,
    pub reads: BTreeSet<RepoName>,
}

impl DraftLabels {
    /// The draft with these labels in the place of its own, if it is the one they name.
    #[must_use]
    pub fn on(&self, draft: &DraftItem) -> Option<DraftItem> {
        (self.name == draft.name).then(|| DraftItem {
            tags: self.tags.clone(),
            repo: self.repo.clone(),
            reads: self.reads.clone(),
            ..draft.clone()
        })
    }
}

/// A draft that is on the board now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SentItem {
    pub draft: DraftItem,
    pub by: PlumeName,
    pub at: UnixMillis,
}

/// Who closed a thread, and when.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Closing {
    pub by: PlumeName,
    pub at: UnixMillis,
}

/// Where a person works out what to build, until it is work on the board.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Thread {
    pub id: ThreadId,
    pub title: Title,
    pub tags: BTreeSet<Tag>,
    /// A hint for its designer of where the work may be, kept from when threads were filed under
    /// a repo. A thread belongs to no repo: each draft names its own.
    pub repo: Option<RepoName>,
    /// Hints for its designer of other repos to read. Drafts never take them.
    pub reads: BTreeSet<RepoName>,
    pub started_by: PlumeName,
    pub started_at: UnixMillis,
    /// Oldest first.
    pub messages: Vec<Message>,
    /// In the order they were recorded.
    pub decisions: Vec<Decision>,
    /// Waiting to be sent to the board, in the order they were first drafted.
    pub drafts: Vec<DraftItem>,
    /// On the board, in the order they were sent.
    pub sent: Vec<SentItem>,
    pub closed: Option<Closing>,
    /// Whether a designer plume answers what people write.
    pub design_agent: bool,
    /// Set while a person waits for the designer's reply.
    pub awaited: Option<Awaited>,
    /// In the order they were made.
    pub proposals: Vec<Proposal>,
    /// Nobody named it yet: its title is the first words said in it.
    pub untitled: bool,
    pub kind: ThreadKind,
    /// Decisions of other threads, such as the big picture's, that it follows from.
    pub follows: BTreeSet<DecisionId>,
    /// The item it was opened for, when a plume asked about an item that came from no thread.
    /// Questions about that item, its verifications and its reworks are answered here.
    pub opened_for: Option<ItemName>,
    /// Tracker issues the thread is about.
    pub issues: BTreeSet<IssueRef>,
}

/// How a thread is named and filed. Only what is set changes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ThreadFiling {
    pub title: Option<Title>,
    pub tags: Option<BTreeSet<Tag>>,
    /// Set to `Some(None)` to have it in no repo.
    pub repo: Option<Option<RepoName>>,
    pub reads: Option<BTreeSet<RepoName>>,
    pub issues: Option<BTreeSet<IssueRef>>,
}

impl ThreadFiling {
    /// The thread as filed this way.
    #[must_use]
    pub fn applied_to(&self, thread: &Thread) -> Thread {
        let mut filed = thread.clone();
        if let Some(title) = &self.title {
            filed.title = title.clone();
            filed.untitled = false;
        }
        if let Some(tags) = &self.tags {
            filed.tags.clone_from(tags);
        }
        if let Some(repo) = &self.repo {
            filed.repo.clone_from(repo);
        }
        if let Some(reads) = &self.reads {
            filed.reads.clone_from(reads);
        }
        if let Some(issues) = &self.issues {
            filed.issues.clone_from(issues);
        }
        filed
    }
}

impl Thread {
    /// The plumes that answered in it as its designer. They only ever propose here.
    pub fn designers(&self) -> BTreeSet<&PlumeName> {
        let wrote = self.messages.iter().filter(|message| message.designer);
        let proposed = self.proposals.iter().map(|proposal| &proposal.by);
        wrote.map(|message| &message.by).chain(proposed).collect()
    }

    pub fn proposal(&self, id: &ProposalId) -> Option<&Proposal> {
        self.proposals.iter().find(|proposal| &proposal.id == id)
    }

    /// The id the next proposal gets.
    pub fn next_proposal(&self) -> ProposalId {
        let count = u32::try_from(self.proposals.len()).unwrap_or(u32::MAX);
        ProposalId::of(&self.id, count.saturating_add(1))
    }

    pub fn decision(&self, id: &DecisionId) -> Option<&Decision> {
        self.decisions.iter().find(|decision| &decision.id == id)
    }

    /// The id the next decision gets.
    pub fn next_decision(&self) -> DecisionId {
        let count = u32::try_from(self.decisions.len()).unwrap_or(u32::MAX);
        DecisionId::of(&self.id, count.saturating_add(1))
    }

    /// When anything last happened in it.
    pub fn last_active(&self) -> UnixMillis {
        let said = self.messages.iter().map(|message| message.at);
        let decided = self
            .decisions
            .iter()
            .flat_map(|decision| decision.wordings().map(|wording| wording.at));
        let sent = self.sent.iter().map(|sent| sent.at);
        let closed = self.closed.iter().map(|closing| closing.at);
        let handled = self
            .proposals
            .iter()
            .filter_map(|proposal| proposal.handled.as_ref().map(|handled| handled.at));
        said.chain(decided)
            .chain(sent)
            .chain(closed)
            .chain(handled)
            .fold(self.started_at, std::cmp::max)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::{Decision, Message, Recorded, Ruling, Thread};
    use crate::{DecisionId, Line, PlumeName, Prose, ThreadId, Title, UnixMillis};

    fn ruling(decided: &str) -> Ruling {
        Ruling {
            decided: Line::parse(decided).unwrap(),
            why: Prose::parse("A leaked token lasts a day at most.").unwrap(),
            considered: vec![Line::parse("Hourly").unwrap()],
        }
    }

    #[test]
    fn an_edit_holds_and_keeps_what_came_before() {
        let thread = Thread {
            opened_for: None,
            id: ThreadId::parse("tokens").unwrap(),
            title: Title::parse("Tokens").unwrap(),
            tags: BTreeSet::new(),
            repo: None,
            reads: BTreeSet::default(),
            started_by: PlumeName::parse("ethan").unwrap(),
            started_at: UnixMillis::new(1),
            messages: vec![Message {
                by: PlumeName::parse("ethan").unwrap(),
                at: UnixMillis::new(2),
                text: Prose::parse("Rotate?").unwrap(),
                designer: false,
            }],
            decisions: Vec::new(),
            drafts: Vec::new(),
            sent: Vec::new(),
            closed: None,
            design_agent: false,
            awaited: None,
            proposals: Vec::new(),
            untitled: true,
            kind: super::ThreadKind::default(),
            follows: BTreeSet::new(),
            issues: BTreeSet::new(),
        };
        assert!(thread.designers().is_empty());
        let filing = super::ThreadFiling {
            title: Some(Title::parse("Token lives").unwrap()),
            repo: Some(None),
            ..super::ThreadFiling::default()
        };
        let filed = filing.applied_to(&thread);
        assert!(!filed.untitled);
        assert_eq!(filed.title.as_str(), "Token lives");
        assert_eq!(super::ThreadFiling::default().applied_to(&thread), thread);
        let linked: BTreeSet<super::IssueRef> =
            [super::IssueRef::parse("https://github.com/acme/widgets/issues/42").unwrap()].into();
        let linking = super::ThreadFiling {
            issues: Some(linked.clone()),
            ..super::ThreadFiling::default()
        };
        assert_eq!(linking.applied_to(&thread).issues, linked);
        assert_eq!(thread.next_proposal().number(), 1);
        let id = thread.next_decision();
        assert_eq!(id, DecisionId::of(&thread.id, 1));
        let barn = PlumeName::parse("barn").unwrap();
        let decision = Decision {
            id: id.clone(),
            answers: None,
            first: Recorded {
                by: barn.clone(),
                at: UnixMillis::new(3),
                ruling: ruling("Daily"),
            },
            edits: Vec::new(),
        };
        let edited = decision.edited(&barn, UnixMillis::new(9), ruling("Daily, at midnight"));
        assert_eq!(edited.ruling(), &ruling("Daily, at midnight"));
        assert_eq!(edited.wordings().count(), 2);
        assert_eq!(edited.first, decision.first);
        let decided = Thread {
            decisions: vec![edited],
            ..thread
        };
        assert_eq!(decided.last_active(), UnixMillis::new(9));
        assert!(decided.decision(&id).is_some());
        assert_eq!(decided.next_decision().number(), 2);
    }
}
