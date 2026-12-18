import 'package:flutter_test/flutter_test.dart';
import 'package:plumage_gui/design_screen.dart';

void main() {
  test('a reason reads as one sentence after its label', () {
    expect(
      reasonWords('This fixes dropped names', ['One sentence.', 'A flag.']),
      'Why: This fixes dropped names. Also considered: One sentence; A flag.',
    );
  });

  test('no reason leaves only what was considered', () {
    expect(reasonWords(null, ['A flag']), 'Also considered: A flag.');
    expect(reasonWords('  ', []), '');
  });
}
