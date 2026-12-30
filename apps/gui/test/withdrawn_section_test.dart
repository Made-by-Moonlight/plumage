import 'package:core_bridge/core_bridge.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:plumage_gui/work_screen.dart';

import 'samples.dart';

const withdrawnCard = CardDto(
  name: 'old-idea',
  title: 'An idea nobody wants',
  subtitle: 'unused',
  kind: CardKind.work,
  level: CardLevel.standard,
  priority: false,
  status: CardStatus.open,
  when: 'withdrawn by kit 2 h ago',
  tags: [],
  withdrawn: true,
  canDelete: true,
  projectSuspended: false,
  linkLines: [],
  chain: [],
);

void main() {
  testWidgets('withdrawn items are listed apart and removed from there', (
    tester,
  ) async {
    tester.view.physicalSize = const Size(1440, 1400);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    final desk = FakeBoardDesk();
    await tester.pumpWidget(
      app(
        boardDesk: desk,
        workView: WorkView.planned,
        board: boardWith(const [], withdrawn: const [withdrawnCard]),
      ),
    );
    await tester.pumpAndSettle();

    expect(find.text('An idea nobody wants'), findsNothing);
    await tester.tap(find.text('Withdrawn (1)'));
    await tester.pumpAndSettle();
    expect(find.text('An idea nobody wants'), findsOneWidget);

    await tester.tap(find.text('Remove'));
    await tester.pumpAndSettle();
    expect(desk.calls, contains('delete old-idea'));
  });

  testWidgets('with nothing withdrawn there is no section', (tester) async {
    tester.view.physicalSize = const Size(1440, 1400);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(app(workView: WorkView.planned));
    await tester.pumpAndSettle();

    expect(find.textContaining('Withdrawn ('), findsNothing);
  });
}
