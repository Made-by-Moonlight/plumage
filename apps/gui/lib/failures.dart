import 'package:core_bridge/core_bridge.dart';
import 'package:design_system/design_system.dart';
import 'package:material_ui/material_ui.dart';

String failureMessage(BoardFailure failure) => switch (failure) {
  BoardFailure.badServerUrl => 'The server address is not a valid URL.',
  BoardFailure.runtimeUnavailable =>
    'Plumage could not start its network runtime.',
  BoardFailure.serverUnreachable =>
    'Cannot reach the server. Showing what we saw last.',
  BoardFailure.boardUnavailable =>
    'The server is up but cannot reach its board database.',
  BoardFailure.serverMisbehaved =>
    'The server answered in a way this app does not understand. '
        'One of them may be a newer version.',
};

enum Reaction { answer, moreContext }

String answerFailureMessage(Reaction reaction, AnswerFailure failure) {
  final settledBy = failure.settledBy ?? 'someone';
  final why = switch (failure.problem) {
    AnswerProblem.blank => 'it is empty',
    AnswerProblem.tooLong => 'it is longer than 5,000 characters',
    AnswerProblem.unreadable => 'it holds characters that cannot be kept',
    AnswerProblem.questionGone => 'the server does not know this question',
    AnswerProblem.alreadyAnswered => '$settledBy answered first',
    AnswerProblem.withdrawn =>
      '$settledBy withdrew the question, because it needs no answer',
    AnswerProblem.contextAlreadyWanted =>
      '$settledBy already asked for more context',
    AnswerProblem.contended => 'the item kept changing; send it again',
    AnswerProblem.runtimeUnavailable =>
      'Plumage could not start its network runtime',
    AnswerProblem.serverUnreachable =>
      'the server cannot be reached; send it again once it can',
    AnswerProblem.boardUnavailable =>
      'the server cannot reach its board database; send it again later',
    AnswerProblem.serverMisbehaved =>
      'the server answered in a way this app does not understand',
  };
  return switch (reaction) {
    Reaction.answer => 'Your answer was not sent: $why.',
    Reaction.moreContext => 'Your request for more context was not sent: $why.',
  };
}

class FailureBanner extends StatelessWidget {
  const FailureBanner({super.key, required this.message});

  final String message;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    return Semantics(
      liveRegion: true,
      child: Container(
        width: double.infinity,
        padding: const EdgeInsets.symmetric(horizontal: 16, vertical: 12),
        decoration: BoxDecoration(
          color: colors.panel,
          border: Border.all(color: colors.attention),
          borderRadius: BorderRadius.circular(8),
        ),
        child: Text(message, style: TextStyle(color: colors.text)),
      ),
    );
  }
}
