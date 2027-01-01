use std::fmt::Display;

use plumage_client_app::{
    Card, CardState, CheckRun, ItemDetail, ProgressEntry, Taking, WorkResult, age_label, total_text,
};
use plumage_kernel::{Decision, GateKind, ItemEdit, UnixMillis};

use crate::commands::field_word;

use crate::markdown::plain;
use crate::questions::{needs, question_rows};

fn section(heading: &str, rows: impl IntoIterator<Item = Option<String>>) -> String {
    let body: String = rows.into_iter().flatten().collect();
    if body.is_empty() {
        body
    } else {
        format!("\n{heading}\n{body}")
    }
}

pub fn row<T: Display>(label: &str, value: Option<&T>) -> Option<String> {
    value.map(|value| {
        let text = value.to_string().replace('\n', &format!("\n{:17}", ""));
        format!("  {label:<14} {text}\n")
    })
}

pub fn rows<T: Display>(label: &str, values: &[T]) -> Option<String> {
    (!values.is_empty()).then(|| {
        values
            .iter()
            .enumerate()
            .filter_map(|(at, value)| row(if at == 0 { label } else { "" }, Some(value)))
            .collect()
    })
}

fn state(card: &Card, now: UnixMillis) -> String {
    format!("{}, {}", card.hands(), card.when(now))
}

fn entry_text(entry: &ProgressEntry, now: UnixMillis) -> String {
    [
        Some(format!(
            "  {}, {} ago\n",
            entry.plume,
            age_label(now, entry.at)
        )),
        row("  done", Some(&entry.done)),
        row("  learned", entry.learned.as_ref()),
        row("  left", entry.left.as_ref()),
        row("  branch", entry.branch.as_ref()),
        row("  commit", entry.commit.as_ref()),
    ]
    .into_iter()
    .flatten()
    .collect()
}

fn result_text(result: &WorkResult, card: &Card, now: UnixMillis) -> String {
    let checked = result
        .checked
        .as_ref()
        .map(|checked| format!("{} ago", age_label(now, checked.at)));
    let runs = result.checked.iter().flat_map(|checked| &checked.runs);
    let failed_tries = match &card.state {
        CardState::Claimed { failed_tries, .. } if *failed_tries > 0 => Some(failed_tries),
        CardState::Open
        | CardState::Waiting(_)
        | CardState::Claimed { .. }
        | CardState::Done { .. } => None,
    };
    section(
        "Result",
        [
            row("summary", Some(&result.summary)),
            row("commit", result.final_commit.as_ref()),
            row("checked", checked.as_ref()),
        ]
        .into_iter()
        .chain(runs.flat_map(run_rows))
        .chain([row("failed tries", failed_tries)]),
    )
}

fn run_rows(run: &CheckRun) -> [Option<String>; 2] {
    if run.passed {
        [row("  passed", Some(&run.command)), None]
    } else {
        [
            row("  failed", Some(&run.command)),
            row("    output", run.output.as_ref()),
        ]
    }
}

fn scope_text(card: &Card, brief: &plumage_client_app::Brief) -> String {
    let project = card
        .project
        .as_ref()
        .map_or_else(|| "none".to_owned(), ToString::to_string);
    section(
        "Scope",
        [
            row("level", Some(&card.level)),
            row("priority", card.priority.then_some(&"yes")),
            row("held", brief.hold_for_approval.then_some(&"for approval")),
            row("project", Some(&project)),
            row("repo", brief.repo.as_ref()),
            rows("reads", &brief.reads),
            row("base commit", brief.base_commit.as_ref()),
            rows("tags", &card.tags),
            rows("paths", &brief.paths),
            rows("out of scope", &brief.out_of_scope),
        ],
    )
}

pub fn item_text(item: &ItemDetail, happening: Option<&str>) -> String {
    let ItemDetail {
        now,
        card,
        brief,
        links: _,
        progress,
        reported: _,
        observed: _,
        result,
        questions,
        answered_by: _,
        decision,
        edits,
        repos: _,
        sessions: _,
        cost: _,
        shared_design: _,
        taking,
        steps: _,
    } = item;
    [
        format!(
            "{} ({})\n{}\n",
            card.title.as_str(),
            card.name,
            state(card, *now)
        ),
        happening
            .map(|words| format!("{words}\n"))
            .unwrap_or_default(),
        withdrawn_text(card),
        waiting_text(item),
        status_text(item),
        section(
            "Goal",
            [
                row("outcome", brief.outcome.as_ref()),
                row("why", brief.why.as_ref()),
            ],
        ),
        scope_text(card, brief),
        section(
            "Done when",
            [
                rows("checks", &brief.checks),
                rows("judge", &brief.judge),
                row("verified after merge", brief.verify.reason()),
            ],
        ),
        links_text(item),
        decision.as_ref().map_or_else(Default::default, |decision| {
            format!(
                "\nDecided on work {}\n{}",
                decision.id.work(),
                decision_text(decision, *now)
            )
        }),
        section(
            "Questions",
            questions.iter().flat_map(|question| {
                let asked = format!(
                    "  {}, asked {} ago; {}\n",
                    question.id,
                    age_label(*now, question.opening.at),
                    needs(question)
                );
                std::iter::once(Some(asked)).chain(question_rows(
                    question,
                    item.answerer(&question.id),
                    *now,
                ))
            }),
        ),
        section(
            "Progress",
            progress.iter().map(|entry| Some(entry_text(entry, *now))),
        ),
        result
            .as_ref()
            .map_or_else(Default::default, |result| result_text(result, card, *now)),
        taking_text(taking.as_ref(), *now),
        cost_text(item),
        section(
            "Edits",
            edits.iter().map(|edit| Some(edit_text(edit, *now))),
        ),
    ]
    .concat()
}

fn links_text(item: &ItemDetail) -> String {
    let ItemDetail { card, links, .. } = item;
    let withdrawn_needs: Vec<String> = card
        .waits_on_withdrawn
        .iter()
        .map(|need| format!("{need}, which is withdrawn"))
        .collect();
    section(
        "Links",
        [
            row("parent", links.parent.as_ref()),
            rows("needs", &links.needs),
            rows("waits on", &withdrawn_needs),
            row("verifies", card.verifies.as_ref()),
            row("reworks", links.reworks.as_ref()),
            row("decision", links.decision.as_ref()),
            row("decided in", links.decided_in.as_ref()),
            rows("issues", &links.issues.iter().collect::<Vec<_>>()),
            design_row(card),
        ],
    )
}

fn design_row(card: &Card) -> Option<String> {
    let design = card.design.as_ref()?;
    let state = if design.signed_off {
        "it no longer holds the work".to_owned()
    } else {
        format!(
            "held at the gate {} until a person signs it off",
            GateKind::DesignSignOff.title()
        )
    };
    Some(format!(
        "  waits for design: {} in {}, {state}\n",
        design.wait.name, design.wait.project
    ))
}

fn taking_text(taking: Option<&Taking>, now: UnixMillis) -> String {
    section(
        "Time",
        taking.into_iter().flat_map(|taking| {
            [
                Some(format!(
                    "  first picked up {} ago\n",
                    age_label(now, taking.started_at)
                )),
                Some(format!("  {}\n", taking.summary())),
            ]
        }),
    )
}

fn cost_text(item: &ItemDetail) -> String {
    if !item.has_cost() {
        return String::new();
    }
    let runs = item
        .sessions
        .iter()
        .map(|run| Some(format!("  {}: {}\n", item.run_label(run), run.summary())));
    let total = std::iter::once(Some(format!("  total: {}\n", total_text(&item.cost))));
    let shared = item.shared_design.iter().map(|design| {
        Some(format!(
            "  {} (not in the total): {}\n",
            design.label(),
            design.summary()
        ))
    });
    section("Cost", runs.chain(total).chain(shared))
}

fn status_text(item: &ItemDetail) -> String {
    section(
        "Status",
        item.status_rows().into_iter().flat_map(|status| {
            [
                Some(format!(
                    "  {:<14} {}, {} ago\n",
                    status.label, status.line, status.age
                )),
                row("problem", status.problem.as_ref()),
            ]
        }),
    )
}

fn waiting_text(item: &ItemDetail) -> String {
    let suspended = suspended_text(&item.card, item.now);
    let waits = item.waits_for_repos();
    let person = item.needs_person_reason();
    section(
        "Waiting",
        [
            row("needs a person", person.as_ref()),
            row("why", suspended.as_ref()),
            row("why", waits.as_ref()),
            rows("given back", &item.given_back()),
            rows("held back", &item.held_back()),
        ],
    )
}

fn suspended_text(card: &Card, now: UnixMillis) -> Option<String> {
    let reason = card.suspended_reason()?;
    Some(match &card.suspended {
        Some(suspension) => format!(
            "{reason} {} ago; no plume takes it until `plumage unsuspend`",
            age_label(now, suspension.at)
        ),
        None => reason,
    })
}

fn withdrawn_text(card: &Card) -> String {
    section(
        "Withdrawn",
        card.withdrawn.iter().flat_map(|withdrawal| {
            [
                row("by", Some(&withdrawal.by)),
                row("reason", Some(&withdrawal.reason)),
            ]
        }),
    )
}

fn edit_text(edit: &ItemEdit, now: UnixMillis) -> String {
    let changes = edit.changes.iter().filter_map(|change| {
        let was = if change.was.is_empty() {
            "nothing".to_owned()
        } else {
            change.was.join("\n")
        };
        row(&format!("  {} was", field_word(change.field)), Some(&was))
    });
    std::iter::once(format!("  {}, {} ago\n", edit.by, age_label(now, edit.at)))
        .chain(changes)
        .collect()
}

fn decision_text(decision: &Decision, now: UnixMillis) -> String {
    let latest = decision.latest();
    let mut text = format!(
        "  {}, {} decided {} ago\n",
        decision.id,
        decision.first.by,
        age_label(now, decision.first.at)
    );
    let mut lines = vec![
        row("decided", Some(&latest.ruling.decided)),
        row("why", Some(&plain(latest.ruling.why.as_str()))),
        rows("considered", &latest.ruling.considered),
        row("answers", decision.answers.as_ref()),
    ];
    for earlier in decision.wordings().take(decision.edits.len()) {
        lines.push(row("worded once", Some(&earlier.ruling.decided)));
    }
    if !decision.edits.is_empty() {
        lines.push(Some(format!(
            "    edited by {} {} ago\n",
            latest.by,
            age_label(now, latest.at)
        )));
    }
    text.extend(lines.into_iter().flatten());
    text
}

#[cfg(test)]
mod tests {
    use plumage_client_app::{
        Brief, Card, CardState, CheckRun, Checked, GaveUp, HeldBack, ItemDetail, Links,
        ProgressEntry, RepoWanted, WorkResult,
    };
    use plumage_client_app::{RunCost, SharedDesign};
    use plumage_kernel::ItemCost;
    use plumage_kernel::{
        CommitId, Craft, Decision, FieldChange, ItemEdit, ItemField, ItemKind, ItemLevel, ItemName,
        Micros, PlumeName, Recorded, Ruling, SessionCost, Suspension, Tag, Title, TokenUsage,
        UnixMillis, VerifyWhen, Withdrawal, WorkId,
    };

    use plumage_client_app::ShownStatus;
    use plumage_kernel::{Line, Phase};

    use super::item_text;
    use crate::questions::tests::answered;

    fn bare() -> ItemDetail {
        ItemDetail {
            sessions: Vec::new(),
            cost: plumage_kernel::ItemCost::default(),
            shared_design: Vec::new(),
            taking: None,
            steps: Vec::new(),
            now: UnixMillis::new(120_000),
            card: Card {
                given_up: Vec::new(),
                held_back: Vec::new(),
                after_merge: None,
                merge_wait: None,
                design: None,
                name: ItemName::parse("token-rotation").unwrap(),
                title: Title::parse("Rotate plume tokens daily").unwrap(),
                kind: ItemKind::Work,
                level: ItemLevel::Standard,
                verifies: None,
                tags: Vec::new(),
                added_at: UnixMillis::new(0),
                state: CardState::Open,
                needs_person: false,
                to_explain: None,
                withdrawn: None,
                waits_on_withdrawn: Vec::new(),
                suspended: None,
                waits_on_suspended: Vec::new(),
                repo_gap: None,
                needs: Vec::new(),
                reworks: None,
                decided_in: None,
                project: None,
                decision: None,
                claimed_before: false,
                picked_up_at: None,
                priority: false,
            },
            brief: Brief::default(),
            links: Links::default(),
            progress: Vec::new(),
            reported: None,
            observed: None,
            result: None,
            questions: Vec::new(),
            answered_by: Vec::new(),
            decision: None,
            edits: Vec::new(),
            repos: Vec::new(),
        }
    }

    fn run(command: &str, passed: bool) -> CheckRun {
        CheckRun {
            command: command.parse().unwrap(),
            passed,
            output: Some("2 tests\nran".parse().unwrap()),
        }
    }

    fn said(phase: Phase, line: &str, issue: Option<&str>, seconds_ago: i64) -> ShownStatus {
        ShownStatus {
            plume: PlumeName::parse("tawny").unwrap(),
            at: UnixMillis::new(120_000 - seconds_ago * 1000),
            phase,
            line: Line::parse(line).unwrap(),
            issue: issue.map(|raw| Line::parse(raw).unwrap()),
        }
    }

    #[test]
    fn shows_the_reported_and_observed_lines_with_ages_and_problems() {
        let mut item = bare();
        item.reported = Some(said(Phase::Building, "Writing the job.", None, 90));
        item.observed = Some(said(Phase::Stuck, "in a tool", Some("gone quiet"), 5));

        let text = item_text(&item, None);

        assert!(text.contains("Status\n"));
        assert!(text.contains("reported       building: Writing the job., 1 min ago"));
        assert!(text.contains("observed       stuck: in a tool, 5 s ago"));
        assert!(text.contains("problem        gone quiet"));
    }

    #[test]
    fn shows_only_the_observed_line_when_the_plume_said_nothing() {
        let mut item = bare();
        item.observed = Some(said(Phase::Reading, "between tool calls", None, 2));

        let text = item_text(&item, None);

        assert!(text.contains("observed       reading: between tool calls, 2 s ago"));
        assert!(!text.contains("reported"));
        assert!(!item_text(&bare(), None).contains("Status"));
    }

    #[test]
    fn prints_what_each_session_cost_and_says_so_when_one_reported_nothing() {
        let run = |tokens: Option<u64>, cost: SessionCost| RunCost {
            item: None,
            work: None,
            plume: PlumeName::parse("wren").unwrap(),
            harness: "claude".to_owned(),
            model: Some("claude-sonnet-5-5".to_owned()),
            started_at: UnixMillis::new(0),
            tokens: tokens.map(|input| TokenUsage {
                input,
                ..TokenUsage::default()
            }),
            cost,
        };
        let mut item = bare();
        item.sessions = vec![
            run(Some(41_000), SessionCost::Priced(Micros(90_000))),
            run(None, SessionCost::NotReported),
        ];
        item.cost = ItemCost {
            priced: Micros(90_000),
            unpriced: 0,
            not_reported: 1,
        };

        let text = item_text(&item, None);

        assert!(text.contains("\nCost\n"));
        assert!(text.contains("wren, claude, claude-sonnet-5-5: tokens 41k, cost $0.09"));
        assert!(
            text.contains(
                "wren, claude, claude-sonnet-5-5: tokens not reported, cost not reported"
            )
        );
        assert!(text.contains("total: $0.09 + 1 not reported"));
    }

    #[test]
    fn prints_design_shared_with_other_items_apart_from_the_total() {
        let mut item = bare();
        item.shared_design = vec![SharedDesign {
            work: WorkId::parse("plume-identity").unwrap(),
            items: 3,
            cost: ItemCost {
                priced: Micros(120_000),
                unpriced: 0,
                not_reported: 1,
            },
        }];

        let text = item_text(&item, None);

        assert!(text.contains("\nCost\n"));
        assert!(text.contains("design, shared with 3 items (not in the total): $0.12 + 1 not reported, on work plume-identity"));
        assert!(text.contains("total: $0.00"));
    }

    #[test]
    fn says_a_design_that_holds_the_work_is_held_at_its_gate() {
        let mut item = bare();
        let wait = plumage_kernel::DesignWait {
            project: "shop".parse().unwrap(),
            name: "checkout".parse().unwrap(),
        };
        item.card.design = Some(Box::new(plumage_client_app::AwaitedDesign {
            wait: wait.clone(),
            signed_off: false,
        }));
        assert!(item_text(&item, None).contains(
            "waits for design: checkout in shop, held at the gate Design sign-off until a person signs it off"
        ));

        item.card.design = Some(Box::new(plumage_client_app::AwaitedDesign {
            wait,
            signed_off: true,
        }));
        assert!(item_text(&item, None).contains("checkout in shop, it no longer holds the work"));
    }

    #[test]
    fn says_that_the_project_is_suspended_or_which_suspended_work_it_needs() {
        let mut item = bare();
        item.now = UnixMillis::new(120_000);
        item.card.state = CardState::Open;
        item.card.waits_on_suspended =
            vec![(ItemName::parse("song").unwrap(), "finch".parse().unwrap())];
        assert!(item_text(&item, None).contains("Waits on song in finch, which is suspended"));
        item.card.project = Some("wren".parse().unwrap());
        item.card.suspended = Some(Box::new(Suspension {
            by: PlumeName::parse("ana").unwrap(),
            at: UnixMillis::new(0),
            ends_sessions: false,
        }));
        assert!(
            item_text(&item, None).contains(
                "wren was suspended by ana 2 min ago; no plume takes it until `plumage unsuspend`"
            ),
            "{}",
            item_text(&item, None)
        );
    }

    #[test]
    fn prints_no_cost_for_an_item_no_session_worked_on() {
        assert!(!item_text(&bare(), None).contains("Cost"));
    }

    #[test]
    fn prints_who_withdrew_an_item_what_waits_on_one_and_each_edit() {
        let kit = PlumeName::parse("kit").unwrap();
        let mut item = bare();
        item.card.withdrawn = Some(Withdrawal {
            by: kit.clone(),
            at: UnixMillis::new(60_000),
            reason: "Its checks cannot run on the roost.".parse().unwrap(),
        });
        item.card.waits_on_withdrawn = vec![ItemName::parse("old-plan").unwrap()];
        item.edits = vec![ItemEdit {
            by: kit,
            at: UnixMillis::new(0),
            changes: vec![
                FieldChange {
                    field: ItemField::Checks,
                    was: vec!["just test".to_owned(), "just lint".to_owned()],
                },
                FieldChange {
                    field: ItemField::Tags,
                    was: Vec::new(),
                },
                FieldChange {
                    field: ItemField::Level,
                    was: vec!["standard".to_owned()],
                },
            ],
        }];
        item.card.level = ItemLevel::Deep;
        insta::assert_snapshot!(item_text(&item, None));
    }

    #[test]
    fn says_who_gave_an_item_back_and_for_how_long_they_are_skipped() {
        let mut item = bare();
        item.card.given_up = vec![GaveUp {
            plume: PlumeName::parse("wren").unwrap(),
            until: UnixMillis::new(120_000 + 30 * 60_000),
        }];
        insta::assert_snapshot!(item_text(&item, None), @r"
        Rotate plume tokens daily (token-rotation)
        unclaimed, added 2 min ago

        Waiting
          given back     A plume that gave it up is not offered it for 30 min more, unless it changes first

        Scope
          level          standard
          project        none
        ");
    }

    #[test]
    fn says_what_happens_to_work_no_plume_is_at() {
        let merging = "merging token-rotation: waiting for its checks";
        insta::assert_snapshot!(item_text(&bare(), Some(merging)), @"
        Rotate plume tokens daily (token-rotation)
        unclaimed, added 2 min ago
        merging token-rotation: waiting for its checks

        Scope
          level          standard
          project        none
        ");
    }

    #[test]
    fn says_which_work_a_held_back_item_waits_for() {
        let mut item = bare();
        item.card.held_back = vec![HeldBack {
            plume: PlumeName::parse("wren").unwrap(),
            until: UnixMillis::new(120_000 + 4 * 60_000),
            behind: vec![ItemName::parse("other").unwrap()],
        }];
        insta::assert_snapshot!(item_text(&item, None), @r"
        Rotate plume tokens daily (token-rotation)
        unclaimed, waits for other to end

        Waiting
          held back      A plume put it back because it changes the same files as other; it is not offered it until that work ends, or after 4 min more

        Scope
          level          standard
          project        none
        ");
    }

    #[test]
    fn says_an_open_item_waits_for_a_roost_with_its_repos() {
        let mut item = bare();
        item.brief.repo = Some("plumage".parse().unwrap());
        item.brief.reads = vec!["design".parse().unwrap()];
        item.repos = vec![
            RepoWanted {
                repo: "plumage".parse().unwrap(),
                asked_at: Some(UnixMillis::new(100_000)),
            },
            RepoWanted {
                repo: "design".parse().unwrap(),
                asked_at: None,
            },
        ];
        insta::assert_snapshot!(item_text(&item, None), @r"
        Rotate plume tokens daily (token-rotation)
        unclaimed, added 2 min ago

        Waiting
          why            it waits for a machine with every repo it needs; none asked for work lately in design (never); add the repo with `plumage repo add NAME REMOTE`

        Scope
          level          standard
          project        none
          repo           plumage
          reads          design
        ");
    }

    #[test]
    fn prints_an_item_from_before_briefs() {
        insta::assert_snapshot!(item_text(&bare(), None));
    }

    #[test]
    fn prints_everything_known_about_an_item() {
        let mut item = bare();
        let tawny = PlumeName::parse("tawny").unwrap();
        let commit = CommitId::parse(&"a1".repeat(20)).unwrap();
        item.card.tags = vec![Tag::parse("auth").unwrap()];
        item.card.state = CardState::Claimed {
            craft: Some(Craft::parse("claude", Some("opus"), Some("high")).unwrap()),
            plume: tawny.clone(),
            renewed_at: UnixMillis::new(100_000),
            paused: None,
            failed_tries: 2,
        };
        item.brief = Brief {
            outcome: Some("No token lives longer than a day.".parse().unwrap()),
            why: Some("Tokens leak.\nShort lives limit it.".parse().unwrap()),
            repo: Some("made-by-moonlight/plumage".parse().unwrap()),
            base_commit: Some(commit.clone()),
            paths: vec!["crates/auth".parse().unwrap()],
            out_of_scope: vec!["The login page".parse().unwrap()],
            checks: vec!["just check".parse().unwrap(), "just test".parse().unwrap()],
            judge: vec!["Old tokens stop working".parse().unwrap()],
            reads: vec!["design".parse().unwrap(), "docs".parse().unwrap()],
            verify: VerifyWhen::AfterMerge {
                reason: "The install trial runs on main".parse().unwrap(),
            },
            hold_for_approval: true,
        };
        item.card.project = Some("finch".parse().unwrap());
        item.links = Links {
            parent: Some("auth-overhaul".parse().unwrap()),
            needs: vec!["clock-port".parse().unwrap()],
            reworks: Some("old-rotation".parse().unwrap()),
            decision: Some("docs/repo-design.md".parse().unwrap()),
            decided_in: Some("token-lives-d1".parse().unwrap()),
            project: Some("finch".parse().unwrap()),
            issues: std::collections::BTreeSet::default(),
            design: None,
        };
        item.decision = Some(Decision {
            id: "token-lives-d1".parse().unwrap(),
            answers: Some("token-rotation-q1".parse().unwrap()),
            first: Recorded {
                by: PlumeName::parse("ana").unwrap(),
                at: UnixMillis::new(30_000),
                ruling: Ruling {
                    decided: "Tokens live a day.".parse().unwrap(),
                    why: "A leak lasts no longer.".parse().unwrap(),
                    considered: vec!["A week".parse().unwrap()],
                },
            },
            edits: Vec::new(),
        });
        item.progress = vec![ProgressEntry {
            plume: tawny,
            at: UnixMillis::new(60_000),
            done: "Wrote the job.".parse().unwrap(),
            learned: Some("The clock is injected.".parse().unwrap()),
            left: Some("Wire it up.".parse().unwrap()),
            branch: Some("plume/token-rotation".parse().unwrap()),
            commit: Some(commit.clone()),
        }];
        item.result = Some(WorkResult {
            summary: "Tokens now rotate.".parse().unwrap(),
            final_commit: Some(commit),
            checked: Some(Checked {
                at: UnixMillis::new(110_000),
                runs: vec![run("just check", true), run("just test", false)],
            }),
        });

        item.questions = vec![answered("token-rotation", 1)];

        insta::assert_snapshot!(item_text(&item, None));
    }

    #[test]
    fn says_who_answered_each_question_and_that_an_agent_did_for_a_person() {
        use plumage_kernel::{Giver, QuestionId};
        let mut item = bare();
        item.questions = vec![answered("token-rotation", 1)];
        assert!(!item_text(&item, None).contains("answered by"));
        let question = QuestionId::of(&ItemName::parse("token-rotation").unwrap(), 1);
        item.answered_by = vec![(
            question,
            Giver::Agent {
                plume: PlumeName::parse("kite").unwrap(),
                for_person: Some(PlumeName::parse("tawny").unwrap()),
            },
        )];
        assert!(item_text(&item, None).contains("answered by    kite, an agent, for tawny"));
    }
}
