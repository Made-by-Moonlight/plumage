import 'package:core_bridge/core_bridge.dart';
import 'package:design_system/design_system.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:plumage_gui/plume_watch_screen.dart';
import 'package:plumage_gui/rail.dart';

import 'samples.dart';

const wrenRow = PlumeRowDto(
  plume: 'wren',
  activity: PlumeActivityDto.working,
  doing: 'working on token-rotation',
  runningOn: 'claude',
  today: r'$3.40',
);

const heronRow = PlumeRowDto(
  plume: 'heron',
  activity: PlumeActivityDto.idle,
  doing: 'designer, seen 1 min ago',
);

WatchLineDto thought(String text) => WatchLineDto(
  at: 0,
  kind: WatchKindDto.thought,
  text: text,
  output: '',
  result: '',
);

WatchLineDto said(String text) => WatchLineDto(
  at: 0,
  kind: WatchKindDto.said,
  text: text,
  output: '',
  result: '',
);

WatchLineDto command(
  String title,
  String result, {
  String output = '',
  WatchOutcomeDto outcome = WatchOutcomeDto.passed,
}) => WatchLineDto(
  at: 0,
  kind: WatchKindDto.command,
  text: title,
  output: output,
  outcome: outcome,
  result: result,
);

WatchDto session(
  List<WatchLineDto> lines, {
  WatchPulseDto pulse = WatchPulseDto.live,
  String live = 'Live. Watching does not disturb it.',
}) => WatchDto(
  plume: 'wren',
  title: 'token-rotation',
  sub: 'Worked by wren, on claude',
  lines: lines,
  pulse: pulse,
  live: live,
);

const wrenEntry = WatchEntryDto(
  plume: 'wren',
  title: 'token-rotation',
  doing: 'Thinking',
  isQuiet: false,
  isPaused: false,
  here: true,
);

Future<void> openWatch(
  WidgetTester tester,
  FakePlumeWatchDesk desk, {
  String plume = 'wren',
  PlumageColors colors = PlumageColors.night,
}) async {
  tester.view.physicalSize = const Size(1440, 900);
  tester.view.devicePixelRatio = 1;
  addTearDown(tester.view.reset);
  await tester.pumpWidget(
    app(
      plumes: const PlumesDto(here: true, plumes: [wrenRow, heronRow]),
      watchDesk: desk,
      colors: colors,
    ),
  );
  await tester.tap(
    find.byWidgetPredicate(
      (one) => one is RailLink && one.section == Section.settings,
    ),
  );
  await tester.pump();
  await tester.tap(find.text('Plumes on this computer'));
  await tester.pump();
  await tester.tap(find.byKey(Key('watch-$plume')));
  await tester.pump();
  await tester.pump();
}

Future<void> closeWatch(WidgetTester tester) async {
  await tester.pumpWidget(const SizedBox());
}

Future<void> settle(WidgetTester tester) async {
  for (var frame = 0; frame < 10; frame++) {
    await tester.pump();
  }
}

double endOf(WidgetTester tester) {
  final list = tester.state<ScrollableState>(
    find.descendant(
      of: find.byKey(const Key('watch-lines')),
      matching: find.byType(Scrollable),
    ),
  );
  return list.position.maxScrollExtent - list.position.pixels;
}

void main() {
  test('times are told in the person\'s own hours and minutes', () {
    final at = DateTime(2026, 12, 28, 9, 5).millisecondsSinceEpoch;
    expect(clockWords(at), '09:05');
  });

  testWidgets('a plume opens from the Plumes page and shows its session', (
    tester,
  ) async {
    final desk = FakePlumeWatchDesk(
      entries: const [wrenEntry],
      sessions: {
        'wren': session([
          thought('The row collapses.'),
          command(
            'flutter test',
            'failed, 9 s',
            output: 'Expected: height 20',
            outcome: WatchOutcomeDto.failed,
          ),
          said('Both places use one widget.'),
          command('just check', 'running', outcome: WatchOutcomeDto.running),
        ]),
      },
    );
    await openWatch(tester, desk);

    expect(desk.opened, contains('wren'));
    expect(find.text('Working now'), findsOneWidget);
    expect(find.text('token-rotation'), findsWidgets);
    expect(find.text('Worked by wren, on claude'), findsOneWidget);
    expect(find.textContaining('thinking'), findsOneWidget);
    expect(find.textContaining('The row collapses.'), findsOneWidget);
    expect(find.text(r'$ flutter test'), findsOneWidget);
    expect(find.text('failed, 9 s'), findsOneWidget);
    expect(find.text('Expected: height 20'), findsOneWidget);
    expect(find.text('Both places use one widget.'), findsOneWidget);
    expect(find.text('running'), findsOneWidget);
    expect(find.text('Live. Watching does not disturb it.'), findsOneWidget);
    await closeWatch(tester);
  });

  testWidgets('only the terminal hides everything but the commands', (
    tester,
  ) async {
    final desk = FakePlumeWatchDesk(
      entries: const [wrenEntry],
      sessions: {
        'wren': session([
          thought('hm'),
          said('Saying something.'),
          command('just test', 'passed, 2.0 s'),
        ]),
      },
    );
    await openWatch(tester, desk);

    await tester.tap(find.byKey(const Key('watch-terminal')));
    await tester.pump();
    expect(find.textContaining('hm'), findsNothing);
    expect(find.text('Saying something.'), findsNothing);
    expect(find.text(r'$ just test'), findsOneWidget);

    await tester.tap(find.byKey(const Key('watch-everything')));
    await tester.pump();
    expect(find.text('Saying something.'), findsOneWidget);
    await closeWatch(tester);
  });

  testWidgets('new output arrives by itself', (tester) async {
    final desk = FakePlumeWatchDesk(
      entries: const [wrenEntry],
      sessions: {
        'wren': session([command('just test', 'running')]),
      },
    );
    await openWatch(tester, desk);
    expect(find.text('Tests all passed.'), findsNothing);

    desk.sessions['wren'] = session([
      command('just test', 'passed, 17 s'),
      said('Tests all passed.'),
    ]);
    await tester.pump(const Duration(seconds: 2));
    await tester.pump();

    expect(find.text('Tests all passed.'), findsOneWidget);
    expect(find.text('passed, 17 s'), findsOneWidget);
    await closeWatch(tester);
  });

  testWidgets('it follows the end until the person scrolls up', (tester) async {
    List<WatchLineDto> lines(int count) => [
      for (var number = 0; number < count; number++)
        said('Line number $number'),
    ];
    final desk = FakePlumeWatchDesk(
      entries: const [wrenEntry],
      sessions: {'wren': session(lines(40))},
    );
    await openWatch(tester, desk);
    await settle(tester);
    expect(endOf(tester), 0);

    desk.sessions['wren'] = session(lines(45));
    await tester.pump(const Duration(seconds: 2));
    await settle(tester);
    expect(endOf(tester), 0);
    expect(find.byKey(const Key('watch-to-the-end')), findsNothing);

    await tester.drag(
      find.byKey(const Key('watch-lines')),
      const Offset(0, 400),
    );
    await tester.pump();
    final away = endOf(tester);
    expect(away, greaterThan(0));
    expect(find.byKey(const Key('watch-to-the-end')), findsOneWidget);

    desk.sessions['wren'] = session(lines(50));
    await tester.pump(const Duration(seconds: 2));
    await settle(tester);
    expect(find.text('Line number 24'), findsOneWidget);
    expect(find.text('Line number 49'), findsNothing);

    await tester.tap(find.byKey(const Key('watch-to-the-end')));
    await settle(tester);
    expect(endOf(tester), 0);
    expect(find.text('Line number 49'), findsOneWidget);
    expect(find.byKey(const Key('watch-to-the-end')), findsNothing);
    await closeWatch(tester);
  });

  testWidgets('a quiet plume says so and when Plumage steps in', (
    tester,
  ) async {
    const quiet = WatchEntryDto(
      plume: 'wren',
      title: 'token-rotation',
      doing: 'Quiet for 34 min',
      isQuiet: true,
      isPaused: false,
      here: true,
    );
    final desk = FakePlumeWatchDesk(
      entries: const [quiet],
      sessions: {
        'wren': session(
          [command('just bench', 'running')],
          pulse: WatchPulseDto.quiet,
          live:
              'Nothing new for 34 min. '
              'After an hour Plumage stops it and tries again.',
        ),
      },
    );
    await openWatch(tester, desk);

    expect(find.text('Quiet for 34 min'), findsOneWidget);
    expect(
      find.text(
        'Nothing new for 34 min. After an hour Plumage stops it and tries '
        'again.',
      ),
      findsOneWidget,
    );
    await closeWatch(tester);
  });

  testWidgets('a plume on another machine shows only its status and why', (
    tester,
  ) async {
    const words =
        'heron works on another machine, so only its status is shown here.';
    final desk = FakePlumeWatchDesk(
      entries: const [wrenEntry],
      sessions: {
        'heron': const WatchDto(
          plume: 'heron',
          title: 'heron',
          sub: 'heron: designer, seen 1 min ago',
          lines: [],
          pulse: WatchPulseDto.elsewhere,
          live: words,
        ),
      },
    );
    await openWatch(tester, desk, plume: 'heron');

    expect(find.byKey(const Key('watch-elsewhere')), findsOneWidget);
    expect(find.text(words), findsOneWidget);
    expect(find.text('heron: designer, seen 1 min ago'), findsOneWidget);
    await closeWatch(tester);
  });

  testWidgets('a live plume is paused and a paused one is resumed', (
    tester,
  ) async {
    final desk = FakePlumeWatchDesk(
      entries: const [wrenEntry],
      sessions: {
        'wren': session([said('Working.')]),
      },
    );
    await openWatch(tester, desk);
    expect(find.byKey(const Key('watch-resume')), findsNothing);
    await tester.tap(find.byKey(const Key('watch-pause')));
    await settle(tester);
    expect(desk.paused, ['wren']);

    desk.sessions['wren'] = session(
      [command('flutter test', 'paused', outcome: WatchOutcomeDto.paused)],
      pulse: WatchPulseDto.paused,
      live: 'Paused. It carries on from here when you resume it.',
    );
    await tester.pump(const Duration(seconds: 3));
    await settle(tester);
    expect(find.byKey(const Key('watch-pause')), findsNothing);
    expect(
      find.text('Paused. It carries on from here when you resume it.'),
      findsOneWidget,
    );
    await tester.tap(find.byKey(const Key('watch-resume')));
    await settle(tester);
    expect(desk.resumed, ['wren']);
    await closeWatch(tester);
  });

  testWidgets('a refused pause is said in the foot', (tester) async {
    final desk = FakePlumeWatchDesk(
      entries: const [wrenEntry],
      sessions: {
        'wren': session([said('Working.')]),
      },
    )..refusal = 'no roost runs on this computer';
    await openWatch(tester, desk);
    await tester.tap(find.byKey(const Key('watch-pause')));
    await settle(tester);
    expect(find.text('no roost runs on this computer'), findsOneWidget);
    await closeWatch(tester);
  });

  testWidgets('another plume is chosen from the list and back returns', (
    tester,
  ) async {
    const kiteEntry = WatchEntryDto(
      plume: 'kite',
      title: 'search-the-brain',
      doing: 'Thinking',
      isQuiet: false,
      isPaused: false,
      here: true,
    );
    final desk = FakePlumeWatchDesk(
      entries: const [wrenEntry, kiteEntry],
      sessions: {
        'wren': session([said('From wren.')]),
        'kite': session([said('From kite.')]),
      },
    );
    await openWatch(tester, desk);
    expect(find.text('From wren.'), findsOneWidget);

    await tester.tap(find.byKey(const Key('watch-entry-kite')));
    await tester.pump();
    await tester.pump();
    expect(find.text('From kite.'), findsOneWidget);
    expect(find.text('From wren.'), findsNothing);

    await tester.tap(find.byKey(const Key('watch-close')));
    await tester.pump();
    expect(find.text('Running on now'), findsOneWidget);
    await closeWatch(tester);
  });

  testWidgets('choosing another section leaves the watch behind', (
    tester,
  ) async {
    final desk = FakePlumeWatchDesk(
      entries: const [wrenEntry],
      sessions: {
        'wren': session([said('From wren.')]),
      },
    );
    await openWatch(tester, desk);
    expect(find.text('From wren.'), findsOneWidget);

    await tester.tap(
      find.byWidgetPredicate(
        (one) => one is RailLink && one.section == Section.settings,
      ),
    );
    await tester.pump();
    expect(find.text('From wren.'), findsNothing);
    await closeWatch(tester);
  });

  for (final (name, colors) in [
    ('Night', PlumageColors.night),
    ('Daylight', PlumageColors.daylight),
    ('Tawny', PlumageColors.tawny),
    ('Snowy', PlumageColors.snowy),
    ('Kingfisher', PlumageColors.kingfisher),
  ]) {
    testWidgets('is drawn in the theme colours in $name', (tester) async {
      final desk = FakePlumeWatchDesk(
        entries: const [wrenEntry],
        sessions: {
          'wren': session([
            thought('Thinking aloud.'),
            command(
              'just test',
              'failed, 3.0 s',
              outcome: WatchOutcomeDto.failed,
            ),
          ]),
        },
      );
      await openWatch(tester, desk, colors: colors);

      final thinking = tester.widget<Text>(
        find.textContaining('Thinking aloud'),
      );
      expect(thinking.style?.color, colors.text2);
      final failed = tester.widget<Text>(find.text('failed, 3.0 s'));
      expect(failed.style?.color, colors.areaColor(3));
      final list = tester.widget<Container>(
        find.byKey(const Key('watch-list')),
      );
      expect((list.decoration as BoxDecoration?)?.color, colors.panel);
      expect(tester.takeException(), isNull);
      await closeWatch(tester);
    });
  }
}
