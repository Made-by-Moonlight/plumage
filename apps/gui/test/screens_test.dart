import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:plumage_gui/work_screen.dart';

import 'design_samples.dart';
import 'pictures.dart';
import 'samples.dart';

void main() {
  screen('UnderWay', const Size(1440, 1000), (tester, colors) async {
    await tester.pumpWidget(
      app(
        underWay: underWayDesign,
        workView: WorkView.underWay,
        colors: colors,
      ),
    );
    await tester.pumpAndSettle();
  });

  screen('Feature', const Size(1440, 1120), (tester, colors) async {
    await tester.pumpWidget(
      app(
        underWay: underWayDesign,
        workView: WorkView.underWay,
        colors: colors,
      ),
    );
    await tester.pumpAndSettle();
    await tester.tap(find.text('Withdrawn section on the board'));
    await tester.pumpAndSettle();
  });
}
