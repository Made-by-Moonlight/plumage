use std::collections::BTreeSet;

use crate::{
    CheckCommand, DecisionId, IssueRef, ItemName, Line, Outcome, PlumeName, Prose, QuestionId,
    RepoName, Tag, Title, UnixMillis,
};

/// A designer plume writing a reply, until it lets go or its hold lapses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReplyHold {
    pub by: PlumeName,
    pub since: UnixMillis,
    pub until: UnixMillis,
}

/// Work waits for its designer to answer what a person wrote.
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

/// A decision of a piece of work. An edit is added after the first wording and never takes it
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

/// A work item a designer drafted, with everything it needs on the board but the verification,
/// which Plumage adds itself once the work passes its checks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DraftItem {
    /// What the item is called on the board.
    pub name: ItemName,
    pub title: Title,
    /// The decision it carries out.
    pub decision: DecisionId,
    /// Left empty, the item gets no tags.
    pub tags: BTreeSet<Tag>,
    pub outcome: Outcome,
    pub why: Option<Prose>,
    /// The one repo the item changes. A designer must name it; nothing defaults it.
    pub repo: Option<RepoName>,
    /// Left empty, the repo's default checks apply, as for any item.
    pub checks: Vec<CheckCommand>,
    pub paths: Vec<Line>,
    pub out_of_scope: Vec<Line>,
    /// Points for the verifier to judge, which no command can check.
    pub judge: Vec<Line>,
    /// Other repos to read beside the item's own, checked out apart from its work.
    pub reads: BTreeSet<RepoName>,
    /// Items, or other drafts of the same proposal, to finish first.
    pub needs: BTreeSet<ItemName>,
    /// Tracker issues the work is about, which stay the source of truth for what is asked.
    pub issues: BTreeSet<IssueRef>,
    /// Whether the item is taken before others once sent.
    pub priority: bool,
}

/// A draft that is on the board now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SentItem {
    pub draft: DraftItem,
    pub by: PlumeName,
    pub at: UnixMillis,
}

#[cfg(test)]
mod tests {
    use super::{Decision, Recorded, Ruling};
    use crate::{DecisionId, Line, PlumeName, Prose, UnixMillis, WorkId};

    fn ruling(decided: &str) -> Ruling {
        Ruling {
            decided: Line::parse(decided).unwrap(),
            why: Prose::parse("A leaked token lasts a day at most.").unwrap(),
            considered: vec![Line::parse("Hourly").unwrap()],
        }
    }

    #[test]
    fn an_edit_holds_and_keeps_what_came_before() {
        let barn = PlumeName::parse("barn").unwrap();
        let decision = Decision {
            id: DecisionId::of(&WorkId::parse("tokens").unwrap(), 1),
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
        assert_eq!(decision.latest().ruling, ruling("Daily"));
    }
}
