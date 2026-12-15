import 'package:core_bridge/core_bridge.dart';
import 'package:design_system/design_system.dart';
import 'package:material_ui/material_ui.dart';

String failureMessage(BoardFailure failure) => switch (failure) {
  BoardFailure.badServerUrl => 'The server address is not a valid URL.',
  BoardFailure.runtimeUnavailable =>
    'Plumage could not start its network runtime.',
  BoardFailure.serverUnreachable =>
    'Cannot reach the server. Showing the last board we saw.',
  BoardFailure.boardUnavailable =>
    'The server is up but cannot reach its board database.',
  BoardFailure.serverMisbehaved => 'The server answered in a way this app does not understand. It may be a newer version.',
};

class BoardScreen extends StatelessWidget {
  const BoardScreen({
    super.key,
    required this.server,
    required this.board,
    required this.failure,
  });

  final String server;
  final BoardDto? board;
  final BoardFailure? failure;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    final shown = board;
    final problem = failure;
    return Scaffold(
      backgroundColor: colors.bg,
      body: Padding(
        padding: const EdgeInsets.all(32),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            Text(
              'Board',
              style: TextStyle(
                color: colors.text,
                fontSize: 28,
                fontWeight: FontWeight.w600,
              ),
            ),
            const SizedBox(height: 4),
            Text(
              'Plumes choose their own work. $server',
              style: TextStyle(color: colors.textMuted, fontSize: 14),
            ),
            if (problem != null) ...[
              const SizedBox(height: 16),
              FailureBanner(message: failureMessage(problem)),
            ],
            const SizedBox(height: 24),
            Expanded(
              child: shown == null
                  ? Center(
                      child: Text(
                        problem == null ? 'Loading the board…' : '',
                        style: TextStyle(color: colors.textMuted),
                      ),
                    )
                  : BoardColumns(board: shown),
            ),
          ],
        ),
      ),
    );
  }
}

class FailureBanner extends StatelessWidget {
  const FailureBanner({super.key, required this.message});

  final String message;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    return Container(
      width: double.infinity,
      padding: const EdgeInsets.symmetric(horizontal: 16, vertical: 12),
      decoration: BoxDecoration(
        color: colors.panel,
        border: Border.all(color: colors.attention),
        borderRadius: BorderRadius.circular(8),
      ),
      child: Text(message, style: TextStyle(color: colors.text)),
    );
  }
}

class BoardColumns extends StatelessWidget {
  const BoardColumns({super.key, required this.board});

  final BoardDto board;

  @override
  Widget build(BuildContext context) {
    return Row(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        for (final (index, column) in board.columns.indexed) ...[
          if (index > 0) const SizedBox(width: 16),
          Expanded(child: BoardColumn(column: column)),
        ],
      ],
    );
  }
}

class BoardColumn extends StatelessWidget {
  const BoardColumn({super.key, required this.column});

  final ColumnDto column;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Wrap(
          spacing: 8,
          children: [
            Text(
              column.heading,
              style: TextStyle(
                color: colors.text,
                fontSize: 15,
                fontWeight: FontWeight.w600,
              ),
            ),
            Text(
              '${column.cards.length}',
              style: TextStyle(color: colors.textMuted, fontSize: 15),
            ),
          ],
        ),
        const SizedBox(height: 12),
        Expanded(
          child: ListView.separated(
            itemCount: column.cards.length,
            separatorBuilder: (_, _) => const SizedBox(height: 10),
            itemBuilder: (_, index) => BoardCard(card: column.cards[index]),
          ),
        ),
      ],
    );
  }
}

class BoardCard extends StatelessWidget {
  const BoardCard({super.key, required this.card});

  final CardDto card;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    final (shape, kindLabel) = switch (card.kind) {
      CardKind.work => (MarkShape.filledSquare, 'Work item'),
      CardKind.verification => (MarkShape.openSquare, 'Verification item'),
    };
    final holderColor = switch (card.status) {
      CardStatus.inProgress => colors.working,
      CardStatus.done => colors.done,
      CardStatus.open => colors.textMuted,
    };
    return Container(
      padding: const EdgeInsets.all(14),
      decoration: BoxDecoration(
        color: colors.panel,
        border: Border.all(color: colors.line),
        borderRadius: BorderRadius.circular(10),
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Row(
            children: [
              KindMark(shape: shape, label: kindLabel),
              const SizedBox(width: 8),
              Expanded(
                child: Text(
                  card.name,
                  style: TextStyle(
                    color: colors.text,
                    fontFamily: 'monospace',
                    fontWeight: FontWeight.w600,
                  ),
                ),
              ),
            ],
          ),
          const SizedBox(height: 4),
          Text(card.subtitle, style: TextStyle(color: colors.text2)),
          if (card.tags.isNotEmpty) ...[
            const SizedBox(height: 8),
            Wrap(
              spacing: 6,
              runSpacing: 6,
              children: [for (final tag in card.tags) TagChip(tag: tag)],
            ),
          ],
          const SizedBox(height: 8),
          Wrap(
            spacing: 12,
            runSpacing: 2,
            children: [
              Text(
                card.holder ?? 'unclaimed',
                style: TextStyle(color: holderColor, fontSize: 13),
              ),
              Text(
                card.when,
                style: TextStyle(color: colors.textMuted, fontSize: 13),
              ),
            ],
          ),
        ],
      ),
    );
  }
}
