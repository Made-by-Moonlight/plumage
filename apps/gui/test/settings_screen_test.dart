import 'package:core_bridge/core_bridge.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:plumage_gui/rail.dart';
import 'package:plumage_gui/settings_screen.dart';

import 'samples.dart';

Future<void> openSettings(WidgetTester tester, FakePricesDesk desk) async {
  await tester.pumpWidget(app(pricesDesk: desk));
  await tester.tap(
    find.byWidgetPredicate(
      (one) => one is RailLink && one.section == Section.settings,
    ),
  );
  await tester.pumpAndSettle();
  await tester.tap(find.text('Prices'));
  await tester.pumpAndSettle();
}

void main() {
  testWidgets('changes the theme from Settings', (tester) async {
    await tester.pumpWidget(app(pricesDesk: FakePricesDesk()));
    await tester.tap(
      find.byWidgetPredicate(
        (one) => one is RailLink && one.section == Section.settings,
      ),
    );
    await tester.pumpAndSettle();
    expect(find.text('In use'), findsOneWidget);
    await tester.tap(find.byKey(const Key('theme-daylight')));
    await tester.pumpAndSettle();
    expect(find.text('Dove'), findsOneWidget);
    expect(find.text('In use'), findsOneWidget);
  });

  test('tells a price in words, leaving out a kind of token with no price', () {
    expect(
      priceWords(FakePricesDesk.sonnet),
      'in \$2.00 · out \$10.00 · cache read \$0.10',
    );
    expect(tableDate(const []), isNull);
    expect(
      tableDate([
        FakePricesDesk.sonnet,
        const PriceDto(
          model: 'm',
          input: '1.00',
          output: '2.00',
          setOn: '2026-12-01',
        ),
      ]),
      '2026-12-01',
    );
  });

  testWidgets('shows each model price with when it was set', (tester) async {
    await openSettings(tester, FakePricesDesk());

    expect(find.text('Plumes on this computer'), findsOneWidget);

    expect(find.text('claude-sonnet-5-5'), findsOneWidget);
    expect(
      find.text(
        'in \$2.00 · out \$10.00 · cache read \$0.10 per million tokens',
      ),
      findsOneWidget,
    );
    expect(find.text('set 2026-11-03'), findsOneWidget);
    expect(find.text('Price table updated 2026-11-03'), findsOneWidget);
    expect(
      find.textContaining('Item costs recompute when you change it.'),
      findsOneWidget,
    );
  });

  testWidgets('changes a price and shows the new one with today as its date', (
    tester,
  ) async {
    final desk = FakePricesDesk();
    await openSettings(tester, desk);

    await tester.tap(find.byKey(const Key('edit-price-claude-sonnet-5-5')));
    await tester.pumpAndSettle();
    await tester.enterText(find.byKey(const Key('price-input')), '3.50');
    await tester.tap(find.byKey(const Key('save-price')));
    await tester.pumpAndSettle();

    expect(desk.sent.single.model, 'claude-sonnet-5-5');
    expect(desk.sent.single.input, '3.50');
    expect(desk.sent.single.output, '10.00');
    expect(find.textContaining('in \$3.50'), findsOneWidget);
    expect(find.text('set 2026-12-20'), findsOneWidget);
  });

  testWidgets('adds a model with no cache prices', (tester) async {
    final desk = FakePricesDesk();
    await openSettings(tester, desk);

    await tester.ensureVisible(find.byKey(const Key('add-price')));
    await tester.tap(find.byKey(const Key('add-price')));
    await tester.pumpAndSettle();
    await tester.enterText(find.byKey(const Key('price-model')), 'gpt');
    await tester.enterText(find.byKey(const Key('price-input')), '1.25');
    await tester.enterText(find.byKey(const Key('price-output')), '10');
    await tester.tap(find.byKey(const Key('save-price')));
    await tester.pumpAndSettle();

    expect(find.text('gpt'), findsOneWidget);
    expect(
      find.text('in \$1.25 · out \$10 per million tokens'),
      findsOneWidget,
    );
  });

  testWidgets('keeps the dialog open and says why a price was refused', (
    tester,
  ) async {
    final desk = FakePricesDesk();
    await openSettings(tester, desk);
    await tester.tap(find.byKey(const Key('edit-price-claude-sonnet-5-5')));
    await tester.pumpAndSettle();
    desk.failure = const PriceFailure(reason: 'the output price: not dollars');
    await tester.tap(find.byKey(const Key('save-price')));
    await tester.pumpAndSettle();

    expect(find.text('the output price: not dollars'), findsOneWidget);
    expect(find.byKey(const Key('save-price')), findsOneWidget);
  });

  testWidgets('says when the prices cannot be read', (tester) async {
    final desk = FakePricesDesk(
      failure: const PriceFailure(reason: 'could not reach the server'),
    );
    await openSettings(tester, desk);

    expect(find.byKey(const Key('prices-failure')), findsOneWidget);
    expect(find.text('could not reach the server'), findsOneWidget);
  });
}
