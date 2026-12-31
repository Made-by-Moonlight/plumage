use std::collections::{BTreeMap, BTreeSet};

use plumage_kernel::{
    ChatProposal, Decision, DecisionId, DraftItem, Handled, ItemLevel, ItemName, PlumeName,
    ProjectId, ProposalId, Recorded, Ruling, SentItem, UnixMillis, WorkIdeas,
};

use crate::{Brief, DefaultChecks, Item, ItemState, Links, Listing, Task};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatProposed {
    pub ruling: Option<Ruling>,
    pub drafts: Vec<DraftItem>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ProposeError {
    #[error("an item named {0} is on the board already")]
    NameTaken(ItemName),
    #[error("{0} is drafted twice in this proposal")]
    DraftedTwice(ItemName),
    #[error("{0} names no repo; name the one repo it changes")]
    NoRepo(ItemName),
    #[error("this work has no decision {0}")]
    UnknownDecision(DecisionId),
    #[error("{0} is neither on the board nor drafted in this proposal")]
    UnknownNeed(ItemName),
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ChatProposalError {
    #[error("this work has no proposal {0}")]
    NoSuchProposal(ProposalId),
    #[error("{by} already took or put aside this proposal")]
    AlreadyHandled { by: PlumeName, accepted: bool },
    #[error("an item named {0} is on the board already")]
    NameTaken(ItemName),
    #[error("{0} is neither on the board nor proposed with it")]
    UnknownNeed(ItemName),
    #[error("{0} names no repo; name the one repo it changes")]
    NoRepo(ItemName),
}

pub fn propose(
    ideas: &WorkIdeas,
    by: &PlumeName,
    at: UnixMillis,
    proposed: &ChatProposed,
    on_board: &BTreeSet<ItemName>,
) -> Result<Option<ChatProposal>, ProposeError> {
    if proposed.ruling.is_none() && proposed.drafts.is_empty() {
        return Ok(None);
    }
    let mut names = BTreeSet::new();
    let mut drafts = Vec::new();
    for draft in &proposed.drafts {
        if on_board.contains(&draft.name) {
            return Err(ProposeError::NameTaken(draft.name.clone()));
        }
        if !names.insert(&draft.name) {
            return Err(ProposeError::DraftedTwice(draft.name.clone()));
        }
        if draft.repo.is_none() {
            return Err(ProposeError::NoRepo(draft.name.clone()));
        }
        let decision = match proposed.ruling {
            Some(_) => ideas.next_decision(),
            None if ideas.decision(&draft.decision).is_some() => draft.decision.clone(),
            None => return Err(ProposeError::UnknownDecision(draft.decision.clone())),
        };
        drafts.push(DraftItem {
            decision,
            ..draft.clone()
        });
    }
    for draft in &drafts {
        let unknown = draft
            .needs
            .iter()
            .find(|need| !names.contains(need) && !on_board.contains(*need));
        if let Some(unknown) = unknown {
            return Err(ProposeError::UnknownNeed(unknown.clone()));
        }
    }
    Ok(Some(ChatProposal {
        id: ideas.next_proposal(),
        by: by.clone(),
        at,
        ruling: proposed.ruling.clone(),
        drafts,
        handled: None,
    }))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Accepted {
    pub decision: Option<Decision>,
    pub sent: Vec<SentItem>,
    pub items: Vec<Item>,
    pub handled: Handled,
}

fn unhandled<'i>(
    ideas: &'i WorkIdeas,
    id: &ProposalId,
) -> Result<&'i ChatProposal, ChatProposalError> {
    let proposal = ideas
        .proposal(id)
        .ok_or_else(|| ChatProposalError::NoSuchProposal(id.clone()))?;
    match &proposal.handled {
        Some(handled) => Err(ChatProposalError::AlreadyHandled {
            by: handled.by.clone(),
            accepted: handled.accepted,
        }),
        None => Ok(proposal),
    }
}

pub fn accept(
    project: &ProjectId,
    ideas: &WorkIdeas,
    id: &ProposalId,
    by: &PlumeName,
    at: UnixMillis,
    on_board: &BTreeSet<ItemName>,
    defaults: &DefaultChecks,
) -> Result<Accepted, ChatProposalError> {
    let proposal = unhandled(ideas, id)?;
    let decision = proposal.ruling.as_ref().map(|ruling| Decision {
        id: ideas.next_decision(),
        answers: None,
        first: Recorded {
            by: by.clone(),
            at,
            ruling: ruling.clone(),
        },
        edits: Vec::new(),
    });
    let proposed: BTreeSet<&ItemName> = proposal.drafts.iter().map(|draft| &draft.name).collect();
    let mut sent = Vec::new();
    let mut items = Vec::new();
    for draft in &proposal.drafts {
        if on_board.contains(&draft.name) {
            return Err(ChatProposalError::NameTaken(draft.name.clone()));
        }
        let unknown = draft
            .needs
            .iter()
            .find(|need| !proposed.contains(need) && !on_board.contains(*need));
        if let Some(unknown) = unknown {
            return Err(ChatProposalError::UnknownNeed(unknown.clone()));
        }
        if draft.repo.is_none() {
            return Err(ChatProposalError::NoRepo(draft.name.clone()));
        }
        let carried_out = DraftItem {
            decision: decision
                .as_ref()
                .map_or_else(|| draft.decision.clone(), |it| it.id.clone()),
            ..draft.clone()
        };
        items.push(item_from_draft(project, &carried_out, at, defaults));
        sent.push(SentItem {
            draft: carried_out,
            by: by.clone(),
            at,
        });
    }
    Ok(Accepted {
        decision,
        sent,
        items,
        handled: Handled {
            by: by.clone(),
            at,
            accepted: true,
        },
    })
}

pub fn discard(
    ideas: &WorkIdeas,
    id: &ProposalId,
    by: &PlumeName,
    at: UnixMillis,
) -> Result<Handled, ChatProposalError> {
    unhandled(ideas, id)?;
    Ok(Handled {
        by: by.clone(),
        at,
        accepted: false,
    })
}

fn item_from_draft(
    project: &ProjectId,
    draft: &DraftItem,
    at: UnixMillis,
    defaults: &DefaultChecks,
) -> Item {
    let brief = defaults.fill_besides(Brief {
        outcome: Some(draft.outcome.clone()),
        why: draft.why.clone(),
        repo: draft.repo.clone(),
        checks: draft.checks.clone(),
        paths: draft.paths.clone(),
        out_of_scope: draft.out_of_scope.clone(),
        judge: draft.judge.clone(),
        reads: draft.reads.clone(),
        ..Brief::default()
    });
    Item {
        name: draft.name.clone(),
        title: draft.title.clone(),
        task: Task::Work,
        level: ItemLevel::default(),
        priority: draft.priority,
        tags: draft.tags.clone(),
        brief,
        links: Links {
            project: Some(project.clone()),
            needs: draft.needs.clone(),
            decided_in: Some(draft.decision.clone()),
            issues: draft.issues.clone(),
            ..Links::default()
        },
        added_at: at,
        state: ItemState::Open,
        given_up_by: BTreeMap::new(),
        held_back_by: BTreeMap::new(),
        built_by: BTreeSet::new(),
        needs_person: false,
        to_explain: None,
        withdrawn: None,
        claimed_before: false,
        listing: Listing::Listed,
        first_claimed_at: None,
        worked: Some(std::time::Duration::ZERO),
        merge_wait: None,
        suspended: None,
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use plumage_kernel::{
        DecisionId, DraftItem, ItemName, Line, Outcome, PlumeName, ProjectId, Prose, RepoName,
        Ruling, Title, UnixMillis, WorkId, WorkIdeas,
    };

    use super::{ChatProposalError, ChatProposed, ProposeError, accept, discard, propose};
    use crate::{DefaultChecks, Task};

    fn name(raw: &str) -> ItemName {
        ItemName::parse(raw).unwrap()
    }

    fn ethan() -> PlumeName {
        PlumeName::parse("ethan").unwrap()
    }

    fn wren() -> PlumeName {
        PlumeName::parse("wren").unwrap()
    }

    fn at(millis: i64) -> UnixMillis {
        UnixMillis::new(millis)
    }

    fn work() -> WorkId {
        WorkId::parse("tokens").unwrap()
    }

    fn project() -> ProjectId {
        ProjectId::parse("finch").unwrap()
    }

    fn ruling() -> Ruling {
        Ruling {
            decided: Line::parse("Tokens live a day").unwrap(),
            why: Prose::parse("It limits a leak to a day.").unwrap(),
            considered: Vec::new(),
        }
    }

    fn draft(raw: &str, needs: &[&str]) -> DraftItem {
        DraftItem {
            name: name(raw),
            title: Title::parse("Rotate tokens").unwrap(),
            decision: DecisionId::of(&work(), 1),
            tags: BTreeSet::new(),
            outcome: Outcome::parse("No token lives longer than a day.").unwrap(),
            why: None,
            repo: Some(RepoName::parse("plumage").unwrap()),
            checks: Vec::new(),
            paths: Vec::new(),
            out_of_scope: Vec::new(),
            judge: vec![Line::parse("Images show in the chat").unwrap()],
            reads: BTreeSet::new(),
            needs: needs.iter().map(|raw| name(raw)).collect(),
            issues: BTreeSet::new(),
            priority: false,
        }
    }

    fn proposing(ruling: Option<Ruling>, drafts: Vec<DraftItem>) -> ChatProposed {
        ChatProposed { ruling, drafts }
    }

    fn proposed_once(proposed: &ChatProposed) -> WorkIdeas {
        let mut ideas = WorkIdeas::none(&work());
        let made = propose(&ideas, &wren(), at(1), proposed, &BTreeSet::new())
            .unwrap()
            .unwrap();
        ideas.proposals.push(made);
        ideas
    }

    #[test]
    fn a_proposal_of_nothing_is_not_made() {
        let ideas = WorkIdeas::none(&work());
        let made = propose(
            &ideas,
            &wren(),
            at(1),
            &proposing(None, Vec::new()),
            &BTreeSet::new(),
        );
        assert_eq!(made, Ok(None));
    }

    #[test]
    fn drafts_with_a_ruling_carry_out_the_decision_it_will_record() {
        let ideas = proposed_once(&proposing(Some(ruling()), vec![draft("rotate", &[])]));
        let made = &ideas.proposals[0];
        assert_eq!(made.id.to_string(), "tokens-p1");
        assert_eq!(made.drafts[0].decision.to_string(), "tokens-d1");
    }

    #[test]
    fn a_draft_without_a_ruling_needs_a_decision_the_work_has() {
        let ideas = WorkIdeas::none(&work());
        let refused = propose(
            &ideas,
            &wren(),
            at(1),
            &proposing(None, vec![draft("rotate", &[])]),
            &BTreeSet::new(),
        );
        let unknown = DecisionId::of(&work(), 1);
        assert_eq!(refused, Err(ProposeError::UnknownDecision(unknown)));
    }

    #[test]
    fn a_draft_is_refused_for_a_taken_name_a_twin_a_missing_repo_or_an_unknown_need() {
        let ideas = WorkIdeas::none(&work());
        let on_board: BTreeSet<ItemName> = [name("rotate")].into();
        let ask = |drafts: Vec<DraftItem>, on_board: &BTreeSet<ItemName>| {
            propose(
                &ideas,
                &wren(),
                at(1),
                &proposing(Some(ruling()), drafts),
                on_board,
            )
        };
        assert_eq!(
            ask(vec![draft("rotate", &[])], &on_board),
            Err(ProposeError::NameTaken(name("rotate")))
        );
        assert_eq!(
            ask(
                vec![draft("rotate", &[]), draft("rotate", &[])],
                &BTreeSet::new()
            ),
            Err(ProposeError::DraftedTwice(name("rotate")))
        );
        let bare = DraftItem {
            repo: None,
            ..draft("rotate", &[])
        };
        assert_eq!(
            ask(vec![bare], &BTreeSet::new()),
            Err(ProposeError::NoRepo(name("rotate")))
        );
        assert_eq!(
            ask(vec![draft("rotate", &["ghost"])], &BTreeSet::new()),
            Err(ProposeError::UnknownNeed(name("ghost")))
        );
    }

    #[test]
    fn accepting_records_the_decision_under_the_person_and_makes_items_linked_to_it() {
        let ideas = proposed_once(&proposing(
            Some(ruling()),
            vec![draft("rotate", &[]), draft("expire", &["rotate"])],
        ));
        let id = ideas.next_proposal();
        let id = plumage_kernel::ProposalId::of(id.work(), 1);
        let accepted = accept(
            &project(),
            &ideas,
            &id,
            &ethan(),
            at(5),
            &BTreeSet::new(),
            &DefaultChecks::default(),
        )
        .unwrap();
        let decision = accepted.decision.unwrap();
        assert_eq!(decision.id.to_string(), "tokens-d1");
        assert_eq!(decision.first.by, ethan());
        assert_eq!(accepted.items.len(), 2);
        assert_eq!(accepted.items[0].brief.judge.len(), 1);
        assert!(accepted.items.iter().all(|item| {
            item.links.decided_in.as_ref() == Some(&decision.id)
                && item.links.project == Some(project())
                && item.task == Task::Work
        }));
        assert_eq!(accepted.sent[0].by, ethan());
        assert!(accepted.handled.accepted);
    }

    #[test]
    fn accepting_refuses_what_cannot_go_on_the_board_and_takes_nothing() {
        let ideas = proposed_once(&proposing(Some(ruling()), vec![draft("rotate", &[])]));
        let id = plumage_kernel::ProposalId::of(&work(), 1);
        let taken: BTreeSet<ItemName> = [name("rotate")].into();
        let accept = |ideas: &WorkIdeas, on_board: &BTreeSet<ItemName>| {
            accept(
                &project(),
                ideas,
                &id,
                &ethan(),
                at(5),
                on_board,
                &DefaultChecks::default(),
            )
        };
        assert_eq!(
            accept(&ideas, &taken),
            Err(ChatProposalError::NameTaken(name("rotate")))
        );
        let mut needy = ideas.clone();
        needy.proposals[0].drafts[0].needs = [name("ghost")].into();
        assert_eq!(
            accept(&needy, &BTreeSet::new()),
            Err(ChatProposalError::UnknownNeed(name("ghost")))
        );
        let mut bare = ideas;
        bare.proposals[0].drafts[0].repo = None;
        assert_eq!(
            accept(&bare, &BTreeSet::new()),
            Err(ChatProposalError::NoRepo(name("rotate")))
        );
    }

    #[test]
    fn a_proposal_is_taken_or_put_aside_once() {
        let mut ideas = proposed_once(&proposing(Some(ruling()), vec![draft("rotate", &[])]));
        let id = plumage_kernel::ProposalId::of(&work(), 1);
        let ghost = plumage_kernel::ProposalId::of(&work(), 9);
        assert_eq!(
            discard(&ideas, &ghost, &ethan(), at(5)),
            Err(ChatProposalError::NoSuchProposal(ghost))
        );
        ideas.proposals[0].handled = Some(discard(&ideas, &id, &ethan(), at(5)).unwrap());
        assert_eq!(
            discard(&ideas, &id, &wren(), at(6)),
            Err(ChatProposalError::AlreadyHandled {
                by: ethan(),
                accepted: false
            })
        );
    }
}
