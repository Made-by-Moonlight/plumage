import 'package:core_bridge/core_bridge.dart';
import 'package:design_system/design_system.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:plumage_gui/failures.dart';
import 'package:plumage_gui/main.dart';
import 'package:plumage_gui/questions_screen.dart';
import 'package:plumage_gui/rail.dart';

import 'samples.dart';

Finder rail(Section section) =>
    find.byWidgetPredicate((one) => one is RailLink && one.section == section);

final mark = find.byKey(const Key('questions-wait'));
final answerField = find.byType(TextField);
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
        .map((problem) => answerFailureMessage(AnswerFailure(problem: problem)))
        .toSet();
    expect(messages, hasLength(AnswerProblem.values.length));
    const taken = AnswerFailure(
      problem: AnswerProblem.alreadyAnswered,
      answeredBy: 'barn',
    );
    expect(answerFailureMessage(taken), contains('barn answered first'));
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
          closed: [answered],
          onAnswer: (_, _) async =>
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
    expect(find.textContaining('The page greets'), findsOneWidget);
    expect(find.widgetWithText(OutlinedButton, 'Hello'), findsOneWidget);
  });

  testWidgets('a choice is sent and the question is done with', (tester) async {
    final sent = <(String, String)>[];
    Future<AnswerFailure?> keep(String id, String text) async {
      sent.add((id, text));
      return null;
    }

    await tester.pumpWidget(app(open: [first], onAnswer: keep));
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
    Future<AnswerFailure?> refuse(String id, String text) async =>
        const AnswerFailure(problem: AnswerProblem.serverUnreachable);
    Widget showing({BoardFailure? failure, List<QuestionDto>? open}) => app(
      open: open ?? [first, second],
      questionsFailure: failure,
      onAnswer: refuse,
    );

    await tester.pumpWidget(showing());
    await openQuestions(tester);
    await tester.enterText(answerField, 'Hello.\nWith a stop.');
    await tester.pump();
    await tapOn(tester, send);
    await tester.pump();
    expect(find.textContaining('Your answer was not sent'), findsOneWidget);
    expect(typed(tester), 'Hello.\nWith a stop.');

    await tester.pumpWidget(showing(failure: BoardFailure.serverUnreachable));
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
      answer: const AnswerDto(text: 'Hi', given: 'barn, 1 s ago'),
    );
    await tester.pumpWidget(
      app(open: [second], closed: [taken], onAnswer: refuse),
    );
    expect(find.text('Answered by barn, 1 s ago'), findsOneWidget);
    expect(find.text('What you typed and did not send'), findsOneWidget);
    expect(find.text('Hello.\nWith a stop.'), findsOneWidget);
  });

  testWidgets('answered questions can be read', (tester) async {
    await tester.pumpWidget(app(closed: [answered]));
    expect(mark, findsNothing);
    await openQuestions(tester);
    expect(find.text('Nothing waits for you.'), findsOneWidget);
    expect(find.text('The short one.'), findsOneWidget);
    expect(answerField, findsNothing);
  });

  testWidgets('works with the keyboard alone', (tester) async {
    final sent = <String>[];
    await tester.pumpWidget(
      app(
        open: [first],
        onAnswer: (_, text) async {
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
    await press(LogicalKeyboardKey.enter);
    expect(find.text('What it considered'), findsOneWidget);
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
}
