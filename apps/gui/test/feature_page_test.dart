import 'dart:typed_data';

import 'package:core_bridge/core_bridge.dart';
import 'package:design_system/design_system.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';
import 'package:plumage_gui/feature_page.dart';
import 'package:plumage_gui/work_screen.dart';

import 'pictures.dart';
import 'design_samples.dart';
import 'samples.dart';

int closed = 0;

Future<void> shown(
  WidgetTester tester,
  FeaturePageDto page, {
  PlumageColors colors = PlumageColors.night,
}) async {
  tester.view.physicalSize = const Size(1440, 1200);
  tester.view.devicePixelRatio = 1;
  addTearDown(tester.view.reset);
  await tester.pumpWidget(
    PlumageTheme(
      colors: colors,
      child: MaterialApp(
        theme: ThemeData(brightness: colors.brightness),
        home: Scaffold(
          body: FeaturePageScreen(
            open: () async => (page: page, failure: null),
            onClose: () => closed += 1,
          ),
        ),
      ),
    ),
  );
  await tester.pumpAndSettle();
}

void main() {
  setUpAll(loadFonts);

  testWidgets('a feature says what it is, why, and what changed its spec', (
    tester,
  ) async {
    await shown(tester, sampleFeaturePage);

    expect(find.text('Idle tickets on the board'), findsOneWidget);
    expect(
      find.text('The board lists only work that is really open.'),
      findsOneWidget,
    );
    expect(
      find.text('Half of the 17 open tickets were withdrawn.'),
      findsOneWidget,
    );
    expect(find.text('changed by 2'), findsOneWidget);
    expect(find.text('added by 2'), findsOneWidget);
    expect(find.text('agreed at the start'), findsOneWidget);
    expect(find.text('Withdrawn work is not open.'), findsOneWidget);
    expect(find.text('Withdrawn work is not listed.'), findsOneWidget);
    expect(find.textContaining('Built differently'), findsOneWidget);
    expect(find.text('Left out on purpose'), findsOneWidget);
  });

  testWidgets('the spec views share a row and are as wide as their words', (
    tester,
  ) async {
    await shown(tester, sampleFeaturePage);

    final labels = ['What changed', 'As it is now', 'As first agreed'];
    final rows = {
      for (final label in labels)
        tester
            .getTopLeft(
              find.ancestor(
                of: find.text(label),
                matching: find.byType(ViewTab),
              ),
            )
            .dy,
    };
    expect(rows, hasLength(1));
    for (final label in labels) {
      final tab = find.ancestor(
        of: find.text(label),
        matching: find.byType(ViewTab),
      );
      expect(tester.getSize(tab).width, lessThan(200));
      expect(tester.getSize(tab).height, 44);
      expect(
        tester.getSize(tab).width,
        tester
                .getSize(
                  find.descendant(
                    of: find.ancestor(
                      of: find.text(label),
                      matching: find.byType(ViewTab),
                    ),
                    matching: find.byType(Text),
                  ),
                )
                .width +
            32,
      );
    }
  });

  testWidgets(
    'left out rows say which mark decided them, and days are marked',
    (tester) async {
      await shown(tester, designFeaturePage());

      expect(find.text('decided in 3'), findsOneWidget);
      expect(find.text('decided in 4'), findsOneWidget);
      expect(find.text('Sat'), findsOneWidget);
      expect(find.text('waiting for you'), findsNothing);
      expect(find.text('added by 3, widened by 4'), findsOneWidget);
    },
  );

  testWidgets('the question beside a line shows who answered it', (
    tester,
  ) async {
    await shown(tester, sampleFeaturePage);

    expect(find.textContaining('claude, an agent, for tawny'), findsOneWidget);
    expect(find.textContaining('not the person'), findsOneWidget);
    expect(find.text('Require both'), findsOneWidget);
    expect(find.textContaining('(chosen)'), findsNothing);
  });

  testWidgets('choosing a line opens its cause, and the reverse', (
    tester,
  ) async {
    await shown(tester, sampleFeaturePage);

    await tester.tap(find.text('Every ticket gives its reason.').first);
    await tester.pumpAndSettle();
    expect(find.text('Withdrawn work leaves the open list.'), findsOneWidget);
    expect(find.text('Two cases still show nothing.'), findsNothing);

    await tester.tap(
      find.text('Should tickets with no repo give a reason too?'),
    );
    await tester.pumpAndSettle();
    expect(find.text('Two cases still show nothing.'), findsOneWidget);
  });

  testWidgets('the spec is shown as first agreed or as it is now', (
    tester,
  ) async {
    await shown(tester, sampleFeaturePage);

    await tester.tap(find.text('As first agreed'));
    await tester.pumpAndSettle();
    expect(find.text('Withdrawn work is not open.'), findsOneWidget);
    expect(find.text('Withdrawn work is not listed.'), findsNothing);
    expect(find.text('Work with no repo says so.'), findsNothing);
    expect(find.text('Left out on purpose'), findsNothing);

    await tester.tap(find.text('As it is now'));
    await tester.pumpAndSettle();
    expect(find.text('Withdrawn work is not listed.'), findsOneWidget);
    expect(find.text('Withdrawn work is not open.'), findsNothing);
  });

  testWidgets('work from before specs says so', (tester) async {
    await shown(
      tester,
      FeaturePageDto(
        name: 'old',
        title: 'Old work',
        stretches: const [],
        began: '2026-12-25 11:47',
        events: const [],
        lines: const [],
        leftOut: const [],
        days: const [],
        hasSpec: false,
      ),
    );

    expect(find.textContaining('before specs were kept'), findsOneWidget);
  });

  testWidgets('it draws in every theme without overflowing', (tester) async {
    for (final colors in [
      PlumageColors.night,
      PlumageColors.daylight,
      PlumageColors.tawny,
      PlumageColors.snowy,
      PlumageColors.kingfisher,
    ]) {
      await shown(tester, sampleFeaturePage, colors: colors);
      expect(tester.takeException(), isNull);
    }
  });

  testWidgets('a feature that cannot be loaded says why', (tester) async {
    await tester.pumpWidget(
      PlumageTheme(
        colors: PlumageColors.night,
        child: MaterialApp(
          home: Scaffold(
            body: FeaturePageScreen(
              onClose: () {},
              open: () async => (
                page: null,
                failure: const FeaturePageFailure(
                  problem: FeaturePageProblem.serverUnreachable,
                ),
              ),
            ),
          ),
        ),
      ),
    );
    await tester.pumpAndSettle();
    expect(find.text('Cannot reach the server.'), findsOneWidget);
  });

  testWidgets(
    'as first agreed, a rewritten line says it was agreed at the start',
    (tester) async {
      await shown(tester, sampleFeaturePage);

      await tester.tap(find.text('As first agreed'));
      await tester.pumpAndSettle();
      expect(find.text('agreed at the start'), findsWidgets);
      expect(find.textContaining('changed by'), findsNothing);
    },
  );

  test('a line added and then changed says both', () {
    final both = FeatureLineDto(
      first: 'a',
      now: 'b',
      agreedAtStart: false,
      addedBy: 3,
      changedBy: 4,
      causedBy: Uint32List.fromList([3, 4]),
    );
    expect(originWords(both, SpecView.changed), 'added by 3, widened by 4');
    expect(causeOf(both, SpecView.changed), 4);
  });

  testWidgets('the timeline spans the page and its steps are said in words', (
    tester,
  ) async {
    await shown(tester, sampleFeaturePage);

    final timeline = tester.getSize(find.byType(FeatureTimeline));
    expect(timeline.width, greaterThan(1200));
    expect(find.text('waiting'), findsNothing);
    expect(find.byType(Tooltip), findsWidgets);
  });

  testWidgets('every control can be reached and used from the keyboard', (
    tester,
  ) async {
    await shown(tester, sampleFeaturePage);

    await tester.sendKeyEvent(LogicalKeyboardKey.tab);
    await tester.pump();
    expect(FocusManager.instance.primaryFocus, isNotNull);
    await tester.sendKeyEvent(LogicalKeyboardKey.enter);
    await tester.pump();
    expect(closed, greaterThan(0));
  });

  testWidgets('All work goes back', (tester) async {
    closed = 0;
    await shown(tester, sampleFeaturePage);
    await tester.tap(find.text('All work'));
    expect(closed, 1);
  });
}
