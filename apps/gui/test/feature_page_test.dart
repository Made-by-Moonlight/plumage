import 'package:core_bridge/core_bridge.dart';
import 'package:design_system/design_system.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:plumage_gui/feature_page.dart';

import 'samples.dart';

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
        home: FeaturePageScreen(open: () async => (page: page, failure: null)),
      ),
    ),
  );
  await tester.pumpAndSettle();
}

void main() {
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

  testWidgets('the question beside a line shows who answered it', (
    tester,
  ) async {
    await shown(tester, sampleFeaturePage);

    expect(find.textContaining('claude, an agent, for tawny'), findsOneWidget);
    expect(find.textContaining('not the person'), findsOneWidget);
    expect(find.text('Require both (chosen)'), findsOneWidget);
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
          home: FeaturePageScreen(
            open: () async => (
              page: null,
              failure: const FeaturePageFailure(
                problem: FeaturePageProblem.serverUnreachable,
              ),
            ),
          ),
        ),
      ),
    );
    await tester.pumpAndSettle();
    expect(find.text('Cannot reach the server.'), findsOneWidget);
  });
}
