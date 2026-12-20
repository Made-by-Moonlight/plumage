import 'package:core_bridge/core_bridge.dart';

Set<String> waitingQuestionIds(DesignDto design) => {
  for (final thread in design.threads)
    for (final question in thread.openQuestions)
      if (question.stage == QuestionStage.awaitsPerson) question.id,
};

List<QuestionDto> newlyArrived(Set<String>? seen, DesignDto design) {
  if (seen == null) {
    return const [];
  }
  return [
    for (final thread in design.threads)
      for (final question in thread.openQuestions)
        if (question.stage == QuestionStage.awaitsPerson &&
            !seen.contains(question.id))
          question,
  ];
}
