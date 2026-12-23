import 'package:design_system/design_system.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:plumage_gui/clusters_view.dart';
import 'package:plumage_gui/rail.dart';

import 'samples.dart';

Finder _rail(Section section) =>
    find.byWidgetPredicate((one) => one is RailLink && one.section == section);

Future<void> _openAtlas(WidgetTester tester) async {
  await tester.tap(_rail(Section.atlas));
  await tester.pump();
}

Offset _screenPointForWorld(
  WidgetTester tester,
  Finder canvasFinder,
  Offset worldPoint,
) {
  final rect = tester.getRect(canvasFinder);
  final viewport = ClustersViewport(
    size: rect.size,
    zoom: 1.0,
    pan: Offset.zero,
  );
  return rect.topLeft + viewport.worldToScreen(worldPoint);
}

void main() {
  group('clusters layout', () {
    test('sizes hubs by plume count and keeps hubs inside canvas bounds', () {
      final layout = ClustersLayout.compute(showcaseClusters);

      final auth = layout.hubForTag('auth')!;
      final board = layout.hubForTag('board')!;
      final presence = layout.hubForTag('presence')!;
      final sessions = layout.hubForTag('sessions')!;
      final docs = layout.hubForTag('docs')!;
      final empty = layout.hubForTag('ui')!;

      expect(auth.radius, greaterThan(board.radius));
      expect(board.radius, greaterThan(sessions.radius));
      expect(sessions.radius, greaterThan(presence.radius));
      expect(presence.radius, greaterThan(docs.radius));

      expect(presence.isWaiting, isTrue);
      expect(auth.isWaiting, isFalse);
      expect(empty.hasNoPlumes, isTrue);
      expect(auth.hasNoPlumes, isFalse);

      for (final hub in layout.hubs) {
        expect(hub.center.dx - hub.haloRadius, greaterThan(0));
        expect(
          hub.center.dx + hub.haloRadius,
          lessThan(ClustersLayout.worldWidth),
        );
        expect(hub.center.dy - hub.haloRadius, greaterThan(0));
        expect(
          hub.center.dy + hub.haloRadius,
          lessThan(ClustersLayout.worldHeight),
        );
      }
    });

    test('draws thicker links for areas sharing more items', () {
      final layout = ClustersLayout.compute(richClusters);

      ClusterLink linkBetween(String first, String second) =>
          layout.links.firstWhere(
            (item) =>
                (item.link.first == first && item.link.second == second) ||
                (item.link.first == second && item.link.second == first),
          );

      final authSessions = linkBetween('auth', 'sessions');
      final authBoard = linkBetween('auth', 'board');
      final boardDocs = linkBetween('board', 'docs');

      expect(authSessions.strokeWidth, greaterThan(authBoard.strokeWidth));
      expect(authBoard.strokeWidth, greaterThan(boardDocs.strokeWidth));
    });

    test('places single-area and shared plumes with tethers to each area', () {
      final layout = ClustersLayout.compute(richClusters);

      expect(layout.plumesKnown, isTrue);
      expect(layout.plumes, hasLength(4));

      final shared = layout.plumeForName('ethan-tawny')!;
      expect(shared.areaTags, unorderedEquals(['auth', 'sessions']));
      expect(shared.tethers, hasLength(2));

      final single = layout.plumeForName('wren')!;
      final auth = layout.hubForTag('auth')!;
      expect(single.areaTags, ['auth']);
      expect(single.tethers, hasLength(1));
      expect((single.center - auth.center).distance, greaterThan(auth.radius));

      final unavailable = ClustersLayout.compute(unavailablePlumesClusters);
      expect(unavailable.plumesKnown, isFalse);
      expect(unavailable.plumes, isEmpty);

      final zero = ClustersLayout.compute(zeroPlumesClusters);
      expect(zero.plumesKnown, isTrue);
      expect(zero.plumes, isEmpty);
      expect(zero.hubForTag('auth')!.hasNoPlumes, isTrue);
    });
  });

  group('clusters widget', () {
    final graph = find.byKey(const Key('atlas-graph'));
    final sidePanel = find.byKey(const Key('atlas-side-panel'));
    final canvas = find.byKey(const Key('atlas-clusters-canvas'));
    final zoomControls = find.byKey(const Key('atlas-zoom-controls'));
    final legend = find.byKey(const Key('atlas-clusters-legend'));

    testWidgets(
      'works at 1280x800 with hubs, plumes, shared links and side panel',
      (tester) async {
        tester.view.physicalSize = const Size(1280, 800);
        tester.view.devicePixelRatio = 1;
        addTearDown(tester.view.reset);

        final desk = FakeAtlasDesk(
          clustersData: richClusters,
          focusData: sampleFocus,
        );
        await tester.pumpWidget(app(clusters: richClusters, atlasDesk: desk));
        await _openAtlas(tester);

        expect(find.text('4 plumes in 5 areas'), findsOneWidget);
        expect(canvas, findsOneWidget);
        expect(zoomControls, findsOneWidget);
        expect(legend, findsOneWidget);
        expect(
          find.text(
            'Hub size is plumes in the area. Thick links are items two areas share.',
          ),
          findsOneWidget,
        );
        expect(find.text('Not available'), findsNothing);

        final graphRect = tester.getRect(graph);
        final panelRect = tester.getRect(sidePanel);
        expect(panelRect.left, greaterThanOrEqualTo(graphRect.right - 0.5));
        expect(panelRect.top, closeTo(graphRect.top, 0.5));
        expect(panelRect.width, closeTo(AtlasSpacing.inspectorWidth, 0.5));

        final layout = ClustersLayout.compute(richClusters);
        final authPoint = _screenPointForWorld(
          tester,
          canvas,
          layout.hubForTag('auth')!.center,
        );
        await tester.tapAt(authPoint);
        await tester.pump();

        expect(find.text('18 items'), findsOneWidget);
        expect(find.text('Plumes present'), findsOneWidget);
        expect(find.text('ethan-tawny'), findsOneWidget);
        expect(find.text('wren'), findsOneWidget);
        expect(find.text('Shares most with'), findsOneWidget);
        expect(find.text('6 items'), findsOneWidget);
        expect(find.text('Focus on auth'), findsOneWidget);

        final plumePoint = _screenPointForWorld(
          tester,
          canvas,
          layout.plumeForName('ethan-tawny')!.center,
        );
        await tester.tapAt(plumePoint);
        await tester.pump();

        expect(find.text('Present in 2 areas'), findsOneWidget);
        expect(find.text('Areas'), findsOneWidget);

        await tester.tap(find.byKey(const Key('atlas-zoom-in')));
        await tester.pump();
        await tester.tap(find.byKey(const Key('atlas-zoom-out')));
        await tester.pump();
        await tester.tap(find.byKey(const Key('atlas-zoom-fit')));
        await tester.pump();

        await tester.ensureVisible(find.text('Focus on auth'));
        await tester.tap(find.text('Focus on auth'));
        await tester.pumpAndSettle();
        expect(desk.calls, ['lineage', 'focus auth']);
        expect(tester.takeException(), isNull);
      },
    );

    testWidgets(
      'works at 800 wide with full-width graph above the side panel',
      (tester) async {
        tester.view.physicalSize = const Size(800, 800);
        tester.view.devicePixelRatio = 1;
        addTearDown(tester.view.reset);

        await tester.pumpWidget(app(clusters: richClusters));
        await _openAtlas(tester);

        expect(find.text('4 plumes in 5 areas'), findsOneWidget);
        expect(canvas, findsOneWidget);
        expect(zoomControls, findsOneWidget);
        expect(legend, findsOneWidget);

        final graphRect = tester.getRect(graph);
        final panelRect = tester.getRect(sidePanel);
        final fullWidth = 800.0 - 76.0;
        expect(graphRect.width, closeTo(fullWidth, 0.5));
        expect(panelRect.width, closeTo(fullWidth, 0.5));
        expect(panelRect.top, greaterThanOrEqualTo(graphRect.bottom - 0.5));

        final layout = ClustersLayout.compute(richClusters);
        final authPoint = _screenPointForWorld(
          tester,
          canvas,
          layout.hubForTag('auth')!.center,
        );
        await tester.tapAt(authPoint);
        await tester.pump();

        expect(find.text('18 items'), findsOneWidget);
        expect(find.text('ethan-tawny'), findsOneWidget);

        await tester.ensureVisible(find.text('ethan-tawny'));
        await tester.tap(find.text('ethan-tawny'));
        await tester.pump();
        expect(find.text('Present in 2 areas'), findsOneWidget);

        await tester.ensureVisible(canvas);
        await tester.tapAt(tester.getRect(canvas).topLeft + const Offset(4, 4));
        await tester.pump();
        expect(find.text('Board work grouped by tag'), findsOneWidget);
        expect(tester.takeException(), isNull);
      },
    );

    testWidgets(
      'says not available only when plume presence cannot be fetched',
      (tester) async {
        tester.view.physicalSize = const Size(1280, 800);
        tester.view.devicePixelRatio = 1;
        addTearDown(tester.view.reset);

        await tester.pumpWidget(app(clusters: zeroPlumesClusters));
        await _openAtlas(tester);

        expect(find.text('0 plumes in 2 areas'), findsOneWidget);
        expect(find.text('0'), findsOneWidget);
        expect(find.text('Not available'), findsNothing);
        expect(find.textContaining('unavailable'), findsNothing);

        await tester.tap(find.text('auth'));
        await tester.pump();
        expect(find.text('No plumes present in this area.'), findsOneWidget);
        expect(find.text('Not available'), findsNothing);

        await tester.pumpWidget(app(clusters: unavailablePlumesClusters));
        await tester.pump();

        expect(
          find.text('1 area · plume presence unavailable'),
          findsOneWidget,
        );
        expect(find.text('Not available'), findsOneWidget);
        expect(find.text('Plume presence is not available.'), findsOneWidget);
        expect(tester.takeException(), isNull);
      },
    );

    for (final palette in PlumagePalette.values) {
      testWidgets('renders clusters view in ${palette.label} theme', (
        tester,
      ) async {
        tester.view.physicalSize = const Size(1280, 800);
        tester.view.devicePixelRatio = 1;
        addTearDown(tester.view.reset);

        await tester.pumpWidget(
          app(clusters: richClusters, colors: palette.colors),
        );
        await _openAtlas(tester);

        expect(canvas, findsOneWidget);
        expect(tester.takeException(), isNull);
      });
    }
  });
}
