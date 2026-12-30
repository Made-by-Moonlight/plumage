import 'package:core_bridge/core_bridge.dart';
import 'package:design_system/design_system.dart';
import 'package:flutter/semantics.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:plumage_gui/work_screen.dart';

import 'samples.dart';

Future<FakeBoardDesk> shown(
  WidgetTester tester, {
  FakeBoardDesk? desk,
  PlumageColors colors = PlumageColors.night,
  Size size = const Size(1440, 1400),
  OpenLinkSpy? opened,
}) async {
  tester.view.physicalSize = size;
  tester.view.devicePixelRatio = 1;
  addTearDown(tester.view.reset);
  final used = desk ?? FakeBoardDesk();
  await tester.pumpWidget(
    app(
      boardDesk: used,
      colors: colors,
      workView: WorkView.planned,
      linkOpener: opened?.open,
    ),
  );
  await tester.pumpAndSettle();
  return used;
}

class OpenLinkSpy {
  final List<String> urls = [];

  Future<void> open(String url) async => urls.add(url);
}

void main() {
  testWidgets('lays features out by what has to happen first', (tester) async {
    await shown(tester);

    expect(find.text('4 features planned, 1 can start now'), findsOneWidget);
    for (final heading in [
      'Under way',
      'Can start now',
      'Then',
      'After that',
      'Later',
    ]) {
      expect(find.text(heading), findsWidgets);
    }
    expect(find.text('Record every step'), findsWidgets);
    expect(find.text('Spec page'), findsWidgets);
  });

  testWidgets('the chosen feature says what it waits on and what it frees', (
    tester,
  ) async {
    await shown(tester);

    expect(find.text('Designs drawn in the chat'), findsWidgets);
    expect(find.text('Nothing has to happen first'), findsOneWidget);
    expect(find.text('What it frees'), findsOneWidget);

    await tester.tap(find.bySemanticsLabel(RegExp('^Spec page, .*frees')));
    await tester.pumpAndSettle();

    expect(find.text('What has to happen first'), findsOneWidget);
    expect(
      find.textContaining('Murmur first version', findRichText: true),
      findsWidgets,
    );
    expect(
      find.bySemanticsLabel(RegExp('Work timeline.*waited on by the chosen')),
      findsOneWidget,
    );
  });

  testWidgets('a feature says in words what it frees and how it stands', (
    tester,
  ) async {
    await shown(tester);

    expect(
      find.bySemanticsLabel(
        'Designs drawn in the chat, Plumage, being built, frees 2',
      ),
      findsOneWidget,
    );
    expect(
      find.bySemanticsLabel(
        'Record every step, Plumage, can start now, frees 2',
      ),
      findsOneWidget,
    );
  });

  testWidgets('aiming for a feature asks the desk and reloads the map', (
    tester,
  ) async {
    final desk = FakeBoardDesk();
    await shown(tester, desk: desk);
    desk.planned = plannedOf(
      [
        plannedFeature(
          'history',
          'Record every step',
          standing: PlannedStandingDto.canStart,
          note: 'can start now',
          column: 1,
          row: 0,
          place: 1,
        ),
        plannedFeature(
          'designs',
          'Designs drawn in the chat',
          standing: PlannedStandingDto.underWay,
          note: 'being built',
          column: 0,
          row: 0,
        ),
      ],
      head: '1 to finish before Designs drawn in the chat',
      aiming: 'designs',
    );
    desk.calls.clear();

    await tester.tap(find.text('Finish this first'));
    await tester.pumpAndSettle();

    expect(desk.calls, ['aimFor designs true', 'openPlanned - designs']);
    expect(
      find.text('1 to finish before Designs drawn in the chat'),
      findsOneWidget,
    );
    expect(find.text('Stop aiming for this'), findsOneWidget);
    expect(find.text('place 1 of 2'), findsOneWidget);

    await tester.tap(find.text('Stop aiming for this'));
    await tester.pumpAndSettle();
    expect(desk.calls.last, 'openPlanned - -');
    expect(desk.calls, contains('aimFor designs false'));
  });

  testWidgets('picking what is freed but off the map clears aim and filter', (
    tester,
  ) async {
    final desk = FakeBoardDesk();
    desk.planned = plannedOf(
      [
        plannedFeature(
          'designs',
          'Designs drawn in the chat',
          standing: PlannedStandingDto.underWay,
          note: 'being built',
          column: 0,
          row: 0,
          frees: [related('far', 'Far away page')],
        ),
      ],
      head: '0 to finish before Designs drawn in the chat',
      aiming: 'designs',
    );
    await shown(tester, desk: desk);
    desk.planned = plannedOf([
      plannedFeature(
        'designs',
        'Designs drawn in the chat',
        standing: PlannedStandingDto.underWay,
        note: 'being built',
        column: 0,
        row: 0,
      ),
      plannedFeature('far', 'Far away page', column: 1, row: 0),
    ]);
    desk.calls.clear();

    await tester.tap(find.text('Far away page').first);
    await tester.pumpAndSettle();

    expect(desk.calls, ['aimFor designs false', 'openPlanned - -']);
    expect(find.text('Nothing is planned.'), findsNothing);
    expect(find.text('Far away page'), findsWidgets);
  });

  testWidgets('an aim that left the map is stopped on the server', (
    tester,
  ) async {
    final desk = FakeBoardDesk();
    await shown(tester, desk: desk);
    desk.planned = plannedOf([
      plannedFeature('designs', 'Designs drawn in the chat', column: 0, row: 0),
    ]);
    desk.calls.clear();

    await tester.tap(find.text('Finish this first'));
    await tester.pumpAndSettle();

    expect(
      desk.calls,
      containsAllInOrder(['aimFor designs true', 'aimFor designs false']),
    );
  });

  testWidgets('aiming at another feature first stops the aim before it', (
    tester,
  ) async {
    final desk = FakeBoardDesk();
    desk.planned = plannedOf(
      [
        plannedFeature(
          'designs',
          'Designs drawn in the chat',
          standing: PlannedStandingDto.underWay,
          note: 'being built',
          column: 0,
          row: 0,
        ),
        plannedFeature(
          'history',
          'Record every step',
          standing: PlannedStandingDto.canStart,
          note: 'can start now',
          column: 1,
          row: 0,
        ),
      ],
      head: '0 to finish before Designs drawn in the chat',
      aiming: 'designs',
    );
    await shown(tester, desk: desk);
    await tester.tap(find.text('Record every step').first);
    await tester.pumpAndSettle();
    desk.calls.clear();

    await tester.tap(find.text('Aim for this'));
    await tester.pumpAndSettle();

    expect(
      desk.calls,
      containsAllInOrder(['aimFor designs false', 'aimFor history true']),
    );
  });

  testWidgets('a refused aim says why', (tester) async {
    final desk = FakeBoardDesk();
    await shown(tester, desk: desk);
    desk.failure = const CurateFailure(
      reason: 'a plume holds it',
      neededBy: [],
    );

    await tester.tap(find.text('Finish this first'));
    await tester.pumpAndSettle();

    expect(find.text('a plume holds it'), findsOneWidget);
  });

  testWidgets('a project filter asks for that project', (tester) async {
    final desk = FakeBoardDesk();
    await shown(tester, desk: desk);
    desk.calls.clear();

    await tester.tap(find.text('Murmur'));
    await tester.pumpAndSettle();

    expect(desk.calls, ['openPlanned Murmur -']);
    await tester.tap(find.text('All projects'));
    await tester.pumpAndSettle();
    expect(desk.calls.last, 'openPlanned - -');
  });

  testWidgets(
    'a lone suspended project can be chosen while other work is shown',
    (tester) async {
      final desk = FakeBoardDesk();
      desk.planned = plannedOf(
        [],
        head: 'Nothing is planned',
        projects: ['Finch'],
        onTheirOwn: [AloneDto(name: 'loose', title: 'Loose fix')],
        hasSuspended: true,
      );
      await shown(tester, desk: desk);

      expect(find.text('All projects'), findsOneWidget);
      desk.calls.clear();
      await tester.tap(find.text('Finch'));
      await tester.pumpAndSettle();

      expect(desk.calls, ['openPlanned Finch -']);
    },
  );

  testWidgets('the filter stays hidden when nothing is suspended', (
    tester,
  ) async {
    final desk = FakeBoardDesk();
    desk.planned = plannedOf(
      [],
      head: 'Nothing is planned',
      projects: ['Finch'],
      onTheirOwn: [AloneDto(name: 'loose', title: 'Loose fix')],
    );
    await shown(tester, desk: desk);

    expect(find.text('All projects'), findsNothing);
  });

  testWidgets('a lone suspended project can still be chosen in the filter', (
    tester,
  ) async {
    final desk = FakeBoardDesk();
    desk.planned = plannedOf(
      [],
      head: 'Nothing is planned',
      projects: ['Finch'],
    );
    await shown(tester, desk: desk);

    expect(find.text('All projects'), findsOneWidget);
    desk.calls.clear();
    await tester.tap(find.text('Finch'));
    await tester.pumpAndSettle();

    expect(desk.calls, ['openPlanned Finch -']);
  });

  testWidgets('work waiting on a suspended project says so on its card', (
    tester,
  ) async {
    final desk = FakeBoardDesk();
    desk.planned = plannedOf([
      plannedFeature(
        'choir',
        'Choir',
        note: 'waits on Song in Finch, which is suspended',
        held: true,
        column: 1,
        row: 0,
      ),
    ]);
    await shown(tester, desk: desk);

    expect(
      find.text('waits on Song in Finch, which is suspended'),
      findsWidgets,
    );
  });

  testWidgets('picking suspended work off the map chooses its project', (
    tester,
  ) async {
    final desk = FakeBoardDesk();
    desk.planned = plannedOf([
      plannedFeature(
        'choir',
        'Choir',
        note: 'waits on Song in Finch, which is suspended',
        held: true,
        column: 1,
        row: 0,
        first: [
          related(
            'song',
            'Song',
            project: 'Finch',
            note: 'its project is suspended',
            suspended: true,
          ),
        ],
      ),
    ]);
    await shown(tester, desk: desk);
    desk.calls.clear();

    await tester.tap(find.bySemanticsLabel(RegExp(r'^1\. Song, ')));
    await tester.pumpAndSettle();

    expect(desk.calls, ['openPlanned Finch -']);
  });

  testWidgets('small fixes fold behind Show more and open their sheet', (
    tester,
  ) async {
    final desk = await shown(tester);
    await tester.ensureVisible(find.text('On their own'));
    await tester.pumpAndSettle();

    expect(find.text('Show 2 more'), findsOneWidget);
    expect(find.text('Show clearly that everything is paused'), findsNothing);
    await tester.tap(find.text('Show 2 more'));
    await tester.pumpAndSettle();
    expect(find.text('Show clearly that everything is paused'), findsOneWidget);
    await tester.tap(find.text('Show fewer'));
    await tester.pumpAndSettle();
    expect(find.text('Show 2 more'), findsOneWidget);

    desk.calls.clear();
    await tester.tap(find.text('Drafts with no checks are refused'));
    await tester.pumpAndSettle();
    expect(desk.calls, ['open drafts-with-no-checks-are-refused']);
  });

  testWidgets('ideas show their level and link, and a level can be set', (
    tester,
  ) async {
    final spy = OpenLinkSpy();
    final desk = await shown(tester, opened: spy);
    await tester.ensureVisible(find.text('Ideas'));
    await tester.pumpAndSettle();

    expect(find.text('Always have a designer around'), findsOneWidget);
    expect(find.text('GitHub #122'), findsOneWidget);
    expect(find.text('Keep'), findsNWidgets(2));
    expect(find.text('Build it'), findsNWidgets(2));

    await tester.tap(find.text('GitHub #122'));
    await tester.pump();
    expect(spy.urls, ['https://github.com/made/plumage/issues/122']);

    await tester.tap(find.text('Keep').first);
    await tester.pumpAndSettle();
    expect(desk.calls, contains('setIdeaLevel plumage 122 keep'));
  });

  testWidgets('nothing planned says so', (tester) async {
    await shown(
      tester,
      desk: FakeBoardDesk(
        planned: plannedOf(const [], head: 'Nothing is planned'),
      ),
    );

    expect(find.text('Nothing is planned'), findsOneWidget);
    expect(find.text('Nothing is planned.'), findsOneWidget);
    expect(find.text('No small fixes are waiting.'), findsOneWidget);
    expect(find.text('No project has ideas coming in.'), findsOneWidget);
  });

  testWidgets('a failing load says why', (tester) async {
    await shown(
      tester,
      desk: FakeBoardDesk(
        planned: null,
        plannedFailure: const PlannedFailure(
          problem: PlannedProblem.serverUnreachable,
        ),
      ),
    );
    expect(tester.takeException(), isNull);
  });

  testWidgets('the word roost appears nowhere on the screen', (tester) async {
    await shown(tester);
    final words = tester
        .widgetList<Text>(find.byType(Text))
        .map((text) => text.data ?? text.textSpan?.toPlainText() ?? '')
        .join(' ')
        .toLowerCase();
    expect(words.contains('roost'), isFalse);
  });

  testWidgets('every state is said in words and it works from the keyboard', (
    tester,
  ) async {
    final handle = tester.ensureSemantics();
    await shown(tester);

    final node = tester.getSemantics(
      find.bySemanticsLabel(
        'Record every step, Plumage, can start now, frees 2',
      ),
    );
    expect(node.label, contains('can start now'));
    expect(node.getSemanticsData().hasAction(SemanticsAction.tap), isTrue);
    expect(
      tester
          .getSemantics(
            find.bySemanticsLabel(RegExp('^Spec page, .*frees')).first,
          )
          .label,
      contains('waiting'),
    );
    handle.dispose();
  });

  for (final (name, colors) in [
    ('Nightjar', PlumageColors.night),
    ('Daylight', PlumageColors.daylight),
    ('Tawny', PlumageColors.tawny),
    ('Snowy', PlumageColors.snowy),
    ('Kingfisher', PlumageColors.kingfisher),
  ]) {
    testWidgets('it renders in $name without overflow', (tester) async {
      await shown(tester, colors: colors);
      await shown(tester, colors: colors, size: const Size(800, 800));
      expect(tester.takeException(), isNull);
    });
  }

  testWidgets('twenty-five features stay readable', (tester) async {
    final features = [
      for (var i = 0; i < 25; i++)
        plannedFeature(
          'f$i',
          'Feature $i',
          column: 1 + i % 4,
          row: i ~/ 4,
          note: 'waiting',
        ),
    ];
    await shown(
      tester,
      desk: FakeBoardDesk(
        planned: plannedOf(
          features,
          head: '25 features planned, 7 can start now',
        ),
      ),
    );
    expect(find.text('25 features planned, 7 can start now'), findsOneWidget);
    expect(tester.takeException(), isNull);
  });

  testWidgets('buttons hug their words and sit side by side at 1440', (
    tester,
  ) async {
    await shown(tester);
    final all = tester.getSize(find.text('All projects').hitTestable().first);
    expect(all.width, lessThan(300));

    final aim = tester.getRect(
      find.ancestor(
        of: find.text('Finish this first'),
        matching: find.byType(InkWell),
      ),
    );
    expect(aim.width, lessThan(300));

    await tester.ensureVisible(find.text('Ideas'));
    await tester.pumpAndSettle();
    final keep = tester.getRect(find.text('Keep').first);
    final build = tester.getRect(find.text('Build it').first);
    expect(keep.top, build.top);
    expect(keep.left, lessThan(build.left));
  });

  testWidgets('the chosen panel has three columns and ideas sit beside the '
      'small fixes at 1440', (tester) async {
    await shown(tester);
    final first = tester.getTopLeft(
      find.textContaining(RegExp('happen first')).first,
    );
    final frees = tester.getTopLeft(
      find.textContaining(RegExp('What it frees|Nothing waits on it')).first,
    );
    expect(first.dy, frees.dy);
    expect(first.dx, lessThan(frees.dx));

    await tester.ensureVisible(find.text('Ideas'));
    await tester.pumpAndSettle();
    final alone = tester.getTopLeft(find.text('On their own'));
    final ideas = tester.getTopLeft(find.text('Ideas'));
    expect(alone.dy, ideas.dy);
    expect(alone.dx, lessThan(ideas.dx));
  });
}
