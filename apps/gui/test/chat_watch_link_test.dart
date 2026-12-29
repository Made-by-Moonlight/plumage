import 'package:core_bridge/core_bridge.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:plumage_gui/rail.dart';

import 'samples.dart';

const wrenHere = WatchEntryDto(
  plume: 'wren',
  title: 'token-rotation',
  doing: 'Thinking',
  isQuiet: false,
  isPaused: false,
  here: true,
);

const wrenElsewhere = WatchEntryDto(
  plume: 'wren',
  title: 'token-rotation',
  doing: 'Working on another machine',
  isQuiet: false,
  isPaused: false,
  here: false,
);

Future<void> openChat(WidgetTester tester, FakePlumeWatchDesk watch) async {
  tester.view.physicalSize = const Size(1440, 900);
  tester.view.devicePixelRatio = 1;
  addTearDown(tester.view.reset);
  await tester.pumpWidget(
    app(projectDesk: FakeProjectDesk(), watchDesk: watch),
  );
  await tester.tap(
    find.byWidgetPredicate(
      (one) => one is RailLink && one.section == Section.design,
    ),
  );
  await tester.pump();
  await tester.pump();
}

void main() {
  final questionId = workSample.waiting.first.questionId;

  testWidgets('a question from a plume working here links to its watch view', (
    tester,
  ) async {
    final watch = FakePlumeWatchDesk(entries: const [wrenHere]);
    await openChat(tester, watch);

    expect(find.byKey(Key('watch-$questionId')), findsOneWidget);
    await tester.tap(find.byKey(Key('watch-$questionId')));
    await tester.pump();
    await tester.pump();

    expect(find.byKey(const Key('watch-list')), findsOneWidget);
    expect(watch.opened, contains('wren'));
  });

  testWidgets('a plume not working on this machine has no link', (
    tester,
  ) async {
    await openChat(tester, FakePlumeWatchDesk(entries: const [wrenElsewhere]));
    expect(find.byKey(Key('watch-$questionId')), findsNothing);
    expect(find.text('Watch it work'), findsNothing);
  });

  testWidgets('a plume that is not listed has no link', (tester) async {
    await openChat(tester, FakePlumeWatchDesk());
    expect(find.text('Watch it work'), findsNothing);
  });
}
