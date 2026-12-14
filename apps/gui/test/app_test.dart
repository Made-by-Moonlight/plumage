import 'package:flutter_test/flutter_test.dart';
import 'package:plumage_gui/main.dart';

void main() {
  testWidgets('shows the app name', (tester) async {
    await tester.pumpWidget(const PlumageApp());

    expect(find.text('Plumage'), findsOneWidget);
  });
}
