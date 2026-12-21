import 'package:flutter_test/flutter_test.dart';
import 'package:plumage_gui/arrivals.dart';

import 'samples.dart';

void main() {
  final asking = designWith([
    thread(id: 'greeting', asked: [first, second]),
  ]);

  test('the first load returns none', () {
    expect(newlyArrived(null, asking), isEmpty);
  });

  test('a waiting question not seen before is new', () {
    final arrived = newlyArrived({first.id}, asking);
    expect(arrived.map((one) => one.id), [second.id]);
  });

  test('questions already seen are not returned again', () {
    expect(newlyArrived(waitingQuestionIds(asking), asking), isEmpty);
  });

  test('an answered question is never returned', () {
    final settled = designWith([
      thread(id: 'title', asked: [answered]),
    ]);
    expect(newlyArrived(<String>{}, settled), isEmpty);
    expect(waitingQuestionIds(settled), isEmpty);
  });
}
