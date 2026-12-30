import 'package:core_bridge/core_bridge.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:plumage_gui/rail.dart';

import 'samples.dart';

WaitingDto asking(
  String id,
  String title,
  String text, {
  String facts = '',
  List<ChoiceDto> choices = const [],
}) => WaitingDto(
  questionId: id,
  itemTitle: title,
  by: 'wren',
  clock: '14:02',
  atMillis: 0,
  statement: StatementDto(
    question: text,
    whyItMatters: 'Why $id matters.',
    facts: facts,
    choices: choices,
  ),
);

WorkDto threadOn(String id, String label, List<WaitingDto> waiting) => WorkDto(
  id: id,
  label: label,
  awaitingSignOff: const [],
  archived: false,
  waiting: waiting,
  replies: 0,
);

final greeting = asking(
  'greeting-q1',
  'Greet the reader',
  'Hello or hi?',
  facts: 'The page has no greeting today.',
  choices: const [
    ChoiceDto(text: 'Hello', leadsTo: 'A formal page.'),
    ChoiceDto(text: 'Hi', leadsTo: 'A casual page.'),
  ],
);
final footer = asking(
  'footer-q1',
  'Add a footer',
  'Is a footer wanted?',
  facts: 'Three pages end without one.',
);
final rejoin = asking(
  'rejoin-q1',
  'Rejoin replay',
  'Should a rejoining plume keep a rotated token?',
  facts: 'Tokens rotate every day.',
  choices: const [ChoiceDto(text: 'Keep it', leadsTo: 'No new token.')],
);
final stray = asking(
  'stray-q1',
  'An item no thread sent',
  'Which branch holds the fix?',
  facts: 'Two branches carry it.',
);

final works = [
  threadOn('greeting-page', 'greeting page', [greeting]),
  threadOn('footer-work', 'footer', [footer]),
  threadOn('rejoin-work', 'rejoin', [rejoin]),
  threadOn('other-questions', 'Other questions', [stray]),
];

FakeProjectDesk desk() => FakeProjectDesk(
  projects: [ProjectSummaryDto(id: 'plumage', title: 'Plumage', open: works)],
  chat: ProjectDto(
    id: 'plumage',
    title: 'Plumage',
    open: works,
    messages: const [],
  ),
);

QuestionDto asked(String id, String text) => question(id, text);

void main() {
  Finder rail(Section section) => find.byWidgetPredicate(
    (one) => one is RailLink && one.section == section,
  );

  Finder shownQuestion(String id) => find.descendant(
    of: find.byKey(const Key('thread-pane')),
    matching: find.byKey(Key('question-$id')),
  );

  Future<void> sized(WidgetTester tester) async {
    tester.view.physicalSize = const Size(1440, 1600);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
  }

  void expectInFull(WaitingDto waiting) {
    final box = shownQuestion(waiting.questionId);
    expect(box, findsOneWidget);
    for (final text in [
      waiting.statement.question,
      waiting.statement.whyItMatters,
      waiting.statement.facts,
      for (final choice in waiting.statement.choices)
        '${choice.text} → ${choice.leadsTo}',
    ]) {
      expect(
        find.descendant(of: box, matching: find.text(text)),
        findsOneWidget,
      );
    }
  }

  CardDto waitingCard(String name, String text, String questionId) => CardDto(
    name: name,
    title: name,
    subtitle: text,
    kind: CardKind.work,
    level: CardLevel.standard,
    priority: false,
    status: CardStatus.waiting,
    when: 'asked 4 min ago',
    tags: const [],
    questionId: questionId,
    withdrawn: false,
    canDelete: false,
    linkLines: const [],
    chain: const [],
  );

  testWidgets('the count on Design leads to the oldest waiting question', (
    tester,
  ) async {
    await sized(tester);
    await tester.pumpWidget(
      app(
        projectDesk: desk(),
        questions: waitingOn([
          asked('footer-q1', 'Is a footer wanted?'),
          asked('greeting-q1', 'Hello or hi?'),
        ]),
      ),
    );
    expect(find.bySemanticsLabel(RegExp('Chat.*2')), findsOneWidget);

    await tester.tap(rail(Section.design));
    await tester.pumpAndSettle();

    expectInFull(footer);
    expect(shownQuestion('greeting-q1'), findsNothing);
  });

  testWidgets('a waiting row on the board leads to the question clicked', (
    tester,
  ) async {
    await sized(tester);
    final board = BoardDto(
      withdrawn: const ColumnDto(
        id: ColumnId.withdrawn,
        heading: 'Withdrawn',
        cards: [],
      ),
      decisions: const [],
      waiting: ColumnDto(
        id: ColumnId.waiting,
        heading: 'Waiting on a design decision',
        cards: [
          waitingCard('greeting', 'Hello or hi?', 'greeting-q1'),
          waitingCard('rejoin-replay', 'Keep a rotated token?', 'rejoin-q1'),
        ],
      ),
      columns: const [],
    );
    await tester.pumpWidget(
      app(
        projectDesk: desk(),
        board: board,
        questions: waitingOn([
          asked('greeting-q1', 'Hello or hi?'),
          asked('rejoin-q1', 'Should a rejoining plume keep a rotated token?'),
        ]),
      ),
    );

    await tester.tap(find.text('Keep a rotated token?'));
    await tester.pumpAndSettle();

    expectInFull(rejoin);
    expect(shownQuestion('greeting-q1'), findsNothing);
  });

  testWidgets('the new-question line leads to the question that arrived', (
    tester,
  ) async {
    await sized(tester);
    await tester.pumpWidget(app(projectDesk: desk(), questions: waitingOn([])));
    await tester.pumpWidget(
      app(
        projectDesk: desk(),
        questions: waitingOn([asked('footer-q1', 'Is a footer wanted?')]),
      ),
    );

    await tester.tap(
      find.descendant(
        of: find.byKey(const Key('new-question-line')),
        matching: find.text('Open'),
      ),
    );
    await tester.pumpAndSettle();

    expectInFull(footer);
  });

  testWidgets('a row in the Atlas leads to the question clicked', (
    tester,
  ) async {
    await sized(tester);
    await tester.pumpWidget(
      app(
        projectDesk: desk(),
        clusters: sampleClusters,
        questions: waitingOn([
          asked('greeting-q1', 'Hello or hi?'),
          asked('rejoin-q1', 'Should a rejoining plume keep a rotated token?'),
        ]),
        atlasDesk: FakeAtlasDesk(
          clustersData: sampleClusters,
          lineageData: reworkLineage,
        ),
      ),
    );
    await tester.tap(rail(Section.atlas));
    await tester.pump();
    await tester.tap(find.text('Lineage'));
    await tester.pumpAndSettle();

    final row = find.text('Should a rejoining plume keep a rotated token?');
    await tester.ensureVisible(row);
    await tester.tap(row);
    await tester.pumpAndSettle();

    expectInFull(greeting);
    expect(shownQuestion('rejoin-q1'), findsNothing);
  });

  testWidgets('a question on an item no thread sent is found and shown', (
    tester,
  ) async {
    await sized(tester);
    final board = BoardDto(
      withdrawn: const ColumnDto(
        id: ColumnId.withdrawn,
        heading: 'Withdrawn',
        cards: [],
      ),
      decisions: const [],
      waiting: ColumnDto(
        id: ColumnId.waiting,
        heading: 'Waiting on a design decision',
        cards: [
          waitingCard('stray', 'Which branch holds the fix?', 'stray-q1'),
        ],
      ),
      columns: const [],
    );
    await tester.pumpWidget(
      app(
        projectDesk: desk(),
        board: board,
        questions: waitingOn([
          asked('stray-q1', 'Which branch holds the fix?'),
        ]),
      ),
    );

    await tester.tap(find.text('Which branch holds the fix?').first);
    await tester.pumpAndSettle();

    expectInFull(stray);
    expect(find.text('Reply to answer the question'), findsOneWidget);
  });

  testWidgets('the count on Design leads to a question while Design is open', (
    tester,
  ) async {
    await sized(tester);
    await tester.pumpWidget(
      app(
        projectDesk: desk(),
        opensOnQuestions: true,
        questions: waitingOn([
          asked('footer-q1', 'Is a footer wanted?'),
          asked('greeting-q1', 'Hello or hi?'),
        ]),
      ),
    );
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const Key('thread-back')));
    await tester.pumpAndSettle();
    expect(shownQuestion('footer-q1'), findsNothing);

    await tester.tap(rail(Section.design));
    await tester.pumpAndSettle();

    expectInFull(footer);
  });

  testWidgets('questions that load after Design opened are still shown', (
    tester,
  ) async {
    await sized(tester);
    await tester.pumpWidget(app(projectDesk: desk(), opensOnQuestions: true));
    await tester.pumpWidget(
      app(
        projectDesk: desk(),
        opensOnQuestions: true,
        questions: waitingOn([asked('greeting-q1', 'Hello or hi?')]),
      ),
    );
    await tester.pumpAndSettle();

    expectInFull(greeting);
  });

  testWidgets('a reply answers the question that was clicked', (tester) async {
    await sized(tester);
    final shared = threadOn('other-questions', 'Other questions', [
      stray,
      footer,
    ]);
    final sharing = FakeProjectDesk(
      projects: [
        ProjectSummaryDto(id: 'plumage', title: 'Plumage', open: [shared]),
      ],
      chat: ProjectDto(
        id: 'plumage',
        title: 'Plumage',
        open: [shared],
        messages: const [],
      ),
    );
    final board = BoardDto(
      withdrawn: const ColumnDto(
        id: ColumnId.withdrawn,
        heading: 'Withdrawn',
        cards: [],
      ),
      decisions: const [],
      waiting: ColumnDto(
        id: ColumnId.waiting,
        heading: 'Waiting on a design decision',
        cards: [waitingCard('footer', 'Is a footer wanted?', 'footer-q1')],
      ),
      columns: const [],
    );
    await tester.pumpWidget(
      app(
        projectDesk: sharing,
        board: board,
        questions: waitingOn([
          asked('stray-q1', 'Which branch holds the fix?'),
          asked('footer-q1', 'Is a footer wanted?'),
        ]),
      ),
    );
    await tester.tap(find.text('Is a footer wanted?').first);
    await tester.pumpAndSettle();
    expectInFull(footer);

    await tester.enterText(find.byKey(const Key('thread-message')), 'Yes.');
    await tester.tap(find.byKey(const Key('thread-send')));
    await tester.pumpAndSettle();

    expect(
      sharing.calls,
      contains('say plumage other-questions [footer-q1] Yes.'),
    );
  });

  testWidgets('the thread for other questions cannot be archived', (
    tester,
  ) async {
    await sized(tester);
    await tester.pumpWidget(
      app(
        projectDesk: desk(),
        opensOnQuestions: true,
        questions: waitingOn([
          asked('stray-q1', 'Which branch holds the fix?'),
        ]),
      ),
    );
    await tester.pumpAndSettle();

    expectInFull(stray);
    expect(find.byKey(const Key('archive-work')), findsNothing);
    expect(find.text('Remove'), findsNothing);
  });
}
