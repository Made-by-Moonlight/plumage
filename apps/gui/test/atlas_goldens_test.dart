import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:design_system/design_system.dart';
import 'package:plumage_gui/clusters_view.dart';
import 'package:plumage_gui/rail.dart';

import 'pictures.dart';
import 'samples.dart';

Future<void> _show(
  WidgetTester tester,
  PlumageColors colors,
  String view,
) async {
  await tester.pumpWidget(
    app(
      clusters: showcaseClusters,
      board: showcaseBoard,
      colors: colors,
      atlasDesk: FakeAtlasDesk(
        clustersData: showcaseClusters,
        focusData: showcaseFocus,
        lineageData: showcaseLineage,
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
  await tester.runAsync(() async {
    for (final one in find.byType(Image).evaluate()) {
      await precacheImage((one.widget as Image).image, one);
    }
  });
  await tester.pump();
  if (view == 'Clusters') {
    final canvas = find.byKey(const Key('atlas-clusters-canvas'));
    final rect = tester.getRect(canvas);
    final viewport = ClustersViewport(
      size: rect.size,
      zoom: 1.0,
      pan: Offset.zero,
    );
    final plume = ClustersLayout.compute(showcaseClusters)
        .plumeForName('ethan-tawny')!;
    await tester.tapAt(rect.topLeft + viewport.worldToScreen(plume.center));
    await tester.pumpAndSettle();
  }
}

void main() {
  const size = Size(1440, 900);
  screen('Atlas', size, (tester, colors) => _show(tester, colors, 'Clusters'));
  screen(
    'AtlasFocus',
    size,
    (tester, colors) => _show(tester, colors, 'Focus'),
  );
  screen(
    'AtlasLineage',
    size,
    (tester, colors) => _show(tester, colors, 'Lineage'),
  );
}
