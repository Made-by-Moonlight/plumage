import 'package:core_bridge/core_bridge.dart';
import 'package:design_system/design_system.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:plumage_gui/atlas_lineage.dart';
import 'package:plumage_gui/atlas_screen.dart';
import 'package:plumage_gui/project_screen.dart';
import 'package:plumage_gui/failures.dart';
import 'package:plumage_gui/main.dart';
import 'package:plumage_gui/rail.dart';

import 'samples.dart';

Finder rail(Section section) =>
    find.byWidgetPredicate((one) => one is RailLink && one.section == section);

final mark = find.byKey(const Key('design-wait'));
final moreContext = find.widgetWithText(TextButton, 'Ask for more context');

Future<void> tapOn(WidgetTester tester, Finder finder) async {
  await tester.ensureVisible(finder);
  await tester.tap(finder);
  await tester.pump();
}

void main() {
  test('uses the server it is started with', () {
    expect(serverIn([]), defaultServer);
    expect(serverIn(['-psn_0_1']), defaultServer);
    expect(serverIn(['--server=http://127.0.0.1:1']), 'http://127.0.0.1:1');
  });

  test('opens on the design questions when started for them', () {
    expect(opensOnQuestions([]), isFalse);
    expect(
      opensOnQuestions(['--server=http://127.0.0.1:1', questionsOption]),
      isTrue,
    );
  });

  test('explains every failure', () {
    for (final failure in BoardFailure.values) {
      expect(failureMessage(failure), isNotEmpty);
    }
  });

  testWidgets('renders every column and card', (tester) async {
    await tester.pumpWidget(app());

    expect(find.text('In progress'), findsOneWidget);
    expect(find.text('Done in the last day'), findsOneWidget);
    expect(find.text('Waiting on a design decision'), findsNothing);
    expect(find.text('Rotate plume tokens daily'), findsOneWidget);
    expect(find.text('in progress'), findsOneWidget);
    expect(find.text('Checks token-rotation'), findsOneWidget);
    expect(find.text('unclaimed'), findsOneWidget);
    expect(mark, findsNothing);
    expect(
      find.byWidgetPredicate(
        (widget) =>
            widget is KindMark &&
            widget.shape == MarkShape.openSquare &&
            widget.label == 'Verification item',
      ),
      findsOneWidget,
    );
  });

  testWidgets('withdrawn cards sit in their own section with a remove action', (
    tester,
  ) async {
    const gone = CardDto(
      name: 'gone',
      title: 'Gone work',
      subtitle: 'Withdrawn: Not needed.',
      kind: CardKind.work,
      level: CardLevel.standard,
      priority: false,
      status: CardStatus.open,
      when: 'withdrawn by kit 2 h ago',
      tags: [],
      withdrawn: true,
      canDelete: true,
      linkLines: [],
      chain: [],
    );
    await tester.pumpWidget(
      app(
        board: const BoardDto(
          withdrawn: ColumnDto(
            id: ColumnId.withdrawn,
            heading: 'Withdrawn',
            cards: [gone],
          ),
          decisions: [],
          waiting: ColumnDto(
            id: ColumnId.waiting,
            heading: 'Waiting on a design decision',
            cards: [],
          ),
          columns: [ColumnDto(id: ColumnId.open, heading: 'Open', cards: [])],
        ),
      ),
    );

    expect(find.text('Remove'), findsNothing);
    await tester.tap(find.text('Withdrawn (1)'));
    await tester.pumpAndSettle();
    expect(find.text('Withdrawn'), findsOneWidget);
    expect(find.text('Remove'), findsOneWidget);
  });

  group('the withdrawn section', () {
    const gone = CardDto(
      name: 'gone',
      title: 'Gone work',
      subtitle: 'Withdrawn: Not needed.',
      kind: CardKind.work,
      level: CardLevel.standard,
      priority: false,
      status: CardStatus.open,
      when: 'withdrawn by kit 2 h ago',
      tags: [],
      withdrawn: true,
      canDelete: true,
      linkLines: [],
      chain: [],
    );
    const board = BoardDto(
      withdrawn: ColumnDto(
        id: ColumnId.withdrawn,
        heading: 'Withdrawn',
        cards: [gone],
      ),
      decisions: [],
      waiting: ColumnDto(
        id: ColumnId.waiting,
        heading: 'Waiting on a design decision',
        cards: [],
      ),
      columns: [ColumnDto(id: ColumnId.open, heading: 'Open', cards: [])],
    );

    testWidgets('remove asks the desk to delete the item', (tester) async {
      final desk = FakeBoardDesk();
      await tester.pumpWidget(app(board: board, boardDesk: desk));
      await tester.tap(find.text('Withdrawn (1)'));
      await tester.pumpAndSettle();
      await tester.tap(find.text('Remove'));
      await tester.pumpAndSettle();
      expect(desk.calls, ['delete gone']);
    });

    testWidgets('a refused remove says why and offers to take along what '
        'needs the item', (tester) async {
      final desk = FakeBoardDesk(
        failure: const CurateFailure(
          reason: 'second needs gone',
          neededBy: ['second'],
        ),
      );
      await tester.pumpWidget(app(board: board, boardDesk: desk));
      await tester.tap(find.text('Withdrawn (1)'));
      await tester.pumpAndSettle();
      await tester.tap(find.text('Remove'));
      await tester.pumpAndSettle();
      expect(find.text('second needs gone'), findsOneWidget);
      await tester.tap(find.text('Remove it with second'));
      await tester.pumpAndSettle();
      expect(desk.calls.last, 'delete gone second');
      expect(find.text('second needs gone'), findsNothing);
    });
  });

  testWidgets('a priority card carries a priority marker', (tester) async {
    const urgent = CardDto(
      name: 'token-renewal-frame',
      title: 'Renew tokens in a frame',
      subtitle: 'Rotate plume tokens daily',
      kind: CardKind.work,
      level: CardLevel.standard,
      priority: true,
      status: CardStatus.open,
      when: 'added 2 min ago',
      tags: [],
      withdrawn: false,
      canDelete: false,
      linkLines: [],
      chain: [],
    );
    await tester.pumpWidget(
      app(
        board: const BoardDto(
          withdrawn: ColumnDto(
            id: ColumnId.withdrawn,
            heading: 'Withdrawn',
            cards: [],
          ),
          decisions: [],
          waiting: ColumnDto(
            id: ColumnId.waiting,
            heading: 'Waiting on a design decision',
            cards: [],
          ),
          columns: [
            ColumnDto(id: ColumnId.open, heading: 'Open', cards: [urgent]),
          ],
        ),
      ),
    );

    expect(find.text('priority'), findsOneWidget);
  });

  testWidgets('a card shows the craft its holder worked with', (tester) async {
    const crafted = CardDto(
      name: 'token-rotation',
      title: 'Rotate plume tokens daily',
      subtitle: 'Rotate plume tokens daily',
      kind: CardKind.work,
      level: CardLevel.standard,
      priority: false,
      status: CardStatus.inProgress,
      holder: 'ethan-tawny',
      holderCraft: 'claude opus (high)',
      when: 'renewed 20 s ago',
      tags: [],
      withdrawn: false,
      canDelete: false,
      linkLines: [],
      chain: [],
    );
    await tester.pumpWidget(
      app(
        board: const BoardDto(
          withdrawn: ColumnDto(
            id: ColumnId.withdrawn,
            heading: 'Withdrawn',
            cards: [],
          ),
          decisions: [],
          waiting: ColumnDto(
            id: ColumnId.waiting,
            heading: 'Waiting on a design decision',
            cards: [],
          ),
          columns: [
            ColumnDto(
              id: ColumnId.inProgress,
              heading: 'In progress',
              cards: [crafted],
            ),
          ],
        ),
      ),
    );

    expect(find.text('in progress with claude opus (high)'), findsOneWidget);
  });

  group('an item on the board', () {
    final card = find.text('Checks token-rotation');

    Future<FakeBoardDesk> openItem(
      WidgetTester tester, {
      CurateFailure? failure,
    }) async {
      final desk = FakeBoardDesk(failure: failure);
      await tester.pumpWidget(app(boardDesk: desk));
      await tester.tap(card);
      await tester.pumpAndSettle();
      return desk;
    }

    Finder button(String label) => find.widgetWithText(OutlinedButton, label);

    testWidgets('opens with everything known about it', (tester) async {
      final desk = await openItem(tester);
      expect(desk.calls, ['open verify-token-rotation']);
      expect(find.text('Goal'), findsOneWidget);
      expect(find.text('Done when'), findsOneWidget);
      expect(find.text('Edits'), findsOneWidget);
      expect(find.text('unclaimed, added 2 min ago'), findsOneWidget);
      expect(button('Edit'), findsOneWidget);
      expect(button('Withdraw'), findsOneWidget);
      expect(button('Delete'), findsOneWidget);
      await tester.tap(find.widgetWithText(FilledButton, 'Close'));
      await tester.pumpAndSettle();
      expect(find.text('Goal'), findsNothing);
    });

    testWidgets('shows who gave it up and why it needs a person', (
      tester,
    ) async {
      final desk = FakeBoardDesk(
        item: const ItemDto(
          name: 'verify-token-rotation',
          title: 'Rotate plume tokens daily',
          kind: CardKind.work,
          level: CardLevel.standard,
          state: 'unclaimed, waits for a person to allow it',
          canChange: true,
          canDelete: false,
          isHeld: false,
          current: EditInput(repo: 'plumage', giveBack: false),
          repo: 'plumage',
          reads: [],
          tags: ['auth'],
          sections: [
            SectionDto(
              heading: 'Waiting',
              rows: [
                RowDto(
                  label: 'needs a person',
                  value:
                      'snowy, wren each gave this item up, so no plume may '
                      'take it until a person allows it.',
                ),
                RowDto(
                  label: 'given back',
                  value:
                      'snowy is not offered it for 45 min more, unless it '
                      'changes first',
                ),
                RowDto(
                  label: '',
                  value:
                      'wren is not offered it for 30 min more, unless it '
                      'changes first',
                ),
              ],
            ),
          ],
        ),
      );
      await tester.pumpWidget(app(boardDesk: desk));
      await tester.tap(card);
      await tester.pumpAndSettle();
      expect(find.text('Waiting'), findsOneWidget);
      expect(find.text('needs a person'), findsOneWidget);
      expect(
        find.text(
          'snowy, wren each gave this item up, so no plume may take it until '
          'a person allows it.',
        ),
        findsOneWidget,
      );
      expect(find.text('given back'), findsOneWidget);
      expect(
        find.text(
          'snowy is not offered it for 45 min more, unless it changes first',
        ),
        findsOneWidget,
      );
      expect(
        find.text(
          'wren is not offered it for 30 min more, unless it changes first',
        ),
        findsOneWidget,
      );
    });

    testWidgets('is withdrawn with a reason and says so', (tester) async {
      final desk = await openItem(tester);
      await tester.tap(button('Withdraw'));
      await tester.pumpAndSettle();
      await tester.enterText(find.byType(TextField), 'The plan changed.');
      await tester.tap(find.widgetWithText(FilledButton, 'Withdraw it'));
      await tester.pumpAndSettle();
      expect(
        desk.calls,
        contains('withdraw verify-token-rotation The plan changed.'),
      );
      expect(
        find.text('Withdrawn by kit 0 s ago: The plan changed.'),
        findsOneWidget,
      );
      expect(button('Withdraw'), findsNothing);
      expect(button('Edit'), findsNothing);
    });

    testWidgets('sends only the fields a person changed', (tester) async {
      final desk = await openItem(tester);
      await tester.tap(button('Edit'));
      await tester.pumpAndSettle();
      final checks = find.widgetWithText(
        TextField,
        'Checks, one command per line',
      );
      await tester.enterText(checks, 'just check\njust test');
      await tester.tap(find.widgetWithText(FilledButton, 'Keep the changes'));
      await tester.pumpAndSettle();
      final sent = desk.edits.single;
      expect(sent.checks, 'just check\njust test');
      expect(sent.outcome, isNull);
      expect(sent.tags, isNull);
      expect(find.text('Changed.'), findsOneWidget);
    });

    testWidgets('edits its chips', (tester) async {
      final desk = await openItem(tester);
      expect(find.widgetWithText(InputChip, 'plumage'), findsOneWidget);
      expect(find.byTooltip('Remove plumage'), findsNothing);
      expect(find.byTooltip('Replace plumage'), findsOneWidget);
      await tester.tap(find.byTooltip('Remove design'));
      await tester.pumpAndSettle();
      expect(desk.edits.single.reads, '');
      expect(desk.edits.single.tags, isNull);
      await tester.tap(find.byKey(const ValueKey('+ tags')));
      await tester.pumpAndSettle();
      await tester.enterText(
        find.byKey(const ValueKey('add tags')),
        'security',
      );
      await tester.testTextInput.receiveAction(TextInputAction.done);
      await tester.pumpAndSettle();
      expect(desk.edits.last.tags, 'auth security');
      expect(desk.edits.last.reads, isNull);
    });

    Future<void> moveTo(WidgetTester tester, String repo) async {
      await tester.tap(find.byTooltip('Replace plumage'));
      await tester.pumpAndSettle();
      await tester.enterText(find.byKey(const ValueKey('add changes')), repo);
      await tester.testTextInput.receiveAction(TextInputAction.done);
      await tester.pumpAndSettle();
    }

    testWidgets('moves to another repo before anyone claims it', (
      tester,
    ) async {
      final desk = await openItem(tester);
      await moveTo(tester, 'ninox');
      final sent = desk.edits.single;
      expect(sent.repo, 'ninox');
      expect(sent.giveBack, isFalse);
      expect(sent.tags, isNull);
      expect(find.text('Moved to ninox.'), findsOneWidget);
    });

    testWidgets('a held item moves only once the person gives it back', (
      tester,
    ) async {
      final desk = FakeBoardDesk(
        item: const ItemDto(
          name: 'verify-token-rotation',
          title: 'Rotate plume tokens daily',
          kind: CardKind.work,
          level: CardLevel.standard,
          state: 'in progress, renewed 2 min ago',
          canChange: false,
          canDelete: false,
          isHeld: true,
          current: EditInput(repo: 'plumage', giveBack: false),
          repo: 'plumage',
          reads: ['design'],
          tags: ['auth'],
          sections: [],
        ),
      );
      await tester.pumpWidget(app(boardDesk: desk));
      await tester.tap(card);
      await tester.pumpAndSettle();
      expect(find.byTooltip('Remove design'), findsNothing);
      await moveTo(tester, 'ninox');
      expect(find.textContaining('Work on it is under way'), findsOneWidget);
      await tester.tap(find.widgetWithText(TextButton, 'Cancel'));
      await tester.pumpAndSettle();
      expect(desk.edits, isEmpty);
      await moveTo(tester, 'ninox');
      await tester.tap(
        find.widgetWithText(FilledButton, 'Give it back and move it'),
      );
      await tester.pumpAndSettle();
      expect(desk.edits.single.repo, 'ninox');
      expect(desk.edits.single.giveBack, isTrue);
    });

    testWidgets('shows and edits an item level from the sheet', (tester) async {
      final desk = await openItem(tester);
      expect(find.text('light'), findsOneWidget);
      expect(find.text('standard'), findsOneWidget);
      expect(find.text('deep'), findsOneWidget);
      await tester.tap(find.text('deep'));
      await tester.pumpAndSettle();
      final sent = desk.edits.single;
      expect(sent.level, CardLevel.deep);
      expect(sent.giveBack, isFalse);
      expect(find.text('Changed.'), findsOneWidget);
    });

    testWidgets('does not edit level while a plume holds the item', (
      tester,
    ) async {
      final desk = FakeBoardDesk(
        item: const ItemDto(
          name: 'verify-token-rotation',
          title: 'Rotate plume tokens daily',
          kind: CardKind.work,
          level: CardLevel.standard,
          state: 'in progress, renewed 2 min ago',
          canChange: false,
          canDelete: false,
          isHeld: true,
          current: EditInput(repo: 'plumage', giveBack: false),
          repo: 'plumage',
          reads: ['design'],
          tags: ['auth'],
          sections: [],
        ),
      );
      await tester.pumpWidget(app(boardDesk: desk));
      await tester.tap(card);
      await tester.pumpAndSettle();
      await tester.tap(find.text('deep'));
      await tester.pumpAndSettle();
      expect(desk.edits, isEmpty);
    });

    testWidgets('a refused delete offers to take what needs it along', (
      tester,
    ) async {
      final desk = await openItem(
        tester,
        failure: const CurateFailure(
          reason: 'second needs verify-token-rotation',
          neededBy: ['second'],
        ),
      );
      await tester.tap(button('Delete'));
      await tester.pumpAndSettle();
      await tester.tap(find.widgetWithText(FilledButton, 'Delete'));
      await tester.pumpAndSettle();
      expect(find.text('second needs verify-token-rotation'), findsOneWidget);
      await tester.tap(button('Delete it with second'));
      await tester.pumpAndSettle();
      await tester.tap(find.widgetWithText(FilledButton, 'Delete'));
      await tester.pumpAndSettle();
      expect(desk.calls.last, 'delete verify-token-rotation second');
      expect(find.text('Goal'), findsNothing);
    });

    testWidgets('a withdrawn card says so on the board', (tester) async {
      await tester.pumpWidget(
        app(
          board: BoardDto(
            waiting: boardWith(const []).waiting,
            columns: [
              const ColumnDto(
                id: ColumnId.open,
                heading: 'Open',
                cards: [
                  CardDto(
                    name: 'old-plan',
                    title: 'Old plan',
                    subtitle: 'Withdrawn: The plan changed.',
                    kind: CardKind.work,
                    level: CardLevel.standard,
                    priority: false,
                    status: CardStatus.open,
                    when: 'withdrawn by kit 1 min ago',
                    tags: [],
                    withdrawn: true,
                    canDelete: false,
                    linkLines: [],
                    chain: [],
                  ),
                ],
              ),
            ],
            withdrawn: ColumnDto(
              id: ColumnId.withdrawn,
              heading: 'Withdrawn',
              cards: [],
            ),
            decisions: const [],
          ),
        ),
      );
      expect(find.text('withdrawn'), findsOneWidget);
      expect(find.text('Withdrawn: The plan changed.'), findsOneWidget);
    });

    testWidgets('a card shows non-standard levels on the board', (
      tester,
    ) async {
      await tester.pumpWidget(
        app(
          board: BoardDto(
            waiting: boardWith(const []).waiting,
            withdrawn: ColumnDto(
              id: ColumnId.withdrawn,
              heading: 'Withdrawn',
              cards: [],
            ),
            decisions: const [],
            columns: [
              const ColumnDto(
                id: ColumnId.open,
                heading: 'Open',
                cards: [
                  CardDto(
                    name: 'quick-fix',
                    title: 'Small fix',
                    subtitle: 'Small fix',
                    kind: CardKind.work,
                    level: CardLevel.light,
                    priority: false,
                    status: CardStatus.open,
                    when: 'added 1 min ago',
                    tags: [],
                    withdrawn: false,
                    canDelete: false,
                    linkLines: [],
                    chain: [],
                  ),
                  CardDto(
                    name: 'normal-task',
                    title: 'Normal task',
                    subtitle: 'Normal task',
                    kind: CardKind.work,
                    level: CardLevel.standard,
                    priority: false,
                    status: CardStatus.open,
                    when: 'added 1 min ago',
                    tags: [],
                    withdrawn: false,
                    canDelete: false,
                    linkLines: [],
                    chain: [],
                  ),
                  CardDto(
                    name: 'hard-plan',
                    title: 'Think it through',
                    subtitle: 'Think it through',
                    kind: CardKind.work,
                    level: CardLevel.deep,
                    priority: false,
                    status: CardStatus.open,
                    when: 'added 1 min ago',
                    tags: [],
                    withdrawn: false,
                    canDelete: false,
                    linkLines: [],
                    chain: [],
                  ),
                ],
              ),
            ],
          ),
        ),
      );
      expect(find.text('light'), findsOneWidget);
      expect(find.text('deep'), findsOneWidget);
      expect(find.text('standard'), findsNothing);
    });
  });

  group('links on the board', () {
    const port = CardDto(
      name: 'port',
      title: 'The forge port',
      subtitle: 'The forge port',
      kind: CardKind.work,
      level: CardLevel.standard,
      priority: false,
      status: CardStatus.done,
      holder: 'wren',
      when: 'done 1 min ago',
      tags: [],
      withdrawn: false,
      canDelete: false,
      linkLines: ['holds up adapter'],
      chain: ['adapter', 'budget', 'port'],
    );
    const adapter = CardDto(
      name: 'adapter',
      title: 'The forge adapter',
      subtitle: 'The forge adapter',
      kind: CardKind.work,
      level: CardLevel.standard,
      priority: false,
      status: CardStatus.open,
      when: 'added 2 min ago',
      tags: [],
      withdrawn: false,
      canDelete: false,
      linkLines: ['waits on port ✓', 'holds up budget'],
      chain: ['adapter', 'budget', 'port'],
    );
    const budget = CardDto(
      name: 'budget',
      title: 'The CI budget',
      subtitle: 'The CI budget',
      kind: CardKind.work,
      level: CardLevel.standard,
      priority: false,
      status: CardStatus.open,
      when: 'added 1 min ago',
      tags: [],
      withdrawn: false,
      canDelete: false,
      linkLines: ['waits on adapter'],
      waitsSummary: 'waits on 1 item',
      chain: ['adapter', 'budget', 'port'],
    );
    const alone = CardDto(
      name: 'alone',
      title: 'Unrelated',
      subtitle: 'Unrelated',
      kind: CardKind.work,
      level: CardLevel.standard,
      priority: false,
      status: CardStatus.open,
      when: 'added 3 min ago',
      tags: [],
      withdrawn: false,
      canDelete: false,
      linkLines: [],
      chain: ['alone'],
    );
    final linked = BoardDto(
      waiting: boardWith(const []).waiting,
      columns: const [
        ColumnDto(
          id: ColumnId.open,
          heading: 'Open',
          cards: [adapter, budget, alone],
        ),
        ColumnDto(
          id: ColumnId.doneRecently,
          heading: 'Done in the last day',
          cards: [port],
        ),
      ],
      withdrawn: ColumnDto(
        id: ColumnId.withdrawn,
        heading: 'Withdrawn',
        cards: [],
      ),
      decisions: const [
        DecisionGroupDto(
          heading: 'Merge verified work',
          decisionId: 'merge-d1',
          rows: [
            TreeRowDto(depth: 0, card: port),
            TreeRowDto(depth: 1, card: adapter),
            TreeRowDto(depth: 2, card: budget),
          ],
        ),
      ],
    );

    void roomy(WidgetTester tester) {
      tester.view.physicalSize = const Size(1600, 1400);
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);
    }

    double opacityOf(WidgetTester tester, String name) => tester
        .widget<Opacity>(
          find
              .ancestor(of: find.text(name), matching: find.byType(Opacity))
              .last,
        )
        .opacity;

    testWidgets('each card says what it waits on and holds up', (tester) async {
      await tester.pumpWidget(app(board: linked));

      expect(find.text('waits on port ✓'), findsOneWidget);
      expect(find.text('holds up budget'), findsOneWidget);
      expect(find.text('waits on 1 item'), findsOneWidget);
    });

    testWidgets('a key picks a chain, dims the rest and Escape clears it', (
      tester,
    ) async {
      roomy(tester);
      await tester.pumpWidget(app(board: linked));

      Focus.of(tester.element(find.text('The forge adapter'))).requestFocus();
      await tester.pump();
      await tester.sendKeyEvent(LogicalKeyboardKey.keyC);
      await tester.pump();

      expect(find.textContaining('Chain of '), findsOneWidget);
      final dimmed = [
        for (final name in [
          'The forge adapter',
          'The CI budget',
          'The forge port',
          'Unrelated',
        ])
          opacityOf(tester, name),
      ];
      expect(dimmed.where((opacity) => opacity < 1), hasLength(1));

      await tester.sendKeyEvent(LogicalKeyboardKey.escape);
      await tester.pump();

      expect(find.textContaining('Chain of '), findsNothing);
      expect(opacityOf(tester, 'Unrelated'), 1);
    });

    testWidgets('a button picks the chain and Clear drops it', (tester) async {
      roomy(tester);
      await tester.pumpWidget(app(board: linked));

      await tester.tap(find.text('Show chain of adapter'));
      await tester.pump();

      expect(find.text('Chain of adapter'), findsOneWidget);
      expect(opacityOf(tester, 'Unrelated'), lessThan(1));

      await tester.tap(find.text('Clear'));
      await tester.pump();

      expect(find.text('Chain of adapter'), findsNothing);
      expect(opacityOf(tester, 'Unrelated'), 1);
    });

    testWidgets('By decision lists each decision with its items below it', (
      tester,
    ) async {
      await tester.pumpWidget(app(board: linked));

      await tester.tap(find.text('By decision'));
      await tester.pump();

      expect(find.text('Merge verified work'), findsOneWidget);
      expect(find.text('The forge port · done'), findsOneWidget);
      expect(find.text('The forge adapter · unclaimed'), findsOneWidget);
      expect(
        find.text('The CI budget · unclaimed · waits on 1 item'),
        findsOneWidget,
      );
      expect(find.text('Open'), findsNothing);
    });
  });

  testWidgets('keeps the last board when the server is unreachable', (
    tester,
  ) async {
    await tester.pumpWidget(app(boardFailure: BoardFailure.serverUnreachable));
    expect(
      find.text(failureMessage(BoardFailure.serverUnreachable)),
      findsOneWidget,
    );
    expect(find.text('Rotate plume tokens daily'), findsOneWidget);
  });

  testWidgets('offers to start Plumage only where it is stopped', (
    tester,
  ) async {
    final start = find.widgetWithText(FilledButton, 'Start Plumage');
    const away = BoardFailure.serverUnreachable;
    var starts = 0;
    Future<void> show({
      BoardFailure? failure = away,
      ServerHere server = ServerHere.stopped,
      bool isStarting = false,
      String? startFailure,
    }) => tester.pumpWidget(
      app(
        boardFailure: failure,
        designFailure: failure,
        server: server,
        isStarting: isStarting,
        startFailure: startFailure,
        onStart: () => starts++,
      ),
    );

    for (final server in [ServerHere.unknown, ServerHere.running]) {
      await show(server: server);
      expect(start, findsNothing);
    }
    expect(find.textContaining('does not answer yet'), findsOneWidget);
    await show(failure: BoardFailure.boardUnavailable);
    expect(start, findsNothing);

    await show();
    expect(
      find.text('Plumage is not running on this machine.'),
      findsOneWidget,
    );
    await tester.tap(start);
    await show(isStarting: true);
    expect(find.text('Starting Plumage…'), findsOneWidget);
    expect(start, findsNothing);
    await tester.tap(rail(Section.work));
    await tester.pump();
    await show(failure: null, startFailure: 'the roost did not start');
    expect(find.textContaining('the roost did not start'), findsOneWidget);
    await tester.tap(start);
    expect(starts, 2);
    await show(failure: null);
    expect(start, findsNothing);
  });

  testWidgets('a waiting item leads to its question in the design chat', (
    tester,
  ) async {
    tester.view.physicalSize = const Size(1440, 1200);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(
      app(board: boardWith([waitingCard]), questions: waitingOn([first])),
    );
    expect(find.text('Waiting on a design decision'), findsOneWidget);
    expect(mark, findsOneWidget);
    await tester.tap(find.text('Paused on: Hello or hi?'));
    await tester.pump();

    expect(designPage, findsOneWidget);
  });

  testWidgets('the design count includes designs awaiting sign-off', (
    tester,
  ) async {
    tester.view.physicalSize = const Size(1440, 1200);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(app(designSignOffs: 1));
    expect(mark, findsOneWidget);

    await tester.pumpWidget(app(designSignOffs: 0));
    expect(mark, findsNothing);
  });

  testWidgets('finished work waiting for a merge shows why and its link', (
    tester,
  ) async {
    tester.view.physicalSize = const Size(1440, 1200);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    final opened = <String>[];
    final desk = FakeBoardDesk();
    await tester.pumpWidget(
      app(
        board: boardWith([mergeCard]),
        boardDesk: desk,
        linkOpener: (url) async => opened.add(url),
      ),
    );

    expect(
      find.text(
        'Needs a person to merge it at the gate Your approval: It changes tools/rules.toml.',
      ),
      findsOneWidget,
    );
    expect(mark, findsNothing);

    await tester.tap(find.text('https://forge.test/pull/1'));
    await tester.pump();
    expect(opened, ['https://forge.test/pull/1']);

    await tester.tap(find.text('Rotate plume tokens daily').first);
    await tester.pump();
    expect(desk.calls, contains('open token-rotation'));
  });

  group('design', () {
    Future<void> openDesign(WidgetTester tester) async {
      await tester.tap(rail(Section.design));
      await tester.pumpAndSettle();
    }

    test('explains every project failure', () {
      final messages = ProjectProblem.values
          .map(
            (problem) =>
                projectFailureMessage(ProjectFailure(problem: problem)),
          )
          .toSet();
      expect(messages, hasLength(ProjectProblem.values.length));
    });

    testWidgets('lists projects with their open work and the one chat', (
      tester,
    ) async {
      tester.view.physicalSize = const Size(1440, 1600);
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      await tester.pumpWidget(app());
      await openDesign(tester);

      expect(find.text('Projects'), findsOneWidget);
      expect(find.byKey(const Key('new-project')), findsOneWidget);
      expect(find.byKey(const Key('work-plume-status')), findsOneWidget);
      expect(find.byKey(const Key('work-tray-on-mac')), findsOneWidget);
      expect(find.byKey(const Key('thread-plume-status')), findsOneWidget);
      expect(find.byKey(const Key('thread-tray-on-mac')), findsOneWidget);
      expect(
        find.text('Should a plume with no status yet show a blank line?'),
        findsOneWidget,
      );
      expect(find.text('needs your answer'), findsWidgets);
      expect(find.text('Every plume row shows it.'), findsNothing);
      await tester.tap(find.byKey(const Key('ask-more-plume-status-q1')));
      await tester.pump();
      expect(find.text('Every plume row shows it.'), findsOneWidget);
      expect(find.text('Blank line → The row stays quiet.'), findsOneWidget);
      await tester.tap(find.text('Less'));
      await tester.pump();
      expect(find.text('Every plume row shows it.'), findsNothing);
      expect(find.byKey(const Key('message-me')), findsNothing);
      expect(find.text('1 reply'), findsOneWidget);
      expect(find.text('Reply in thread'), findsOneWidget);
      expect(
        find.textContaining('wren, 14:02: Should a plume with no status'),
        findsOneWidget,
      );
    });

    testWidgets('a proposal or question waiting stands out in the main chat', (
      tester,
    ) async {
      tester.view.physicalSize = const Size(1440, 1600);
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      await tester.pumpWidget(app());
      await openDesign(tester);
      expect(find.byKey(const Key('ask-plume-status-q1')), findsOneWidget);
      expect(
        find.byKey(const Key('thread-attention-plume-status')),
        findsNothing,
      );
      expect(
        find.byKey(const Key('thread-attention-tray-on-mac')),
        findsNothing,
      );
    });

    testWidgets(
      'a thread folds to its header and stays folded after a reload',
      (tester) async {
        tester.view.physicalSize = const Size(1440, 1600);
        tester.view.devicePixelRatio = 1;
        addTearDown(tester.view.reset);
        final desk = FakeProjectDesk();
        await tester.pumpWidget(app(projectDesk: desk));
        await openDesign(tester);
        expect(find.text('The tray needs to work on a Mac.'), findsOneWidget);

        await tester.tap(find.byKey(const Key('thread-fold-tray-on-mac')));
        await tester.pumpAndSettle();
        expect(find.text('The tray needs to work on a Mac.'), findsNothing);
        expect(find.byKey(const Key('reply-tray-on-mac')), findsNothing);
        expect(
          find.byKey(const Key('thread-title-tray-on-mac')),
          findsOneWidget,
        );
        expect(
          tester
              .widget<Text>(find.byKey(const Key('thread-count-tray-on-mac')))
              .data,
          '1 message',
        );
        expect(
          find.text('What should a plume with no status show?'),
          findsOneWidget,
        );

        await tester.pumpWidget(const SizedBox());
        await tester.pumpWidget(app(projectDesk: desk));
        await openDesign(tester);
        expect(find.text('The tray needs to work on a Mac.'), findsNothing);
        expect(
          find.byKey(const Key('thread-count-tray-on-mac')),
          findsOneWidget,
        );

        await tester.tap(find.byKey(const Key('thread-fold-tray-on-mac')));
        await tester.pumpAndSettle();
        expect(find.text('The tray needs to work on a Mac.'), findsOneWidget);
        expect(desk.kept['plumage'], isEmpty);
      },
    );

    testWidgets('a reply opens the thread, the answer arrives and counts', (
      tester,
    ) async {
      tester.view.physicalSize = const Size(1440, 1600);
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      final desk = FakeProjectDesk();
      await tester.pumpWidget(app(projectDesk: desk));
      await openDesign(tester);
      expect(find.byKey(const Key('thread-pane')), findsNothing);
      expect(find.widgetWithText(TextField, 'Message Plumage'), findsOneWidget);

      await tester.tap(find.byKey(const Key('reply-tray-on-mac')));
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('thread-pane')), findsOneWidget);
      expect(find.byKey(const Key('thread-back')), findsOneWidget);
      expect(find.byKey(const Key('project-message')), findsOneWidget);
      expect(find.byKey(const Key('thread-message')), findsOneWidget);

      await tester.enterText(
        find.byKey(const Key('thread-message')),
        'Start with the menu bar.',
      );
      await tester.tap(find.byKey(const Key('thread-send')));
      await tester.pumpAndSettle();
      expect(
        desk.calls,
        contains('say plumage tray-on-mac Start with the menu bar.'),
      );
      expect(find.text('1 reply'), findsNWidgets(3));

      desk.arrives('tray-on-mac', 'Menu bar it is.');
      await tester.pumpWidget(app(projectDesk: desk, revision: 1));
      await tester.pumpAndSettle();
      expect(
        find.descendant(
          of: find.byKey(const Key('thread-pane')),
          matching: find.text('Menu bar it is.'),
        ),
        findsOneWidget,
      );
      expect(find.byKey(const Key('thread-new-tray-on-mac')), findsNothing);
      expect(
        find.byKey(const Key('thread-replies-tray-on-mac')),
        findsOneWidget,
      );
      expect(find.text('2 replies'), findsNWidgets(2));
      expect(
        tester
            .widget<Text>(find.byKey(const Key('thread-latest-tray-on-mac')))
            .data,
        contains('Menu bar it is.'),
      );
      expect(
        tester
            .widget<Text>(find.byKey(const Key('thread-replies-tray-on-mac')))
            .data,
        '2 replies',
      );
    });

    testWidgets('a thread stays open, draft and all, when it gets its title', (
      tester,
    ) async {
      tester.view.physicalSize = const Size(1440, 1600);
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      final desk = FakeProjectDesk();
      desk.arrives('unfiled-10', 'A question without a title.');
      await tester.pumpWidget(app(projectDesk: desk));
      await openDesign(tester);

      await tester.tap(find.byKey(const Key('reply-unfiled-10')));
      await tester.pumpAndSettle();
      await tester.enterText(
        find.byKey(const Key('thread-message')),
        'Half a thought',
      );

      desk.titles('unfiled-10', 'cache-it', 'Cache it', 'Cache it is.');
      await tester.pumpWidget(app(projectDesk: desk, revision: 1));
      await tester.pumpAndSettle();

      final pane = find.byKey(const Key('thread-pane'));
      expect(pane, findsOneWidget);
      expect(
        find.descendant(of: pane, matching: find.text('Cache it is.')),
        findsOneWidget,
      );
      expect(
        find.descendant(of: pane, matching: find.text('Cache it')),
        findsWidgets,
      );
      expect(
        tester
            .widget<TextField>(find.byKey(const Key('thread-message')))
            .controller!
            .text,
        'Half a thought',
      );
    });

    testWidgets('a thread names the designer writing in it only meanwhile', (
      tester,
    ) async {
      tester.view.physicalSize = const Size(1440, 1600);
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      final desk = FakeProjectDesk();
      void designerIs(String? name) {
        desk.chat = ProjectDto(
          id: desk.chat.id,
          title: desk.chat.title,
          open: [
            for (final work in desk.chat.open)
              WorkDto(
                id: work.id,
                label: work.label,
                awaitingSignOff: const [],
                archived: work.archived,
                waiting: work.waiting,
                replies: work.replies,
                latestReply: work.latestReply,
                designer: work.id == 'tray-on-mac' ? name : null,
              ),
          ],
          messages: desk.chat.messages,
        );
      }

      await tester.pumpWidget(app(projectDesk: desk));
      await openDesign(tester);
      expect(find.textContaining('is typing'), findsNothing);

      designerIs('wren');
      await tester.pumpWidget(app(projectDesk: desk, revision: 1));
      await tester.pumpAndSettle();
      expect(
        find.descendant(
          of: find.byKey(const Key('thread-typing-tray-on-mac')),
          matching: find.text('Aerie is typing…'),
        ),
        findsOneWidget,
      );
      expect(find.textContaining('is typing'), findsOneWidget);

      await tester.tap(find.byKey(const Key('reply-tray-on-mac')));
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('thread-pane-typing')), findsOneWidget);

      designerIs(null);
      await tester.pumpWidget(app(projectDesk: desk, revision: 2));
      await tester.pumpAndSettle();
      expect(find.textContaining('is typing'), findsNothing);
    });

    testWidgets('a draft stays in the thread it was typed in', (tester) async {
      tester.view.physicalSize = const Size(1440, 1600);
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      final desk = FakeProjectDesk();
      await tester.pumpWidget(app(projectDesk: desk));
      await openDesign(tester);

      String typedInThread() => tester
          .widget<TextField>(find.byKey(const Key('thread-message')))
          .controller!
          .text;

      await tester.tap(find.byKey(const Key('reply-tray-on-mac')));
      await tester.pumpAndSettle();
      await tester.enterText(
        find.byKey(const Key('thread-message')),
        'For the tray',
      );
      await tester.tap(find.byKey(const Key('reply-plume-status')));
      await tester.pumpAndSettle();
      expect(typedInThread(), '');
      await tester.tap(find.byKey(const Key('reply-tray-on-mac')));
      await tester.pumpAndSettle();
      expect(typedInThread(), 'For the tray');
    });

    testWidgets('a draft survives its thread being titled while closed', (
      tester,
    ) async {
      tester.view.physicalSize = const Size(1440, 1600);
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      final desk = FakeProjectDesk();
      desk.arrives('unfiled-10', 'A question without a title.');
      await tester.pumpWidget(app(projectDesk: desk));
      await openDesign(tester);

      await tester.tap(find.byKey(const Key('reply-unfiled-10')));
      await tester.pumpAndSettle();
      await tester.enterText(
        find.byKey(const Key('thread-message')),
        'Half a thought',
      );
      await tester.tap(find.byKey(const Key('reply-tray-on-mac')));
      await tester.pumpAndSettle();

      desk.titles('unfiled-10', 'cache-it', 'Cache it', 'Cache it is.');
      await tester.pumpWidget(app(projectDesk: desk, revision: 1));
      await tester.pumpAndSettle();
      expect(
        tester
            .widget<TextField>(find.byKey(const Key('thread-message')))
            .controller!
            .text,
        '',
      );

      await tester.tap(find.byKey(const Key('reply-cache-it')));
      await tester.pumpAndSettle();
      expect(
        tester
            .widget<TextField>(find.byKey(const Key('thread-message')))
            .controller!
            .text,
        'Half a thought',
      );
    });

    testWidgets('the main chat opens on its newest thread', (tester) async {
      tester.view.physicalSize = const Size(1440, 700);
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      final desk = FakeProjectDesk();
      for (var number = 1; number <= 30; number++) {
        desk.arrives(
          'topic-$number',
          number.isEven ? 'Short.' : List.filled(40, 'A long line.').join(' '),
        );
      }
      desk.arrives('topic-31', 'The very last one.');
      await tester.pumpWidget(app(projectDesk: desk));
      await openDesign(tester);
      await tester.pumpAndSettle();
      final newest = find.byKey(const Key('reply-topic-31'));
      expect(newest, findsOneWidget);
      expect(tester.getRect(newest).bottom, lessThanOrEqualTo(700));
    });

    testWidgets('the newest message shows, and a reader is not pulled down', (
      tester,
    ) async {
      tester.view.physicalSize = const Size(1440, 700);
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      final desk = FakeProjectDesk();
      for (var number = 1; number <= 30; number++) {
        desk.arrives('tray-on-mac', 'Line $number of the answer.');
      }
      await tester.pumpWidget(app(projectDesk: desk));
      await openDesign(tester);
      await tester.tap(find.byKey(const Key('reply-tray-on-mac')));
      await tester.pumpAndSettle();
      final pane = find.byKey(const Key('thread-pane'));
      expect(
        find.descendant(
          of: pane,
          matching: find.text('Line 30 of the answer.'),
        ),
        findsOneWidget,
      );

      final list = find.descendant(of: pane, matching: find.byType(ListView));
      await tester.drag(list, const Offset(0, 600));
      await tester.pumpAndSettle();
      expect(
        find.descendant(
          of: pane,
          matching: find.text('Line 30 of the answer.'),
        ),
        findsNothing,
      );
      desk.arrives('tray-on-mac', 'Line 31 of the answer.');
      await tester.pumpWidget(app(projectDesk: desk, revision: 1));
      await tester.pumpAndSettle();
      expect(
        find.descendant(
          of: pane,
          matching: find.text('Line 31 of the answer.'),
        ),
        findsNothing,
      );
    });

    testWidgets('replies in a thread that is not open are marked new', (
      tester,
    ) async {
      tester.view.physicalSize = const Size(1440, 1600);
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      final desk = FakeProjectDesk();
      await tester.pumpWidget(app(projectDesk: desk));
      await openDesign(tester);
      expect(find.byKey(const Key('thread-new-tray-on-mac')), findsNothing);

      await tester.tap(find.byKey(const Key('reply-plume-status')));
      await tester.pumpAndSettle();
      desk.arrives('tray-on-mac', 'Menu bar it is.');
      await tester.pumpWidget(app(projectDesk: desk, revision: 1));
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('thread-new-tray-on-mac')), findsOneWidget);
      expect(find.text('1 new'), findsOneWidget);
      expect(
        tester
            .widget<Text>(find.byKey(const Key('thread-replies-tray-on-mac')))
            .data,
        '1 reply',
      );
      expect(
        tester
            .widget<Text>(find.byKey(const Key('thread-latest-tray-on-mac')))
            .data,
        contains('Menu bar it is.'),
      );

      await tester.tap(find.byKey(const Key('reply-tray-on-mac')));
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('thread-new-tray-on-mac')), findsNothing);
    });

    testWidgets(
      'on a narrow window the thread takes the width and Back leaves',
      (tester) async {
        tester.view.physicalSize = const Size(900, 1600);
        tester.view.devicePixelRatio = 1;
        addTearDown(tester.view.reset);
        await tester.pumpWidget(app());
        await openDesign(tester);
        await tester.tap(find.byKey(const Key('reply-tray-on-mac')));
        await tester.pumpAndSettle();
        expect(find.byKey(const Key('thread-pane')), findsOneWidget);
        expect(find.byKey(const Key('project-message')), findsNothing);
        expect(
          tester.getSize(find.byKey(const Key('thread-pane'))).width,
          greaterThan(500),
        );
        await tester.tap(find.byKey(const Key('thread-back')));
        await tester.pumpAndSettle();
        expect(find.byKey(const Key('thread-pane')), findsNothing);
        expect(find.byKey(const Key('project-message')), findsOneWidget);
      },
    );

    testWidgets(
      'a waiting question and the archive warning show in the open thread',
      (tester) async {
        tester.view.physicalSize = const Size(900, 1600);
        tester.view.devicePixelRatio = 1;
        addTearDown(tester.view.reset);
        final desk = FakeProjectDesk();
        await tester.pumpWidget(app(projectDesk: desk));
        await openDesign(tester);
        await tester.tap(find.byKey(const Key('reply-plume-status')));
        await tester.pumpAndSettle();
        expect(find.byKey(const Key('project-message')), findsNothing);
        expect(
          find.descendant(
            of: find.byKey(const Key('thread-pane')),
            matching: find.byKey(const Key('question-plume-status-q1')),
          ),
          findsOneWidget,
        );
        await tester.tap(find.byKey(const Key('archive-work')));
        await tester.pumpAndSettle();
        expect(
          find.descendant(
            of: find.byKey(const Key('thread-pane')),
            matching: find.byKey(const Key('archive-warning')),
          ),
          findsOneWidget,
        );
        await tester.tap(find.byKey(const Key('keep-work')));
        await tester.pumpAndSettle();
        expect(find.byKey(const Key('archive-warning')), findsNothing);
      },
    );

    testWidgets('every kind of message starts at the same left edge', (
      tester,
    ) async {
      tester.view.physicalSize = const Size(1440, 1600);
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      await tester.pumpWidget(app());
      await openDesign(tester);
      double left(Finder text) => tester.getTopLeft(text).dx;
      final person = left(
        find.text('What should a plume with no status show?'),
      );
      final plume = left(
        find.text('Should a plume with no status yet show a blank line?'),
      );
      expect(plume, person);
      expect(find.byKey(const Key('face-aerie')), findsNothing);
      expect(find.byKey(const Key('face-plume-wren')), findsOneWidget);

      await tester.tap(find.byKey(const Key('reply-plume-status')));
      await tester.pumpAndSettle();
      final pane = find.byKey(const Key('thread-pane'));
      Finder inPane(Finder finder) =>
          find.descendant(of: pane, matching: finder);
      final edge = left(
        inPane(find.text('What should a plume with no status show?')),
      );
      expect(
        left(inPane(find.text('Decided: keep two status lines per item.'))),
        edge,
      );
      expect(
        left(
          inPane(
            find.text('Should a plume with no status yet show a blank line?'),
          ),
        ),
        edge,
      );
      expect(inPane(find.byKey(const Key('face-aerie'))), findsOneWidget);
      expect(inPane(find.byKey(const Key('face-plume-wren'))), findsOneWidget);
      expect(find.text('You'), findsWidgets);
      expect(find.text('Aerie'), findsWidgets);
    });

    testWidgets('a question is answered from its thread and then clears', (
      tester,
    ) async {
      tester.view.physicalSize = const Size(1440, 1600);
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      final desk = FakeProjectDesk();
      await tester.pumpWidget(app(projectDesk: desk));
      await openDesign(tester);
      expect(find.text('needs your answer'), findsWidgets);
      await tester.tap(find.byKey(const Key('answer-plume-status-q1')));
      await tester.pumpAndSettle();
      final pane = find.byKey(const Key('thread-pane'));
      expect(
        find.descendant(
          of: pane,
          matching: find.byKey(const Key('question-plume-status-q1')),
        ),
        findsOneWidget,
      );
      await tester.enterText(
        find.byKey(const Key('thread-message')),
        'Show a blank line.',
      );
      await tester.tap(find.byKey(const Key('thread-send')));
      await tester.pumpAndSettle();
      expect(
        desk.calls,
        contains('say plumage plume-status Show a blank line.'),
      );
      desk.chat = ProjectDto(
        id: desk.chat.id,
        title: desk.chat.title,
        open: [quietWork, quietWork],
        messages: desk.chat.messages,
      );
      await tester.pumpWidget(app(projectDesk: desk, revision: 1));
      await tester.pumpAndSettle();
      expect(find.text('needs your answer'), findsNothing);
    });

    testWidgets(
      'a question stays in the chat, highlighted, beside its thread',
      (tester) async {
        tester.view.physicalSize = const Size(1440, 1600);
        tester.view.devicePixelRatio = 1;
        addTearDown(tester.view.reset);
        await tester.pumpWidget(app());
        await openDesign(tester);
        await tester.tap(find.byKey(const Key('answer-plume-status-q1')));
        await tester.pumpAndSettle();

        expect(find.byKey(const Key('thread-pane')), findsOneWidget);
        expect(find.byKey(const Key('ask-plume-status-q1')), findsOneWidget);
        expect(
          find.byKey(const Key('thread-attention-plume-status')),
          findsNothing,
        );
        expect(find.byKey(const Key('new-line')), findsOneWidget);
        expect(find.byKey(const Key('replies-line')), findsOneWidget);
        expect(find.text('Close'), findsOneWidget);
        expect(find.text('Message Plumage'), findsOneWidget);
      },
    );

    testWidgets('Escape closes the thread and opening it focuses its reply', (
      tester,
    ) async {
      tester.view.physicalSize = const Size(1440, 1600);
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      await tester.pumpWidget(app());
      await openDesign(tester);
      await tester.tap(find.byKey(const Key('reply-tray-on-mac')));
      await tester.pumpAndSettle();
      final field = tester.widget<TextField>(
        find.byKey(const Key('thread-message')),
      );
      expect(field.focusNode ?? FocusManager.instance.primaryFocus, isNotNull);
      expect(
        tester
            .state<EditableTextState>(
              find.descendant(
                of: find.byKey(const Key('thread-message')),
                matching: find.byType(EditableText),
              ),
            )
            .widget
            .focusNode
            .hasPrimaryFocus,
        isTrue,
      );

      await tester.sendKeyEvent(LogicalKeyboardKey.escape);
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('thread-pane')), findsNothing);
    });

    for (final palette in PlumagePalette.values) {
      testWidgets('the chat draws in the ${palette.label} theme', (
        tester,
      ) async {
        tester.view.physicalSize = const Size(1440, 1600);
        tester.view.devicePixelRatio = 1;
        addTearDown(tester.view.reset);
        await tester.pumpWidget(app(colors: palette.colors));
        await openDesign(tester);
        await tester.tap(find.byKey(const Key('answer-plume-status-q1')));
        await tester.pumpAndSettle();

        final plume = tester.widget<Container>(
          find.byKey(const Key('face-plume-wren')).first,
        );
        expect(
          (plume.decoration! as BoxDecoration).color,
          palette.colors.areas.first,
        );
        final aerie = tester.widget<Container>(
          find.byKey(const Key('face-aerie')).first,
        );
        expect(
          (aerie.decoration! as BoxDecoration).color,
          palette.colors.accent,
        );
        expect(tester.takeException(), isNull);
      });
    }

    testWidgets('a message can be sent while another thread waits', (
      tester,
    ) async {
      tester.view.physicalSize = const Size(1440, 1600);
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      final desk = FakeProjectDesk();
      await tester.pumpWidget(app(projectDesk: desk));
      await openDesign(tester);
      await tester.tap(find.byKey(const Key('reply-plume-status')));
      await tester.pumpAndSettle();
      await tester.enterText(
        find.byKey(const Key('project-message')),
        'Also, the tray icon is too dark.',
      );
      await tester.tap(find.byKey(const Key('project-send')));
      await tester.pumpAndSettle();
      expect(
        desk.calls.any(
          (call) => call.contains('Also, the tray icon is too dark.'),
        ),
        isTrue,
      );
      expect(find.byKey(const Key('thread-pane')), findsOneWidget);
      expect(find.text('needs your answer'), findsWidgets);
    });

    testWidgets('an archive warning does not follow to another thread', (
      tester,
    ) async {
      tester.view.physicalSize = const Size(1440, 1600);
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      await tester.pumpWidget(app());
      await openDesign(tester);
      await tester.tap(find.byKey(const Key('reply-plume-status')));
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const Key('archive-work')));
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('archive-warning')), findsOneWidget);

      await tester.tap(find.byKey(const Key('reply-tray-on-mac')));
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('thread-pane')), findsOneWidget);
      expect(find.byKey(const Key('archive-warning')), findsNothing);
    });

    testWidgets('removing the work clears its archive warning', (tester) async {
      tester.view.physicalSize = const Size(1440, 1600);
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      await tester.pumpWidget(app());
      await openDesign(tester);
      await tester.tap(find.byKey(const Key('reply-plume-status')));
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const Key('archive-work')));
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('archive-warning')), findsOneWidget);

      await tester.tap(find.text('Remove'));
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('thread-pane')), findsNothing);
      expect(find.byKey(const Key('archive-warning')), findsNothing);
    });

    testWidgets('a thread opened from the list keeps the others marked new', (
      tester,
    ) async {
      tester.view.physicalSize = const Size(1440, 1600);
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      final desk = FakeProjectDesk();
      await tester.pumpWidget(app(projectDesk: desk));
      await openDesign(tester);
      desk.arrives('tray-on-mac', 'Menu bar it is.');
      await tester.tap(find.byKey(const Key('reply-plume-status')));
      await tester.pumpAndSettle();
      await tester.enterText(
        find.byKey(const Key('thread-message')),
        'Blank, then.',
      );
      await tester.tap(find.byKey(const Key('thread-send')));
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('thread-new-tray-on-mac')), findsOneWidget);

      await tester.tap(find.byKey(const Key('work-plume-status')));
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('thread-new-tray-on-mac')), findsOneWidget);
    });

    testWidgets('a thread missing from the open work still opens whole', (
      tester,
    ) async {
      tester.view.physicalSize = const Size(1440, 1600);
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      const closed = [
        ChatMessageDto(
          work: 'old-design',
          by: 'ana',
          isMe: true,
          ago: '2 d ago',
          clock: '10:00',
          atMillis: 0,
          day: 'Today',
          text: 'Should the tray hide?',
          images: [],
          designs: [],
          proposals: [],
          sent: [],
        ),
        ChatMessageDto(
          work: 'old-design',
          by: 'heron',
          isMe: false,
          ago: '2 d ago',
          clock: '10:00',
          atMillis: 0,
          day: 'Today',
          text: 'No, it stays.',
          images: [],
          designs: [],
          proposals: [],
          sent: [],
        ),
      ];
      final desk = FakeProjectDesk(
        chat: const ProjectDto(
          id: 'plumage',
          title: 'Plumage',
          open: [quietWork],
          messages: closed,
        ),
      );
      await tester.pumpWidget(app(projectDesk: desk));
      await openDesign(tester);
      expect(find.byKey(const Key('thread-replies-old-design')), findsOne);
      expect(find.text('1 reply'), findsOneWidget);
      expect(find.textContaining('No, it stays.'), findsOneWidget);
      await tester.tap(find.byKey(const Key('reply-old-design')));
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('thread-pane')), findsOneWidget);
      expect(find.textContaining('No, it stays.'), findsNWidgets(2));
    });

    testWidgets(
      'a design shows as a picture that opens full size, with earlier versions',
      (tester) async {
        tester.view.physicalSize = const Size(1440, 1600);
        tester.view.devicePixelRatio = 1;
        addTearDown(tester.view.reset);
        DesignPictureDto drawn(int version) => DesignPictureDto(
          name: 'board',
          version: version,
          picture: ImageDto(name: 'board.png', bytes: pixel),
          link: 'plumage:design/plumage/$version/board',
        );
        final desk = FakeProjectDesk(
          chat: ProjectDto(
            id: 'plumage',
            title: 'Plumage',
            open: const [quietWork],
            messages: [
              ChatMessageDto(
                clock: '10:00',
                atMillis: 0,
                day: 'Today',
                work: 'old-design',
                by: 'heron',
                isMe: false,
                ago: '1 m ago',
                text: 'Here is the board.',
                images: const [],
                designs: [
                  ChatDesignDto(shown: drawn(2), earlier: [drawn(1)]),
                  ChatDesignDto(
                    shown: DesignPictureDto(
                      name: 'rail',
                      version: 1,
                      missingReason: 'no browser was found',
                      link: 'plumage:design/plumage/1/rail',
                    ),
                    earlier: const [],
                  ),
                ],
                proposals: const [],
                sent: const [],
              ),
            ],
          ),
        );
        await tester.pumpWidget(app(projectDesk: desk));
        await openDesign(tester);

        expect(
          find.byKey(const Key('thread-picture-old-design-design-0-label')),
          findsOneWidget,
        );
        expect(find.text('board · version 2'), findsOneWidget);
        expect(find.text('no browser was found'), findsOneWidget);

        await tester.tap(
          find.byKey(const Key('thread-picture-old-design-design-0')),
        );
        await tester.pumpAndSettle();
        expect(find.byKey(const Key('design-viewer-picture')), findsOneWidget);

        await tester.tap(find.byKey(const Key('design-version-1')));
        await tester.pumpAndSettle();
        expect(find.text('board · version 1'), findsOneWidget);
        expect(find.byKey(const Key('design-viewer-picture')), findsOneWidget);

        await tester.tap(find.byKey(const Key('design-viewer-close')));
        await tester.pumpAndSettle();
        await tester.tap(
          find.byKey(const Key('thread-picture-old-design-design-1')),
        );
        await tester.pumpAndSettle();
        expect(find.byKey(const Key('design-viewer-link')), findsOneWidget);
      },
    );

    testWidgets('one click signs off the version shown, or says why not', (
      tester,
    ) async {
      tester.view.physicalSize = const Size(1440, 1600);
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      DesignPictureDto drawn(int version, {String? by}) => DesignPictureDto(
        name: 'board',
        version: version,
        picture: ImageDto(name: 'board.png', bytes: pixel),
        link: 'plumage:design/plumage/$version/board',
        signedOffBy: by,
        signedOffClock: by == null ? null : '10:05',
      );
      final desk = FakeProjectDesk(
        chat: ProjectDto(
          id: 'plumage',
          title: 'Plumage',
          open: const [quietWork],
          messages: [
            ChatMessageDto(
              clock: '10:00',
              atMillis: 0,
              day: 'Today',
              work: 'old-design',
              by: 'heron',
              isMe: false,
              ago: '1 m ago',
              text: 'Here is the board.',
              images: const [],
              designs: [
                ChatDesignDto(
                  shown: drawn(2),
                  earlier: [drawn(1, by: 'tawny')],
                ),
              ],
              proposals: const [],
              sent: const [],
            ),
          ],
        ),
      );
      await tester.pumpWidget(app(projectDesk: desk));
      await openDesign(tester);

      await tester.tap(
        find.byKey(const Key('thread-picture-old-design-design-0')),
      );
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('design-viewer-signed-off')), findsNothing);

      await tester.tap(find.byKey(const Key('design-version-1')));
      await tester.pumpAndSettle();
      expect(find.text('Signed off by tawny at 10:05'), findsOneWidget);
      expect(find.byKey(const Key('design-sign-off')), findsNothing);

      await tester.tap(find.byKey(const Key('design-version-2')));
      await tester.pumpAndSettle();
      desk.failure = const ProjectFailure(problem: ProjectProblem.notAPerson);
      await tester.tap(find.byKey(const Key('design-sign-off')));
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('design-sign-off-refused')), findsOneWidget);

      desk.failure = null;
      await tester.tap(find.byKey(const Key('design-sign-off')));
      await tester.pumpAndSettle();
      expect(desk.calls, contains('sign off plumage board 2'));
      expect(find.byKey(const Key('design-viewer')), findsNothing);
    });

    testWidgets('a picture-only message shows its picture in the thread card', (
      tester,
    ) async {
      tester.view.physicalSize = const Size(1440, 1600);
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      final desk = FakeProjectDesk(
        chat: ProjectDto(
          id: 'plumage',
          title: 'Plumage',
          open: const [quietWork],
          messages: [
            ChatMessageDto(
              clock: '10:00',
              atMillis: 0,
              day: 'Today',
              work: 'old-design',
              by: 'ana',
              isMe: true,
              ago: '1 m ago',
              text: picturesOnly,
              images: [ImageDto(name: 'mockup.png', bytes: pixel)],
              designs: const [],
              proposals: const [],
              sent: const [],
            ),
          ],
        ),
      );
      await tester.pumpWidget(app(projectDesk: desk));
      await openDesign(tester);
      expect(
        find.byKey(const Key('thread-picture-old-design-0')),
        findsOneWidget,
      );
      expect(find.text(picturesOnly), findsNothing);
    });

    testWidgets(
      'a picked picture shows as a preview and goes with the message',
      (tester) async {
        tester.view.physicalSize = const Size(1440, 1600);
        tester.view.devicePixelRatio = 1;
        addTearDown(tester.view.reset);
        final desk = FakeProjectDesk();
        final sources = FakeImageSources(
          picked: [ImageDto(name: 'mockup.png', bytes: pixel)],
        );
        await tester.pumpWidget(app(projectDesk: desk, imageSources: sources));
        await openDesign(tester);

        await tester.tap(find.byKey(const Key('project-attach')));
        await tester.pumpAndSettle();
        expect(find.byKey(const Key('attachment-0')), findsOneWidget);

        await tester.tap(find.byKey(const Key('project-send')));
        await tester.pumpAndSettle();
        expect(
          desk.calls.any((call) => call.endsWith('with mockup.png')),
          isTrue,
        );
        expect(find.byKey(const Key('attachment-0')), findsNothing);
      },
    );

    testWidgets('a pasted picture can be taken off before sending', (
      tester,
    ) async {
      tester.view.physicalSize = const Size(1440, 1600);
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      final desk = FakeProjectDesk();
      final sources = FakeImageSources(
        pasted: [ImageDto(name: 'pasted.png', bytes: pixel)],
      );
      await tester.pumpWidget(app(projectDesk: desk, imageSources: sources));
      await openDesign(tester);

      await tester.tap(find.byKey(const Key('project-message')));
      await tester.sendKeyDownEvent(LogicalKeyboardKey.controlLeft);
      await tester.sendKeyEvent(LogicalKeyboardKey.keyV);
      await tester.sendKeyUpEvent(LogicalKeyboardKey.controlLeft);
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('attachment-0')), findsOneWidget);

      await tester.tap(find.byKey(const Key('attachment-remove-0')));
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('attachment-0')), findsNothing);
    });

    testWidgets('a file that is not a picture is refused with a message', (
      tester,
    ) async {
      tester.view.physicalSize = const Size(1440, 1600);
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      final sources = FakeImageSources(
        picked: [ImageDto(name: 'notes.txt', bytes: Uint8List(4))],
      );
      await tester.pumpWidget(app(imageSources: sources));
      await openDesign(tester);

      await tester.tap(find.byKey(const Key('project-attach')));
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('attachment-0')), findsNothing);
      expect(
        find.text('Only PNG, JPEG, GIF and WebP pictures can be attached.'),
        findsOneWidget,
      );
    });

    testWidgets('a picture stays in the thread it was attached in', (
      tester,
    ) async {
      tester.view.physicalSize = const Size(1440, 1600);
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      final sources = FakeImageSources(
        picked: [ImageDto(name: 'mockup.png', bytes: pixel)],
      );
      await tester.pumpWidget(app(imageSources: sources));
      await openDesign(tester);

      await tester.tap(find.byKey(const Key('reply-tray-on-mac')));
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const Key('thread-attach')));
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('attachment-0')), findsOneWidget);

      await tester.tap(find.byKey(const Key('reply-plume-status')));
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('attachment-0')), findsNothing);

      await tester.tap(find.byKey(const Key('reply-tray-on-mac')));
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('attachment-0')), findsOneWidget);
    });

    testWidgets('a picture stays in the project it was attached in', (
      tester,
    ) async {
      tester.view.physicalSize = const Size(1440, 1600);
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      final desk = FakeProjectDesk(
        projects: [
          summarySample,
          const ProjectSummaryDto(id: 'other', title: 'Other', open: []),
        ],
      );
      final sources = FakeImageSources(
        picked: [ImageDto(name: 'mockup.png', bytes: pixel)],
      );
      await tester.pumpWidget(app(projectDesk: desk, imageSources: sources));
      await openDesign(tester);

      await tester.tap(find.byKey(const Key('project-attach')));
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('attachment-0')), findsOneWidget);

      await tester.tap(find.byKey(const Key('project-other')));
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('attachment-0')), findsNothing);

      await tester.tap(find.byKey(const Key('project-plumage')));
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('attachment-0')), findsOneWidget);
    });

    testWidgets('a picture follows its thread when it gets its title', (
      tester,
    ) async {
      tester.view.physicalSize = const Size(1440, 1600);
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      final desk = FakeProjectDesk();
      desk.arrives('unfiled-10', 'A question without a title.');
      final sources = FakeImageSources(
        picked: [ImageDto(name: 'mockup.png', bytes: pixel)],
      );
      await tester.pumpWidget(app(projectDesk: desk, imageSources: sources));
      await openDesign(tester);

      await tester.tap(find.byKey(const Key('reply-unfiled-10')));
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const Key('thread-attach')));
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('attachment-0')), findsOneWidget);

      desk.titles('unfiled-10', 'cache-it', 'Cache it', 'Cache it is.');
      await tester.pumpWidget(
        app(projectDesk: desk, imageSources: sources, revision: 1),
      );
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('thread-pane')), findsOneWidget);
      expect(find.byKey(const Key('attachment-0')), findsOneWidget);
    });

    testWidgets('a proposal under the designer answer is sent in one step', (
      tester,
    ) async {
      tester.view.physicalSize = const Size(1440, 1600);
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      final desk = FakeProjectDesk();
      await tester.pumpWidget(app(projectDesk: desk));
      await openDesign(tester);
      await tester.tap(find.byKey(const Key('reply-plume-status')));
      await tester.pumpAndSettle();
      expect(find.text('Decision: Keep two status lines per item'), findsOne);
      expect(find.byKey(const Key('draft-two-status-lines')), findsOne);
      expect(find.byKey(const Key('judge-two-status-lines-0')), findsOne);
      expect(find.byKey(const Key('judge-two-status-lines-1')), findsOne);
      expect(find.text('Judge: The second line stays short.'), findsOne);
      expect(find.textContaining('status-earlier'), findsOne);
      await tester.tap(find.byKey(const Key('sent-work-status-earlier')));
      await tester.pumpAndSettle();
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('thread-pane')), findsOneWidget);
      await tester.tap(find.byKey(const Key('accept-plume-status-p1')));
      await tester.pumpAndSettle();
      expect(desk.calls, contains('accept plumage plume-status-p1'));
    });

    testWidgets('a proposal can be put aside', (tester) async {
      tester.view.physicalSize = const Size(1440, 1600);
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      final desk = FakeProjectDesk();
      await tester.pumpWidget(app(projectDesk: desk));
      await openDesign(tester);
      await tester.tap(find.byKey(const Key('reply-plume-status')));
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const Key('discard-plume-status-p1')));
      await tester.pumpAndSettle();
      expect(desk.calls, contains('discard plumage plume-status-p1'));
    });

    testWidgets('the chat says when GitHub cannot be reached', (tester) async {
      const notice =
          "GitHub can't be reached; unlocking your SSH keys may help.";
      final desk = FakeProjectDesk(
        chat: ProjectDto(
          id: chatSample.id,
          title: chatSample.title,
          open: chatSample.open,
          messages: chatSample.messages,
          notice: notice,
        ),
      );
      await tester.pumpWidget(app(projectDesk: desk));
      await openDesign(tester);
      expect(find.byKey(const Key('chat-notice')), findsOneWidget);
      expect(find.text(notice), findsOneWidget);
    });

    testWidgets('the line goes away by itself in an open chat', (tester) async {
      const notice =
          "GitHub can't be reached; unlocking your SSH keys may help.";
      final desk = FakeProjectDesk(
        chat: ProjectDto(
          id: chatSample.id,
          title: chatSample.title,
          open: chatSample.open,
          messages: chatSample.messages,
          notice: notice,
        ),
      );
      await tester.pumpWidget(
        app(projectDesk: desk, projectRefresh: const Duration(seconds: 10)),
      );
      await openDesign(tester);
      expect(find.byKey(const Key('chat-notice')), findsOneWidget);
      desk.chat = chatSample;
      await tester.pump(const Duration(seconds: 11));
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('chat-notice')), findsNothing);
    });

    testWidgets('a chat with no notice shows none', (tester) async {
      await tester.pumpWidget(app(projectDesk: FakeProjectDesk()));
      await openDesign(tester);
      expect(find.byKey(const Key('chat-notice')), findsNothing);
    });

    testWidgets('a work in the list opens its thread and Remove clears it', (
      tester,
    ) async {
      final desk = FakeProjectDesk();
      await tester.pumpWidget(app(projectDesk: desk));
      await openDesign(tester);

      await tester.tap(find.byKey(const Key('work-plume-status')));
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('thread-pane')), findsOneWidget);

      await tester.enterText(
        find.byKey(const Key('thread-message')),
        'Nothing.',
      );
      await tester.tap(find.byKey(const Key('thread-send')));
      await tester.pumpAndSettle();
      expect(desk.calls, contains('say plumage plume-status Nothing.'));

      await tester.tap(find.text('Remove'));
      await tester.pumpAndSettle();
      expect(desk.calls, contains('remove work plumage plume-status'));
      expect(find.byKey(const Key('thread-pane')), findsNothing);
      expect(find.textContaining('does not know this piece'), findsNothing);
      expect(find.byKey(const Key('work-plume-status')), findsNothing);
      expect(find.byKey(const Key('work-tray-on-mac')), findsOneWidget);
    });

    testWidgets(
      'Archive puts a piece of work away and Show archived finds it',
      (tester) async {
        tester.view.physicalSize = const Size(1440, 1600);
        tester.view.devicePixelRatio = 1;
        addTearDown(tester.view.reset);
        final desk = FakeProjectDesk();
        await tester.pumpWidget(app(projectDesk: desk));
        await openDesign(tester);

        await tester.tap(find.byKey(const Key('work-tray-on-mac')));
        await tester.pumpAndSettle();
        await tester.tap(find.byKey(const Key('archive-work')));
        await tester.pumpAndSettle();
        expect(desk.calls, contains('archive plumage tray-on-mac'));
        expect(find.byKey(const Key('work-tray-on-mac')), findsNothing);
        expect(find.byKey(const Key('thread-tray-on-mac')), findsNothing);
        expect(find.byKey(const Key('thread-plume-status')), findsOneWidget);

        await tester.tap(find.byKey(const Key('toggle-archived')));
        await tester.pumpAndSettle();
        expect(find.text('tray on Mac (archived)'), findsOneWidget);
        expect(find.byKey(const Key('thread-tray-on-mac')), findsOneWidget);

        await tester.tap(find.byKey(const Key('work-tray-on-mac')));
        await tester.pumpAndSettle();
        expect(find.byKey(const Key('archive-work')), findsNothing);
        expect(
          find.text('Archived work: bring it back to write in it'),
          findsOneWidget,
        );
        await tester.tap(find.byKey(const Key('restore-work')));
        await tester.pumpAndSettle();
        expect(desk.calls, contains('restore plumage tray-on-mac'));
        expect(find.text('tray on Mac (archived)'), findsNothing);
        expect(find.byKey(const Key('work-tray-on-mac')), findsOneWidget);
      },
    );

    testWidgets('several pieces of work are archived at once, the waiting one '
        'only after saying so', (tester) async {
      final desk = FakeProjectDesk();
      await tester.pumpWidget(app(projectDesk: desk));
      await openDesign(tester);

      await tester.tap(find.byKey(const Key('pick-work')));
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const Key('work-plume-status')));
      await tester.tap(find.byKey(const Key('work-tray-on-mac')));
      await tester.pumpAndSettle();
      expect(find.text('2 selected'), findsOneWidget);
      await tester.tap(find.byKey(const Key('archive-picked')));
      await tester.pumpAndSettle();

      expect(
        find.textContaining('A plume waits on you for plume status'),
        findsOneWidget,
      );
      expect(find.byKey(const Key('work-plume-status')), findsOneWidget);
      await tester.tap(find.byKey(const Key('keep-work')));
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('archive-warning')), findsNothing);

      await tester.tap(find.byKey(const Key('archive-picked')));
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const Key('archive-anyway')));
      await tester.pumpAndSettle();
      expect(
        desk.calls,
        contains('archive plumage plume-status,tray-on-mac anyway'),
      );
      expect(find.byKey(const Key('work-plume-status')), findsNothing);
      expect(find.byKey(const Key('work-tray-on-mac')), findsNothing);
    });

    testWidgets(
      'a message in the whole chat names no work for the designer to file',
      (tester) async {
        final desk = FakeProjectDesk();
        await tester.pumpWidget(app(projectDesk: desk));
        await openDesign(tester);

        expect(
          find.widgetWithText(TextField, 'Message Plumage'),
          findsOneWidget,
        );
        await tester.enterText(
          find.byKey(const Key('project-message')),
          'Plumes could wear hats.',
        );
        await tester.tap(find.byKey(const Key('project-send')));
        await tester.pumpAndSettle();
        expect(
          desk.calls,
          contains('say plumage unnamed Plumes could wear hats.'),
        );
      },
    );

    testWidgets('New starts a project from the first message', (tester) async {
      final desk = FakeProjectDesk();
      await tester.pumpWidget(app(projectDesk: desk));
      await openDesign(tester);

      await tester.tap(find.byKey(const Key('new-project')));
      await tester.pumpAndSettle();
      expect(find.textContaining('What are you working on?'), findsOneWidget);
      await tester.enterText(
        find.byKey(const Key('project-message')),
        'A bill splitter',
      );
      await tester.tap(find.byKey(const Key('project-send')));
      await tester.pumpAndSettle();
      expect(desk.calls, contains('start A bill splitter'));
    });

    testWidgets('Remove project asks the server and says when refused', (
      tester,
    ) async {
      final desk = FakeProjectDesk(
        failure: const ProjectFailure(problem: ProjectProblem.brainRefused),
      );
      await tester.pumpWidget(app(projectDesk: desk));
      await openDesign(tester);
      await tester.tap(find.text('Remove project'));
      await tester.pumpAndSettle();
      expect(desk.calls, contains('remove project plumage'));
      expect(
        find.text(
          projectFailureMessage(
            const ProjectFailure(problem: ProjectProblem.brainRefused),
          ),
        ),
        findsOneWidget,
      );
    });
  });

  group('atlas', () {
    final graph = find.byKey(const Key('atlas-graph'));
    final sidePanel = find.byKey(const Key('atlas-side-panel'));
    final viewSwitch = find.byKey(const Key('atlas-view-switch'));

    Future<void> openAtlas(WidgetTester tester) async {
      await tester.tap(rail(Section.atlas));
      await tester.pump();
    }

    test('explains every atlas failure', () {
      final messages = AtlasProblem.values
          .map((problem) => atlasFailureMessage(AtlasFailure(problem: problem)))
          .toSet();
      expect(messages, hasLength(AtlasProblem.values.length));
      for (final problem in AtlasProblem.values) {
        expect(atlasFailureMessage(AtlasFailure(problem: problem)), isNotEmpty);
      }
      expect(boardFailureOfAtlas(AtlasProblem.unknownArea), isNull);
      expect(
        boardFailureOfAtlas(AtlasProblem.serverUnreachable),
        BoardFailure.serverUnreachable,
      );
    });

    testWidgets('opens from the rail with header, switch and empty state', (
      tester,
    ) async {
      tester.view.physicalSize = const Size(1280, 800);
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);

      final desk = FakeAtlasDesk();
      await tester.pumpWidget(app(clusters: emptyClusters, atlasDesk: desk));
      expect(rail(Section.atlas), findsOneWidget);

      await openAtlas(tester);
      expect(find.text('Atlas'), findsNWidgets(3));
      expect(viewSwitch, findsOneWidget);
      expect(find.text('Clusters'), findsOneWidget);
      expect(find.text('Focus'), findsOneWidget);
      expect(find.text('Lineage'), findsOneWidget);
      expect(find.text('No items on the board yet'), findsNWidgets(2));
      expect(find.text('Inspector'), findsOneWidget);
      expect(find.text('No items yet'), findsOneWidget);
      expect(desk.calls, isEmpty);

      await tester.tap(find.text('Focus'));
      await tester.pumpAndSettle();
      expect(find.text('No areas to focus on yet'), findsOneWidget);
      expect(desk.calls, isEmpty);

      await tester.tap(find.text('Lineage'));
      await tester.pumpAndSettle();
      expect(find.text('No decisions or items to trace yet'), findsOneWidget);
      expect(desk.calls, ['lineage']);
      expect(tester.takeException(), isNull);
    });

    testWidgets('side panel sits beside the graph at 1280x800', (tester) async {
      tester.view.physicalSize = const Size(1280, 800);
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);

      await tester.pumpWidget(app(clusters: emptyClusters));
      await openAtlas(tester);

      final graphRect = tester.getRect(graph);
      final panelRect = tester.getRect(sidePanel);
      expect(panelRect.left, greaterThanOrEqualTo(graphRect.right - 0.5));
      expect(panelRect.top, closeTo(graphRect.top, 0.5));
      expect(panelRect.width, closeTo(AtlasSpacing.inspectorWidth, 0.5));
      expect(graphRect.width, closeTo(1280 - 76 - 320, 1));
      expect(tester.takeException(), isNull);
    });

    testWidgets(
      'side panel sits below the graph at 800 wide and graph keeps full width',
      (tester) async {
        tester.view.physicalSize = const Size(800, 800);
        tester.view.devicePixelRatio = 1;
        addTearDown(tester.view.reset);

        await tester.pumpWidget(app(clusters: emptyClusters));
        await openAtlas(tester);

        final graphRect = tester.getRect(graph);
        final panelRect = tester.getRect(sidePanel);
        final fullWidth = 800.0 - 76.0;
        expect(graphRect.width, closeTo(fullWidth, 0.5));
        expect(panelRect.width, closeTo(fullWidth, 0.5));
        expect(panelRect.top, greaterThanOrEqualTo(graphRect.bottom - 0.5));
        expect(tester.takeException(), isNull);
      },
    );

    testWidgets(
      'the focus view names each plume with the craft it worked with',
      (tester) async {
        tester.view.physicalSize = const Size(1280, 800);
        tester.view.devicePixelRatio = 1;
        addTearDown(tester.view.reset);

        final desk = FakeAtlasDesk(
          clustersData: sampleClusters,
          focusData: craftedFocus,
        );
        await tester.pumpWidget(app(clusters: sampleClusters, atlasDesk: desk));
        await openAtlas(tester);
        await tester.tap(find.text('Focus'));
        await tester.pumpAndSettle();

        expect(
          find.text('ethan-tawny using claude opus (high)'),
          findsOneWidget,
        );
      },
    );

    testWidgets('switches between Clusters, Focus and Lineage with real data', (
      tester,
    ) async {
      tester.view.physicalSize = const Size(1280, 800);
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);

      final desk = FakeAtlasDesk(
        clustersData: sampleClusters,
        focusData: sampleFocus,
        lineageData: sampleLineage,
      );
      await tester.pumpWidget(app(clusters: sampleClusters, atlasDesk: desk));
      await openAtlas(tester);
      expect(find.text('2 plumes in 2 areas'), findsOneWidget);

      await tester.tap(find.text('Focus'));
      await tester.pumpAndSettle();
      expect(desk.calls, ['focus auth', 'lineage']);
      expect(
        find.text('Everything one area touches, two steps out'),
        findsOneWidget,
      );
      expect(find.byKey(const Key('focus-node-sessions')), findsOneWidget);

      await tester.tap(find.text('Lineage'));
      await tester.pumpAndSettle();
      expect(desk.calls, ['focus auth', 'lineage', 'lineage']);
      expect(find.text('From decisions to verified work'), findsOneWidget);
      expect(find.text('Decisions'), findsOneWidget);
      expect(
        find.descendant(
          of: find.byType(AtlasScreen),
          matching: find.text('Work'),
        ),
        findsOneWidget,
      );
      expect(find.text('Verification'), findsOneWidget);
      expect(find.text('Rotate plume tokens daily'), findsOneWidget);
      expect(find.text('token-rotation'), findsNWidgets(2));
      expect(find.text('verify-token-rotation'), findsNWidgets(2));

      await tester.tap(rail(Section.work));
      await tester.pump();
      await openAtlas(tester);
      expect(find.text('From decisions to verified work'), findsOneWidget);

      await tester.tap(
        find.descendant(of: viewSwitch, matching: find.text('Clusters')),
      );
      await tester.pumpAndSettle();
      expect(find.text('2 plumes in 2 areas'), findsOneWidget);

      await tester.tap(
        find.descendant(of: viewSwitch, matching: find.text('Focus')),
      );
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('focus-node-sessions')), findsOneWidget);
      expect(tester.takeException(), isNull);
    });

    testWidgets('marks plume numbers unavailable when presence is absent', (
      tester,
    ) async {
      tester.view.physicalSize = const Size(1280, 800);
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);

      await tester.pumpWidget(app(clusters: unavailablePlumesClusters));
      await openAtlas(tester);

      expect(find.text('1 area · plume presence unavailable'), findsOneWidget);
      expect(find.text('Not available'), findsOneWidget);
      expect(tester.takeException(), isNull);
    });

    for (final palette in PlumagePalette.values) {
      testWidgets('renders in ${palette.label} theme with design tokens', (
        tester,
      ) async {
        tester.view.physicalSize = const Size(1280, 800);
        tester.view.devicePixelRatio = 1;
        addTearDown(tester.view.reset);

        await tester.pumpWidget(
          app(clusters: emptyClusters, colors: palette.colors),
        );
        await openAtlas(tester);

        final graphBox = tester.widget<Container>(graph);
        expect(graphBox.color, palette.colors.canvas);
        expect(graphBox.padding, AtlasSpacing.graphPadding);
        final panelBox = tester.widget<Container>(sidePanel);
        final decoration = panelBox.decoration! as BoxDecoration;
        expect(decoration.color, palette.colors.panel);
        expect(panelBox.padding, AtlasSpacing.inspectorPadding);
        expect(tester.takeException(), isNull);
      });
    }

    testWidgets(
      'lineage links decisions, work, verifications and dashed rework with inspector panel',
      (tester) async {
        tester.view.physicalSize = const Size(1280, 800);
        tester.view.devicePixelRatio = 1;
        addTearDown(tester.view.reset);

        final desk = FakeAtlasDesk(
          clustersData: sampleClusters,
          lineageData: reworkLineage,
        );
        await tester.pumpWidget(
          app(
            clusters: sampleClusters,
            questions: waitingOn([first]),
            atlasDesk: desk,
          ),
        );
        await openAtlas(tester);
        await tester.tap(find.text('Lineage'));
        await tester.pumpAndSettle();

        expect(
          find.byKey(const Key('lineage-decision-plume-identity-d1')),
          findsOneWidget,
        );
        expect(
          find.byKey(const Key('lineage-decision-brains-d1')),
          findsOneWidget,
        );
        expect(
          find.byKey(const Key('lineage-work-token-rotation')),
          findsOneWidget,
        );
        expect(
          find.byKey(const Key('lineage-work-token-rotation-rework-1')),
          findsOneWidget,
        );
        expect(
          find.byKey(const Key('lineage-verification-verify-token-rotation')),
          findsOneWidget,
        );
        expect(
          find.byKey(
            const Key('lineage-verification-verify-token-rotation-rework-1'),
          ),
          findsOneWidget,
        );

        final edgePaint = tester.widget<CustomPaint>(
          find.byKey(const Key('atlas-lineage-edges')),
        );
        final painter = edgePaint.painter! as LineageEdgesPainter;
        expect(
          painter.edges.where(
            (edge) =>
                edge.kind == LineageEdgeKind.decisionToWork &&
                !edge.isDashed &&
                edge.fromId == 'plume-identity-d1' &&
                edge.toId == 'token-rotation',
          ),
          hasLength(1),
        );
        expect(
          painter.edges.where(
            (edge) =>
                edge.kind == LineageEdgeKind.workToVerification &&
                !edge.isDashed &&
                edge.fromId == 'token-rotation' &&
                edge.toId == 'verify-token-rotation',
          ),
          hasLength(1),
        );
        expect(
          painter.edges.where(
            (edge) =>
                edge.kind == LineageEdgeKind.rework &&
                edge.isDashed &&
                edge.fromId == 'token-rotation' &&
                edge.toId == 'token-rotation-rework-1',
          ),
          hasLength(1),
        );

        expect(find.text('Dashed line shows rework'), findsOneWidget);
        expect(find.text('plume-identity-d1'), findsNWidgets(2));
        expect(
          find.text('Worded by ana, 2 min ago (first by ana, 5 min ago)'),
          findsOneWidget,
        );
        expect(find.text('it limits a leaked token to a day.'), findsOneWidget);
        expect(
          find.text('Considered: Hourly rotation; Lifetime tokens'),
          findsOneWidget,
        );
        expect(find.text('What came from it'), findsOneWidget);
        expect(find.text('rework of token-rotation'), findsOneWidget);
        expect(find.text('Questions it raised'), findsOneWidget);
        expect(
          find.text('Should a rejoining plume keep a rotated token?'),
          findsOneWidget,
        );
        expect(
          find.widgetWithText(FilledButton, 'Open in design'),
          findsOneWidget,
        );

        await tester.tap(
          find.byKey(const Key('lineage-work-token-rotation-rework-1')),
        );
        await tester.pumpAndSettle();
        expect(find.text('Work · waiting'), findsOneWidget);
        expect(find.text('Fix token rotation on rejoin'), findsOneWidget);
        expect(find.text('reworks'), findsOneWidget);

        await tester.tap(
          find.byKey(const Key('lineage-verification-verify-token-rotation')),
        );
        await tester.pumpAndSettle();
        expect(find.text('Verification · done'), findsOneWidget);
        expect(find.text('verifies'), findsOneWidget);

        await tester.tap(find.byKey(const Key('lineage-decision-brains-d1')));
        await tester.pumpAndSettle();
        expect(find.text('Decided by bob, 1 min ago'), findsOneWidget);
        expect(
          find.text('Local storage keeps every plume fast offline.'),
          findsOneWidget,
        );
        expect(find.text('No questions raised.'), findsOneWidget);

        await tapOn(
          tester,
          find.widgetWithText(FilledButton, 'Open in design'),
        );
        await tester.pumpAndSettle();
        expect(designPage, findsOneWidget);
        expect(tester.takeException(), isNull);
      },
    );

    testWidgets(
      'lineage raised question opens the design chat and zoom controls work',
      (tester) async {
        tester.view.physicalSize = const Size(1280, 800);
        tester.view.devicePixelRatio = 1;
        addTearDown(tester.view.reset);

        final desk = FakeAtlasDesk(
          clustersData: sampleClusters,
          lineageData: reworkLineage,
        );
        await tester.pumpWidget(
          app(
            clusters: sampleClusters,
            questions: waitingOn([first]),
            atlasDesk: desk,
          ),
        );
        await openAtlas(tester);
        await tester.tap(find.text('Lineage'));
        await tester.pumpAndSettle();

        await tester.tap(find.bySemanticsLabel('Zoom in'));
        await tester.pump();
        await tester.tap(find.bySemanticsLabel('Zoom out'));
        await tester.pump();
        await tester.tap(find.bySemanticsLabel('Fit graph'));
        await tester.pump();

        await tapOn(
          tester,
          find.text('Should a rejoining plume keep a rotated token?'),
        );
        await tester.pumpAndSettle();
        expect(designPage, findsOneWidget);
        expect(tester.takeException(), isNull);
      },
    );

    for (final size in [const Size(1280, 800), const Size(800, 800)]) {
      testWidgets(
        'lineage fits ${size.width.toInt()}x${size.height.toInt()} with panel placement',
        (tester) async {
          tester.view.physicalSize = size;
          tester.view.devicePixelRatio = 1;
          addTearDown(tester.view.reset);

          final desk = FakeAtlasDesk(
            clustersData: sampleClusters,
            lineageData: reworkLineage,
          );
          await tester.pumpWidget(
            app(clusters: sampleClusters, atlasDesk: desk),
          );
          await openAtlas(tester);
          await tester.tap(
            find.descendant(of: viewSwitch, matching: find.text('Lineage')),
          );
          await tester.pumpAndSettle();

          final graphRect = tester.getRect(graph);
          final panelRect = tester.getRect(sidePanel);
          if (size.width >= 1200) {
            expect(panelRect.left, greaterThanOrEqualTo(graphRect.right - 0.5));
          } else {
            expect(graphRect.width, closeTo(size.width - 76, 0.5));
            expect(panelRect.top, greaterThanOrEqualTo(graphRect.bottom - 0.5));
          }
          expect(
            find.text('Worded by ana, 2 min ago (first by ana, 5 min ago)'),
            findsOneWidget,
          );
          expect(
            find.text('Should a rejoining plume keep a rotated token?'),
            findsOneWidget,
          );
          expect(
            find.widgetWithText(FilledButton, 'Open in design'),
            findsOneWidget,
          );
          expect(tester.takeException(), isNull);
        },
      );
    }

    testWidgets(
      'lineage handles missing design details and standalone work honestly',
      (tester) async {
        tester.view.physicalSize = const Size(1280, 800);
        tester.view.devicePixelRatio = 1;
        addTearDown(tester.view.reset);

        final desk = FakeAtlasDesk(
          clustersData: sampleClusters,
          lineageData: sampleLineage,
        );
        await tester.pumpWidget(app(clusters: sampleClusters, atlasDesk: desk));
        await openAtlas(tester);
        await tester.tap(
          find.descendant(of: viewSwitch, matching: find.text('Lineage')),
        );
        await tester.pumpAndSettle();
        expect(find.text('Wording author unavailable'), findsOneWidget);
        expect(
          find.widgetWithText(FilledButton, 'Open in design'),
          findsOneWidget,
        );
        expect(tester.takeException(), isNull);
      },
    );

    test(
      'lineage layout handles rework cycles and question-to-decision links',
      () {
        const cyclic = LineageDto(
          decisions: [
            LineageDecisionDto(
              id: 'auth-d2',
              decided: 'Revoke on rejoin',
              ruling: null,
              work: [],
            ),
          ],
          work: [
            LineageItemDto(
              name: 'first',
              title: 'First',
              status: CardStatus.open,
              reworks: 'second',
              verifications: [],
              questions: ['first-q1'],
            ),
            LineageItemDto(
              name: 'second',
              title: 'Second',
              status: CardStatus.open,
              reworks: 'first',
              verifications: [],
              questions: [],
            ),
          ],
          verifications: [
            LineageItemDto(
              name: 'verify-orphan',
              title: 'Checks orphan',
              status: CardStatus.open,
              verifies: 'orphan',
              verifications: [],
              questions: [],
            ),
          ],
          questions: [
            LineageQuestionDto(
              id: 'first-q1',
              item: 'first',
              asked: 'Revoke on rejoin?',
              answeredBy: 'auth-d2',
            ),
          ],
          reworks: [
            ReworkDto(work: 'second', rework: 'first'),
            ReworkDto(work: 'first', rework: 'second'),
          ],
        );

        final layout = LineageLayout.compute(
          cyclic,
          availableWidth: 800,
          availableHeight: 500,
        );
        expect(layout.decisions, hasLength(1));
        expect(layout.work, hasLength(2));
        expect(layout.verifications, hasLength(1));
        expect(
          layout.edges.where(
            (edge) => edge.kind == LineageEdgeKind.rework && edge.isDashed,
          ),
          hasLength(2),
        );
        expect(
          layout.edges.where(
            (edge) =>
                edge.kind == LineageEdgeKind.questionToDecision &&
                edge.isDashed,
          ),
          hasLength(1),
        );
        expect(workOfDecision('auth-d2'), 'auth');
        expect(workOfDecision('not-a-decision'), isNull);
      },
    );
  });

  group('plumes', () {
    const samplePlumes = PlumesDto(
      here: true,
      limit: 2,
      plumes: [
        PlumeRowDto(
          plume: 'wren',
          activity: PlumeActivityDto.working,
          doing: 'working on token-rotation',
          runningOn: 'claude',
          today: '\$3.40 + 1 not reported',
        ),
        PlumeRowDto(
          plume: 'finch',
          activity: PlumeActivityDto.idle,
          doing: 'idle',
          runningOn: 'codex',
          today: '\$0.00',
        ),
        PlumeRowDto(
          plume: 'heron',
          activity: PlumeActivityDto.replying,
          doing: 'replying in the Plumage chat',
          runningOn: 'claude',
          today: '2 not reported',
        ),
        PlumeRowDto(
          plume: 'kite',
          activity: PlumeActivityDto.attention,
          doing: 'faulty, needs you',
        ),
      ],
    );

    for (final width in [800.0, 1440.0]) {
      testWidgets('renders the Today column at ${width.toInt()} px', (
        tester,
      ) async {
        tester.view.physicalSize = Size(width, 700);
        tester.view.devicePixelRatio = 1;
        addTearDown(tester.view.reset);

        await tester.pumpWidget(app(plumes: samplePlumes));
        await tester.tap(rail(Section.settings));
        await tester.pump();
        await tester.tap(find.text('Plumes on this computer'));
        await tester.pump();

        expect(find.text('Plume'), findsOneWidget);
        expect(find.text('Doing'), findsOneWidget);
        expect(find.text('Running on now'), findsOneWidget);
        expect(find.text('Today'), findsOneWidget);
        expect(find.text('wren'), findsOneWidget);
        expect(find.text('\$3.40 + 1 not reported'), findsOneWidget);
        expect(find.text('finch'), findsOneWidget);
        expect(find.text('\$0.00'), findsOneWidget);
        expect(find.text('heron'), findsOneWidget);
        expect(find.text('2 not reported'), findsOneWidget);
        expect(find.text('kite'), findsOneWidget);
        expect(find.text('—'), findsNWidgets(2));
        expect(tester.takeException(), isNull);
      });
    }

    Future<void> openPlumes(
      WidgetTester tester,
      PlumesDto shown,
      FakePlumeLimitDesk desk,
    ) async {
      await tester.pumpWidget(app(plumes: shown, limitDesk: desk));
      await tester.tap(rail(Section.settings));
      await tester.pump();
      await tester.tap(find.text('Plumes on this computer'));
      await tester.pump();
    }

    testWidgets('shows the limit and lets a person change it', (tester) async {
      final desk = FakePlumeLimitDesk();
      await openPlumes(tester, samplePlumes, desk);

      expect(find.textContaining('At most 2 plumes work at once.'), findsOne);
      await tester.tap(find.byKey(const Key('plume-limit-more')));
      await tester.pump();
      await tester.tap(find.byKey(const Key('plume-limit-less')));
      await tester.pump();
      await tester.tap(find.byKey(const Key('plume-limit-toggle')));
      await tester.pump();

      expect(desk.sent, [3, 1, null]);
    });

    testWidgets(
      'offers a limit when there is none, and says why one is refused',
      (tester) async {
        final desk = FakePlumeLimitDesk(
          failure: const LimitFailure(reason: 'the roost is away'),
        );
        await openPlumes(tester, const PlumesDto(plumes: [], here: true), desk);

        expect(find.textContaining('No limit on how many plumes'), findsOne);
        await tester.tap(find.byKey(const Key('plume-limit-toggle')));
        await tester.pump();

        expect(desk.sent, [1]);
        expect(find.text('the roost is away'), findsOneWidget);
      },
    );

    testWidgets('has no limit to set without a roost on this computer', (
      tester,
    ) async {
      await openPlumes(
        tester,
        const PlumesDto(plumes: [], here: false),
        FakePlumeLimitDesk(),
      );

      expect(find.byKey(const Key('plume-limit-words')), findsNothing);
    });

    testWidgets('shows paused notice, empty state, and server failures', (
      tester,
    ) async {
      await tester.pumpWidget(
        app(
          plumes: const PlumesDto(
            paused: 'Paused since 2 h ago',
            plumes: [],
            here: false,
          ),
          plumesFailure: BoardFailure.serverUnreachable,
        ),
      );
      await tester.tap(rail(Section.settings));
      await tester.pump();
      await tester.tap(find.text('Plumes on this computer'));
      await tester.pump();

      expect(
        find.text(failureMessage(BoardFailure.serverUnreachable)),
        findsOneWidget,
      );
      expect(find.text('Paused since 2 h ago'), findsOneWidget);
      expect(find.text('No plumes yet.'), findsOneWidget);
    });
  });

  group('while everything is paused', () {
    const kept = CardDto(
      name: 'token-rotation',
      title: 'Rotate plume tokens daily',
      subtitle: 'Rotate plume tokens daily',
      kind: CardKind.work,
      level: CardLevel.standard,
      priority: false,
      status: CardStatus.inProgress,
      holder: 'ethan-tawny',
      when: 'renewed 20 s ago',
      tags: [],
      withdrawn: false,
      canDelete: false,
      linkLines: [],
      chain: [],
    );
    final board = BoardDto(
      decisions: const [],
      waiting: const ColumnDto(
        id: ColumnId.waiting,
        heading: 'Waiting on a design decision',
        cards: [],
      ),
      columns: const [
        ColumnDto(
          id: ColumnId.inProgress,
          heading: 'In progress',
          cards: [kept],
        ),
      ],
      withdrawn: const ColumnDto(
        id: ColumnId.withdrawn,
        heading: 'Withdrawn',
        cards: [],
      ),
    );
    const paused = PlumesDto(
      paused: 'Paused since 2 min ago',
      plumes: [],
      here: true,
    );
    const running = PlumesDto(plumes: [], here: true);

    int workingColoured(WidgetTester tester) {
      final working = PlumageTheme.of(
        tester.element(find.byType(Scaffold).first),
      ).working;
      final texts = tester
          .widgetList<Text>(find.byType(Text))
          .where((text) => text.style?.color == working);
      final boxes = tester
          .widgetList<DecoratedBox>(find.byType(DecoratedBox))
          .where((box) {
            final decoration = box.decoration;
            return decoration is BoxDecoration && decoration.color == working;
          });
      return texts.length + boxes.length;
    }

    testWidgets('the header says so, and the kept card is paused', (
      tester,
    ) async {
      await tester.pumpWidget(
        app(board: board, plumes: paused, onResume: () async => null),
      );

      expect(
        find.text('Everything is paused. Paused since 2 min ago'),
        findsOneWidget,
      );
      expect(find.byKey(const Key('resume-all')), findsOneWidget);
      expect(find.text('paused'), findsOneWidget);
      expect(find.text('Paused'), findsOneWidget);
      expect(find.text('0 plumes paused'), findsOneWidget);
      expect(find.text('in progress', skipOffstage: false), findsNothing);
      expect(find.text('In progress', skipOffstage: false), findsNothing);
      expect(find.textContaining('present'), findsNothing);
      expect(workingColoured(tester), 0);
    });

    testWidgets('the header and card go back once resumed', (tester) async {
      await tester.pumpWidget(
        app(board: board, plumes: running, onResume: () async => null),
      );

      expect(find.byKey(const Key('paused-header')), findsNothing);
      expect(find.byKey(const Key('resume-all')), findsNothing);
      expect(find.text('in progress'), findsOneWidget);
      expect(find.text('In progress'), findsOneWidget);
      expect(find.text('0 plumes present'), findsOneWidget);
      expect(workingColoured(tester), greaterThan(0));
    });

    testWidgets('resume asks to resume everything', (tester) async {
      var asked = 0;
      await tester.pumpWidget(
        app(
          board: board,
          plumes: paused,
          onResume: () async {
            asked += 1;
            return null;
          },
        ),
      );
      await tester.tap(find.byKey(const Key('resume-all')));
      await tester.pump();

      expect(asked, 1);
    });
  });
}
