import 'package:core_bridge/core_bridge.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:design_system/design_system.dart';
import 'package:plumage_gui/focus_graph.dart';
import 'package:plumage_gui/focus_view.dart';
import 'package:plumage_gui/main.dart';
import 'package:plumage_gui/rail.dart';

import 'auth_fixtures.dart';
import 'samples.dart';

Finder _rail(Section section) =>
    find.byWidgetPredicate((one) => one is RailLink && one.section == section);

Future<void> _openFocus(
  WidgetTester tester, {
  DesignDto? design,
  BoardDto? board,
  FakeAtlasDesk? desk,
  Size size = const Size(1280, 800),
}) async {
  tester.view.physicalSize = size;
  tester.view.devicePixelRatio = 1;
  addTearDown(tester.view.reset);
  await tester.pumpWidget(
    app(
      clusters: richClusters,
      design: design,
      board: board,
      atlasDesk:
          desk ??
          FakeAtlasDesk(clustersData: richClusters, focusData: twoStepFocus),
    ),
  );
  await tester.tap(_rail(Section.atlas));
  await tester.pump();
  await tester.tap(find.text('Focus'));
  await tester.pumpAndSettle();
}

CardDto _waitingCard(String name, String subtitle, List<String> tags) =>
    CardDto(
      name: name,
      subtitle: subtitle,
      kind: CardKind.work,
      level: CardLevel.standard,
      priority: false,
      status: CardStatus.waiting,
      when: 'tawny asked 3 min ago',
      tags: tags,
      withdrawn: false,
      linkLines: [],
      chain: [],
    );

void main() {
  group('focus layout', () {
    test('puts the area in the middle and neighbours on rings by steps', () {
      final layout = FocusLayout.compute(twoStepFocus, const Size(800, 600));

      final centre = layout.centre;
      final near = layout.nodeForTag('sessions')!;
      final far = layout.nodeForTag('presence')!;
      expect(centre.area.tag, 'auth');
      expect(centre.offset, const Offset(400, 300));
      expect(layout.nodes, hasLength(5));
      expect(
        (far.offset - centre.offset).distance >
            (near.offset - centre.offset).distance,
        isTrue,
      );
      expect(near.steps, 1);
      expect(far.steps, 2);
    });

    test('lists the three areas shared with most items first', () {
      final shares = sharesMost(twoStepFocus);

      expect(shares.map((link) => otherEnd(link, 'auth')), [
        'sessions',
        'board',
        'deploy',
      ]);
    });
  });

  group('focus view', () {
    for (final size in const [Size(1280, 800), Size(800, 700)]) {
      testWidgets(
        'shows neighbours, who is needed and shares at ${size.width.toInt()} wide',
        (tester) async {
          await _openFocus(
            tester,
            size: size,
            board: boardWith([
              _waitingCard('rejoin', 'Paused on: keep its token?', ['auth']),
            ]),
          );

          for (final tag in [
            'auth',
            'sessions',
            'board',
            'deploy',
            'presence',
          ]) {
            expect(find.byKey(Key('focus-node-$tag')), findsOneWidget);
          }
          expect(
            find.text('Faded rings are neighbouring areas.'),
            findsOneWidget,
          );
          expect(find.text('Needs a person'), findsOneWidget);
          expect(
            find.textContaining('Paused on: keep its token?'),
            findsOneWidget,
          );
          expect(find.text('Shares most with'), findsOneWidget);
          expect(find.byKey(const Key('focus-share-sessions')), findsOneWidget);
          expect(find.byKey(const Key('focus-share-presence')), findsNothing);
          expect(find.text('Discuss auth in design'), findsOneWidget);
          expect(tester.takeException(), isNull);
        },
      );
    }

    testWidgets('says nothing needs a person when nothing waits', (
      tester,
    ) async {
      await _openFocus(tester, board: boardWith([]));

      expect(
        find.text('Nothing in auth is waiting on a person.'),
        findsOneWidget,
      );
    });

    testWidgets('lists only waiting items tagged with the area', (
      tester,
    ) async {
      await _openFocus(
        tester,
        board: boardWith([
          _waitingCard('rejoin', 'Paused on: keep its token?', ['auth']),
          _waitingCard('lag', 'Paused on: which lag?', ['presence']),
        ]),
        design: designWith([thread()]),
      );

      expect(find.textContaining('Paused on: keep its token?'), findsOneWidget);
      expect(find.textContaining('Paused on: which lag?'), findsNothing);
    });

    testWidgets('says the board is unavailable when it is not loaded', (
      tester,
    ) async {
      tester.view.physicalSize = const Size(1280, 800);
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      await tester.pumpWidget(
        PlumageApp(
          colors: PlumageColors.night,
          home: Scaffold(
            body: FocusInspector(
              focus: twoStepFocus,
              board: null,
              onSelectArea: (_) {},
              onDiscuss: (_) {},
              onShowItems: () {},
              decisions: null,
            ),
          ),
        ),
      );

      expect(find.text('The board is not available.'), findsOneWidget);
    });

    testWidgets('choosing an area from Clusters focuses on that area', (
      tester,
    ) async {
      tester.view.physicalSize = const Size(1280, 800);
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      final desk = FakeAtlasDesk(
        clustersData: richClusters,
        focusData: twoStepFocus,
        focusByTag: {'board': boardFocus},
      );
      await tester.pumpWidget(app(clusters: richClusters, atlasDesk: desk));
      await tester.tap(_rail(Section.atlas));
      await tester.pump();
      await tester.tap(find.text('board'));
      await tester.pumpAndSettle();
      await tester.ensureVisible(find.text('Focus on board'));
      await tester.tap(find.text('Focus on board'));
      await tester.pumpAndSettle();

      expect(desk.calls, ['focus board', 'lineage']);
      expect(find.text('Discuss board in design'), findsOneWidget);
      expect(find.text('Discuss auth in design'), findsNothing);
      expect(find.text('plume presence unavailable'), findsOneWidget);
      expect(
        find.text('No neighbouring areas share tags with board.'),
        findsOneWidget,
      );
      expect(
        find.text('board shares no items with another area.'),
        findsOneWidget,
      );
    });

    testWidgets('choosing a neighbour focuses on it', (tester) async {
      final desk = FakeAtlasDesk(
        clustersData: richClusters,
        focusData: twoStepFocus,
      );
      await _openFocus(tester, desk: desk);

      await tester.tap(find.byKey(const Key('focus-node-sessions')));
      await tester.pumpAndSettle();

      expect(desk.calls, ['focus auth', 'lineage', 'focus sessions']);
    });

    testWidgets('Discuss in design opens the area\'s thread', (tester) async {
      await _openFocus(tester, design: designWith([thread()]));

      await tester.tap(find.byKey(const Key('focus-discuss')));
      await tester.pumpAndSettle();

      expect(find.text('Plume identity at scale'), findsWidgets);
      expect(find.text('Start the thread'), findsNothing);
    });

    testWidgets(
      'Discuss in design starts a thread tagged with the area when none exists',
      (tester) async {
        await _openFocus(tester, design: designWith([]));

        await tester.tap(find.byKey(const Key('focus-discuss')));
        await tester.pumpAndSettle();

        expect(find.text('Start the thread'), findsOneWidget);
        expect(find.widgetWithText(TextField, 'About auth: '), findsOneWidget);
      },
    );
  });

  group('focus graph', () {
    testWidgets('draws decisions, work, verifications and plumes of the area', (
      tester,
    ) async {
      tester.view.physicalSize = const Size(1440, 900);
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      await tester.pumpWidget(
        app(
          clusters: richClusters,
          board: authBoard,
          atlasDesk: FakeAtlasDesk(
            clustersData: richClusters,
            focusData: twoStepFocus,
            lineageData: authLineage,
          ),
        ),
      );
      await tester.tap(_rail(Section.atlas));
      await tester.pump();
      await tester.tap(find.text('Focus'));
      await tester.pumpAndSettle();

      for (final key in [
        'decision-rotate-plume-tokens-daily',
        'work-token-rotation',
        'verification-verify-token-rotation',
        'plume-ethan-tawny',
      ]) {
        expect(find.byKey(Key('focus-piece-$key')), findsOneWidget);
      }
      expect(find.text('Show items'), findsOneWidget);
      expect(find.text('decisions'), findsOneWidget);
    });

    test('puts no pieces on the graph before the lineage is known', () {
      final layout = FocusGraphLayout.compute(
        focus: twoStepFocus,
        board: authBoard,
        lineage: null,
        size: const Size(800, 600),
        neighbourOffsets: const {},
      );
      expect(layout.isEmpty, isTrue);
    });
  });
}
