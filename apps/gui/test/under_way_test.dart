import 'package:core_bridge/core_bridge.dart';
import 'package:design_system/design_system.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:plumage_gui/failures.dart';
import 'package:plumage_gui/gates_panel.dart';
import 'package:plumage_gui/project_screen.dart';
import 'package:plumage_gui/rail.dart';
import 'package:plumage_gui/work_screen.dart';

import 'pictures.dart';
import 'samples.dart';

final asking = feature(
  'asking',
  attention: AttentionDto.needsYou,
  reason: 'Paused on: Should withdrawn items have a Remove button?',
  waited: '2 d',
  stretches: const [
    StretchDto(kind: StepKindDto.built, from: 3000, to: 6000),
    StretchDto(kind: StepKindDto.waitingForPerson, from: 6000, to: 10000),
  ],
);

final idle = feature(
  'idle',
  attention: AttentionDto.waiting,
  stretches: const [
    StretchDto(kind: StepKindDto.waiting, from: 2000, to: 10000),
  ],
);

final moving = feature('moving', priority: true);

Finder tabFor(String label) =>
    find.ancestor(of: find.text(label), matching: find.byType(ViewTab));

Future<void> shown(
  WidgetTester tester,
  UnderWayDto? underWay, {
  PlumageColors colors = PlumageColors.night,
  BoardFailure? failure,
  ProjectDesk? projectDesk,
}) async {
  tester.view.physicalSize = const Size(1440, 1200);
  tester.view.devicePixelRatio = 1;
  addTearDown(tester.view.reset);
  await tester.pumpWidget(
    app(
      underWay: underWay,
      underWayFailure: failure,
      workView: WorkView.underWay,
      colors: colors,
      projectDesk: projectDesk,
    ),
  );
  await tester.pump();
}

void main() {
  setUpAll(loadFonts);

  testWidgets('a design awaiting sign-off is signed off on its row', (
    tester,
  ) async {
    final desk = FakeProjectDesk();
    final awaiting = feature(
      'awaiting',
      attention: AttentionDto.needsYou,
      reason: 'Waits for a person to sign off the design login',
      signOff: const SignOffDto(project: 'plumage', name: 'login', version: 3),
    );
    await shown(
      tester,
      underWayOf([
        project('Plumage', [awaiting, moving]),
      ]),
      projectDesk: desk,
    );

    expect(find.text('Sign it off'), findsOneWidget);
    await tester.tap(find.text('Sign it off'));
    await tester.pump();

    expect(desk.calls, ['sign off plumage login 3']);
  });

  testWidgets('every project strip shares one scale', (tester) async {
    await shown(
      tester,
      underWayOf([
        project('Plumage', [moving, idle, asking]),
        project('Tap', [feature('lone')]),
      ]),
    );

    final scales = tester
        .widgetList<ActivityBars>(find.byType(ActivityBars))
        .map((bars) => bars.scale)
        .toList();
    expect(scales, [3, 3]);
  });

  testWidgets('Work is first in the side menu and opens on what is under way', (
    tester,
  ) async {
    await shown(
      tester,
      underWayOf([
        project('Plumage', [moving]),
      ]),
    );

    expect(Section.values.first, Section.work);
    expect(find.text('Board'), findsNothing);
    expect(find.text('1 feature under way, 0 need you'), findsOneWidget);
    expect(find.text('Under way'), findsOneWidget);
    expect(find.text('Planned'), findsOneWidget);
  });

  testWidgets('a feature opens inside the app, under Work, and goes back', (
    tester,
  ) async {
    await shown(
      tester,
      underWayOf([
        project('Plumage', [moving]),
      ]),
    );

    await tester.tap(find.byType(FeatureRow));
    await tester.pumpAndSettle();

    expect(find.text('The spec'), findsOneWidget);
    expect(find.text('Atlas'), findsOneWidget);
    expect(find.text('Settings'), findsOneWidget);
    expect(find.byType(AppBar), findsNothing);

    await tester.tap(find.text('All work'));
    await tester.pumpAndSettle();
    expect(find.text('The spec'), findsNothing);
    expect(find.text('1 feature under way, 0 need you'), findsOneWidget);
  });

  testWidgets('what needs you comes first, with its reason in words', (
    tester,
  ) async {
    await shown(
      tester,
      underWayOf([
        project('Plumage', [asking, moving, idle]),
      ]),
    );

    expect(find.text('3 features under way, 1 needs you'), findsOneWidget);
    expect(
      find.text('Paused on: Should withdrawn items have a Remove button?'),
      findsOneWidget,
    );
    expect(find.text('asks you, 2 d'), findsOneWidget);
    expect(find.text('1 needs you'), findsOneWidget);
    final names = tester
        .widgetList<Text>(find.byType(Text))
        .map((one) => one.textSpan?.toPlainText() ?? one.data ?? '')
        .where((words) => words.startsWith('Title of'))
        .toList();
    expect(names, [
      'Title of asking',
      'Title of moving priority',
      'Title of idle',
    ]);
  });

  testWidgets('every kind of step is named, and every state is said in words', (
    tester,
  ) async {
    await shown(
      tester,
      underWayOf([
        project('Plumage', [asking, moving, idle]),
      ]),
    );

    for (final words in [
      'Worked out',
      'Built',
      'Checked',
      'Fixed again',
      'Waiting for you',
      'Merged',
      'Spec changed',
    ]) {
      expect(find.text(words), findsOneWidget);
    }
    expect(find.text('Waiting'), findsNWidgets(2));
    expect(find.text('being checked'), findsOneWidget);
    expect(find.text('waiting 3 h'), findsOneWidget);
    expect(
      find.bySemanticsLabel(RegExp('Title of asking, asks you, 2 d')),
      findsOneWidget,
    );
  });

  testWidgets('a feature whose spec changed draws without trouble', (
    tester,
  ) async {
    await shown(
      tester,
      underWayOf([
        project('Plumage', [
          feature('marked', specChanges: const [0, 4000, 10000]),
        ]),
      ]),
    );

    expect(find.text('Title of marked'), findsOneWidget);
    expect(tester.takeException(), isNull);
  });

  testWidgets('the filters keep what needs you, or what waits', (tester) async {
    await shown(
      tester,
      underWayOf([
        project('Plumage', [asking, moving, idle]),
        project('Ninox', [feature('other')]),
      ]),
    );

    await tester.tap(find.text('Needs you'));
    await tester.pump();
    expect(find.textContaining('Title of asking'), findsOneWidget);
    expect(find.textContaining('Title of moving'), findsNothing);
    expect(find.text('Ninox'), findsNothing);

    await tester.tap(find.text('Waiting').first);
    await tester.pump();
    expect(find.textContaining('Title of idle'), findsOneWidget);
    expect(find.textContaining('Title of asking'), findsNothing);

    await tester.tap(find.text('All work'));
    await tester.pump();
    expect(find.textContaining('Title of moving'), findsOneWidget);
  });

  testWidgets('the first ten show and the rest fold behind Show N more', (
    tester,
  ) async {
    final many = [for (var i = 0; i < 13; i++) feature('f${i + 100}')];
    await shown(tester, underWayOf([project('Plumage', many)]));

    expect(find.textContaining('Title of f1'), findsNWidgets(10));
    expect(find.text('Show 3 more, all moving'), findsOneWidget);

    await tester.tap(find.text('Show 3 more, all moving'));
    await tester.pump();
    expect(find.textContaining('Title of f1'), findsNWidgets(13));
    expect(find.textContaining('Show'), findsNothing);
  });

  testWidgets('a project opens and closes, and work with no project is named', (
    tester,
  ) async {
    await shown(
      tester,
      underWayOf([
        project('Plumage', [moving]),
        project(null, [feature('loose')]),
      ]),
    );

    expect(find.textContaining('Title of moving'), findsOneWidget);
    expect(find.textContaining('Title of loose'), findsNothing);
    expect(find.text('Other work'), findsOneWidget);

    await tester.tap(find.text('Other work'));
    await tester.pump();
    expect(find.textContaining('Title of loose'), findsOneWidget);

    await tester.tap(find.text('Plumage').last);
    await tester.pump();
    expect(find.textContaining('Title of moving'), findsNothing);
  });

  testWidgets('choosing a feature opens its item, as the board did', (
    tester,
  ) async {
    final desk = FakeBoardDesk();
    tester.view.physicalSize = const Size(1440, 1200);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(
      app(
        underWay: underWayOf([
          project('Plumage', [moving]),
        ]),
        workView: WorkView.underWay,
        boardDesk: desk,
      ),
    );
    await tester.pump();

    await tester.tap(find.textContaining('Title of moving'));
    await tester.pumpAndSettle();

    expect(desk.calls, isNotEmpty);
  });

  testWidgets(
    'the tabs of each group share a row and are as wide as their words',
    (tester) async {
      await shown(
        tester,
        underWayOf([
          project('Plumage', [moving]),
        ]),
      );

      for (final group in [
        ['Planned', 'Under way'],
        ['All work', 'Needs you', 'Waiting'],
      ]) {
        final rows = {
          for (final label in group) tester.getRect(tabFor(label)).top,
        };
        expect(rows, hasLength(1));
        for (final label in group) {
          final tab = tester.getRect(tabFor(label));
          final words = tester.getRect(
            find.descendant(of: tabFor(label), matching: find.byType(Text)),
          );
          expect(tab.width, lessThan(200));
          expect(tab.width, closeTo(words.width + 32, 1));
          expect(tab.height, 44);
        }
      }
    },
  );

  testWidgets('Planned and Under way sit in the top bar, above the headline', (
    tester,
  ) async {
    await shown(
      tester,
      underWayOf([
        project('Plumage', [moving]),
      ]),
    );

    final headline = tester.getTopLeft(
      find.text('1 feature under way, 0 need you'),
    );
    expect(tester.getTopLeft(tabFor('Under way')).dy, lessThan(headline.dy));
    expect(tester.getTopLeft(tabFor('Planned')).dy, lessThan(headline.dy));
  });

  testWidgets('the filters keep clear of the headline', (tester) async {
    await shown(
      tester,
      underWayOf([
        project('Plumage', [moving]),
      ]),
    );

    final headline = tester.getRect(
      find.text('1 feature under way, 0 need you'),
    );
    final filters = tester.getRect(find.text('All work'));
    expect(
      filters.left - headline.right >= 24 || filters.top >= headline.bottom,
      isTrue,
    );
  });

  testWidgets('nothing under way is said so, and a failure is shown', (
    tester,
  ) async {
    await shown(tester, underWayOf([]));
    expect(find.text('Nothing is under way'), findsOneWidget);

    await shown(tester, null, failure: BoardFailure.serverUnreachable);
    expect(
      find.text(failureMessage(BoardFailure.serverUnreachable)),
      findsOneWidget,
    );
  });

  testWidgets('the number working now leads to the plumes', (tester) async {
    await shown(
      tester,
      underWayOf([
        project('Plumage', [moving]),
      ], working: 3),
    );

    expect(find.text('3 working now'), findsOneWidget);
    final link = tester.widget<Text>(find.text('3 working now'));
    expect(link.style?.decoration, TextDecoration.underline);
    await tester.tap(find.text('3 working now'));
    await tester.pump();
    expect(find.text('Plumes'), findsWidgets);
  });

  testWidgets('Planned opens the map of what comes before what', (
    tester,
  ) async {
    final desk = FakeBoardDesk();
    await tester.pumpWidget(
      app(
        underWay: underWayOf([
          project('Plumage', [moving]),
        ]),
        boardDesk: desk,
        workView: WorkView.underWay,
      ),
    );
    await tester.pump();
    await tester.tap(find.text('Planned'));
    await tester.pumpAndSettle();

    expect(desk.calls, contains('openPlanned - -'));
    expect(find.text('4 features planned, 1 can start now'), findsOneWidget);
    expect(find.text('Can start now'), findsOneWidget);
    expect(find.text('waits on three or more'), findsOneWidget);
    expect(find.text('Nothing has to happen first'), findsOneWidget);
    expect(find.text('What it frees'), findsOneWidget);
  });

  testWidgets('a narrow window scrolls instead of overflowing', (tester) async {
    tester.view.physicalSize = const Size(800, 800);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(
      app(
        underWay: underWayOf([
          project('Plumage', [asking, moving, idle]),
        ]),
        workView: WorkView.underWay,
      ),
    );
    await tester.pump();

    expect(find.text('3 features under way, 1 needs you'), findsOneWidget);
    expect(tester.takeException(), isNull);
  });

  testWidgets('a narrow window with work now keeps the tabs whole', (
    tester,
  ) async {
    tester.view.physicalSize = const Size(800, 800);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(
      app(
        underWay: underWayOf([
          project('Plumage', [asking, moving, idle]),
        ], working: 3),
        workView: WorkView.underWay,
      ),
    );
    await tester.pump();

    expect(tester.takeException(), isNull);
    expect(find.text('Find a plume, item or decision'), findsNothing);
    for (final label in ['Planned', 'Under way']) {
      final tab = tester.getRect(tabFor(label));
      final words = tester.getRect(
        find.descendant(of: tabFor(label), matching: find.byType(Text)),
      );
      expect(tab.height, 44);
      expect(tab.width, closeTo(words.width + 32, 1));
    }
  });

  for (final (width, working) in [
    (1440.0, 0),
    (1440.0, 3),
    (800.0, 3),
    (685.0, 0),
  ]) {
    testWidgets(
      'at ${width.round()} px with $working working, nothing overflows and each tab keeps its height',
      (tester) async {
        tester.view.physicalSize = Size(width, 800);
        tester.view.devicePixelRatio = 1;
        addTearDown(tester.view.reset);
        await tester.pumpWidget(
          app(
            underWay: underWayOf([
              project('Plumage', [asking, moving, idle]),
            ], working: working),
            workView: WorkView.underWay,
          ),
        );
        await tester.pump();

        expect(tester.takeException(), isNull);
        for (final label in [
          'Planned',
          'Under way',
          'All work',
          'Needs you',
          'Waiting',
        ]) {
          expect(tester.getRect(tabFor(label)).height, 44);
        }
      },
    );
  }

  testWidgets('the header is as tall as the design draws it', (tester) async {
    await shown(
      tester,
      underWayOf([
        project('Plumage', [moving]),
      ], working: 3),
    );

    final bar = tester.getRect(
      find
          .ancestor(
            of: find.text('Find a plume, item or decision'),
            matching: find.byType(Container),
          )
          .last,
    );
    expect(bar.top, 0);
    expect(bar.height, 60);
  });

  testWidgets('sixty features in five projects stay readable', (tester) async {
    final projects = [
      for (final name in ['Plumage', 'Ninox', 'Murmur', 'Website', 'Tap'])
        project(name, [
          for (var i = 0; i < 12; i++)
            feature(
              '$name$i',
              attention: i % 6 == 0
                  ? AttentionDto.needsYou
                  : AttentionDto.moving,
              reason: i % 6 == 0 ? 'It asks you something.' : null,
            ),
        ]),
    ];
    await shown(tester, underWayOf(projects));

    expect(find.text('60 features under way, 10 need you'), findsOneWidget);
    expect(tester.takeException(), isNull);
  });

  for (final (name, colors) in [
    ('Nightjar', PlumageColors.night),
    ('Daylight', PlumageColors.daylight),
    ('Tawny', PlumageColors.tawny),
    ('Snowy', PlumageColors.snowy),
    ('Kingfisher', PlumageColors.kingfisher),
  ]) {
    testWidgets('it is drawn in $name', (tester) async {
      final activity = emptyActivity();
      activity[3] = 1;
      final held = feature(
        'held',
        attention: AttentionDto.needsYou,
        reason: 'Waits for a person to approve it',
        gate: const GateStopDto(
          place: 5,
          title: 'Your approval',
          words: 'your approval',
          waitsForYou: true,
        ),
      );
      final checked = feature(
        'checked',
        gate: const GateStopDto(
          place: 3,
          title: 'Matches its spec',
          words: 'spec check',
          waitsForYou: false,
        ),
      );
      await shown(
        tester,
        underWayOf([
          project(
            'Plumage',
            [asking, moving, idle, held, checked],
            activity: activity,
            gates: standardGates,
            addable: const [GateAddDto(slug: 'x-gate', title: 'Extra gate')],
          ),
        ]),
        colors: colors,
      );
      await tester.tap(find.text('Change'));
      await tester.pump();

      expect(find.text('5 features under way, 2 need you'), findsOneWidget);
      expect(find.text('Done'), findsOneWidget);
      expect(find.text('Add a gate'), findsOneWidget);
      expect(find.byType(GateDots), findsNWidgets(2));
      expect(tester.takeException(), isNull);
    });
  }

  testWidgets('a feature can be reached and opened from the keyboard', (
    tester,
  ) async {
    final desk = FakeBoardDesk();
    tester.view.physicalSize = const Size(1440, 1200);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(
      app(
        underWay: underWayOf([
          project('Plumage', [asking]),
        ]),
        workView: WorkView.underWay,
        boardDesk: desk,
      ),
    );
    await tester.pump();

    var onFeature = false;
    for (var press = 0; press < 60 && !onFeature; press++) {
      await tester.sendKeyEvent(LogicalKeyboardKey.tab);
      await tester.pump();
      final focused = FocusManager.instance.primaryFocus?.context;
      onFeature = focused?.findAncestorWidgetOfExactType<FeatureRow>() != null;
    }
    expect(onFeature, isTrue);

    await tester.sendKeyEvent(LogicalKeyboardKey.enter);
    await tester.pumpAndSettle();
    expect(desk.calls, isNotEmpty);
  });

  testWidgets('a project shows its merge gates in order', (tester) async {
    await shown(
      tester,
      underWayOf([
        project('Plumage', [moving], gates: standardGates),
      ]),
    );

    expect(find.text('Merge gates'), findsOneWidget);
    expect(
      find.textContaining('Fits onto main', findRichText: true),
      findsOneWidget,
    );
    expect(
      find.textContaining(
        'Your approval (protected files)',
        findRichText: true,
      ),
      findsOneWidget,
    );
    expect(find.text('Change'), findsOneWidget);
  });

  testWidgets('a piece at a gate shows where it is, in words and dots', (
    tester,
  ) async {
    final held = feature(
      'held',
      attention: AttentionDto.needsYou,
      reason: 'Waits for a person to approve it',
      gate: const GateStopDto(
        place: 5,
        title: 'Your approval',
        words: 'your approval',
        waitsForYou: true,
      ),
      waited: '20 h',
    );
    await shown(
      tester,
      underWayOf([
        project('Plumage', [held], gates: standardGates),
      ]),
    );

    expect(find.text('your approval, asks you, 20 h'), findsOneWidget);
    expect(
      find.bySemanticsLabel(RegExp('At gate 5 of 5, Your approval')),
      findsOneWidget,
    );
  });

  testWidgets('a piece waiting at a gate names it in words', (tester) async {
    final unclaimed = feature(
      'unclaimed',
      attention: AttentionDto.waiting,
      gate: const GateStopDto(
        place: 3,
        title: 'Matches its spec',
        words: 'spec check',
        waitsForYou: false,
      ),
      stretches: const [
        StretchDto(kind: StepKindDto.waiting, from: 2000, to: 10000),
      ],
    );
    final quiet = feature(
      'quiet',
      gate: const GateStopDto(
        place: 3,
        title: 'Matches its spec',
        words: 'spec check',
        waitsForYou: false,
      ),
      stretches: const [],
    );
    await shown(
      tester,
      underWayOf([
        project('Plumage', [unclaimed, quiet], gates: standardGates),
      ]),
    );

    expect(find.text('waiting 3 h'), findsOneWidget);
    expect(find.text('spec check'), findsOneWidget);
  });

  testWidgets('the gate dot says in colour what the words say', (tester) async {
    await shown(
      tester,
      underWayOf([
        project('Plumage', [
          feature(
            'asking-check',
            attention: AttentionDto.needsYou,
            reason: 'Paused on: Which spec?',
            gate: const GateStopDto(
              place: 3,
              title: 'Matches its spec',
              words: 'spec check',
              waitsForYou: true,
            ),
          ),
        ], gates: standardGates),
      ]),
    );

    expect(find.text('spec check, asks you, 3 h'), findsOneWidget);
    final dots = tester.widgetList<Container>(
      find.descendant(
        of: find.byType(GateDots),
        matching: find.byType(Container),
      ),
    );
    final here = (dots.elementAt(2).decoration as BoxDecoration).color;
    expect(here, PlumageColors.night.attention);
  });

  testWidgets('a feature with several pieces says how many are in', (
    tester,
  ) async {
    await shown(
      tester,
      underWayOf([
        project('Plumage', [
          feature(
            'many',
            pieces: 8,
            piecesMerged: 3,
            gate: const GateStopDto(
              place: 3,
              title: 'Matches its spec',
              words: 'spec check',
              waitsForYou: false,
            ),
          ),
          feature(
            'napping',
            pieces: 5,
            piecesMerged: 2,
            attention: AttentionDto.waiting,
            waited: '3 d',
          ),
          feature(
            'checking',
            pieces: 8,
            piecesMerged: 7,
            gate: const GateStopDto(
              place: 2,
              title: 'Checks are green',
              words: 'checks running',
              waitsForYou: false,
            ),
          ),
          feature('single', pieces: 1),
        ], gates: standardGates),
      ]),
    );

    expect(find.text('3 of 8, spec check'), findsOneWidget);
    expect(find.text('2 of 5, waiting 3 d'), findsOneWidget);
    expect(find.text('7 of 8, checks running'), findsOneWidget);
    expect(find.text('being built'), findsNothing);
    expect(find.textContaining('1 of'), findsNothing);
  });

  testWidgets('every feature keeps its words on one line and one height', (
    tester,
  ) async {
    await shown(
      tester,
      underWayOf([
        project('Plumage', [
          feature(
            'asked',
            attention: AttentionDto.needsYou,
            gate: const GateStopDto(
              place: 3,
              title: 'Matches its spec',
              words: 'spec check',
              waitsForYou: true,
            ),
          ),
          feature(
            'failed',
            attention: AttentionDto.needsYou,
            failedTries: 3,
            gate: const GateStopDto(
              place: 3,
              title: 'Matches its spec',
              words: 'spec check',
              waitsForYou: true,
            ),
          ),
          feature(
            'sign',
            attention: AttentionDto.needsYou,
            waited: '20 h',
            signOff: const SignOffDto(
              project: 'plumage',
              name: 'sign',
              version: 1,
            ),
            gate: const GateStopDto(
              place: 4,
              title: 'Design sign-off',
              words: 'design sign-off',
              waitsForYou: true,
            ),
          ),
          feature('calm', pieces: 8, piecesMerged: 3),
          feature('calmer', pieces: 13, piecesMerged: 10),
        ], gates: standardGates),
      ]),
    );

    expect(find.text('spec check, asks you, 3 h'), findsOneWidget);
    expect(find.text('spec check, failed 3 times'), findsOneWidget);
    expect(find.text('design sign-off, 20 h'), findsOneWidget);
    for (final words in [
      'spec check, asks you, 3 h',
      'spec check, failed 3 times',
      'design sign-off, 20 h',
      '3 of 8, being checked',
    ]) {
      expect(tester.getSize(find.text(words)).height, lessThan(20));
    }
    final rows = find.byType(FeatureRow);
    final calm = tester.getSize(rows.at(3)).height;
    expect(tester.getSize(rows.at(4)).height, calm);
  });

  testWidgets('the dot of a gate is yellow where the person is waited for', (
    tester,
  ) async {
    Color? dotAt(WidgetTester tester, int place) {
      final dots = tester.widgetList<Container>(
        find.descendant(
          of: find.byType(GateDots),
          matching: find.byType(Container),
        ),
      );
      return (dots.elementAt(place - 1).decoration as BoxDecoration).color;
    }

    GateStopDto at(int place, {required bool you}) => GateStopDto(
      place: place,
      title: 'Matches its spec',
      words: 'spec check',
      waitsForYou: you,
    );
    final colors = PlumageColors.night;
    await shown(
      tester,
      underWayOf([
        project('Plumage', [
          feature(
            'asked',
            attention: AttentionDto.needsYou,
            gate: at(3, you: true),
          ),
        ], gates: standardGates),
      ]),
    );
    expect(dotAt(tester, 1), colors.done);
    expect(dotAt(tester, 2), colors.done);
    expect(dotAt(tester, 3), colors.attention);
    expect(dotAt(tester, 4), Colors.transparent);

    await shown(
      tester,
      underWayOf([
        project('Plumage', [
          feature('checking', gate: at(3, you: false)),
        ], gates: standardGates),
      ]),
    );
    await tester.pump();
    expect(dotAt(tester, 3), colors.decision);
    expect(colors.decision, isNot(colors.attention));
  });

  testWidgets('waiting work is drawn in the bars of a project', (tester) async {
    final activity = emptyActivity();
    activity[StepKindDto.waiting.index] = 2;
    activity[StepKindDto.built.index] = 1;
    await shown(
      tester,
      underWayOf([
        project('Plumage', [moving], activity: activity),
      ]),
    );

    final colors = PlumageColors.night;
    final bars = find.descendant(
      of: find.byType(ActivityBars),
      matching: find.byType(CustomPaint),
    );
    expect(
      tester.renderObject(bars.first),
      paints
        ..rect(color: colors.work)
        ..rect(color: colors.edge),
    );
  });

  testWidgets('what is folded away says what it is doing', (tester) async {
    final many = [
      for (var i = 0; i < 10; i++) feature('shown$i'),
      for (var i = 0; i < 3; i++) feature('moving$i'),
    ];
    await shown(tester, underWayOf([project('Plumage', many)]));
    expect(find.text('Show 3 more, all moving'), findsOneWidget);

    final mixed = [
      for (var i = 0; i < 10; i++) feature('shown$i'),
      feature('moving'),
      feature('napping', attention: AttentionDto.waiting),
      feature('napping2', attention: AttentionDto.waiting),
    ];
    await shown(tester, underWayOf([project('Plumage', mixed)]));
    await tester.pump();
    expect(find.text('Show 3 more, 1 moving, 2 waiting'), findsOneWidget);
  });

  testWidgets('Planned shows the number working now like Under way', (
    tester,
  ) async {
    tester.view.physicalSize = const Size(1440, 1200);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(
      app(
        underWay: underWayOf([
          project('Plumage', [moving]),
        ], working: 3),
        workView: WorkView.planned,
      ),
    );
    await tester.pump();

    expect(find.text('3 working now'), findsOneWidget);
  });

  testWidgets('changing opens the gates and each action is sent', (
    tester,
  ) async {
    final desk = FakeProjectDesk();
    await shown(
      tester,
      underWayOf([
        project(
          'Plumage',
          [moving],
          gates: standardGates,
          addable: const [GateAddDto(slug: 'x-gate', title: 'Extra gate')],
        ),
      ]),
      projectDesk: desk,
    );

    await tester.tap(find.text('Change'));
    await tester.pump();
    expect(find.text('Done'), findsOneWidget);
    expect(find.text('in every project'), findsNWidgets(3));
    expect(find.text('Add a gate'), findsOneWidget);

    await tester.tap(find.text('Earlier'));
    await tester.tap(find.text('Later'));
    await tester.tap(find.text('Remove').first);
    await tester.tap(find.text('Extra gate'));
    await tester.tap(find.text('Hold everything'));
    await tester.pump();

    expect(desk.calls, [
      'gates plumage move your-approval 4',
      'gates plumage move design-sign-off 5',
      'gates plumage remove design-sign-off 0',
      'gates plumage add x-gate 0',
      'gates plumage choose your-approval:everything 0',
    ]);

    await tester.tap(find.text('Done'));
    await tester.pump();
    expect(find.text('Add a gate'), findsNothing);
  });

  group('suspending a project', () {
    final since = DateTime(2026, 12, 28, 12).millisecondsSinceEpoch;

    testWidgets('a project row offers Suspend and asks to suspend it', (
      tester,
    ) async {
      final desk = FakeProjectDesk();
      await shown(
        tester,
        underWayOf([
          project('Plumage', [moving]),
        ]),
        projectDesk: desk,
      );

      expect(find.text('Resume'), findsNothing);
      await tester.tap(find.text('Suspend'));
      await tester.pump();

      expect(desk.calls, ['suspend plumage']);
    });

    testWidgets('a suspended project comes last, folded, and says since when', (
      tester,
    ) async {
      final desk = FakeProjectDesk();
      await shown(
        tester,
        underWayOf([
          project('Murmur', [moving]),
          project('Finch', [asking], suspendedAt: since),
        ]),
        projectDesk: desk,
      );

      expect(find.text('Suspended since 28 Dec'), findsOneWidget);
      expect(
        tester.getTopLeft(find.text('Finch')).dy,
        greaterThan(tester.getTopLeft(find.text('Murmur')).dy),
      );
      expect(
        find.textContaining('Title of asking', findRichText: true),
        findsNothing,
      );
      expect(
        find.textContaining('Title of moving', findRichText: true),
        findsOneWidget,
      );
      expect(find.text('Resume'), findsOneWidget);
      expect(find.text('Suspend'), findsOneWidget);

      await tester.tap(find.text('Resume'));
      await tester.pump();
      expect(desk.calls, ['resume finch']);
    });

    testWidgets('what waits for you inside is shown but not counted', (
      tester,
    ) async {
      await shown(
        tester,
        underWayOf([
          project('Finch', [asking], suspendedAt: since),
        ]),
      );

      expect(find.text('1 feature under way, 0 need you'), findsOneWidget);
      expect(find.text('1 needs you'), findsNothing);
      await tester.tap(find.text('Finch'));
      await tester.pump();
      expect(
        find.textContaining('Title of asking', findRichText: true),
        findsOneWidget,
      );
      expect(
        find.textContaining('Should withdrawn items have a Remove button?'),
        findsOneWidget,
      );
    });

    testWidgets('a suspended project with nothing under way can be resumed', (
      tester,
    ) async {
      final desk = FakeProjectDesk();
      await shown(
        tester,
        underWayOf([project('Finch', [], suspendedAt: since)]),
        projectDesk: desk,
      );

      await tester.tap(find.text('Resume'));
      await tester.pump();
      expect(desk.calls, ['resume finch']);
    });

    testWidgets(
      'a project with nothing under way is one row after the busy ones',
      (tester) async {
        final finished = DateTime(2026, 12, 24, 12).millisecondsSinceEpoch;
        final desk = FakeProjectDesk();
        await shown(
          tester,
          underWayOf([
            project('Ninox', [moving]),
            project('Murmur', [], planned: 3, lastFinished: finished),
            project('Finch', [], suspendedAt: since),
          ]),
          projectDesk: desk,
        );

        expect(find.text('Nothing under way'), findsNWidgets(2));
        expect(find.text('3 planned'), findsOneWidget);
        expect(find.text('last finished 24 Dec'), findsOneWidget);
        final busy = tester.getTopLeft(find.text('Ninox')).dy;
        final quiet = tester.getTopLeft(find.text('Murmur')).dy;
        final folded = tester.getTopLeft(find.text('Finch')).dy;
        expect(busy < quiet && quiet < folded, isTrue);

        await tester.tap(find.widgetWithText(TextButton, 'Suspend').at(1));
        await tester.pump();
        expect(desk.calls, ['suspend murmur']);
      },
    );

    testWidgets('the Needs you filter leaves suspended projects out', (
      tester,
    ) async {
      await shown(
        tester,
        underWayOf([
          project('Murmur', [asking]),
          project('Finch', [asking], suspendedAt: since),
        ]),
      );

      await tester.tap(find.text('Needs you'));
      await tester.pump();

      expect(find.text('Murmur'), findsOneWidget);
      expect(find.text('Finch'), findsNothing);
    });

    testWidgets('the Waiting filter does not open a suspended project', (
      tester,
    ) async {
      await shown(
        tester,
        underWayOf([
          project('Finch', [idle], suspendedAt: since),
        ]),
      );

      await tester.tap(find.text('Waiting').first);
      await tester.pump();

      expect(find.text('Finch'), findsOneWidget);
      expect(
        find.textContaining('Title of idle', findRichText: true),
        findsNothing,
      );
    });

    testWidgets('every project row keeps one right-hand column', (
      tester,
    ) async {
      await shown(
        tester,
        underWayOf([
          project('Murmur', [moving]),
          project('Finch', [asking], suspendedAt: since),
          project(null, [idle]),
        ]),
      );

      final now = tester.getRect(find.text('Now')).left;
      expect(tester.getRect(find.text('Suspended since 28 Dec')).left, now);
      expect(tester.getRect(find.text('0 waiting')).left, now);
      final bars = find.byType(ActivityBars);
      expect(bars, findsNWidgets(3));
      final right = tester.getRect(bars.first).right;
      for (var at = 1; at < 3; at++) {
        expect(tester.getRect(bars.at(at)).right, right);
      }
    });

    testWidgets('Suspend is reachable as a button of its own', (tester) async {
      final handle = tester.ensureSemantics();
      await shown(
        tester,
        underWayOf([
          project('Plumage', [moving]),
        ]),
      );

      expect(
        tester.getSemantics(find.text('Suspend')),
        matchesSemantics(
          label: 'Suspend',
          isButton: true,
          isEnabled: true,
          hasEnabledState: true,
          isFocusable: true,
          hasTapAction: true,
          hasFocusAction: true,
        ),
      );
      handle.dispose();
    });
  });

  testWidgets(
    'what Aerie did by itself is listed and each kind can be turned off',
    (tester) async {
      final desk = FakeProjectDesk();
      await shown(
        tester,
        underWayOf([
          project(
            'Plumage',
            [moving],
            aerie: const AerieDto(
              rows: [
                AerieRowDto(
                  kind: 'answer-questions',
                  title: 'Answer questions',
                  when: '3 min',
                  wokenBy: 'kite asked how long a token lasts',
                  did: 'answered: an hour',
                  why: 'the spec says so',
                ),
              ],
              switches: [
                AerieSwitchDto(
                  kind: 'answer-questions',
                  title: 'Answer questions',
                  allowed: true,
                ),
                AerieSwitchDto(
                  kind: 'get-stuck-work-going',
                  title: 'Get stuck work going',
                  allowed: false,
                ),
                AerieSwitchDto(
                  kind: 'put-fixes-on-board',
                  title: 'Put fixes on the board',
                  allowed: true,
                ),
              ],
            ),
          ),
        ]),
        projectDesk: desk,
      );

      expect(find.text('Aerie by itself'), findsOneWidget);
      expect(find.textContaining('woken by'), findsNothing);
      await tester.tap(find.text('What it did (1)'));
      await tester.pump();
      expect(
        find.text(
          '3 min ago · Answer questions · woken by: kite asked how long a '
          'token lasts · did: answered: an hour · why: the spec says so',
        ),
        findsOneWidget,
      );

      await tester.tap(find.text('Answer questions').first);
      await tester.tap(find.text('Get stuck work going'));
      await tester.pump();
      expect(desk.calls, [
        'aerie plumage answer-questions false',
        'aerie plumage get-stuck-work-going true',
      ]);
    },
  );
}
