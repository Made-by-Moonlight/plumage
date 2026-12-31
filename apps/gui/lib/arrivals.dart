import 'package:core_bridge/core_bridge.dart';

Iterable<QuestionDto> awaitingPerson(QuestionsDto questions) => questions.open
    .where((question) => question.stage == QuestionStage.awaitsPerson);

Set<String> waitingQuestionIds(QuestionsDto questions) => {
  for (final question in awaitingPerson(questions)) question.id,
};

List<QuestionDto> newlyArrived(Set<String>? seen, QuestionsDto questions) {
  if (seen == null) {
    return const [];
  }
  return [
    for (final question in awaitingPerson(questions))
      if (!seen.contains(question.id)) question,
  ];
}
