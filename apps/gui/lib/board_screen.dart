import 'package:core_bridge/core_bridge.dart';
import 'package:design_system/design_system.dart';
import 'package:material_ui/material_ui.dart';

import 'failures.dart';

class BoardScreen extends StatelessWidget {
  const BoardScreen({
    super.key,
    required this.board,
    required this.failure,
    required this.offer,
    required this.onOpenQuestion,
  });

  final BoardDto? board;
  final BoardFailure? failure;
  final StartOffer offer;
  final ValueChanged<String> onOpenQuestion;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    final shown = board;
    final problem = failure;
    return LayoutBuilder(
      builder: (context, space) => Padding(
        padding: const EdgeInsets.all(20),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            if (BoardNotice.isNeeded(problem, offer)) ...[
              BoardNotice(failure: problem, offer: offer),
              const SizedBox(height: 20),
            ],
            if (shown == null)
              Expanded(
                child: Center(
                  child: Text(
                    problem == null ? 'Loading the board…' : '',
                    style: TextStyle(color: colors.textMuted),
                  ),
                ),
              )
            else ...[
              if (shown.waiting.cards.isNotEmpty) ...[
                ConstrainedBox(
                  constraints: BoxConstraints(maxHeight: space.maxHeight / 3),
                  child: WaitingSection(
                    waiting: shown.waiting,
                    onOpenQuestion: onOpenQuestion,
                  ),
                ),
                const SizedBox(height: 20),
              ],
              Expanded(child: BoardColumns(board: shown)),
            ],
          ],
        ),
      ),
    );
  }
}

class WaitingSection extends StatelessWidget {
  const WaitingSection({
    super.key,
    required this.waiting,
    required this.onOpenQuestion,
  });

  final ColumnDto waiting;
  final ValueChanged<String> onOpenQuestion;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    return Column(
      mainAxisSize: MainAxisSize.min,
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        ColumnHeading(column: waiting, color: colors.waiting),
        const SizedBox(height: 10),
        Flexible(
          child: ListView.separated(
            shrinkWrap: true,
            itemCount: waiting.cards.length,
            separatorBuilder: (_, _) => const SizedBox(height: 8),
            itemBuilder: (_, index) {
              final card = waiting.cards[index];
              final question = card.questionId;
              return WaitingRow(
                card: card,
                onTap: question == null ? null : () => onOpenQuestion(question),
              );
            },
          ),
        ),
      ],
    );
  }
}

class WaitingRow extends StatelessWidget {
  const WaitingRow({super.key, required this.card, required this.onTap});

  final CardDto card;
  final VoidCallback? onTap;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    return Semantics(
      button: true,
      child: Material(
        color: colors.attention.withValues(alpha: 0.09),
        shape: RoundedRectangleBorder(
          side: BorderSide(color: colors.attention.withValues(alpha: 0.4)),
          borderRadius: BorderRadius.circular(12),
        ),
        clipBehavior: Clip.antiAlias,
        child: InkWell(
          focusColor: colors.accent.withValues(alpha: 0.25),
          onTap: onTap,
          child: Padding(
            padding: const EdgeInsets.symmetric(horizontal: 14, vertical: 10),
            child: Row(
              children: [
                const QuestionMark(label: 'Open question'),
                const SizedBox(width: 12),
                Expanded(
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      Text(
                        card.name,
                        style: TextStyle(
                          color: colors.text,
                          fontFamily: 'monospace',
                          fontWeight: FontWeight.w600,
                        ),
                      ),
                      const SizedBox(height: 2),
                      Text(
                        card.subtitle,
                        maxLines: 2,
                        overflow: TextOverflow.ellipsis,
                        style: TextStyle(color: colors.attention),
                      ),
                    ],
                  ),
                ),
                const SizedBox(width: 12),
                Text(
                  card.when,
                  style: TextStyle(color: colors.textMuted, fontSize: 13),
                ),
              ],
            ),
          ),
        ),
      ),
    );
  }
}

class ColumnHeading extends StatelessWidget {
  const ColumnHeading({super.key, required this.column, required this.color});

  final ColumnDto column;
  final Color color;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    return Wrap(
      spacing: 8,
      children: [
        Text(
          column.heading,
          style: TextStyle(
            color: color,
            fontSize: 14,
            fontWeight: FontWeight.w600,
          ),
        ),
        Text(
          '${column.cards.length}',
          style: TextStyle(color: colors.textMuted, fontSize: 14),
        ),
      ],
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
        ColumnHeading(column: column, color: colors.text),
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
      CardStatus.open || CardStatus.waiting => colors.textMuted,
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
