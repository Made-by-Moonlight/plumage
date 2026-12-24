use std::collections::{BTreeMap, BTreeSet};

use plumage_kernel::{Decision, DecisionId, ItemName, Question, QuestionId, Thread};

use crate::{Card, ItemDetail};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecisionNode {
    pub id: DecisionId,
    pub decision: Option<Decision>,
    pub work: Vec<ItemName>,
    pub follows: Vec<DecisionId>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkNode {
    pub card: Card,
    pub decision: Option<DecisionId>,
    pub reworks: Option<ItemName>,
    pub verifications: Vec<ItemName>,
    pub questions: Vec<QuestionId>,
    pub waiting_on: Option<QuestionId>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerificationNode {
    pub card: Card,
    pub verifies: ItemName,
    pub questions: Vec<QuestionId>,
    pub waiting_on: Option<QuestionId>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuestionNode {
    pub question: Question,
    pub answered_by: Option<DecisionId>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReworkLink {
    pub work: ItemName,
    pub rework: ItemName,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LineageGraph {
    pub decisions: Vec<DecisionNode>,
    pub work: Vec<WorkNode>,
    pub verifications: Vec<VerificationNode>,
    pub questions: Vec<QuestionNode>,
    pub reworks: Vec<ReworkLink>,
}

impl LineageGraph {
    #[must_use]
    pub fn following(mut self, threads: &[Thread]) -> Self {
        for node in &mut self.decisions {
            let made_in = threads.iter().find(|thread| &thread.id == node.id.thread());
            node.follows =
                made_in.map_or_else(Vec::new, |thread| thread.follows.iter().cloned().collect());
        }
        self
    }

    pub fn of(cards: &[Card], details: &[ItemDetail], decisions: &[Decision]) -> Self {
        let mut decisions_by_id = collect_decisions(decisions, details);
        let (cards_by_name, details_by_name) = collect_items(cards, details);
        let (questions_by_id, mut item_questions) =
            collect_questions(&cards_by_name, &details_by_name);
        let answered_by = answers_by_question(&decisions_by_id);

        let mut direct_decisions: BTreeMap<ItemName, DecisionId> = BTreeMap::new();
        let mut reworks_of: BTreeMap<ItemName, ItemName> = BTreeMap::new();
        let mut verifications_for: BTreeMap<ItemName, BTreeSet<ItemName>> = BTreeMap::new();

        for (name, card) in &cards_by_name {
            if let Some(verifies) = &card.verifies {
                verifications_for
                    .entry(verifies.clone())
                    .or_default()
                    .insert(name.clone());
                continue;
            }
            if let Some(detail) = details_by_name.get(name) {
                if let Some(decision) = direct_decision(detail) {
                    direct_decisions.insert(name.clone(), decision);
                }
                if let Some(original) = &detail.links.reworks {
                    reworks_of.insert(name.clone(), original.clone());
                }
            }
        }

        let mut decision_work: BTreeMap<DecisionId, BTreeSet<ItemName>> = BTreeMap::new();
        let mut work = Vec::new();
        let mut verifications = Vec::new();
        let mut rework_pairs: BTreeSet<(ItemName, ItemName)> = BTreeSet::new();

        for (name, card) in cards_by_name {
            let detail = details_by_name.get(&name).copied();
            let waiting_on = waiting_question(&card, detail);
            let questions = item_questions
                .remove(&name)
                .map_or_else(Vec::new, |ids| ids.into_iter().collect());

            if let Some(verifies) = card.verifies.clone() {
                verifications.push(VerificationNode {
                    card,
                    verifies,
                    questions,
                    waiting_on,
                });
                continue;
            }

            let decision = resolve_decision(&name, &direct_decisions, &reworks_of);
            if let Some(id) = &decision {
                decisions_by_id.entry(id.clone()).or_insert(None);
                decision_work
                    .entry(id.clone())
                    .or_default()
                    .insert(name.clone());
            }
            let reworks = reworks_of.get(&name).cloned();
            if let Some(original) = &reworks {
                rework_pairs.insert((original.clone(), name.clone()));
            }
            let checked_by = verifications_for
                .remove(&name)
                .map_or_else(Vec::new, |items| items.into_iter().collect());
            work.push(WorkNode {
                card,
                decision,
                reworks,
                verifications: checked_by,
                questions,
                waiting_on,
            });
        }

        let decisions = decisions_by_id
            .into_iter()
            .map(|(id, decision)| DecisionNode {
                work: decision_work
                    .remove(&id)
                    .map_or_else(Vec::new, |items| items.into_iter().collect()),
                id,
                decision,
                follows: Vec::new(),
            })
            .collect();

        let questions = questions_by_id
            .into_iter()
            .map(|(id, question)| QuestionNode {
                answered_by: answered_by.get(&id).cloned(),
                question,
            })
            .collect();

        let reworks = rework_pairs
            .into_iter()
            .map(|(work, rework)| ReworkLink { work, rework })
            .collect();

        Self {
            decisions,
            work,
            verifications,
            questions,
            reworks,
        }
    }
}

fn collect_decisions(
    decisions: &[Decision],
    details: &[ItemDetail],
) -> BTreeMap<DecisionId, Option<Decision>> {
    let mut by_id: BTreeMap<DecisionId, Option<Decision>> = BTreeMap::new();
    for decision in decisions {
        record_decision(&mut by_id, decision);
    }
    for detail in details {
        if let Some(decision) = &detail.decision {
            record_decision(&mut by_id, decision);
        }
    }
    by_id
}

fn record_decision(by_id: &mut BTreeMap<DecisionId, Option<Decision>>, candidate: &Decision) {
    let replace = match by_id.get(&candidate.id) {
        None | Some(None) => true,
        Some(Some(existing)) => candidate.edits.len() > existing.edits.len(),
    };
    if replace {
        by_id.insert(candidate.id.clone(), Some(candidate.clone()));
    }
}

fn collect_items<'a>(
    cards: &[Card],
    details: &'a [ItemDetail],
) -> (BTreeMap<ItemName, Card>, BTreeMap<ItemName, &'a ItemDetail>) {
    let mut cards_by_name: BTreeMap<ItemName, Card> = BTreeMap::new();
    let mut details_by_name: BTreeMap<ItemName, &'a ItemDetail> = BTreeMap::new();
    for card in cards {
        cards_by_name
            .entry(card.name.clone())
            .or_insert_with(|| card.clone());
    }
    for detail in details {
        details_by_name
            .entry(detail.card.name.clone())
            .or_insert(detail);
        cards_by_name
            .entry(detail.card.name.clone())
            .or_insert_with(|| detail.card.clone());
    }
    (cards_by_name, details_by_name)
}

fn collect_questions(
    cards: &BTreeMap<ItemName, Card>,
    details: &BTreeMap<ItemName, &ItemDetail>,
) -> (
    BTreeMap<QuestionId, Question>,
    BTreeMap<ItemName, BTreeSet<QuestionId>>,
) {
    let mut by_id: BTreeMap<QuestionId, Question> = BTreeMap::new();
    let mut by_item: BTreeMap<ItemName, BTreeSet<QuestionId>> = BTreeMap::new();
    for (name, card) in cards {
        let mut record = |question: &Question| {
            record_question(&mut by_id, question);
            by_item
                .entry(name.clone())
                .or_default()
                .insert(question.id.clone());
        };
        if let Some(question) = card.question() {
            record(question);
        }
        if let Some(question) = card.to_explain.as_deref() {
            record(question);
        }
        if let Some(detail) = details.get(name) {
            if let Some(question) = detail.card.question() {
                record(question);
            }
            if let Some(question) = detail.card.to_explain.as_deref() {
                record(question);
            }
            for question in &detail.questions {
                record(question);
            }
        }
    }
    (by_id, by_item)
}

fn record_question(by_id: &mut BTreeMap<QuestionId, Question>, candidate: &Question) {
    let replace = match by_id.get(&candidate.id) {
        None => true,
        Some(existing) => candidate.later.len() > existing.later.len(),
    };
    if replace {
        by_id.insert(candidate.id.clone(), candidate.clone());
    }
}

fn answers_by_question(
    decisions: &BTreeMap<DecisionId, Option<Decision>>,
) -> BTreeMap<QuestionId, DecisionId> {
    let mut answers = BTreeMap::new();
    for (id, decision) in decisions {
        if let Some(question_id) = decision.as_ref().and_then(|one| one.answers.as_ref()) {
            answers
                .entry(question_id.clone())
                .or_insert_with(|| id.clone());
        }
    }
    answers
}

fn direct_decision(detail: &ItemDetail) -> Option<DecisionId> {
    detail
        .links
        .decided_in
        .clone()
        .or_else(|| detail.decision.as_ref().map(|one| one.id.clone()))
}

fn resolve_decision(
    item: &ItemName,
    direct: &BTreeMap<ItemName, DecisionId>,
    reworks: &BTreeMap<ItemName, ItemName>,
) -> Option<DecisionId> {
    let mut visited = BTreeSet::new();
    let mut current = Some(item);
    while let Some(name) = current {
        if !visited.insert(name) {
            break;
        }
        if let Some(decision) = direct.get(name) {
            return Some(decision.clone());
        }
        current = reworks.get(name);
    }
    None
}

fn waiting_question(card: &Card, detail: Option<&ItemDetail>) -> Option<QuestionId> {
    card.question()
        .or_else(|| detail.and_then(|one| one.card.question()))
        .map(|question| question.id.clone())
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use plumage_kernel::{
        Choices, Decision, DecisionId, ItemKind, ItemName, Line, Opening, PlumeName, Prose,
        Question, QuestionId, Recorded, Ruling, Stage, Statement, Step, Thread, ThreadId,
        ThreadKind, Title, UnixMillis, Verdict,
    };

    use super::{DecisionNode, LineageGraph, ReworkLink};
    use crate::{Brief, Card, CardState, ItemDetail, Links};

    fn item(name: &str) -> ItemName {
        ItemName::parse(name).unwrap()
    }

    fn plume(name: &str) -> PlumeName {
        PlumeName::parse(name).unwrap()
    }

    fn decision_id(thread: &str, number: u32) -> DecisionId {
        DecisionId::of(&ThreadId::parse(thread).unwrap(), number)
    }

    fn decision(thread: &str, number: u32, decided: &str, answers: Option<QuestionId>) -> Decision {
        Decision {
            id: decision_id(thread, number),
            answers,
            first: Recorded {
                by: plume("slievr"),
                at: UnixMillis::new(10),
                ruling: Ruling {
                    decided: Line::parse(decided).unwrap(),
                    why: Prose::parse("Keeps the lineage clear.").unwrap(),
                    considered: Vec::new(),
                },
            },
            edits: Vec::new(),
        }
    }

    fn work_card(name: &str, state: CardState) -> Card {
        Card {
            given_up: Vec::new(),
            after_merge: None,
            name: item(name),
            title: Title::parse("Rotate tokens").unwrap(),
            kind: ItemKind::Work,
            level: plumage_kernel::ItemLevel::Standard,
            verifies: None,
            tags: Vec::new(),
            added_at: UnixMillis::new(0),
            state,
            needs_person: false,
            to_explain: None,
            withdrawn: None,
            waits_on_withdrawn: Vec::new(),
            needs: Vec::new(),
            reworks: None,
            decided_in: None,
            decision: None,
            claimed_before: false,
            picked_up_at: None,
            priority: false,
        }
    }

    fn verification_card(name: &str, verifies: &str, state: CardState) -> Card {
        Card {
            kind: ItemKind::Verification,
            verifies: Some(item(verifies)),
            ..work_card(name, state)
        }
    }

    fn detail(
        card: Card,
        decided_in: Option<DecisionId>,
        reworks: Option<&str>,
        questions: Vec<Question>,
        linked_decision: Option<Decision>,
    ) -> ItemDetail {
        ItemDetail {
            sessions: Vec::new(),
            cost: plumage_kernel::ItemCost::default(),
            shared_design: Vec::new(),
            taking: None,
            now: UnixMillis::new(100),
            card,
            brief: Brief::default(),
            links: Links {
                reworks: reworks.map(item),
                decided_in,
                ..Links::default()
            },
            progress: Vec::new(),
            reported: None,
            observed: None,
            result: None,
            questions,
            decision: linked_decision,
            edits: Vec::new(),
            repos: Vec::new(),
        }
    }

    fn question(work: &str, number: u32, text: &str) -> Question {
        let name = item(work);
        Question {
            id: QuestionId::of(&name, number),
            item: name,
            opening: Opening {
                by: plume("tawny"),
                at: UnixMillis::new(20),
                statement: Statement {
                    question: text.parse().unwrap(),
                    why_it_matters: Prose::parse("Changes what gets built.").unwrap(),
                    facts: Prose::parse("Both options fit.").unwrap(),
                    choices: Choices::default(),
                },
            },
            later: Vec::new(),
        }
    }

    fn done(verdict: Option<Verdict>) -> CardState {
        CardState::Done {
            craft: None,
            plume: plume("wren"),
            at: UnixMillis::new(50),
            verdict,
        }
    }

    #[test]
    fn empty_inputs_make_an_empty_lineage_graph() {
        assert_eq!(LineageGraph::of(&[], &[], &[]), LineageGraph::default());
    }

    #[test]
    fn a_decision_with_no_work_still_appears() {
        let first = decision("tokens", 1, "Rotate tokens daily", None);
        let graph = LineageGraph::of(&[], &[], std::slice::from_ref(&first));

        assert_eq!(
            graph,
            LineageGraph {
                decisions: vec![DecisionNode {
                    id: first.id.clone(),
                    decision: Some(first),
                    work: Vec::new(),
                    follows: Vec::new(),
                }],
                ..LineageGraph::default()
            }
        );
    }

    #[test]
    fn a_decision_follows_what_its_thread_follows() {
        let big = decision("big-picture", 1, "Plumes are workers", None);
        let first = decision("tokens", 1, "Rotate tokens daily", None);
        let graph = LineageGraph::of(&[], &[], &[big.clone(), first.clone()]);
        let tokens = Thread {
            opened_for: None,
            id: ThreadId::parse("tokens").unwrap(),
            title: Title::parse("Tokens").unwrap(),
            tags: BTreeSet::new(),
            repo: None,
            reads: BTreeSet::new(),
            started_by: PlumeName::parse("ethan").unwrap(),
            started_at: UnixMillis::new(0),
            messages: Vec::new(),
            decisions: vec![first],
            drafts: Vec::new(),
            sent: Vec::new(),
            closed: None,
            design_agent: true,
            awaited: None,
            proposals: Vec::new(),
            untitled: false,
            kind: ThreadKind::Feature,
            follows: [big.id.clone()].into(),
            issues: std::collections::BTreeSet::new(),
        };
        let graph = graph.following(&[tokens]);
        let follows: Vec<(String, Vec<DecisionId>)> = graph
            .decisions
            .iter()
            .map(|node| (node.id.to_string(), node.follows.clone()))
            .collect();
        assert_eq!(
            follows,
            [
                ("big-picture-d1".to_owned(), Vec::new()),
                ("tokens-d1".to_owned(), vec![big.id])
            ]
        );
    }

    #[test]
    fn builds_from_decision_to_work_to_verification() {
        let first = decision("tokens", 1, "Rotate tokens daily", None);
        let work = work_card("token-rotation", done(None));
        let check = verification_card(
            "verify-token-rotation",
            "token-rotation",
            done(Some(Verdict::Pass)),
        );
        let work_detail = detail(
            work.clone(),
            Some(first.id.clone()),
            None,
            Vec::new(),
            Some(first.clone()),
        );

        let graph = LineageGraph::of(
            &[work.clone(), check.clone()],
            &[work_detail],
            std::slice::from_ref(&first),
        );

        assert_eq!(graph.decisions.len(), 1);
        assert_eq!(graph.decisions[0].id, first.id);
        assert_eq!(graph.decisions[0].work, [item("token-rotation")]);

        assert_eq!(graph.work.len(), 1);
        assert_eq!(graph.work[0].card, work);
        assert_eq!(graph.work[0].decision, Some(first.id));
        assert_eq!(graph.work[0].reworks, None);
        assert_eq!(graph.work[0].verifications, [item("verify-token-rotation")]);
        assert_eq!(graph.work[0].questions, Vec::new());
        assert_eq!(graph.work[0].waiting_on, None);

        assert_eq!(graph.verifications.len(), 1);
        assert_eq!(graph.verifications[0].card, check);
        assert_eq!(graph.verifications[0].verifies, item("token-rotation"));
        assert_eq!(graph.verifications[0].waiting_on, None);
        assert_eq!(graph.reworks, Vec::new());
    }

    #[test]
    fn links_a_rework_chain_back_to_failed_work_and_its_decision() {
        let first = decision("tokens", 1, "Rotate tokens daily", None);
        let original = work_card("token-rotation", done(None));
        let failed_check = verification_card(
            "verify-token-rotation",
            "token-rotation",
            done(Some(Verdict::Fail)),
        );
        let rework_one = work_card("token-rotation-rework-1", done(None));
        let rework_two = work_card("token-rotation-rework-2", CardState::Open);
        let second_failed_check = verification_card(
            "verify-token-rotation-rework-1",
            "token-rotation-rework-1",
            done(Some(Verdict::Fail)),
        );

        let details = [
            detail(
                original.clone(),
                Some(first.id.clone()),
                None,
                Vec::new(),
                Some(first.clone()),
            ),
            detail(
                rework_one.clone(),
                None,
                Some("token-rotation"),
                Vec::new(),
                None,
            ),
            detail(
                rework_two.clone(),
                None,
                Some("token-rotation-rework-1"),
                Vec::new(),
                None,
            ),
        ];

        let graph = LineageGraph::of(
            &[
                rework_two,
                failed_check,
                original,
                second_failed_check,
                rework_one,
            ],
            &details,
            std::slice::from_ref(&first),
        );

        assert_eq!(
            graph.decisions[0].work,
            [
                item("token-rotation"),
                item("token-rotation-rework-1"),
                item("token-rotation-rework-2"),
            ]
        );
        assert_eq!(
            graph.reworks,
            [
                ReworkLink {
                    work: item("token-rotation"),
                    rework: item("token-rotation-rework-1"),
                },
                ReworkLink {
                    work: item("token-rotation-rework-1"),
                    rework: item("token-rotation-rework-2"),
                },
            ]
        );
        let rework_node = graph
            .work
            .iter()
            .find(|node| node.card.name == item("token-rotation-rework-1"))
            .unwrap();
        assert_eq!(rework_node.decision, Some(first.id.clone()));
        assert_eq!(rework_node.reworks, Some(item("token-rotation")));
        assert_eq!(
            rework_node.verifications,
            [item("verify-token-rotation-rework-1")]
        );
        let second_rework = graph
            .work
            .iter()
            .find(|node| node.card.name == item("token-rotation-rework-2"))
            .unwrap();
        assert_eq!(second_rework.decision, Some(first.id));
        assert_eq!(second_rework.reworks, Some(item("token-rotation-rework-1")));
    }

    #[test]
    fn tracks_an_item_waiting_on_a_question_and_earlier_questions_raised() {
        let first = decision("tokens", 1, "Rotate tokens daily", None);
        let answered_q = question("token-rotation", 1, "Expire old tokens immediately?")
            .followed_by(
                &plume("slievr"),
                UnixMillis::new(30),
                Step::Answered("Keep them for an hour.".parse().unwrap()),
            );
        let follow_up = decision(
            "tokens",
            2,
            "Keep old tokens valid for an hour",
            Some(answered_q.id.clone()),
        );
        let open_q = question("token-rotation", 2, "Log each rotation?");
        let waiting = work_card(
            "token-rotation",
            CardState::Waiting(Box::new(open_q.clone())),
        );
        let work_detail = detail(
            waiting.clone(),
            Some(first.id.clone()),
            None,
            vec![answered_q.clone(), open_q.clone()],
            Some(first.clone()),
        );

        let graph = LineageGraph::of(
            std::slice::from_ref(&waiting),
            &[work_detail],
            &[first, follow_up.clone()],
        );

        assert_eq!(graph.work.len(), 1);
        assert_eq!(
            graph.work[0].questions,
            [answered_q.id.clone(), open_q.id.clone()]
        );
        assert_eq!(graph.work[0].waiting_on, Some(open_q.id.clone()));

        assert_eq!(graph.questions.len(), 2);
        assert_eq!(graph.questions[0].question.id, answered_q.id);
        assert_eq!(graph.questions[0].answered_by, Some(follow_up.id.clone()));
        assert_eq!(graph.questions[1].question.id, open_q.id);
        assert_eq!(graph.questions[1].question.stage(), Stage::AwaitsPerson);
        assert_eq!(graph.questions[1].answered_by, None);

        assert_eq!(graph.decisions.len(), 2);
        assert_eq!(graph.decisions[1].id, follow_up.id);
        assert_eq!(graph.decisions[1].work, Vec::new());
    }

    #[test]
    fn includes_standalone_work_verification_questions_and_missing_decisions() {
        let standalone = work_card("fix-typo", done(None));
        let verifier_q = question("verify-fix-typo", 1, "Is the British spelling wanted?");
        let check = verification_card(
            "verify-fix-typo",
            "fix-typo",
            CardState::Waiting(Box::new(verifier_q.clone())),
        );
        let unlinked_decision_id = decision_id("other", 3);
        let orphan_work = work_card("orphan", CardState::Open);
        let orphan_detail = detail(
            orphan_work.clone(),
            Some(unlinked_decision_id.clone()),
            None,
            Vec::new(),
            None,
        );

        let graph = LineageGraph::of(&[standalone, check], &[orphan_detail], &[]);

        assert_eq!(graph.decisions.len(), 1);
        assert_eq!(graph.decisions[0].id, unlinked_decision_id);
        assert_eq!(graph.decisions[0].decision, None);
        assert_eq!(graph.decisions[0].work, [item("orphan")]);

        let standalone_node = graph
            .work
            .iter()
            .find(|node| node.card.name == item("fix-typo"))
            .unwrap();
        assert_eq!(standalone_node.decision, None);
        assert_eq!(standalone_node.verifications, [item("verify-fix-typo")]);

        assert_eq!(graph.verifications.len(), 1);
        assert_eq!(
            graph.verifications[0].questions,
            std::slice::from_ref(&verifier_q.id)
        );
        assert_eq!(graph.verifications[0].waiting_on, Some(verifier_q.id));
    }

    #[test]
    fn deduplicates_and_keeps_newer_decision_wordings_and_question_turns() {
        let original_decision = decision("tokens", 1, "Rotate daily", None);
        let edited_decision = original_decision.edited(
            &plume("slievr"),
            UnixMillis::new(40),
            Ruling {
                decided: Line::parse("Rotate daily at midnight").unwrap(),
                why: Prose::parse("Predictable window.").unwrap(),
                considered: Vec::new(),
            },
        );
        let opened_q = question("token-rotation", 1, "Which timezone?");
        let explained_q = opened_q.followed_by(
            &plume("slievr"),
            UnixMillis::new(35),
            Step::MoreWanted(None),
        );
        let mut card = work_card("token-rotation", CardState::Open);
        card.to_explain = Some(Box::new(explained_q.clone()));
        let work_detail = detail(
            work_card("token-rotation", CardState::Open),
            Some(original_decision.id.clone()),
            None,
            vec![opened_q],
            Some(original_decision),
        );

        let graph = LineageGraph::of(
            &[card],
            &[work_detail],
            std::slice::from_ref(&edited_decision),
        );

        assert_eq!(graph.decisions.len(), 1);
        assert_eq!(graph.decisions[0].decision, Some(edited_decision));
        assert_eq!(graph.work.len(), 1);
        assert_eq!(graph.questions.len(), 1);
        assert_eq!(graph.questions[0].question, explained_q);
    }

    #[test]
    fn stops_safely_if_rework_links_form_a_cycle() {
        let first = work_card("first", CardState::Open);
        let second = work_card("second", CardState::Open);
        let details = [
            detail(first, None, Some("second"), Vec::new(), None),
            detail(second, None, Some("first"), Vec::new(), None),
        ];

        let graph = LineageGraph::of(&[], &details, &[]);

        assert_eq!(graph.work.len(), 2);
        assert!(graph.work.iter().all(|node| node.decision.is_none()));
        assert_eq!(graph.reworks.len(), 2);
    }
}
