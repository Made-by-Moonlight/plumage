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
import 'package:plumage_gui/questions_screen.dart';
import 'package:plumage_gui/rail.dart';

import 'samples.dart';

Finder rail(Section section) =>
    find.byWidgetPredicate((one) => one is RailLink && one.section == section);

final mark = find.byKey(const Key('questions-wait'));
final answerField = find.byType(TextField);
final moreContext = find.widgetWithText(OutlinedButton, 'Ask for more context');
final send = find.widgetWithText(FilledButton, 'Send');

String typed(WidgetTester tester) =>
    tester.widget<TextField>(answerField).controller!.text;

Future<void> openQuestions(WidgetTester tester) async {
  await tester.tap(rail(Section.questions));
  await tester.pump();
}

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

  test('explains every failure', () {
    for (final failure in BoardFailure.values) {
      expect(failureMessage(failure), isNotEmpty);
    }
    final messages = AnswerProblem.values
        .map(
          (problem) => answerFailureMessage(
            Reaction.answer,
            AnswerFailure(problem: problem),
          ),
        )
        .toSet();
    expect(messages, hasLength(AnswerProblem.values.length));
    const taken = AnswerFailure(
      problem: AnswerProblem.alreadyAnswered,
      settledBy: 'barn',
    );
    for (final reaction in Reaction.values) {
      expect(
        answerFailureMessage(reaction, taken),
        contains('barn answered first'),
      );
    }
  });

  test('a choice fills the answer and keeps what was typed', () {
    const choices = ['Hello', 'Hi'];
    expect(withChoice(' ', 'Hi', choices), 'Hi');
    expect(withChoice('With a stop.', 'Hi', choices), 'Hi\nWith a stop.');
    expect(
      withChoice('Hi\nWith a stop.', 'Hello', choices),
      'Hello\nWith a stop.',
    );
  });

  for (final width in [800.0, 1440.0]) {
    testWidgets('fits a ${width.toInt()} px window', (tester) async {
      tester.view.physicalSize = Size(width, 600);
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      await tester.pumpWidget(
        app(
          board: boardWith(List.filled(6, waitingCard)),
          open: [first, second],
          unclear: [unclear],
          settled: [answered],
          onReact: (_, _, _) async =>
              const AnswerFailure(problem: AnswerProblem.serverUnreachable),
        ),
      );
      await openQuestions(tester);
      await tester.enterText(answerField, 'Hello.');
      await tester.pump();
      await tapOn(tester, send);
      expect(tester.takeException(), isNull);
    });
  }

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
                    status: CardStatus.open,
                    when: 'withdrawn by kit 1 min ago',
                    tags: [],
                    withdrawn: true,
                  ),
                ],
              ),
            ],
          ),
        ),
      );
      expect(find.text('withdrawn'), findsOneWidget);
      expect(find.text('Withdrawn: The plan changed.'), findsOneWidget);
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
        questionsFailure: failure,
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
    await openQuestions(tester);
    await show(failure: null, startFailure: 'the roost did not start');
    expect(find.textContaining('the roost did not start'), findsOneWidget);
    await tester.tap(start);
    expect(starts, 2);
    await show(failure: null);
    expect(start, findsNothing);
  });

  testWidgets('a waiting item leads to its question', (tester) async {
    await tester.pumpWidget(
      app(board: boardWith([waitingCard]), open: [second, first]),
    );
    expect(find.text('Waiting on a design decision'), findsOneWidget);
    expect(mark, findsOneWidget);
    await tester.tap(find.text('Paused on: Hello or hi?'));
    await tester.pump();

    expect(find.text('tawny asked 3 min ago'), findsOneWidget);
    expect(find.text('The readme uses both words.'), findsOneWidget);
    expect(find.text('A formal page.'), findsOneWidget);
    expect(find.textContaining('The page greets'), findsOneWidget);
    expect(find.widgetWithText(OutlinedButton, 'Hello'), findsOneWidget);
  });

  testWidgets('a long question leaves the answer and its buttons in view', (
    tester,
  ) async {
    tester.view.physicalSize = const Size(800, 600);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(app(open: [longQuestion]));
    await openQuestions(tester);

    expect(answerField.hitTestable(), findsOneWidget);
    expect(send.hitTestable(), findsOneWidget);
    expect(find.text('Ask for more context').hitTestable(), findsOneWidget);
    expect(tester.takeException(), isNull);
  });

  testWidgets('a choice is sent and the question is done with', (tester) async {
    final sent = <(String, String)>[];
    Future<AnswerFailure?> keep(Reaction _, String id, String text) async {
      sent.add((id, text));
      return null;
    }

    await tester.pumpWidget(app(open: [first], onReact: keep));
    await openQuestions(tester);
    expect(tester.widget<FilledButton>(send).onPressed, isNull);
    await tapOn(tester, find.widgetWithText(OutlinedButton, 'Hi'));
    expect(typed(tester), 'Hi');
    await tapOn(tester, send);
    await tester.pump();

    expect(sent, [('greeting-q1', 'Hi')]);
    expect(find.textContaining('Your answer was sent'), findsOneWidget);
    expect(mark, findsNothing);
  });

  testWidgets('typed text survives a failure, a refresh and other questions', (
    tester,
  ) async {
    Future<AnswerFailure?> refuse(Reaction _, String id, String text) async =>
        const AnswerFailure(problem: AnswerProblem.serverUnreachable);
    Widget showing({BoardFailure? failure, List<QuestionDto>? open}) => app(
      open: open ?? [first, second],
      questionsFailure: failure,
      onReact: refuse,
    );

    await tester.pumpWidget(showing());
    await openQuestions(tester);
    await tester.enterText(answerField, 'Hello.\nWith a stop.');
    await tester.pump();
    await tapOn(tester, send);
    await tester.pump();
    expect(find.textContaining('Your answer was not sent'), findsOneWidget);
    expect(typed(tester), 'Hello.\nWith a stop.');

    await tester.showKeyboard(answerField);
    await tester.pumpWidget(showing(failure: BoardFailure.serverUnreachable));
    final editor = tester.widget<EditableText>(
      find.descendant(of: answerField, matching: find.byType(EditableText)),
    );
    expect(editor.focusNode.hasFocus, isTrue);
    expect(typed(tester), 'Hello.\nWith a stop.');
    await tester.tap(find.text('Is a footer wanted?'));
    await tester.pump();
    expect(typed(tester), '');
    await tester.tap(rail(Section.board));
    await tester.pump();
    await openQuestions(tester);
    await tester.tap(find.text('Hello or hi?').first);
    await tester.pump();
    expect(typed(tester), 'Hello.\nWith a stop.');

    final taken = question(
      'greeting-q1',
      'Hello or hi?',
      later: [turn(TurnKind.answered, 'barn', words: 'Hi')],
      stage: QuestionStage.settled,
    );
    await tester.pumpWidget(
      app(open: [second], settled: [taken], onReact: refuse),
    );
    expect(find.text('barn answered 3 min ago'), findsOneWidget);
    expect(find.text('What you typed and did not send'), findsOneWidget);
    expect(find.text('Hello.\nWith a stop.'), findsOneWidget);
  });

  testWidgets('answered questions can be read', (tester) async {
    await tester.pumpWidget(app(settled: [answered]));
    expect(mark, findsNothing);
    await openQuestions(tester);
    expect(find.text('Nothing waits for you.'), findsOneWidget);
    expect(find.text('The short one.'), findsOneWidget);
    expect(answerField, findsNothing);
  });

  testWidgets('more context is asked for without a note and only once', (
    tester,
  ) async {
    final sent = <(Reaction, String)>[];
    Future<AnswerFailure?> keep(
      Reaction reaction,
      String _,
      String text,
    ) async {
      sent.add((reaction, text));
      return null;
    }

    await tester.pumpWidget(app(open: [first], onReact: keep));
    await openQuestions(tester);
    await tapOn(tester, moreContext);
    await tester.pump();
    expect(sent, [(Reaction.moreContext, '')]);
    expect(find.textContaining('A plume explains this next'), findsOneWidget);
    expect(moreContext, findsNothing);
    expect(mark, findsNothing);

    await tester.pumpWidget(app(unclear: [unclear], onReact: keep));
    expect(mark, findsNothing);
    expect(find.text('Nothing waits for you.'), findsOneWidget);
    expect(find.text('Waiting for tawny to explain'), findsNWidgets(2));
    expect(find.text('Who reads it?'), findsOneWidget);
    expect(moreContext, findsNothing);
    await tester.enterText(answerField, 'Hello.');
    await tester.pump();
    await tapOn(tester, send);
    await tester.pump();
    expect(sent.last, (Reaction.answer, 'Hello.'));

    await tester.pumpWidget(app(open: [explained], onReact: keep));
    expect(mark, findsOneWidget);
    expect(find.text('snowy explained 3 min ago'), findsOneWidget);
    expect(find.text('Which word greets children?'), findsNWidgets(2));
    expect(find.text('Before that'), findsOneWidget);
    expect(find.textContaining('Hello or hi?'), findsOneWidget);
    expect(find.text('barn wanted more context 3 min ago'), findsOneWidget);
    expect(moreContext, findsOneWidget);
  });

  testWidgets('what is typed goes along as the note and survives a failure', (
    tester,
  ) async {
    final failures = <AnswerFailure?>[
      const AnswerFailure(problem: AnswerProblem.serverUnreachable),
      null,
    ];
    final sent = <String>[];
    Future<AnswerFailure?> react(Reaction _, String _, String text) async {
      sent.add(text);
      return failures.removeAt(0);
    }

    await tester.pumpWidget(app(open: [first], onReact: react));
    await openQuestions(tester);
    await tester.enterText(answerField, 'Who reads it?');
    await tester.pump();
    await tapOn(tester, moreContext);
    await tester.pump();
    expect(
      find.textContaining('Your request for more context was not sent'),
      findsOneWidget,
    );
    expect(typed(tester), 'Who reads it?');
    await tapOn(tester, moreContext);
    await tester.pump();
    expect(sent, ['Who reads it?', 'Who reads it?']);
    await tester.pumpWidget(app(open: [explained], onReact: react));
    expect(typed(tester), '');
  });

  testWidgets('works with the keyboard alone', (tester) async {
    final sent = <String>[];
    await tester.pumpWidget(
      app(
        open: [first],
        onReact: (_, _, text) async {
          sent.add(text);
          return null;
        },
      ),
    );
    Future<void> press(LogicalKeyboardKey key) async {
      await tester.sendKeyEvent(key);
      await tester.pump();
    }

    await press(LogicalKeyboardKey.tab);
    await press(LogicalKeyboardKey.tab);
    await press(LogicalKeyboardKey.tab);
    await press(LogicalKeyboardKey.tab);
    await press(LogicalKeyboardKey.enter);
    expect(find.text('Why it matters'), findsOneWidget);
    for (var tabs = 0; tabs < 12 && typed(tester).isEmpty; tabs++) {
      await press(LogicalKeyboardKey.tab);
      final focused = FocusManager.instance.primaryFocus?.context;
      if (focused?.findAncestorWidgetOfExactType<OutlinedButton>() != null) {
        await press(LogicalKeyboardKey.enter);
      }
    }
    expect(typed(tester), 'Hello');
    for (var tabs = 0; tabs < 3; tabs++) {
      final focused = FocusManager.instance.primaryFocus?.context;
      if (focused?.findAncestorWidgetOfExactType<TextField>() != null) {
        break;
      }
      await press(LogicalKeyboardKey.tab);
    }
    await tester.sendKeyDownEvent(LogicalKeyboardKey.controlLeft);
    await tester.sendKeyEvent(LogicalKeyboardKey.enter);
    await tester.sendKeyUpEvent(LogicalKeyboardKey.controlLeft);
    await tester.pump();
    expect(sent, ['Hello']);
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
        final asked = [first, answered];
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

    testWidgets('marks the rail while a question from a thread waits', (
      tester,
    ) async {
      await tester.pumpWidget(
        app(
          design: designWith([
            thread(asked: [first]),
          ]),
        ),
      );
      expect(find.byKey(const Key('design-wait')), findsOneWidget);
      await tester.pumpWidget(app(design: designWith([thread()])));
      expect(find.byKey(const Key('design-wait')), findsNothing);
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
      await tester.tap(find.text('Name and file'));
      await tester.pumpAndSettle();
      await tester.enterText(field('Title'), 'Plume identity at scale');
      await tester.tap(find.text('Keep it'));
      await tester.pumpAndSettle();
      expect(desk.calls, [
        'file plume-identity Plume identity at scale|auth sessions|plumage|',
      ]);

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

    testWidgets(
      'a question from the swarm is answered in its thread as a decision',
      (tester) async {
        tester.view.physicalSize = const Size(1440, 900);
        tester.view.devicePixelRatio = 1;
        addTearDown(tester.view.reset);
        final desk = FakeDesk();
        await tester.pumpWidget(
          app(
            design: designWith([
              thread(asked: [first]),
            ]),
            desk: desk,
          ),
        );
        await openDesign(tester);
        expect(find.text('tawny needs a decision'), findsOneWidget);
        await tester.ensureVisible(find.text('Answer here'));
        await tester.tap(find.text('Answer here'));
        await tester.pumpAndSettle();
        await tester.enterText(field('Your answer'), 'Hello');
        await tester.enterText(
          field('Decided, in one line'),
          'Greet with hello',
        );
        await tester.enterText(field('Why'), 'It suits every reader.');
        await tester.tap(find.text('Answer and record the decision'));
        await tester.pumpAndSettle();
        expect(desk.calls, ['answer greeting-q1 Hello Greet with hello']);

        await tester.ensureVisible(find.text('Answer, no decision'));
        await tester.tap(find.text('Answer, no decision'));
        await tester.pumpAndSettle();
        await tester.enterText(field('Your answer'), 'Hi');
        await tester.tap(find.text('Send the answer'));
        await tester.pumpAndSettle();
        expect(desk.calls.last, 'answer greeting-q1 Hi -');
      },
    );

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
      await tester.tap(find.widgetWithText(FilledButton, 'Accept').first);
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
      expect(desk.calls, ['focus auth']);
      expect(
        find.text('Everything one area touches, two steps out'),
        findsOneWidget,
      );
      expect(find.byKey(const Key('focus-node-sessions')), findsOneWidget);

      await tester.tap(find.text('Lineage'));
      await tester.pumpAndSettle();
      expect(desk.calls, ['focus auth', 'lineage']);
      expect(find.text('From decisions to verified work'), findsOneWidget);
      expect(find.text('Decisions'), findsOneWidget);
      expect(find.text('Work'), findsOneWidget);
      expect(find.text('Verification'), findsOneWidget);
      expect(find.text('Rotate plume tokens daily'), findsNWidgets(2));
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
            design: designWith([thread(), brainsThread()]),
            open: [first],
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
        expect(find.text('plume-identity-d1'), findsOneWidget);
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
      'lineage raised question opens in Questions and zoom controls work',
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
            design: designWith([thread(), brainsThread()]),
            open: [first],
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
        expect(find.text('tawny asked 3 min ago'), findsOneWidget);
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
}
