import 'package:core_bridge/core_bridge.dart';
import 'package:design_system/design_system.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:plumage_gui/atlas_lineage.dart';
import 'package:plumage_gui/atlas_screen.dart';
import 'package:plumage_gui/design_screen.dart';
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
    expect(find.text('token-rotation'), findsOneWidget);
    expect(find.text('ethan-tawny'), findsOneWidget);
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

  testWidgets('a priority card carries a priority marker', (tester) async {
    const urgent = CardDto(
      name: 'token-renewal-frame',
      subtitle: 'Rotate plume tokens daily',
      kind: CardKind.work,
      level: CardLevel.standard,
      priority: true,
      status: CardStatus.open,
      when: 'added 2 min ago',
      tags: [],
      withdrawn: false,
      linkLines: [],
      chain: [],
    );
    await tester.pumpWidget(
      app(
        board: const BoardDto(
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
      linkLines: [],
      chain: [],
    );
    await tester.pumpWidget(
      app(
        board: const BoardDto(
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

    expect(find.text('ethan-tawny using claude opus (high)'), findsOneWidget);
  });

  group('an item on the board', () {
    final card = find.text('verify-token-rotation');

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

    testWidgets('shows who found it and edits its chips', (tester) async {
      final desk = await openItem(tester);
      expect(find.text('found by heron in plume-identity-p1'), findsOneWidget);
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
          state: 'tawny, claimed 2 min ago',
          canChange: false,
          canDelete: false,
          heldBy: 'tawny',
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
      expect(find.textContaining('tawny is working on it'), findsOneWidget);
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
          state: 'tawny, claimed 2 min ago',
          canChange: false,
          canDelete: false,
          heldBy: 'tawny',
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
                    subtitle: 'Withdrawn: The plan changed.',
                    kind: CardKind.work,
                    level: CardLevel.standard,
                    priority: false,
                    status: CardStatus.open,
                    when: 'withdrawn by kit 1 min ago',
                    tags: [],
                    withdrawn: true,
                    linkLines: [],
                    chain: [],
                  ),
                ],
              ),
            ],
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
            decisions: const [],
            columns: [
              const ColumnDto(
                id: ColumnId.open,
                heading: 'Open',
                cards: [
                  CardDto(
                    name: 'quick-fix',
                    subtitle: 'Small fix',
                    kind: CardKind.work,
                    level: CardLevel.light,
                    priority: false,
                    status: CardStatus.open,
                    when: 'added 1 min ago',
                    tags: [],
                    withdrawn: false,
                    linkLines: [],
                    chain: [],
                  ),
                  CardDto(
                    name: 'normal-task',
                    subtitle: 'Normal task',
                    kind: CardKind.work,
                    level: CardLevel.standard,
                    priority: false,
                    status: CardStatus.open,
                    when: 'added 1 min ago',
                    tags: [],
                    withdrawn: false,
                    linkLines: [],
                    chain: [],
                  ),
                  CardDto(
                    name: 'hard-plan',
                    subtitle: 'Think it through',
                    kind: CardKind.work,
                    level: CardLevel.deep,
                    priority: false,
                    status: CardStatus.open,
                    when: 'added 1 min ago',
                    tags: [],
                    withdrawn: false,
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
      subtitle: 'The forge port',
      kind: CardKind.work,
      level: CardLevel.standard,
      priority: false,
      status: CardStatus.done,
      holder: 'wren',
      when: 'done 1 min ago',
      tags: [],
      withdrawn: false,
      linkLines: ['holds up adapter'],
      chain: ['adapter', 'budget', 'port'],
    );
    const adapter = CardDto(
      name: 'adapter',
      subtitle: 'The forge adapter',
      kind: CardKind.work,
      level: CardLevel.standard,
      priority: false,
      status: CardStatus.open,
      when: 'added 2 min ago',
      tags: [],
      withdrawn: false,
      linkLines: ['waits on port ✓', 'holds up budget'],
      chain: ['adapter', 'budget', 'port'],
    );
    const budget = CardDto(
      name: 'budget',
      subtitle: 'The CI budget',
      kind: CardKind.work,
      level: CardLevel.standard,
      priority: false,
      status: CardStatus.open,
      when: 'added 1 min ago',
      tags: [],
      withdrawn: false,
      linkLines: ['waits on adapter'],
      waitsSummary: 'waits on 1 item',
      chain: ['adapter', 'budget', 'port'],
    );
    const alone = CardDto(
      name: 'alone',
      subtitle: 'Unrelated',
      kind: CardKind.work,
      level: CardLevel.standard,
      priority: false,
      status: CardStatus.open,
      when: 'added 3 min ago',
      tags: [],
      withdrawn: false,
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

      Focus.of(tester.element(find.text('adapter'))).requestFocus();
      await tester.pump();
      await tester.sendKeyEvent(LogicalKeyboardKey.keyC);
      await tester.pump();

      expect(find.textContaining('Chain of '), findsOneWidget);
      final dimmed = [
        for (final name in ['adapter', 'budget', 'port', 'alone'])
          opacityOf(tester, name),
      ];
      expect(dimmed.where((opacity) => opacity < 1), hasLength(1));

      await tester.sendKeyEvent(LogicalKeyboardKey.escape);
      await tester.pump();

      expect(find.textContaining('Chain of '), findsNothing);
      expect(opacityOf(tester, 'alone'), 1);
    });

    testWidgets('a button picks the chain and Clear drops it', (tester) async {
      roomy(tester);
      await tester.pumpWidget(app(board: linked));

      await tester.tap(find.text('Show chain of adapter'));
      await tester.pump();

      expect(find.text('Chain of adapter'), findsOneWidget);
      expect(opacityOf(tester, 'alone'), lessThan(1));

      await tester.tap(find.text('Clear'));
      await tester.pump();

      expect(find.text('Chain of adapter'), findsNothing);
      expect(opacityOf(tester, 'alone'), 1);
    });

    testWidgets('By decision lists each decision with its items below it', (
      tester,
    ) async {
      await tester.pumpWidget(app(board: linked));

      await tester.tap(find.text('By decision'));
      await tester.pump();

      expect(find.text('Merge verified work'), findsOneWidget);
      expect(find.text('port · wren'), findsOneWidget);
      expect(find.text('adapter · unclaimed'), findsOneWidget);
      expect(find.text('budget · unclaimed · waits on 1 item'), findsOneWidget);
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
    expect(find.text('token-rotation'), findsOneWidget);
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
    await tester.tap(rail(Section.design));
    await tester.pump();
    await show(failure: null, startFailure: 'the roost did not start');
    expect(find.textContaining('the roost did not start'), findsOneWidget);
    await tester.tap(start);
    expect(starts, 2);
    await show(failure: null);
    expect(start, findsNothing);
  });

  testWidgets('a waiting item leads to its question in its thread', (
    tester,
  ) async {
    tester.view.physicalSize = const Size(1440, 1200);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(
      app(
        board: boardWith([waitingCard]),
        design: designWith([
          thread(id: 'other', title: 'Something else'),
          thread(asked: [first]),
        ]),
      ),
    );
    expect(find.text('Waiting on a design decision'), findsOneWidget);
    expect(mark, findsOneWidget);
    await tester.tap(find.text('Paused on: Hello or hi?'));
    await tester.pump();

    expect(find.text('tawny asks about greeting, 3 min ago'), findsOneWidget);
    expect(find.text('Hello or hi?'), findsWidgets);
    expect(find.text('The readme uses both words.'), findsOneWidget);
    expect(find.text('Hello: A formal page.'), findsOneWidget);
    expect(find.text('Answer here'), findsNothing);
    expect(find.widgetWithText(OutlinedButton, 'Hello'), findsNothing);
  });

  group('design', () {
    final composer = find.byWidgetPredicate(
      (one) =>
          one is TextField &&
          one.decoration?.hintText?.startsWith('Think out loud') == true,
    );
    String composed(WidgetTester tester) =>
        tester.widget<TextField>(composer).controller!.text;
    Finder field(String label) => find.byWidgetPredicate(
      (one) => one is TextField && one.decoration?.labelText == label,
    );

    Future<void> openDesign(WidgetTester tester) async {
      await tester.tap(rail(Section.design));
      await tester.pump();
    }

    test('explains every design failure', () {
      final messages = DesignProblem.values
          .map(
            (problem) => designFailureMessage(DesignFailure(problem: problem)),
          )
          .toSet();
      expect(messages, hasLength(DesignProblem.values.length));
      expect(
        designFailureMessage(
          const DesignFailure(problem: DesignProblem.closed, by: 'ana'),
        ),
        contains('ana closed'),
      );
    });

    for (final width in [800.0, 1440.0]) {
      testWidgets('fits a ${width.toInt()} px window', (tester) async {
        tester.view.physicalSize = Size(width, 700);
        tester.view.devicePixelRatio = 1;
        addTearDown(tester.view.reset);
        final asked = [first, answered, unclear];
        await tester.pumpWidget(
          app(
            design: designWith([
              thread(asked: asked),
              thread(id: 'old', title: 'Where brains live', closedBy: 'ana'),
            ]),
          ),
        );
        await openDesign(tester);
        expect(find.text('Plume identity at scale'), findsWidgets);
        expect(find.text('From the swarm'), findsOneWidget);
        final recorded = find.text(
          'Decision recorded: Rotate plume tokens daily',
        );
        await tester.dragUntilVisible(
          recorded,
          find.byType(ListView).at(1),
          const Offset(0, 200),
        );
        expect(recorded, findsOneWidget);
        if (width < 1000) {
          await tester.tap(find.textContaining('Plan ('));
          await tester.pump();
        }
        expect(find.text('Send 1 item to the board'), findsOneWidget);
        expect(find.text('New work for the board'), findsOneWidget);
        expect(tester.takeException(), isNull);
      });
    }

    testWidgets('counts the waiting questions on the rail and each thread', (
      tester,
    ) async {
      await tester.pumpWidget(
        app(
          design: designWith([
            thread(asked: [first, second]),
            thread(id: 'old', title: 'Where brains live', asked: [answered]),
          ]),
        ),
      );
      expect(
        find.descendant(of: mark, matching: find.text('2')),
        findsOneWidget,
      );
      expect(
        find.bySemanticsLabel('Design, 2 wait for your answer'),
        findsOneWidget,
      );
      await openDesign(tester);
      final waiting = find.byKey(const Key('waiting-plume-identity'));
      expect(
        find.descendant(of: waiting, matching: find.text('2 questions wait')),
        findsOneWidget,
      );
      expect(find.byKey(const Key('waiting-old')), findsNothing);
      await tester.pumpWidget(app(design: designWith([thread()])));
      expect(mark, findsNothing);
    });

    testWidgets('a question is a message answered in the thread itself', (
      tester,
    ) async {
      tester.view.physicalSize = const Size(1440, 900);
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      final desk = FakeDesk();
      await tester.pumpWidget(
        app(
          design: designWith([
            thread(asked: [first, answered]),
          ]),
          desk: desk,
        ),
      );
      await openDesign(tester);
      expect(find.text('tawny asks about greeting, 3 min ago'), findsWidgets);
      expect(find.text('Hi: A casual page.'), findsOneWidget);
      expect(
        find.text('barn answered 3 min ago: The short one.'),
        findsOneWidget,
      );
      expect(find.text('Answer here'), findsNothing);
      expect(find.text('Answer, no decision'), findsNothing);
      final answering = find.byWidgetPredicate(
        (one) =>
            one is TextField &&
            one.decoration?.hintText ==
                'Answer the waiting question in your own words',
      );
      expect(answering, findsOneWidget);

      await tester.enterText(answering, 'Hello, for everyone.');
      await tester.pump();
      await tester.tap(find.widgetWithText(FilledButton, 'Send'));
      await tester.pump();
      expect(desk.calls, ['say plume-identity Hello, for everyone.']);

      expect(moreContext, findsOneWidget);
      await tapOn(tester, moreContext);
      await tester.pumpAndSettle();
      expect(desk.calls.last, 'more context greeting-q1');
      expect(find.textContaining('Asked for more context'), findsOneWidget);
    });

    testWidgets('opens on the thread whose question waited longest', (
      tester,
    ) async {
      await tester.pumpWidget(
        app(
          opensOnQuestions: true,
          design: designWith([
            thread(asked: [second]),
            thread(
              id: 'old',
              title: 'Where brains live',
              drafts: const [],
              asked: [first],
            ),
          ], longestWaiting: 'old'),
        ),
      );
      expect(find.text('Where brains live'), findsWidgets);
      expect(find.text('Hello: A formal page.'), findsOneWidget);
    });

    testWidgets('the big picture starts feature threads and drafts nothing', (
      tester,
    ) async {
      tester.view.physicalSize = const Size(1440, 900);
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      final desk = FakeDesk();
      await tester.pumpWidget(app(design: designWith(const []), desk: desk));
      await openDesign(tester);
      await tester.tap(find.text('Open the big picture'));
      await tester.pumpAndSettle();
      expect(desk.calls, ['open the big picture']);
      desk.calls.clear();

      await tester.pumpWidget(
        app(
          design: designWith([
            thread(),
            thread(
              id: 'big-picture',
              title: 'The big picture',
              drafts: const [],
              bigPicture: true,
            ),
          ]),
          desk: desk,
        ),
      );
      await tester.tap(find.text('The big picture').first);
      await tester.pumpAndSettle();
      expect(find.text('Open the big picture'), findsNothing);
      expect(find.textContaining('Big picture ·'), findsOneWidget);
      expect(find.text('Draft work'), findsNothing);
      expect(find.text('Nothing to send yet'), findsNothing);
      expect(find.text('Name and file'), findsNothing);
      await tester.tap(find.text('Start a feature from this'));
      await tester.pumpAndSettle();
      expect(find.text('New feature thread'), findsOneWidget);
      await tester.enterText(
        field('What do you want to work out?'),
        'How tokens rotate.',
      );
      await tester.tap(find.text('Start the thread'));
      await tester.pumpAndSettle();
      expect(desk.calls, [
        'start How tokens rotate.| following plume-identity-d1',
      ]);
    });

    testWidgets('a person goes from a new thread to items on the board', (
      tester,
    ) async {
      tester.view.physicalSize = const Size(1440, 900);
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      final desk = FakeDesk();
      await tester.pumpWidget(app(design: designWith(const []), desk: desk));
      await openDesign(tester);
      expect(
        find.text('Start a thread to work out what to build.'),
        findsOneWidget,
      );
      await tester.tap(find.text('New thread'));
      await tester.pumpAndSettle();
      expect(find.text('Title'), findsNothing);
      expect(find.text('Design agent answers'), findsNothing);
      await tester.enterText(
        field('What do you want to work out?'),
        'How should plumes prove who they are?',
      );
      await tester.tap(find.text('Start the thread'));
      await tester.pumpAndSettle();
      expect(desk.calls, ['start How should plumes prove who they are?|']);
      desk.calls.clear();

      await tester.pumpWidget(
        app(
          design: designWith([
            thread(title: 'How should plumes prove…', untitled: true),
          ]),
          desk: desk,
        ),
      );
      expect(find.text('untitled: the designer names it'), findsOneWidget);
      expect(find.text('Name and file'), findsNothing);
      await tester.tap(find.byTooltip('Click to rename'));
      await tester.pumpAndSettle();
      final renaming = find.byKey(const ValueKey('rename the thread'));
      await tester.enterText(renaming, 'Plume identity at scale');
      await tester.testTextInput.receiveAction(TextInputAction.done);
      await tester.pumpAndSettle();
      expect(desk.calls, ['rename plume-identity Plume identity at scale']);

      await tester.pumpWidget(
        app(
          design: designWith([thread(drafts: const [])]),
          desk: desk,
        ),
      );
      await tester.enterText(composer, 'Rotate plume tokens daily');
      await tester.pump();
      await tester.tap(
        find.widgetWithText(OutlinedButton, 'Record a decision'),
      );
      await tester.pumpAndSettle();
      expect(
        tester
            .widget<TextField>(field('What was decided, in one line'))
            .controller!
            .text,
        'Rotate plume tokens daily',
      );
      await tester.enterText(
        field('Why'),
        'It limits a leaked token to a day.',
      );
      await tester.enterText(
        field('What else was considered, one per line'),
        'Hourly\n\nLifetime tokens',
      );
      await tester.tap(find.text('Record it'));
      await tester.pumpAndSettle();
      expect(
        desk.calls.last,
        'decide plume-identity Rotate plume tokens daily',
      );
      expect(desk.rulings.last.considered, ['Hourly', 'Lifetime tokens']);
      expect(composed(tester), '');
      expect(find.text('Decision recorded.'), findsOneWidget);

      await tester.tap(find.text('Draft work'));
      await tester.pumpAndSettle();
      expect(
        tester
            .widget<TextField>(
              find.byWidgetPredicate(
                (one) =>
                    one is TextField &&
                    one.decoration?.labelText?.startsWith(
                          'Decision it carries out',
                        ) ==
                        true,
              ),
            )
            .controller!
            .text,
        'plume-identity-d1',
      );
      await tester.enterText(
        field('Name on the board, such as token-rotation'),
        'token-rotation',
      );
      await tester.enterText(field('Title'), 'Rotate plume tokens daily');
      await tester.enterText(
        field('Outcome: what is true once it is done'),
        'No token lives longer than a day.',
      );
      await tester.tap(find.text('Keep the draft'));
      await tester.pumpAndSettle();
      expect(desk.calls.last, 'draft plume-identity token-rotation');
      expect(desk.drafts.last.outcome, 'No token lives longer than a day.');

      await tester.pumpWidget(app(design: designWith([thread()]), desk: desk));
      await tester.tap(find.text('Send 1 item to the board'));
      await tester.pump();
      expect(desk.calls.last, 'send plume-identity');
      expect(find.textContaining('Plumes can claim them now'), findsOneWidget);
    });

    testWidgets('what is typed is kept for each thread until it is sent', (
      tester,
    ) async {
      tester.view.physicalSize = const Size(1440, 900);
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      final desk = FakeDesk(
        failure: const DesignFailure(problem: DesignProblem.serverUnreachable),
      );
      final both = designWith([
        thread(),
        thread(id: 'brains', title: 'Where brains live'),
      ]);
      await tester.pumpWidget(app(design: both, desk: desk));
      await openDesign(tester);
      await tester.enterText(composer, 'Daily, over the connection.');
      await tester.pump();
      await tester.tap(find.widgetWithText(FilledButton, 'Send'));
      await tester.pump();
      expect(find.textContaining('cannot be reached'), findsOneWidget);
      expect(composed(tester), 'Daily, over the connection.');
      await tester.tap(find.text('Where brains live'));
      await tester.pump();
      expect(composed(tester), '');
      await tester.tap(rail(Section.board));
      await tester.pump();
      await openDesign(tester);
      await tester.tap(find.text('Plume identity at scale').first);
      await tester.pump();
      expect(composed(tester), 'Daily, over the connection.');

      desk.failure = null;
      await tester.showKeyboard(composer);
      await tester.sendKeyDownEvent(LogicalKeyboardKey.controlLeft);
      await tester.sendKeyEvent(LogicalKeyboardKey.enter);
      await tester.sendKeyUpEvent(LogicalKeyboardKey.controlLeft);
      await tester.pump();
      expect(desk.calls.last, 'say plume-identity Daily, over the connection.');
      expect(composed(tester), '');
    });

    testWidgets('Enter sends, Shift+Enter adds a line, IME composition holds', (
      tester,
    ) async {
      tester.view.physicalSize = const Size(1440, 900);
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      final desk = FakeDesk();
      await tester.pumpWidget(
        app(
          design: designWith([
            thread(),
            thread(
              id: 'big-picture',
              title: 'The big picture',
              drafts: const [],
              bigPicture: true,
            ),
          ]),
          desk: desk,
        ),
      );
      await openDesign(tester);
      expect(
        find.text('Enter sends. Shift+Enter adds a line.'),
        findsOneWidget,
      );
      await tester.enterText(composer, 'First line');
      await tester.showKeyboard(composer);
      await tester.sendKeyDownEvent(LogicalKeyboardKey.shiftLeft);
      await tester.sendKeyEvent(LogicalKeyboardKey.enter);
      await tester.sendKeyUpEvent(LogicalKeyboardKey.shiftLeft);
      await tester.pump();
      expect(desk.calls.where((one) => one.startsWith('say')), isEmpty);

      final controller = tester.widget<TextField>(composer).controller!;
      controller.value = const TextEditingValue(
        text: 'nihon',
        selection: TextSelection.collapsed(offset: 5),
        composing: TextRange(start: 0, end: 5),
      );
      await tester.pump();
      await tester.sendKeyEvent(LogicalKeyboardKey.enter);
      await tester.pump();
      expect(desk.calls.where((one) => one.startsWith('say')), isEmpty);

      controller.value = const TextEditingValue(
        text: 'Sent by enter',
        selection: TextSelection.collapsed(offset: 13),
      );
      await tester.pump();
      await tester.sendKeyEvent(LogicalKeyboardKey.enter);
      await tester.pump();
      expect(desk.calls.last, 'say plume-identity Sent by enter');
      expect(composed(tester), '');

      await tester.tap(find.text('The big picture').first);
      await tester.pumpAndSettle();
      await tester.enterText(composer, 'Big one');
      await tester.showKeyboard(composer);
      await tester.sendKeyEvent(LogicalKeyboardKey.enter);
      await tester.pump();
      expect(desk.calls.last, 'say big-picture Big one');
    });

    testWidgets(
      'a decision is worded anew and its earlier wording stays visible',
      (tester) async {
        tester.view.physicalSize = const Size(1440, 900);
        tester.view.devicePixelRatio = 1;
        addTearDown(tester.view.reset);
        final desk = FakeDesk();
        await tester.pumpWidget(
          app(design: designWith([thread()]), desk: desk),
        );
        await openDesign(tester);
        expect(
          find.textContaining(
            'Earlier wording, ana 5 min ago: Rotate plume tokens weekly',
          ),
          findsOneWidget,
        );
        expect(
          find.textContaining(
            'Also considered: Hourly rotation; Lifetime tokens.',
          ),
          findsOneWidget,
        );
        await tester.tap(find.widgetWithText(OutlinedButton, 'Edit'));
        await tester.pumpAndSettle();
        expect(
          tester
              .widget<TextField>(
                field('What else was considered, one per line'),
              )
              .controller!
              .text,
          'Hourly rotation\nLifetime tokens',
        );
        await tester.enterText(
          field('What was decided, in one line'),
          'Rotate tokens every day',
        );
        await tester.tap(find.text('Keep the new wording'));
        await tester.pumpAndSettle();
        expect(desk.calls, ['edit plume-identity-d1 Rotate tokens every day']);
      },
    );

    testWidgets('the design agent can be switched on, with the reason', (
      tester,
    ) async {
      final desk = FakeDesk();
      await tester.pumpWidget(app(design: designWith([thread()]), desk: desk));
      await openDesign(tester);
      expect(find.text('Design agent: off'), findsOneWidget);
      expect(find.byTooltip(agentReason), findsOneWidget);
      await tester.tap(find.byType(Switch));
      await tester.pump();
      expect(desk.calls, ['agent plume-identity on']);
    });

    testWidgets('says plainly when no designer will reply', (tester) async {
      tester.view.physicalSize = const Size(1440, 900);
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      await tester.pumpWidget(
        app(
          design: designWith([thread(designing: DesigningKind.nobodyAround)]),
        ),
      );
      await openDesign(tester);
      expect(
        find.text('Design agent: on, but nobody will reply'),
        findsOneWidget,
      );
      expect(find.text(nobodyAround), findsOneWidget);
    });

    testWidgets('a proposal is accepted, edited or put aside', (tester) async {
      tester.view.physicalSize = const Size(1440, 900);
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      final desk = FakeDesk();
      await tester.pumpWidget(
        app(
          design: designWith([
            thread(designing: DesigningKind.ready, proposed: [proposal]),
          ]),
          desk: desk,
        ),
      );
      await openDesign(tester);
      expect(find.textContaining('Proposed by owl'), findsNWidgets(2));
      expect(find.text('Proposed by the designer'), findsOneWidget);
      expect(
        find.widgetWithText(FilledButton, 'Accept and send 1 item'),
        findsNWidgets(2),
      );
      await tester.tap(
        find.widgetWithText(FilledButton, 'Accept and send 1 item').first,
      );
      await tester.pump();
      await tester.tap(find.widgetWithText(TextButton, 'Discard').first);
      await tester.pump();
      await tester.tap(find.widgetWithText(OutlinedButton, 'Edit').first);
      await tester.pumpAndSettle();
      await tester.enterText(
        find.widgetWithText(TextField, 'What was decided, in one line'),
        'Rotate tokens every day',
      );
      await tester.tap(find.text('Accept as edited'));
      await tester.pumpAndSettle();
      expect(desk.calls, [
        'accept plume-identity-p1 as proposed',
        'put aside plume-identity-p1',
        'accept plume-identity-p1 Rotate tokens every day',
      ]);
    });

    testWidgets('a thread is renamed in place and Esc keeps the old name', (
      tester,
    ) async {
      final desk = FakeDesk();
      await tester.pumpWidget(app(design: designWith([thread()]), desk: desk));
      await openDesign(tester);
      await tester.tap(find.byTooltip('Click to rename'));
      await tester.pumpAndSettle();
      final renaming = find.byKey(const ValueKey('rename the thread'));
      await tester.enterText(renaming, 'Something else');
      await tester.sendKeyEvent(LogicalKeyboardKey.escape);
      await tester.pumpAndSettle();
      expect(renaming, findsNothing);
      expect(desk.calls, isEmpty);
    });

    testWidgets('a proposed draft is filed with chips before it is accepted', (
      tester,
    ) async {
      tester.view.physicalSize = const Size(1440, 900);
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      final desk = FakeDesk();
      await tester.pumpWidget(
        app(
          design: designWith([
            thread(proposed: [proposal]),
          ]),
          desk: desk,
        ),
      );
      await openDesign(tester);
      expect(find.text('found by owl'), findsOneWidget);
      final labels = find.byKey(const ValueKey('labels token-rotation'));
      Finder within(Finder finder) =>
          find.descendant(of: labels, matching: finder);
      expect(within(find.widgetWithText(InputChip, 'plumage')), findsOne);
      expect(within(find.widgetWithText(InputChip, 'auth')), findsOne);
      await tester.tap(within(find.byKey(const ValueKey('+ tags'))));
      await tester.pumpAndSettle();
      await tester.enterText(
        within(find.byKey(const ValueKey('add tags'))),
        'security,',
      );
      await tester.pumpAndSettle();
      expect(within(find.widgetWithText(InputChip, 'security')), findsOne);
      await tester.tap(within(find.byTooltip('Remove auth')));
      await tester.pumpAndSettle();
      await tester.tap(within(find.byTooltip('Replace plumage')));
      await tester.pumpAndSettle();
      await tester.enterText(
        within(find.byKey(const ValueKey('add changes'))),
        'design',
      );
      await tester.testTextInput.receiveAction(TextInputAction.done);
      await tester.pumpAndSettle();
      await tester.tap(
        find.widgetWithText(FilledButton, 'Accept and send 1 item').first,
      );
      await tester.pumpAndSettle();
      final sent = desk.labelled.single.single;
      expect(sent.name, 'token-rotation');
      expect(sent.tags, ['security']);
      expect(sent.repo, 'design');
      expect(sent.reads, isEmpty);
    });

    testWidgets('accepting over another decision\'s drafts asks first', (
      tester,
    ) async {
      tester.view.physicalSize = const Size(1440, 900);
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      final desk = FakeDesk()
        ..firstAccept = const DesignFailure(
          problem: DesignProblem.replacesOtherDecision,
          named: 'token-rotation (plume-identity-d1)',
        );
      await tester.pumpWidget(
        app(
          design: designWith([
            thread(proposed: [proposal]),
          ]),
          desk: desk,
        ),
      );
      await openDesign(tester);
      await tester.tap(
        find.widgetWithText(FilledButton, 'Accept and send 1 item').first,
      );
      await tester.pumpAndSettle();
      expect(find.text('Replace drafts of another decision?'), findsOneWidget);
      expect(
        find.textContaining('token-rotation (plume-identity-d1)'),
        findsOneWidget,
      );
      await tester.tap(find.widgetWithText(FilledButton, 'Replace them'));
      await tester.pumpAndSettle();
      expect(desk.calls, [
        'accept plume-identity-p1 refused',
        'accept plume-identity-p1 as proposed replacing',
      ]);
    });

    testWidgets('a proposal that could not go says why', (tester) async {
      const refused = ProposalDto(
        id: 'plume-identity-p1',
        by: 'owl',
        age: '1 min ago',
        considered: [],
        drafts: [tokenDraft],
        threads: [],
        repos: [],
        accepted: false,
        refusedBy: 'ana',
        refusal: 'token-rotation names no checks',
      );
      await tester.pumpWidget(
        app(
          design: designWith([
            thread(proposed: [refused]),
          ]),
        ),
      );
      await openDesign(tester);
      expect(
        find.textContaining(
          'Not accepted when ana tried: token-rotation '
          'names no checks.',
        ),
        findsWidgets,
      );
    });

    testWidgets('a designer message is marked as the plume\'s', (tester) async {
      final said = ThreadDto(
        id: 'plume-identity',
        title: 'Plume identity at scale',
        untitled: false,
        bigPicture: false,
        follows: const [],
        tags: const [],
        reads: const [],
        startedBy: 'ana',
        active: 'now',
        summary: '',
        entries: const [
          EntryDto(
            kind: EntryKind.message,
            message: MessageDto(
              by: 'owl',
              age: 'now',
              text: 'Two ways to go.',
              designer: true,
            ),
          ),
        ],
        decisions: const [],
        openQuestions: const [],
        drafts: const [],
        sent: const [],
        designAgent: true,
        designing: DesigningKind.writing,
        designingBy: 'owl',
        openProposals: const [],
      );
      await tester.pumpWidget(app(design: designWith([said])));
      await openDesign(tester);
      expect(find.text('owl, designer plume, now'), findsOneWidget);
      expect(
        find.text('Design agent: owl is writing a reply…'),
        findsOneWidget,
      );
    });

    testWidgets('a closed thread can be reopened and takes no new words', (
      tester,
    ) async {
      tester.view.physicalSize = const Size(1440, 900);
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      final desk = FakeDesk();
      await tester.pumpWidget(
        app(
          design: designWith([thread(closedBy: 'ana')]),
          desk: desk,
        ),
      );
      await openDesign(tester);
      expect(composer, findsNothing);
      expect(find.textContaining('This thread is closed'), findsOneWidget);
      await tester.tap(find.text('Reopen thread'));
      await tester.pump();
      expect(desk.calls, ['reopen plume-identity']);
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
      expect(find.text('Work'), findsOneWidget);
      expect(find.text('Verification'), findsOneWidget);
      expect(find.text('Rotate plume tokens daily'), findsOneWidget);
      expect(find.text('token-rotation'), findsNWidgets(2));
      expect(find.text('verify-token-rotation'), findsNWidgets(2));

      await tester.tap(rail(Section.board));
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
            design: designWith([
              thread(asked: [first]),
              brainsThread(),
            ]),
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
        expect(find.text('Where brains live'), findsWidgets);
        expect(
          find.text('Decision recorded: Store brains in SQLite locally'),
          findsOneWidget,
        );
        expect(tester.takeException(), isNull);
      },
    );

    testWidgets(
      'lineage raised question opens in its thread and zoom controls work',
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
            design: designWith([
              thread(asked: [first]),
              brainsThread(),
            ]),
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
        expect(find.text('tawny asks about greeting, 3 min ago'), findsWidgets);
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
            app(
              clusters: sampleClusters,
              design: designWith([thread(), brainsThread()]),
              atlasDesk: desk,
            ),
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
              work: [],
              follows: [],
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
        expect(threadIdOfDecision('auth-d2', null), 'auth');
        expect(threadIdOfDecision('not-a-decision', null), isNull);
      },
    );
  });

  group('plumes', () {
    const samplePlumes = PlumesDto(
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
          doing: 'replying in design thread big-picture',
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

    testWidgets('shows paused notice, empty state, and server failures', (
      tester,
    ) async {
      await tester.pumpWidget(
        app(
          plumes: const PlumesDto(paused: 'Paused since 2 h ago', plumes: []),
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
}
