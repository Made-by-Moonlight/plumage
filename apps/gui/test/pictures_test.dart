import 'dart:typed_data';

import 'package:material_ui/material_ui.dart';
import 'package:flutter_test/flutter_test.dart';

import 'pictures.dart';

Widget words(String text, {String? family, Color color = Colors.white}) =>
    Directionality(
      textDirection: TextDirection.ltr,
      child: ColoredBox(
        color: Colors.black,
        child: Text(
          text,
          style: TextStyle(fontFamily: family, color: color),
        ),
      ),
    );

void main() {
  setUpAll(loadFonts);

  Future<void> show(WidgetTester tester, Widget widget) async {
    tester.view.physicalSize = const Size(200, 100);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(widget);
  }

  Future<Uint8List> pictureOf(WidgetTester tester, Widget widget) async {
    await show(tester, widget);
    return drawn(tester);
  }

  testWidgets('a picture with text in a font nothing loaded is refused', (
    tester,
  ) async {
    await show(tester, words('Sign it off'));
    await expectLater(drawn(tester), throwsA(isA<MissingLetters>()));
  });

  testWidgets('a picture with a letter its font lacks is refused', (
    tester,
  ) async {
    await show(tester, words('日本', family: 'Roboto'));
    await expectLater(drawn(tester), throwsA(isA<MissingLetters>()));
  });

  testWidgets('a picture whose words are all in a loaded font is drawn', (
    tester,
  ) async {
    final png = await pictureOf(tester, words('Sign it off', family: 'Roboto'));
    expect(png, isNotEmpty);
  });

  testWidgets('a changed picture is told apart from the kept one', (
    tester,
  ) async {
    final kept = await pictureOf(tester, words('Merge', family: 'Roboto'));
    final same = await pictureOf(tester, words('Merge', family: 'Roboto'));
    final changed = await pictureOf(
      tester,
      words('Merge gates', family: 'Roboto', color: Colors.red),
    );
    expect(await tester.runAsync(() => difference(kept, same)), isNull);
    expect(await tester.runAsync(() => difference(kept, changed)), isNotNull);
  });

  testWidgets('a picture of another size is told apart from the kept one', (
    tester,
  ) async {
    final small = await pictureOf(tester, words('Merge', family: 'Roboto'));
    tester.view.physicalSize = const Size(300, 100);
    await tester.pumpWidget(words('Merge', family: 'Roboto'));
    final wide = await drawn(tester);
    final told = await tester.runAsync(() => difference(small, wide));
    expect(told, contains('200x100'));
  });

  testWidgets('a screen that changed fails the comparison with how to redraw', (
    tester,
  ) async {
    final now = await pictureOf(tester, words('Changed', family: 'Roboto'));
    await expectLater(
      keepOrCompare(tester, 'UnderWay', now),
      throwsA(
        isA<TestFailure>().having(
          (one) => one.message,
          'message',
          allOf(contains('UnderWay changed'), contains('just gui screens')),
        ),
      ),
    );
  }, skip: drawing || !comparesHere);

  testWidgets('a screen with no kept picture fails and says how to draw it', (
    tester,
  ) async {
    final now = await pictureOf(tester, words('Changed', family: 'Roboto'));
    await expectLater(
      keepOrCompare(tester, 'NoSuchScreen', now),
      throwsA(
        isA<TestFailure>().having(
          (one) => one.message,
          'message',
          contains('just gui screens NoSuchScreen'),
        ),
      ),
    );
  }, skip: drawing || !comparesHere);
}
