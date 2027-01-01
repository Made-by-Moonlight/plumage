import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:plumage_gui/work_screen.dart';

import 'design_samples.dart';
import 'pictures.dart';
import 'samples.dart';

void main() {
  setUpAll(() => loadFontsWith(textRobotoFile));

  testWidgets('a decided thread shows its first message under the pinned box', (
    tester,
  ) async {
    tester.view.physicalSize = const Size(1440, 900);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(
      app(
        designSignOffs: 1,
        underWay: underWayDesign,
        workView: WorkView.underWay,
        boardDesk: FakeBoardDesk(
          featurePage: featureTalkDesign(TalkState.settled),
        ),
      ),
    );
    await tester.pumpAndSettle();
    await tester.tap(find.text('Withdrawn section on the board'));
    await tester.pumpAndSettle();

    final pin = tester.getRect(find.byKey(const Key('talk-pin')));
    final lines = tester.getRect(find.byKey(const Key('talk-lines')));
    final clock = tester.getRect(find.text('09:14'));
    expect(clock.top, greaterThanOrEqualTo(lines.top));
    expect(clock.top - pin.bottom, closeTo(23, 4));
  });

  for (final (name, state) in [
    ('FeatureTalk', TalkState.talking),
    ('FeatureTalk-just-asked', TalkState.asked),
    ('FeatureTalk-decided', TalkState.settled),
    ('FeatureTalk-given-back', TalkState.givenBack),
    ('FeatureTalk-approval', TalkState.approval),
    ('FeatureTalk-nothing-waiting', TalkState.quiet),
  ]) {
    screen(name, const Size(1440, 900), (tester, colors) async {
      await tester.pumpWidget(
        app(
          designSignOffs: 1,
          underWay: underWayDesign,
          workView: WorkView.underWay,
          boardDesk: FakeBoardDesk(featurePage: featureTalkDesign(state)),
          colors: colors,
        ),
      );
      await tester.pumpAndSettle();
      await tester.tap(find.text('Withdrawn section on the board'));
      await tester.pumpAndSettle();
    }, fonts: () => loadFontsWith(textRobotoFile));
  }
}
