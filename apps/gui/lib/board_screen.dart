import 'dart:async';

import 'package:core_bridge/core_bridge.dart';
import 'package:design_system/design_system.dart';
import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

import 'failures.dart';
import 'item_sheet.dart';
import 'markdown_text.dart';

class BoardScreen extends StatefulWidget {
  const BoardScreen({
    super.key,
    required this.board,
    required this.failure,
    required this.offer,
    required this.onOpenQuestion,
    required this.desk,
    this.isPaused = false,
  });

  final bool isPaused;
  final BoardDto? board;
  final BoardFailure? failure;
  final StartOffer offer;
  final ValueChanged<String> onOpenQuestion;
  final BoardDesk desk;

  @override
  State<BoardScreen> createState() => _BoardScreenState();
}

enum BoardView { columns, decisions }

class _BoardScreenState extends State<BoardScreen> {
  BoardView view = BoardView.columns;
  bool showWithdrawn = false;
  String? selected;

  void select(String name) => setState(() => selected = name);

  void clear() => setState(() => selected = null);

  Set<String>? get chain {
    final name = selected;
    if (name == null) {
      return null;
    }
    final cards = [
      ...?widget.board?.waiting.cards,
      ...?widget.board?.withdrawn.cards,
      for (final column in widget.board?.columns ?? <ColumnDto>[])
        ...column.cards,
    ];
    final card = cards.where((one) => one.name == name).firstOrNull;
    return card == null ? null : {...card.chain, name};
  }

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    final shown = widget.board;
    final problem = widget.failure;
    final offer = widget.offer;
    final desk = widget.desk;
    final marked = chain;
    return Focus(
      canRequestFocus: false,
      onKeyEvent: (_, event) {
        if (event is KeyDownEvent &&
            event.logicalKey == LogicalKeyboardKey.escape &&
            selected != null) {
          clear();
          return KeyEventResult.handled;
        }
        return KeyEventResult.ignored;
      },
      child: LayoutBuilder(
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
                BoardToolbar(
                  view: view,
                  chainOf: selected,
                  withdrawn: shown.withdrawn.cards.length,
                  showWithdrawn: showWithdrawn,
                  onShowWithdrawn: (next) =>
                      setState(() => showWithdrawn = next),
                  onView: (next) => setState(() => view = next),
                  onClear: clear,
                ),
                const SizedBox(height: 16),
                if (view == BoardView.decisions)
                  Expanded(
                    child: DecisionTree(
                      isPaused: widget.isPaused,
                      groups: shown.decisions,
                      chain: marked,
                      selected: selected,
                      onSelect: select,
                      onOpen: (name) => unawaited(
                        showItem(
                          context,
                          desk,
                          name,
                          isPaused: widget.isPaused,
                        ),
                      ),
                    ),
                  )
                else ...[
                  if (shown.waiting.cards.isNotEmpty) ...[
                    ConstrainedBox(
                      constraints: BoxConstraints(
                        maxHeight: space.maxHeight / 3,
                      ),
                      child: WaitingSection(
                        waiting: shown.waiting,
                        chain: marked,
                        onOpenQuestion: widget.onOpenQuestion,
                        onOpen: (name) => unawaited(
                          showItem(
                            context,
                            desk,
                            name,
                            isPaused: widget.isPaused,
                          ),
                        ),
                      ),
                    ),
                    const SizedBox(height: 20),
                  ],
                  Expanded(
                    child: BoardColumns(
                      isPaused: widget.isPaused,
                      board: shown,
                      chain: marked,
                      selected: selected,
                      onSelect: select,
                      onOpen: (name) => unawaited(
                        showItem(
                          context,
                          desk,
                          name,
                          isPaused: widget.isPaused,
                        ),
                      ),
                    ),
                  ),
                  if (showWithdrawn && shown.withdrawn.cards.isNotEmpty) ...[
                    const SizedBox(height: 20),
                    ConstrainedBox(
                      constraints: BoxConstraints(
                        maxHeight: space.maxHeight / 3,
                      ),
                      child: WithdrawnSection(
                        withdrawn: shown.withdrawn,
                        desk: desk,
                        onOpen: (name) =>
                            unawaited(showItem(context, desk, name)),
                      ),
                    ),
                  ],
                ],
              ],
            ],
          ),
        ),
      ),
    );
  }
}

class BoardToolbar extends StatelessWidget {
  const BoardToolbar({
    super.key,
    required this.view,
    required this.chainOf,
    required this.withdrawn,
    required this.showWithdrawn,
    required this.onShowWithdrawn,
    required this.onView,
    required this.onClear,
  });

  final BoardView view;
  final String? chainOf;
  final int withdrawn;
  final bool showWithdrawn;
  final ValueChanged<bool> onShowWithdrawn;
  final ValueChanged<BoardView> onView;
  final VoidCallback onClear;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    final name = chainOf;
    return Wrap(
      spacing: 12,
      runSpacing: 8,
      crossAxisAlignment: WrapCrossAlignment.center,
      children: [
        SegmentedButton<BoardView>(
          segments: const [
            ButtonSegment(value: BoardView.columns, label: Text('Columns')),
            ButtonSegment(
              value: BoardView.decisions,
              label: Text('By decision'),
            ),
          ],
          selected: {view},
          showSelectedIcon: false,
          onSelectionChanged: (chosen) => onView(chosen.first),
        ),
        if (view == BoardView.columns)
          FilterChip(
            label: Text('Withdrawn ($withdrawn)'),
            selected: showWithdrawn,
            onSelected: onShowWithdrawn,
          ),
        if (name != null) ...[
          Text(
            'Chain of $name',
            style: TextStyle(color: colors.accent, fontSize: 13),
          ),
          TextButton(onPressed: onClear, child: const Text('Clear')),
        ],
      ],
    );
  }
}

class ChainDimmed extends StatelessWidget {
  const ChainDimmed({
    super.key,
    required this.chain,
    required this.name,
    required this.child,
  });

  final Set<String>? chain;
  final String name;
  final Widget child;

  @override
  Widget build(BuildContext context) {
    final inChain = chain?.contains(name) ?? true;
    return Opacity(opacity: inChain ? 1 : 0.38, child: child);
  }
}

class ChainKeys extends StatelessWidget {
  const ChainKeys({super.key, required this.onSelect, required this.child});

  final VoidCallback onSelect;
  final Widget child;

  @override
  Widget build(BuildContext context) {
    return Focus(
      canRequestFocus: false,
      onKeyEvent: (_, event) {
        if (event is KeyDownEvent &&
            event.logicalKey == LogicalKeyboardKey.keyC) {
          onSelect();
          return KeyEventResult.handled;
        }
        return KeyEventResult.ignored;
      },
      child: child,
    );
  }
}

class LinkLines extends StatelessWidget {
  const LinkLines({super.key, required this.lines});

  final List<String> lines;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    if (lines.isEmpty) {
      return const SizedBox.shrink();
    }
    return Container(
      margin: const EdgeInsets.only(top: 8),
      padding: const EdgeInsets.only(top: 6),
      decoration: BoxDecoration(
        border: Border(top: BorderSide(color: colors.line)),
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          for (final line in lines)
            Padding(
              padding: const EdgeInsets.only(bottom: 3),
              child: Row(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Icon(Icons.link, size: 12, color: colors.textMuted),
                  const SizedBox(width: 6),
                  Expanded(
                    child: Text(
                      line,
                      style: TextStyle(color: colors.text2, fontSize: 12),
                    ),
                  ),
                ],
              ),
            ),
        ],
      ),
    );
  }
}

class ChainButton extends StatelessWidget {
  const ChainButton({super.key, required this.card, required this.onSelect});

  final CardDto card;
  final VoidCallback onSelect;

  @override
  Widget build(BuildContext context) {
    if (card.chain.length < 2) {
      return const SizedBox.shrink();
    }
    return Align(
      alignment: Alignment.centerLeft,
      child: TextButton(
        onPressed: onSelect,
        style: TextButton.styleFrom(
          visualDensity: VisualDensity.compact,
          padding: const EdgeInsets.symmetric(horizontal: 4),
        ),
        child: Text('Show chain of ${card.name}'),
      ),
    );
  }
}

class WaitingSection extends StatelessWidget {
  const WaitingSection({
    super.key,
    required this.waiting,
    required this.chain,
    required this.onOpenQuestion,
    required this.onOpen,
  });

  final ColumnDto waiting;
  final Set<String>? chain;
  final ValueChanged<String> onOpenQuestion;
  final ValueChanged<String> onOpen;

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
              return ChainDimmed(
                chain: chain,
                name: card.name,
                child: WaitingRow(
                  card: card,
                  onTap: question == null
                      ? () => onOpen(card.name)
                      : () => onOpenQuestion(question),
                ),
              );
            },
          ),
        ),
      ],
    );
  }
}

class WithdrawnSection extends StatefulWidget {
  const WithdrawnSection({
    super.key,
    required this.withdrawn,
    required this.desk,
    required this.onOpen,
  });

  final ColumnDto withdrawn;
  final BoardDesk desk;
  final ValueChanged<String> onOpen;

  @override
  State<WithdrawnSection> createState() => _WithdrawnSectionState();
}

class _WithdrawnSectionState extends State<WithdrawnSection> {
  CurateFailure? failure;
  List<String> attempted = [];

  Future<void> remove(List<String> names) async {
    final refused = await widget.desk.delete(names);
    if (!mounted) {
      return;
    }
    setState(() {
      failure = refused;
      attempted = names;
    });
  }

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    final problem = failure;
    return Column(
      mainAxisSize: MainAxisSize.min,
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        ColumnHeading(column: widget.withdrawn, color: colors.textMuted),
        if (problem != null) ...[
          Text(problem.reason, style: TextStyle(color: colors.attention)),
          if (problem.neededBy.isNotEmpty)
            TextButton(
              onPressed: () =>
                  unawaited(remove([...attempted, ...problem.neededBy])),
              child: Text('Remove it with ${problem.neededBy.join(', ')}'),
            ),
        ],
        const SizedBox(height: 10),
        Flexible(
          child: ListView.separated(
            shrinkWrap: true,
            itemCount: widget.withdrawn.cards.length,
            separatorBuilder: (_, _) => const SizedBox(height: 8),
            itemBuilder: (_, index) {
              final card = widget.withdrawn.cards[index];
              return Row(
                children: [
                  Expanded(
                    child: InkWell(
                      onTap: () => widget.onOpen(card.name),
                      child: Text(
                        '${card.title} — ${card.subtitle}',
                        maxLines: 1,
                        overflow: TextOverflow.ellipsis,
                        style: TextStyle(color: colors.text2),
                      ),
                    ),
                  ),
                  if (card.canDelete)
                    TextButton(
                      onPressed: () => unawaited(remove([card.name])),
                      child: const Text('Remove'),
                    ),
                ],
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
    final pullRequest = card.mergePullRequest;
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
                if (pullRequest == null)
                  const QuestionMark(label: 'Open question')
                else
                  Icon(Icons.call_merge, color: colors.attention, size: 20),
                const SizedBox(width: 12),
                Expanded(
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      Text(
                        card.title,
                        style: TextStyle(
                          color: colors.text,
                          fontFamily: 'monospace',
                          fontWeight: FontWeight.w600,
                        ),
                      ),
                      const SizedBox(height: 2),
                      if (pullRequest == null)
                        Text(
                          card.subtitle,
                          maxLines: 2,
                          overflow: TextOverflow.ellipsis,
                          style: TextStyle(color: colors.attention),
                        )
                      else ...[
                        Text(
                          card.mergeGate == null
                              ? 'Needs a person to merge it: ${card.mergeWhy}'
                              : 'Needs a person to merge it at the gate ${card.mergeGate}: ${card.mergeWhy}',
                          style: TextStyle(color: colors.attention),
                        ),
                        PullRequestLink(url: pullRequest),
                      ],
                      LinkLines(lines: card.linkLines),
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

class PullRequestLink extends StatelessWidget {
  const PullRequestLink({super.key, required this.url});

  final String url;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    final open = LinkOpener.maybeOf(context);
    return InkWell(
      onTap: open == null ? null : () => unawaited(open(url)),
      child: Text(
        url,
        style: TextStyle(
          color: colors.accent,
          decoration: TextDecoration.underline,
        ),
      ),
    );
  }
}

class ColumnHeading extends StatelessWidget {
  const ColumnHeading({
    super.key,
    required this.column,
    required this.color,
    this.isPaused = false,
  });

  final ColumnDto column;
  final Color color;
  final bool isPaused;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    return Wrap(
      spacing: 8,
      children: [
        Text(
          isPaused && column.id == ColumnId.inProgress
              ? 'Paused'
              : column.heading,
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
  const BoardColumns({
    super.key,
    required this.isPaused,
    required this.board,
    required this.chain,
    required this.selected,
    required this.onSelect,
    required this.onOpen,
  });

  final bool isPaused;
  final BoardDto board;
  final Set<String>? chain;
  final String? selected;
  final ValueChanged<String> onSelect;
  final ValueChanged<String> onOpen;

  @override
  Widget build(BuildContext context) {
    final shown = [
      for (final column in board.columns)
        if (column.id != ColumnId.withdrawn) column,
    ];
    return Row(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        for (final (index, column) in shown.indexed) ...[
          if (index > 0) const SizedBox(width: 16),
          Expanded(
            child: BoardColumn(
              isPaused: isPaused,
              column: column,
              chain: chain,
              selected: selected,
              onSelect: onSelect,
              onOpen: onOpen,
            ),
          ),
        ],
      ],
    );
  }
}

class BoardColumn extends StatelessWidget {
  const BoardColumn({
    super.key,
    required this.isPaused,
    required this.column,
    required this.chain,
    required this.selected,
    required this.onSelect,
    required this.onOpen,
  });

  final bool isPaused;
  final ColumnDto column;
  final Set<String>? chain;
  final String? selected;
  final ValueChanged<String> onSelect;
  final ValueChanged<String> onOpen;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        ColumnHeading(column: column, color: colors.text, isPaused: isPaused),
        const SizedBox(height: 12),
        Expanded(
          child: ListView.separated(
            itemCount: column.cards.length,
            separatorBuilder: (_, _) => const SizedBox(height: 10),
            itemBuilder: (_, index) {
              final card = column.cards[index];
              return ChainDimmed(
                chain: chain,
                name: card.name,
                child: ChainKeys(
                  onSelect: () => onSelect(card.name),
                  child: BoardCard(
                    isPaused: isPaused,
                    card: card,
                    selected: selected == card.name,
                    inChain: chain?.contains(card.name) ?? false,
                    onTap: () => onOpen(card.name),
                    onSelect: () => onSelect(card.name),
                  ),
                ),
              );
            },
          ),
        ),
      ],
    );
  }
}

class BoardCard extends StatelessWidget {
  const BoardCard({
    super.key,
    required this.card,
    this.selected = false,
    this.inChain = false,
    this.onTap,
    this.onSelect,
    this.isPaused = false,
  });

  final bool isPaused;
  final CardDto card;
  final bool selected;
  final bool inChain;
  final VoidCallback? onTap;
  final VoidCallback? onSelect;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    final (shape, kindLabel) = switch (card.kind) {
      CardKind.work => (MarkShape.filledSquare, 'Work item'),
      CardKind.verification => (MarkShape.openSquare, 'Verification item'),
    };
    final holderColor = switch (card.status) {
      CardStatus.inProgress => isPaused ? colors.attention : colors.working,
      CardStatus.done => colors.done,
      CardStatus.open || CardStatus.waiting =>
        card.withdrawn ? colors.attention : colors.textMuted,
    };
    final holderName = _stateName(card, isPaused);
    final holderCraft = card.holderCraft;
    final holder = holderCraft == null
        ? holderName
        : '$holderName with $holderCraft';
    return Semantics(
      button: true,
      child: Material(
        color: colors.panel,
        shape: RoundedRectangleBorder(
          side: selected
              ? BorderSide(color: colors.accent, width: 2)
              : inChain
              ? BorderSide(
                  color: colors.accent.withValues(alpha: 0.6),
                  width: 2,
                )
              : BorderSide(color: colors.line),
          borderRadius: BorderRadius.circular(10),
        ),
        clipBehavior: Clip.antiAlias,
        child: InkWell(
          focusColor: colors.accent.withValues(alpha: 0.25),
          onTap: onTap,
          onSecondaryTap: onSelect,
          child: Opacity(
            opacity: card.withdrawn ? 0.6 : 1,
            child: Padding(
              padding: const EdgeInsets.all(14),
              child: CardBody(
                card: card,
                shape: shape,
                kindLabel: kindLabel,
                holder: holder,
                holderColor: holderColor,
                onSelect: onSelect,
              ),
            ),
          ),
        ),
      ),
    );
  }
}

class CardBody extends StatelessWidget {
  const CardBody({
    super.key,
    required this.card,
    required this.shape,
    required this.kindLabel,
    required this.holder,
    required this.holderColor,
    this.onSelect,
  });

  final CardDto card;
  final MarkShape shape;
  final String kindLabel;
  final String holder;
  final Color holderColor;
  final VoidCallback? onSelect;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Row(
          children: [
            KindMark(shape: shape, label: kindLabel),
            const SizedBox(width: 8),
            Expanded(
              child: Text(
                card.title,
                style: TextStyle(
                  color: colors.text,
                  fontFamily: 'monospace',
                  fontWeight: FontWeight.w600,
                ),
              ),
            ),
            if (card.priority) ...[
              const SizedBox(width: 8),
              Container(
                padding: const EdgeInsets.symmetric(horizontal: 7, vertical: 1),
                decoration: BoxDecoration(
                  color: colors.accent.withValues(alpha: 0.14),
                  borderRadius: BorderRadius.circular(999),
                ),
                child: Text(
                  'priority',
                  style: TextStyle(
                    color: colors.accent,
                    fontSize: 11,
                    fontWeight: FontWeight.w600,
                  ),
                ),
              ),
            ],
          ],
        ),
        if (card.subtitle != card.title) ...[
          const SizedBox(height: 4),
          Text(card.subtitle, style: TextStyle(color: colors.text2)),
        ],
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
            Text(holder, style: TextStyle(color: holderColor, fontSize: 13)),
            if (card.level != CardLevel.standard)
              Text(switch (card.level) {
                CardLevel.light => 'light',
                CardLevel.standard => 'standard',
                CardLevel.deep => 'deep',
              }, style: TextStyle(color: colors.textMuted, fontSize: 13)),
            Text(
              card.when,
              style: TextStyle(color: colors.textMuted, fontSize: 13),
            ),
            if (card.waitsSummary case final summary?)
              Text(
                summary,
                style: TextStyle(color: colors.textMuted, fontSize: 13),
              ),
          ],
        ),
        LinkLines(lines: card.linkLines),
        if (onSelect case final select?)
          ChainButton(card: card, onSelect: select),
      ],
    );
  }
}

class DecisionTree extends StatelessWidget {
  const DecisionTree({
    super.key,
    required this.isPaused,
    required this.groups,
    required this.chain,
    required this.selected,
    required this.onSelect,
    required this.onOpen,
  });

  final bool isPaused;
  final List<DecisionGroupDto> groups;
  final Set<String>? chain;
  final String? selected;
  final ValueChanged<String> onSelect;
  final ValueChanged<String> onOpen;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    if (groups.isEmpty) {
      return Text(
        'Nothing on the board yet.',
        style: TextStyle(color: colors.textMuted),
      );
    }
    return ListView.separated(
      itemCount: groups.length,
      separatorBuilder: (_, _) => const SizedBox(height: 12),
      itemBuilder: (_, index) {
        final group = groups[index];
        return Container(
          padding: const EdgeInsets.all(16),
          decoration: BoxDecoration(
            color: colors.panel,
            border: Border.all(color: colors.line),
            borderRadius: BorderRadius.circular(14),
          ),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Row(
                children: [
                  Icon(Icons.diamond, size: 16, color: colors.decision),
                  const SizedBox(width: 10),
                  Expanded(
                    child: Text(
                      group.heading,
                      style: TextStyle(
                        color: colors.text,
                        fontWeight: FontWeight.w600,
                      ),
                    ),
                  ),
                ],
              ),
              const SizedBox(height: 8),
              for (final row in group.rows)
                ChainDimmed(
                  chain: chain,
                  name: row.card.name,
                  child: ChainKeys(
                    onSelect: () => onSelect(row.card.name),
                    child: DecisionRow(
                      isPaused: isPaused,
                      row: row,
                      selected: selected == row.card.name,
                      onOpen: () => onOpen(row.card.name),
                      onSelect: () => onSelect(row.card.name),
                    ),
                  ),
                ),
            ],
          ),
        );
      },
    );
  }
}

class DecisionRow extends StatelessWidget {
  const DecisionRow({
    super.key,
    required this.isPaused,
    required this.row,
    required this.selected,
    required this.onOpen,
    required this.onSelect,
  });

  final bool isPaused;
  final TreeRowDto row;
  final bool selected;
  final VoidCallback onOpen;
  final VoidCallback onSelect;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    final card = row.card;
    final state = _stateName(card, isPaused);
    final summary = card.waitsSummary;
    return Padding(
      padding: EdgeInsets.only(left: row.depth * 20.0),
      child: Row(
        children: [
          Text(
            row.depth == 0 ? '' : '└─ ',
            style: TextStyle(color: colors.textMuted, fontFamily: 'monospace'),
          ),
          Expanded(
            child: InkWell(
              focusColor: colors.accent.withValues(alpha: 0.25),
              onTap: onOpen,
              onSecondaryTap: onSelect,
              child: Padding(
                padding: const EdgeInsets.symmetric(vertical: 4),
                child: Text(
                  [card.title, state, ?summary].join(' · '),
                  style: TextStyle(
                    color: selected ? colors.accent : colors.text2,
                    fontFamily: 'monospace',
                    fontSize: 12,
                    fontWeight: selected ? FontWeight.w600 : FontWeight.w400,
                  ),
                ),
              ),
            ),
          ),
          if (card.chain.length > 1)
            TextButton(
              onPressed: onSelect,
              child: Text('Show chain of ${card.name}'),
            ),
        ],
      ),
    );
  }
}

String _stateName(CardDto card, bool isPaused) {
  if (card.holder != null) {
    if (card.status == CardStatus.done) {
      return 'done';
    }
    return isPaused ? 'paused' : 'in progress';
  }
  return card.withdrawn ? 'withdrawn' : 'unclaimed';
}
