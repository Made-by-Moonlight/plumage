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

class StartOffer {
  const StartOffer({
    required this.server,
    required this.isStarting,
    required this.failure,
    required this.onStart,
  });

  final ServerHere server;
  final bool isStarting;
  final String? failure;
  final VoidCallback onStart;
}

class BoardNotice extends StatelessWidget {
  const BoardNotice({super.key, required this.failure, required this.offer});

  final BoardFailure? failure;
  final StartOffer offer;

  static bool isNeeded(BoardFailure? failure, StartOffer offer) =>
      failure != null || offer.failure != null;

  String message() {
    final problem = failure;
    final notStarted = offer.failure;
    if (offer.isStarting) {
      return 'Starting Plumage…';
    }
    if (notStarted != null) {
      return 'Plumage did not start: $notStarted';
    }
    if (problem == null) {
      return '';
    }
    if (problem != BoardFailure.serverUnreachable) {
      return failureMessage(problem);
    }
    return switch (offer.server) {
      ServerHere.unknown => failureMessage(problem),
      ServerHere.stopped => 'Plumage is not running on this machine.',
      ServerHere.running =>
        'The server on this machine is running but does not answer yet.',
    };
  }

  bool get canStart =>
      offer.failure != null ||
      failure == BoardFailure.serverUnreachable &&
          offer.server == ServerHere.stopped;

  @override
  Widget build(BuildContext context) => FailureBanner(
    message: message(),
    action: offer.isStarting || !canStart
        ? null
        : FilledButton(
            onPressed: offer.onStart,
            child: const Text('Start Plumage'),
          ),
  );
}

class FailureBanner extends StatelessWidget {
  const FailureBanner({super.key, required this.message, this.action});

  final String message;
  final Widget? action;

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
        child: Row(
          children: [
            Expanded(
              child: Text(message, style: TextStyle(color: colors.text)),
            ),
            if (action case final action?) ...[
              const SizedBox(width: 16),
              action,
            ],
          ],
        ),
      ),
    );
  }
}

BoardFailure boardFailureOfUnderWay(UnderWayProblem problem) =>
    switch (problem) {
      UnderWayProblem.runtimeUnavailable => BoardFailure.runtimeUnavailable,
      UnderWayProblem.serverUnreachable => BoardFailure.serverUnreachable,
      UnderWayProblem.boardUnavailable => BoardFailure.boardUnavailable,
      UnderWayProblem.serverMisbehaved => BoardFailure.serverMisbehaved,
    };
