use plumage_client_app::{BoardView, Card, CardLinks, Column};
use plumage_kernel::ItemKind;
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Paragraph, Wrap};

use crate::theme;

pub enum Status {
    Loading,
    Loaded,
    Failed(String),
}

pub struct Screen<'a> {
    pub server: &'a str,
    pub board: Option<&'a BoardView>,
    pub status: Status,
}

pub fn draw(frame: &mut Frame, screen: &Screen) {
    let area = frame.area();
    frame.render_widget(Block::new().style(Style::new().bg(theme::BG)), area);
    let [header, body, footer] = Layout::vertical([
        Constraint::Length(2),
        Constraint::Min(0),
        Constraint::Length(1),
    ])
    .areas(area);
    draw_header(frame, header, screen);
    if let Some(board) = screen.board {
        let body = draw_waiting(frame, body, board);
        let body = draw_withdrawn(frame, body, board);
        let columns: [Rect; 3] = Layout::horizontal([Constraint::Ratio(1, 3); 3])
            .spacing(1)
            .areas(body);
        for (column, area) in board.columns.iter().zip(columns) {
            draw_column(frame, area, column, board);
        }
    }
    frame.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled("q", Style::new().fg(theme::ACCENT)),
            Span::styled(" quit  ", Style::new().fg(theme::TEXT_MUTED)),
            Span::styled("r", Style::new().fg(theme::ACCENT)),
            Span::styled(" refresh", Style::new().fg(theme::TEXT_MUTED)),
        ])),
        footer,
    );
}

fn draw_header(frame: &mut Frame, area: Rect, screen: &Screen) {
    let status = match &screen.status {
        Status::Loading => Span::styled("loading…", Style::new().fg(theme::TEXT_MUTED)),
        Status::Loaded => Span::styled(
            format!("{} items", screen.board.map_or(0, BoardView::card_count)),
            Style::new().fg(theme::TEXT_MUTED),
        ),
        Status::Failed(message) => Span::styled(message.clone(), Style::new().fg(theme::ATTENTION)),
    };
    let lines = vec![
        Line::from(vec![
            Span::styled(
                "Board",
                Style::new().fg(theme::TEXT).add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                format!("  {}", screen.server),
                Style::new().fg(theme::TEXT_MUTED),
            ),
        ]),
        Line::from(status),
    ];
    frame.render_widget(Paragraph::new(lines), area);
}

fn draw_waiting(frame: &mut Frame, body: Rect, board: &BoardView) -> Rect {
    let cards = &board.waiting.cards;
    if cards.is_empty() {
        return body;
    }
    let lines = cards.iter().flat_map(|card| {
        [
            Line::from(vec![
                Span::styled("◇ ", Style::new().fg(theme::ATTENTION)),
                Span::styled(
                    card.title.as_str().to_owned(),
                    Style::new().fg(theme::TEXT).add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    format!("  {}", card.when(board.now)),
                    Style::new().fg(theme::TEXT_MUTED),
                ),
            ]),
            Line::from(Span::styled(
                format!("  {}", card.subtitle()),
                Style::new().fg(theme::ATTENTION),
            )),
        ]
    });
    let lines: Vec<Line> = lines.collect();
    let block = heading(&board.waiting, theme::ATTENTION);
    let wanted = u16::try_from(lines.len()).unwrap_or(u16::MAX);
    let height = wanted.saturating_add(2).min(body.height / 2);
    let [band, rest] =
        Layout::vertical([Constraint::Length(height), Constraint::Min(0)]).areas(body);
    frame.render_widget(Paragraph::new(lines).block(block), band);
    rest
}

fn draw_withdrawn(frame: &mut Frame, body: Rect, board: &BoardView) -> Rect {
    let cards = &board.withdrawn.cards;
    if cards.is_empty() {
        return body;
    }
    let lines: Vec<Line> = cards
        .iter()
        .map(|card| {
            Line::from(vec![
                Span::styled(
                    card.title.as_str().to_owned(),
                    Style::new().fg(theme::TEXT_2),
                ),
                Span::styled(
                    format!("  {}", card.subtitle()),
                    Style::new().fg(theme::TEXT_MUTED),
                ),
            ])
        })
        .collect();
    let wanted = u16::try_from(lines.len()).unwrap_or(u16::MAX);
    let height = wanted.saturating_add(1).min(body.height / 3);
    let [rest, band] =
        Layout::vertical([Constraint::Min(0), Constraint::Length(height)]).areas(body);
    frame.render_widget(
        Paragraph::new(lines).block(heading(&board.withdrawn, theme::TEXT_MUTED)),
        band,
    );
    rest
}

fn heading(column: &Column, colour: Color) -> Block<'static> {
    Block::new()
        .borders(Borders::TOP)
        .border_style(Style::new().fg(theme::LINE))
        .title(Line::from(vec![
            Span::styled(
                column.kind.heading(),
                Style::new().fg(colour).add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                format!(" {}", column.cards.len()),
                Style::new().fg(theme::TEXT_MUTED),
            ),
        ]))
}

fn draw_column(frame: &mut Frame, area: Rect, column: &Column, board: &BoardView) {
    let block = heading(column, theme::TEXT);
    let lines: Vec<Line> = column
        .cards
        .iter()
        .flat_map(|card| card_lines(card, board))
        .collect();
    frame.render_widget(
        Paragraph::new(lines)
            .block(block)
            .wrap(Wrap { trim: false }),
        area,
    );
}

fn card_lines(card: &Card, board: &BoardView) -> Vec<Line<'static>> {
    let (mark, colour) = match card.kind {
        ItemKind::Work => ("■", theme::WORK),
        ItemKind::Verification => ("□", theme::VERIFICATION),
    };
    let tags = card
        .tags
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(" ");
    let linked = board.links.get(&card.name).map(CardLinks::lines);
    let mut heading = vec![
        Span::styled(format!("{mark} "), Style::new().fg(colour)),
        Span::styled(
            card.title.as_str().to_owned(),
            Style::new().fg(theme::TEXT).add_modifier(Modifier::BOLD),
        ),
    ];
    if card.priority {
        heading.push(Span::styled(
            " priority",
            Style::new().fg(theme::ACCENT).add_modifier(Modifier::BOLD),
        ));
    }
    let subtitle = card.subtitle();
    let status = (subtitle != card.title.as_str()).then(|| {
        Line::from(Span::styled(
            format!("  {subtitle}"),
            Style::new().fg(theme::TEXT_2),
        ))
    });
    let mut lines = vec![Line::from(heading)];
    lines.extend(status);
    lines.extend([
        Line::from(vec![
            Span::styled(
                format!("  {}", card.hands()),
                Style::new().fg(theme::TEXT_2),
            ),
            Span::styled(
                format!("  {}", card.when(board.now)),
                Style::new().fg(theme::TEXT_MUTED),
            ),
        ]),
        Line::from(Span::styled(
            format!("  {tags}"),
            Style::new().fg(theme::TEXT_MUTED),
        )),
    ]);
    for link in linked.into_iter().flatten() {
        lines.push(Line::from(Span::styled(
            format!("  ↳ {link}"),
            Style::new().fg(theme::TEXT_2),
        )));
    }
    lines.push(Line::from(""));
    lines
}

#[cfg(test)]
mod tests {
    use plumage_client_app::{BoardView, Card, CardState};
    use plumage_kernel::{
        Craft, ItemKind, ItemName, PlumeName, Remark, Tag, Title, UnixMillis, Withdrawal,
    };
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;

    use super::{Screen, Status, draw};
    use crate::questions::tests::question;

    fn card(name: &str, kind: ItemKind, state: CardState) -> Card {
        Card {
            given_up: Vec::new(),
            held_back: Vec::new(),
            after_merge: None,
            merge_wait: None,
            name: ItemName::parse(name).unwrap(),
            title: Title::parse("Rotate plume tokens daily").unwrap(),
            kind,
            level: plumage_kernel::ItemLevel::Standard,
            verifies: match kind {
                ItemKind::Work => None,
                ItemKind::Verification => Some(ItemName::parse("token-rotation").unwrap()),
            },
            tags: vec![Tag::parse("auth").unwrap()],
            added_at: UnixMillis::new(0),
            state,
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
            design: None,
        }
    }

    fn render(screen: &Screen) -> String {
        let mut terminal = Terminal::new(TestBackend::new(96, 18)).unwrap();
        terminal.draw(|frame| draw(frame, screen)).unwrap();
        terminal.backend().to_string()
    }

    #[test]
    fn renders_the_board() {
        let now = UnixMillis::new(120_000);
        let tawny = PlumeName::parse("ethan-tawny").unwrap();
        let board = BoardView::arrange(
            now,
            vec![
                card(
                    "token-rotation",
                    ItemKind::Work,
                    CardState::Claimed {
                        craft: Some(Craft::parse("claude", Some("opus"), Some("high")).unwrap()),
                        plume: tawny.clone(),
                        renewed_at: UnixMillis::new(100_000),
                        paused: None,
                        failed_tries: 0,
                    },
                ),
                card(
                    "verify-token-rotation",
                    ItemKind::Verification,
                    CardState::Open,
                ),
                card(
                    "atomic-claims",
                    ItemKind::Work,
                    CardState::Done {
                        craft: None,
                        plume: tawny,
                        at: UnixMillis::new(60_000),
                        verdict: None,
                    },
                ),
            ],
        );

        insta::assert_snapshot!(render(&Screen {
            server: "http://127.0.0.1:7457",
            board: Some(&board),
            status: Status::Loaded,
        }));
    }

    #[test]
    fn marks_priority_cards_and_lists_them_first() {
        let plain = Card {
            title: Title::parse("Plain feature").unwrap(),
            ..card("plain-work", ItemKind::Work, CardState::Open)
        };
        let urgent = Card {
            priority: true,
            title: Title::parse("Urgent feature").unwrap(),
            ..card("urgent-work", ItemKind::Work, CardState::Open)
        };
        let board = BoardView::arrange(UnixMillis::new(120_000), vec![plain, urgent]);

        let text = render(&Screen {
            server: "http://127.0.0.1:7457",
            board: Some(&board),
            status: Status::Loaded,
        });

        assert!(text.contains("Urgent feature priority"), "{text}");
        assert!(!text.contains("Plain feature priority"), "{text}");
        assert!(
            text.find("Urgent feature") < text.find("Plain feature"),
            "{text}"
        );
    }

    #[test]
    fn shows_questions_above_the_columns() {
        let item = card(
            "token-rotation",
            ItemKind::Work,
            CardState::Waiting(Box::new(question("token-rotation", 1))),
        );
        let open = card("verify-x", ItemKind::Verification, CardState::Open);
        let board = BoardView::arrange(UnixMillis::new(120_000), vec![item, open]);
        insta::assert_snapshot!(render(&Screen {
            server: "http://127.0.0.1:7457",
            board: Some(&board),
            status: Status::Loaded,
        }));
    }

    fn linked_board() -> BoardView {
        let base = card("adapter", ItemKind::Work, CardState::Open);
        let needs = Card {
            needs: vec![ItemName::parse("adapter").unwrap()],
            ..card("budget", ItemKind::Work, CardState::Open)
        };
        let check = Card {
            verifies: Some(ItemName::parse("adapter").unwrap()),
            ..card("verify-adapter", ItemKind::Verification, CardState::Open)
        };
        BoardView::arrange(UnixMillis::new(120_000), vec![base, needs, check])
    }

    #[test]
    fn shows_what_each_card_waits_on_and_holds_up() {
        insta::assert_snapshot!(render(&Screen {
            server: "http://127.0.0.1:7457",
            board: Some(&linked_board()),
            status: Status::Loaded,
        }));
    }

    #[test]
    fn prints_what_each_card_waits_on_and_holds_up() {
        let text = crate::commands::board_text(&linked_board(), false);

        assert!(text.contains("      holds up budget\n"), "{text}");
        assert!(text.contains("      waits on adapter\n"), "{text}");
        assert!(text.contains("      verifies adapter\n"), "{text}");
    }

    fn withdrawn_board() -> BoardView {
        let gone = Card {
            withdrawn: Some(Withdrawal {
                by: PlumeName::parse("kit").unwrap(),
                at: UnixMillis::new(60_000),
                reason: Remark::parse("Not needed.").unwrap(),
            }),
            title: Title::parse("Gone feature").unwrap(),
            ..card("gone", ItemKind::Work, CardState::Open)
        };
        let live = card("live", ItemKind::Work, CardState::Open);
        BoardView::arrange(UnixMillis::new(120_000), vec![gone, live])
    }

    #[test]
    fn shows_withdrawn_items_in_their_own_section() {
        let text = render(&Screen {
            server: "http://127.0.0.1:7457",
            board: Some(&withdrawn_board()),
            status: Status::Loaded,
        });

        assert!(text.contains("Withdrawn 1"), "{text}");
        assert!(
            text.contains("Gone feature  Withdrawn: Not needed."),
            "{text}"
        );
        assert!(text.contains("2 items"), "{text}");
    }

    #[test]
    fn lists_withdrawn_items_only_when_asked() {
        let gone = Card {
            withdrawn: Some(plumage_kernel::Withdrawal {
                by: plumage_kernel::PlumeName::parse("kit").unwrap(),
                at: UnixMillis::new(60_000),
                reason: plumage_kernel::Remark::parse("Not needed.").unwrap(),
            }),
            ..card("gone", ItemKind::Work, CardState::Open)
        };
        let board = BoardView::arrange(UnixMillis::new(120_000), vec![gone]);

        let without = crate::commands::board_text(&board, false);
        assert!(!without.contains("Withdrawn"), "{without}");
        let with = crate::commands::board_text(&board, true);
        assert!(with.contains("Withdrawn (1)\n"), "{with}");
        assert!(with.contains("Withdrawn: Not needed."), "{with}");
    }

    #[test]
    fn shows_which_work_a_held_back_card_waits_for() {
        let mut held = card("x", ItemKind::Work, CardState::Open);
        held.held_back = vec![plumage_client_app::HeldBack {
            plume: PlumeName::parse("ethan-tawny").unwrap(),
            until: UnixMillis::new(600_000),
            behind: vec![ItemName::parse("other").unwrap()],
        }];
        let board = BoardView::arrange(UnixMillis::new(120_000), vec![held]);

        let text = crate::commands::board_text(&board, false);

        assert!(text.contains("waits for other to end"), "{text}");
    }

    #[test]
    fn prints_work_that_waits_for_a_person_to_merge_it_with_why_and_its_link() {
        let done = CardState::Done {
            plume: plumage_kernel::PlumeName::parse("tawny").unwrap(),
            at: UnixMillis::new(60_000),
            verdict: Some(plumage_kernel::Verdict::Pass),
            craft: None,
        };
        let unmerged = Card {
            merge_wait: Some(plumage_kernel::MergeWait {
                why: plumage_kernel::Line::parse("it changes guarded files: Cargo.toml").unwrap(),
                pull_request: plumage_kernel::Line::parse("https://forge.test/pull/7").unwrap(),
                gate: None,
            }),
            ..card("budget", ItemKind::Work, done)
        };
        let text = crate::commands::board_text(
            &BoardView::arrange(UnixMillis::new(120_000), vec![unmerged]),
            false,
        );

        assert!(text.starts_with("Waiting for a person (1)\n"), "{text}");
        assert!(
            text.contains(
                "      Needs a person to merge it: it changes guarded files: Cargo.toml \
                 (https://forge.test/pull/7)\n"
            ),
            "{text}"
        );
    }

    #[test]
    fn shows_why_the_board_could_not_load() {
        insta::assert_snapshot!(render(&Screen {
            server: "http://127.0.0.1:7457",
            board: None,
            status: Status::Failed("could not reach the server".to_owned()),
        }));
    }
}
