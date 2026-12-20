import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:plumage_gui/rail.dart';

import 'samples.dart';

void main() {
  final line = find.byKey(const Key('new-question-line'));
  final openButton = find.descendant(
    of: find.byKey(const Key('new-question-line')),
    matching: find.text('Open'),
  );
  final none = designWith([thread(id: 'greeting')]);
  final asking = designWith([
    thread(id: 'greeting', asked: [first]),
  ]);

  Finder rail(Section section) => find.byWidgetPredicate(
    (one) => one is RailLink && one.section == section,
  );

  Future<void> sized(WidgetTester tester) async {
    tester.view.physicalSize = const Size(1280, 800);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
  }

  testWidgets('shows on the board when a question arrives', (tester) async {
    await sized(tester);
    await tester.pumpWidget(app(design: none));
    expect(line, findsNothing);

    await tester.pumpWidget(app(design: asking));

    expect(line, findsOneWidget);
    expect(find.textContaining('Hello or hi?'), findsWidgets);
    expect(openButton, findsOneWidget);
  });

  testWidgets('shows on the atlas when a question arrives', (tester) async {
    await sized(tester);
    await tester.pumpWidget(app(design: none));
    await tester.tap(rail(Section.atlas));
    await tester.pumpAndSettle();

    await tester.pumpWidget(app(design: asking));

    expect(line, findsOneWidget);
  });

  testWidgets('is not shown on first load', (tester) async {
    await sized(tester);
    await tester.pumpWidget(app(design: asking));

    expect(line, findsNothing);
  });

  testWidgets('is not shown while on design', (tester) async {
    await sized(tester);
    await tester.pumpWidget(app(design: none));
    await tester.tap(rail(Section.design));
    await tester.pumpAndSettle();

    await tester.pumpWidget(app(design: asking));
    expect(line, findsNothing);

    await tester.tap(rail(Section.board));
    await tester.pumpAndSettle();
    expect(line, findsNothing);
  });

  testWidgets('Open goes to the question and the line is gone', (tester) async {
    await sized(tester);
    await tester.pumpWidget(app(design: none));
    await tester.pumpWidget(app(design: asking));

    await tester.tap(openButton);
    await tester.pumpAndSettle();

    expect(line, findsNothing);
    expect(find.text('Hello or hi?'), findsWidgets);
    await tester.tap(rail(Section.board));
    await tester.pumpAndSettle();
    expect(line, findsNothing);
  });

  testWidgets('dismiss removes the line and it stays gone', (tester) async {
    await sized(tester);
    await tester.pumpWidget(app(design: none));
    await tester.pumpWidget(app(design: asking));

    await tester.tap(find.byTooltip('Dismiss'));
    await tester.pumpAndSettle();
    expect(line, findsNothing);

    await tester.pumpWidget(app(design: asking));
    expect(line, findsNothing);
  });

  testWidgets('the line goes once the question is answered', (tester) async {
    await sized(tester);
    await tester.pumpWidget(app(design: none));
    await tester.pumpWidget(app(design: asking));

    await tester.pumpWidget(app(design: none));

    expect(line, findsNothing);
  });
}
