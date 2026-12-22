import 'dart:io';
import 'dart:ui' as ui;

import 'package:flutter/rendering.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:design_system/design_system.dart';
import 'package:plumage_gui/clusters_view.dart';
import 'package:plumage_gui/rail.dart';

import 'samples.dart';

Future<void> _show(WidgetTester tester, String view) async {
  tester.view.physicalSize = const Size(1440, 900);
  tester.view.devicePixelRatio = 1;
  addTearDown(tester.view.reset);
  await tester.pumpWidget(
    RepaintBoundary(
      child: app(
        clusters: showcaseClusters,
        board: showcaseBoard,
        design: designWith([rotateThread()]),
        colors: PlumageColors.night,
        atlasDesk: FakeAtlasDesk(
          clustersData: showcaseClusters,
          focusData: showcaseFocus,
          lineageData: showcaseLineage,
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

Future<void> _loadGeologica() async {
  final font = FontLoader('Roboto')
    ..addFont(
      File('test/fonts/Geologica.ttf').readAsBytes().then(ByteData.sublistView),
    );
  await font.load();
}

void main() {
  setUpAll(_loadGeologica);
  for (final view in ['Clusters', 'Focus', 'Lineage']) {
    testWidgets('renders the Atlas $view view on Nightjar at 1440x900', (
      tester,
    ) async {
      await _show(tester, view);
      final boundary = tester.renderObject<RenderRepaintBoundary>(
        find.byType(RepaintBoundary).first,
      );
      final bytes = await tester.runAsync(() async {
        final image = await boundary.toImage();
        final data = await image.toByteData(format: ui.ImageByteFormat.png);
        return data!.buffer.asUint8List();
      });
      File('test/goldens/atlas_${view.toLowerCase()}.png')
        ..createSync(recursive: true)
        ..writeAsBytesSync(bytes!);
      expect(bytes.length, greaterThan(1000));
    });
  }
}
