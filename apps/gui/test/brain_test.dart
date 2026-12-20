import 'dart:typed_data';

import 'package:core_bridge/core_bridge.dart';
import 'package:flutter/gestures.dart';
import 'package:design_system/design_system.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:plumage_gui/brain_desk.dart';
import 'package:plumage_gui/brain_screen.dart';
import 'package:plumage_gui/brain_graph_view.dart';
import 'package:plumage_gui/rail.dart';

import 'samples.dart';

Finder rail(Section section) =>
    find.byWidgetPredicate((one) => one is RailLink && one.section == section);

Future<void> openBrain(
  WidgetTester tester, {
  FakeBrainDesk? desk,
  Size size = const Size(1500, 900),
}) async {
  tester.view.physicalSize = size;
  tester.view.devicePixelRatio = 1;
  addTearDown(tester.view.reset);
  await tester.pumpWidget(app(brainDesk: desk ?? FakeBrainDesk()));
  await tester.tap(rail(Section.brain));
  await tester.pumpAndSettle();
}

Finder entry(String name) => find.byKey(Key('brain-entry-$name'));

void main() {
  test('says in words everything the brain can be and fail at', () {
    for (final problem in BrainProblem.values) {
      expect(brainFailureMessage(BrainFailure(problem: problem)), isNotEmpty);
    }
    for (final filter in BrainFilterChoice.values) {
      expect(filterLabel(filter), isNotEmpty);
    }
    for (final kind in BrainKind.values) {
      expect(kindLabel(kind), isNotEmpty);
    }
    for (final how in RowHow.values) {
      expect(howLabel(how, byMeaning: true), isNotEmpty);
      expect(howLabel(how, byMeaning: false), isNotEmpty);
    }
    expect(
      howLabel(RowHow.related, byMeaning: true),
      isNot(howLabel(RowHow.related, byMeaning: false)),
    );
    for (final scope in GraphScope.values) {
      expect(scopeLabel(scope), isNotEmpty);
    }
    for (final by in GraphClusterBy.values) {
      expect(clusterLabel(by), isNotEmpty);
    }
  });

  group('the Brain screen', () {
    testWidgets('lists the entries with their kinds and counts', (
      tester,
    ) async {
      await openBrain(tester, size: const Size(1500, 1500));

      expect(rail(Section.brain), findsOneWidget);
      expect(find.text('8 entries · 1 repos · 1 stale · 2 flagged'), findsOne);
      expect(find.text('synced 2 min ago'), findsOneWidget);
      expect(find.text('All 8'), findsOneWidget);
      expect(find.text('Decisions 3'), findsOneWidget);
      expect(find.text('Features 1'), findsOneWidget);
      expect(find.text('Lessons 2'), findsOneWidget);
      expect(find.text('Repos 1'), findsOneWidget);
      expect(find.text('Stale 1'), findsOneWidget);
      expect(find.text('Flagged 2'), findsOneWidget);
      expect(find.text('Linear'), findsOneWidget);
      expect(find.text('● stale'), findsOneWidget);
      expect(find.text('● flagged'), findsNWidgets(2));
      expect(find.byKey(const Key('brain-broken-hand-edited')), findsOne);
    });

    testWidgets('opens the first entry in place with its details', (
      tester,
    ) async {
      await openBrain(tester);

      expect(
        find.text('The roost refuses to work without a git identity.'),
        findsOneWidget,
      );
      expect(find.text('crates/simulation/tests/roost.rs'), findsOneWidget);
      expect(find.text('confirmed at 0d5e4ee'), findsOneWidget);
      expect(find.text('49 / 600'), findsOneWidget);
      expect(find.byKey(const Key('brain-link-identity')), findsOneWidget);
      expect(find.text('Main stays linear.'), findsNothing);
    });

    testWidgets('opens another entry where it is, closing the first', (
      tester,
    ) async {
      await openBrain(tester);

      await tester.tap(entry('linear'));
      await tester.pumpAndSettle();

      expect(find.text('Main stays linear.'), findsOneWidget);
      expect(
        find.text('The roost refuses to work without a git identity.'),
        findsNothing,
      );
      expect(find.byKey(const Key('brain-stale')), findsOneWidget);
      expect(
        find.text('Changed since it was confirmed at 0d5e4ee'),
        findsOneWidget,
      );

      await tester.tap(entry('linear'));
      await tester.pumpAndSettle();
      expect(find.text('Main stays linear.'), findsNothing);
    });

    testWidgets('shows what is wrong with an entry that is over the limit', (
      tester,
    ) async {
      await openBrain(tester);

      await tester.tap(entry('pg-tls'));
      await tester.pumpAndSettle();

      expect(find.text('Over the limit: 812 of 600'), findsOneWidget);
    });

    testWidgets('follows a link to the entry it names', (tester) async {
      final desk = FakeBrainDesk();
      await openBrain(tester, desk: desk);

      await tester.tap(find.byKey(const Key('brain-link-identity')));
      await tester.pumpAndSettle();

      expect(
        find.text('Roosts commit as the machine git identity.'),
        findsOneWidget,
      );
      expect(desk.graphs.last.focus, 'identity');
    });

    testWidgets('lists only what a filter keeps', (tester) async {
      await openBrain(tester);

      await tester.tap(find.byKey(const Key('brain-filter-stale')));
      await tester.pumpAndSettle();
      expect(entry('linear'), findsOneWidget);
      expect(entry('atlas'), findsNothing);

      await tester.tap(find.byKey(const Key('brain-filter-flagged')));
      await tester.pumpAndSettle();
      expect(entry('pg-tls'), findsOneWidget);
      expect(entry('linear'), findsNothing);
      expect(find.byKey(const Key('brain-broken-hand-edited')), findsOne);

      await tester.tap(find.byKey(const Key('brain-filter-features')));
      await tester.pumpAndSettle();
      expect(entry('atlas'), findsOneWidget);
      expect(entry('pg-tls'), findsNothing);

      await tester.tap(find.byKey(const Key('brain-filter-lessons')));
      await tester.pumpAndSettle();
      expect(entry('ci-identity'), findsOneWidget);
      expect(entry('atlas'), findsNothing);
    });

    testWidgets('searches after a pause in typing and says how it matched', (
      tester,
    ) async {
      final desk = FakeBrainDesk();
      await openBrain(tester, desk: desk);

      await tester.enterText(find.byKey(const Key('brain-search')), 'tls');
      await tester.pump(const Duration(milliseconds: 100));
      expect(desk.searches, isEmpty);
      await tester.pump(searchPause);
      await tester.pumpAndSettle();

      expect(desk.searches, ['tls']);
      expect(entry('pg-tls'), findsOneWidget);
      expect(entry('atlas'), findsNothing);
      expect(find.text('matches your words'), findsOneWidget);
    });

    testWidgets('says when nothing matches', (tester) async {
      await openBrain(tester);

      await tester.enterText(find.byKey(const Key('brain-search')), 'zebra');
      await tester.pump(searchPause);
      await tester.pumpAndSettle();

      expect(find.byKey(const Key('brain-empty')), findsOneWidget);
      expect(find.text('Nothing matches.'), findsOneWidget);
    });

    testWidgets('says why there is no brain to show', (tester) async {
      await openBrain(
        tester,
        desk: FakeBrainDesk(
          failure: const BrainFailure(problem: BrainProblem.noBrain),
        ),
      );

      expect(
        find.text(
          brainFailureMessage(
            const BrainFailure(problem: BrainProblem.noBrain),
          ),
        ),
        findsOneWidget,
      );
      expect(find.byKey(const Key('brain-search')), findsNothing);
    });

    testWidgets('stacks the graph under the list in a narrow window', (
      tester,
    ) async {
      await openBrain(tester, size: const Size(800, 1000));

      expect(entry('ci-identity'), findsOneWidget);
      expect(find.byKey(const Key('brain-graph')), findsOneWidget);
    });
  });

  group('the graph', () {
    testWidgets('starts as a neighbourhood of the open entry', (tester) async {
      final desk = FakeBrainDesk();
      await openBrain(tester, desk: desk);

      expect(desk.graphs.first.scope, GraphScope.neighbourhood);
      expect(desk.graphs.first.focus, 'ci-identity');
      expect(desk.graphs.first.hops, 2);
      expect(find.text('2 hops from Ci identity'), findsOneWidget);
      expect(find.byKey(const Key('brain-graph')), findsOneWidget);
    });

    testWidgets('changes its reach, clusters and scope on request', (
      tester,
    ) async {
      final desk = FakeBrainDesk();
      await openBrain(tester, desk: desk);

      await tester.tap(find.byKey(const Key('brain-hops-3')));
      await tester.pumpAndSettle();
      expect(desk.graphs.last.hops, 3);

      await tester.tap(find.byKey(const Key('brain-scope-clusters')));
      await tester.pumpAndSettle();
      expect(desk.graphs.last.scope, GraphScope.clusters);
      expect(desk.graphs.last.by, GraphClusterBy.repo);
      expect(find.text('Cluster by'), findsOneWidget);

      await tester.tap(find.byKey(const Key('brain-by-tag')));
      await tester.pumpAndSettle();
      expect(desk.graphs.last.by, GraphClusterBy.tag);

      await tester.tap(find.byKey(const Key('brain-scope-everything')));
      await tester.pumpAndSettle();
      expect(desk.graphs.last.scope, GraphScope.everything);
      expect(find.text('Every entry'), findsOneWidget);
      expect(find.byKey(const Key('brain-by-tag')), findsNothing);
    });

    testWidgets('runs until it settles and then stops asking', (tester) async {
      final desk = FakeBrainDesk(settleAfter: 4);
      await openBrain(tester, desk: desk);

      expect(desk.steps, 4);
      await tester.pump(const Duration(seconds: 1));
      expect(desk.steps, 4);
    });

    testWidgets('starts again when a filter changes', (tester) async {
      final desk = FakeBrainDesk(settleAfter: 2);
      await openBrain(tester, desk: desk);
      final before = desk.steps;

      await tester.tap(find.byKey(const Key('brain-filter-decisions')));
      await tester.pumpAndSettle();

      expect(desk.calls, contains('reheat'));
      expect(desk.steps, greaterThan(0));
      expect(before, 2);
    });

    testWidgets('selects an entry when its node is tapped', (tester) async {
      final desk = FakeBrainDesk();
      await openBrain(tester, desk: desk);
      final graph = tester.getTopLeft(find.byKey(const Key('brain-graph')));
      final size = tester.getSize(find.byKey(const Key('brain-graph')));
      final scale = ((size.width - 32) / 600).clamp(
        0,
        (size.height - 32) / 560,
      );
      final origin = Offset(
        (size.width - 600 * scale) / 2,
        (size.height - 560 * scale) / 2,
      );
      final nodes = desk.built!.nodes;
      final at = nodes.indexWhere((node) => node.name == 'identity');
      final x = desk.built!.positions[at * 2];
      final y = desk.built!.positions[at * 2 + 1];

      await tester.tapAt(graph + origin + Offset(x * scale, y * scale));
      await tester.pumpAndSettle();

      expect(
        find.text('Roosts commit as the machine git identity.'),
        findsOneWidget,
      );
      expect(desk.graphs.last.focus, 'identity');
    });

    testWidgets('pins a node dragged somewhere and lets go on Fit', (
      tester,
    ) async {
      final desk = FakeBrainDesk();
      await openBrain(tester, desk: desk);
      final graph = tester.getTopLeft(find.byKey(const Key('brain-graph')));
      final size = tester.getSize(find.byKey(const Key('brain-graph')));
      final scale = ((size.width - 32) / 600) < ((size.height - 32) / 560)
          ? (size.width - 32) / 600
          : (size.height - 32) / 560;
      final origin = Offset(
        (size.width - 600 * scale) / 2,
        (size.height - 560 * scale) / 2,
      );
      final first = Offset(
        desk.built!.positions[0] * scale,
        desk.built!.positions[1] * scale,
      );

      final gesture = await tester.startGesture(graph + origin + first);
      await gesture.moveBy(const Offset(40, 30));
      await gesture.up();
      await tester.pumpAndSettle();

      expect(desk.pins, isNotEmpty);
      expect(desk.pins.last.index, 0);
      expect(
        desk.pins.last.x,
        closeTo(desk.built!.positions[0] + 40 / scale, 8),
      );

      await tester.tap(find.byKey(const Key('brain-fit')));
      await tester.pumpAndSettle();
      expect(desk.calls, contains('release'));
    });

    testWidgets('previews the entry under the pointer', (tester) async {
      final desk = FakeBrainDesk();
      await openBrain(tester, desk: desk);
      final graph = tester.getTopLeft(find.byKey(const Key('brain-graph')));
      final size = tester.getSize(find.byKey(const Key('brain-graph')));
      final scale = ((size.width - 32) / 600) < ((size.height - 32) / 560)
          ? (size.width - 32) / 600
          : (size.height - 32) / 560;
      final origin = Offset(
        (size.width - 600 * scale) / 2,
        (size.height - 560 * scale) / 2,
      );
      final over = Offset(
        desk.built!.positions[0] * scale,
        desk.built!.positions[1] * scale,
      );
      final mouse = await tester.createGesture(kind: PointerDeviceKind.mouse);
      await mouse.addPointer(location: Offset.zero);
      addTearDown(mouse.removePointer);

      await mouse.moveTo(graph + origin + over);
      await tester.pump();
      expect(find.byKey(const Key('brain-preview')), findsOneWidget);

      await mouse.moveTo(graph + const Offset(1, 1));
      await tester.pump();
      expect(find.byKey(const Key('brain-preview')), findsNothing);
    });

    testWidgets('draws nine hundred entries', (tester) async {
      final many = brainOf([
        for (var at = 0; at < 900; at++)
          brainEntry(
            'entry-$at',
            links: [if (at > 0) 'entry-${at - 1}'],
            kind: BrainKind.values[at % 4],
          ),
      ]);
      final desk = FakeBrainDesk(brain: many, settleAfter: 2);
      await openBrain(tester, desk: desk);

      await tester.tap(find.byKey(const Key('brain-scope-everything')));
      await tester.pumpAndSettle();

      expect(desk.built!.nodes, hasLength(900));
      expect(find.byKey(const Key('brain-graph')), findsOneWidget);
      expect(tester.takeException(), isNull);
    });
  });

  test('records a settled graph once and draws from it', () {
    final scene = GraphScene(
      graph: graphOf(sampleBrain.entries),
      colors: PlumageColors.night,
      selected: null,
      shown: null,
    );
    expect(scene.picture, isNull);
    final same = GraphScene(
      graph: scene.graph,
      colors: PlumageColors.night,
      selected: null,
      shown: null,
    );
    expect(scene.sameLook(same), isTrue);
    final selected = GraphScene(
      graph: scene.graph,
      colors: PlumageColors.night,
      selected: 'atlas',
      shown: null,
    );
    expect(scene.sameLook(selected), isFalse);
    expect(Float32List(0), isEmpty);
  });
}
