import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:plumage_gui/rail.dart';

import 'samples.dart';

const restartWords = 'Plumage 0.9.0 is installed. Restart the app to use it.';

void main() {
  testWidgets(
    'offers to restart into a new version and stays open until asked',
    (tester) async {
      final desk = FakeUpdatesDesk(
        last: 'Plumage 0.9.0 was installed',
        restartWords: restartWords,
      );
      await tester.pumpWidget(app(updatesDesk: desk));
      await tester.pumpAndSettle();
      expect(find.text(restartWords), findsOneWidget);
      expect(desk.restarts, 0);
      await tester.pump(const Duration(minutes: 6));
      expect(find.byKey(const Key('restart-line')), findsOneWidget);
      expect(desk.restarts, 0);

      desk.refusal = 'this app was not installed by Homebrew';
      await tester.tap(find.byKey(const Key('restart-app')));
      await tester.pumpAndSettle();
      expect(desk.restarts, 1);
      expect(
        find.text('$restartWords this app was not installed by Homebrew'),
        findsOneWidget,
      );
    },
  );

  testWidgets('shows no offer while this is the newest version', (
    tester,
  ) async {
    await tester.pumpWidget(app(updatesDesk: FakeUpdatesDesk()));
    await tester.pumpAndSettle();
    expect(find.byKey(const Key('restart-line')), findsNothing);
  });

  testWidgets(
    'turns automatic updates off in Settings and says what came of the last',
    (tester) async {
      final desk = FakeUpdatesDesk(
        last:
            'Plumage 0.9.0 did not come up, so 0.8.2 was put back with the '
            'board as it was: the board server did not answer within 90 seconds',
      );
      await tester.pumpWidget(app(updatesDesk: desk));
      await tester.tap(
        find.byWidgetPredicate(
          (one) => one is RailLink && one.section == Section.settings,
        ),
      );
      await tester.pumpAndSettle();
      await tester.tap(find.text('Updates'));
      await tester.pumpAndSettle();
      expect(find.text('Install updates by itself'), findsOneWidget);
      expect(find.textContaining('0.8.2 was put back'), findsOneWidget);
      await tester.tap(find.byKey(const Key('updates-switch')));
      await tester.pumpAndSettle();
      expect(desk.isOn, isFalse);

      desk.refusal = 'the update notes could not be written';
      await tester.tap(find.byKey(const Key('updates-switch')));
      await tester.pumpAndSettle();
      expect(desk.isOn, isFalse);
      expect(find.byKey(const Key('updates-failure')), findsOneWidget);
    },
  );
}
