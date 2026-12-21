import 'package:core_bridge/core_bridge.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:design_system/design_system.dart';
import 'package:plumage_gui/main.dart';
import 'package:plumage_gui/rail.dart';

import 'auth_fixtures.dart';
import 'samples.dart';

Future<void> _show(WidgetTester tester, String view) async {
  tester.view.physicalSize = const Size(1440, 900);
  tester.view.devicePixelRatio = 1;
  addTearDown(tester.view.reset);
  await tester.pumpWidget(
    RepaintBoundary(
      child: app(
        clusters: richClusters,
        colors: PlumageColors.night,
        atlasDesk: FakeAtlasDesk(
          clustersData: richClusters,
          focusData: twoStepFocus,
          lineageData: reworkLineage,
        ),
      ),
    ),
  );
  await tester.tap(
    find.byWidgetPredicate(
      (one) => one is RailLink && one.section == Section.atlas,
    ),
  );
  await tester.pump();
  if (view != 'Clusters') {
    await tester.tap(find.text(view));
  }
  await tester.pumpAndSettle();
}

void main() {
  for (final view in ['Clusters', 'Focus', 'Lineage']) {
    testWidgets('renders the Atlas $view view on Nightjar at 1440x900', (
      tester,
    ) async {
      await _show(tester, view);
      await expectLater(
        find.byType(PlumageApp),
        matchesGoldenFile('goldens/atlas_${view.toLowerCase()}.png'),
      );
    });
  }
}
