import 'dart:async';

import 'package:core_bridge/core_bridge.dart';
import 'package:design_system/design_system.dart';
import 'package:material_ui/material_ui.dart';

import 'failures.dart';

abstract interface class PlumeLimitDesk {
  Future<LimitFailure?> setLimit(int? limit);
}

String limitWords(int? limit) => switch (limit) {
  null => 'No limit on how many plumes work at once.',
  1 => 'At most 1 plume works at once.',
  final count => 'At most $count plumes work at once.',
};

class PlumesScreen extends StatelessWidget {
  const PlumesScreen({
    super.key,
    required this.plumes,
    required this.failure,
    required this.offer,
    required this.limitDesk,
    required this.onWatch,
  });

  final PlumesDto? plumes;
  final void Function(String plume) onWatch;
  final PlumeLimitDesk limitDesk;
  final BoardFailure? failure;
  final StartOffer offer;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    final shown = plumes;
    final problem = failure;
    return Padding(
      padding: const EdgeInsets.symmetric(horizontal: 28, vertical: 24),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          if (BoardNotice.isNeeded(problem, offer)) ...[
            BoardNotice(failure: problem, offer: offer),
            const SizedBox(height: 20),
          ],
          Text(
            'Plumes',
            style: TextStyle(
              color: colors.text,
              fontSize: 24,
              fontWeight: FontWeight.w600,
              letterSpacing: -0.24,
            ),
          ),
          const SizedBox(height: 4),
          Text(
            shown?.paused ??
                'Each plume’s work and what it spent since local midnight.',
            style: TextStyle(
              color: shown?.paused != null
                  ? colors.attention
                  : colors.textMuted,
              fontSize: 13,
              height: 1.5,
            ),
          ),
          const SizedBox(height: 18),
          if (shown != null && shown.here) ...[
            PlumeLimitRow(limit: shown.limit, desk: limitDesk),
            if (shown.disk != null) ...[
              const SizedBox(height: 8),
              Text(
                shown.disk!,
                key: const Key('plumes-disk'),
                style: TextStyle(color: colors.textMuted, fontSize: 13),
              ),
            ],
            const SizedBox(height: 18),
          ],
          if (shown == null)
            Expanded(
              child: Center(
                child: Text(
                  problem == null ? 'Loading plumes…' : '',
                  style: TextStyle(color: colors.textMuted),
                ),
              ),
            )
          else if (shown.plumes.isEmpty)
            Expanded(
              child: Center(
                child: Text(
                  'No plumes yet.',
                  style: TextStyle(color: colors.textMuted),
                ),
              ),
            )
          else
            Expanded(
              child: SingleChildScrollView(
                child: PlumesTable(rows: shown.plumes, onWatch: onWatch),
              ),
            ),
        ],
      ),
    );
  }
}

class PlumeLimitRow extends StatefulWidget {
  const PlumeLimitRow({super.key, required this.limit, required this.desk});

  final int? limit;
  final PlumeLimitDesk desk;

  @override
  State<PlumeLimitRow> createState() => _PlumeLimitRowState();
}

class _PlumeLimitRowState extends State<PlumeLimitRow> {
  String? refusal;
  bool isSaving = false;

  Future<void> choose(int? limit) async {
    setState(() {
      isSaving = true;
      refusal = null;
    });
    final failure = await widget.desk.setLimit(limit);
    if (mounted) {
      setState(() {
        isSaving = false;
        refusal = failure?.reason;
      });
    }
  }

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    final limit = widget.limit;
    final enabled = !isSaving;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Row(
          children: [
            Expanded(
              child: Text(
                '${limitWords(limit)} Plumes at work keep their work when '
                'it is lowered.',
                key: const Key('plume-limit-words'),
                style: TextStyle(color: colors.text2, fontSize: 13),
              ),
            ),
            IconButton(
              key: const Key('plume-limit-less'),
              tooltip: 'Allow one plume fewer',
              onPressed: enabled && limit != null && limit > 1
                  ? () => unawaited(choose(limit - 1))
                  : null,
              icon: const Icon(Icons.remove, size: 16),
            ),
            IconButton(
              key: const Key('plume-limit-more'),
              tooltip: 'Allow one plume more',
              onPressed: enabled && limit != null
                  ? () => unawaited(choose(limit + 1))
                  : null,
              icon: const Icon(Icons.add, size: 16),
            ),
            TextButton(
              key: const Key('plume-limit-toggle'),
              onPressed: enabled
                  ? () => unawaited(choose(limit == null ? 1 : null))
                  : null,
              child: Text(limit == null ? 'Set a limit' : 'Remove the limit'),
            ),
          ],
        ),
        if (refusal case final why?)
          Text(why, style: TextStyle(color: colors.attention, fontSize: 12)),
      ],
    );
  }
}

class PlumesTable extends StatelessWidget {
  const PlumesTable({super.key, required this.rows, required this.onWatch});

  final List<PlumeRowDto> rows;
  final void Function(String plume) onWatch;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    return Table(
      defaultVerticalAlignment: TableCellVerticalAlignment.middle,
      columnWidths: const {
        0: FlexColumnWidth(1.2),
        1: FlexColumnWidth(2.6),
        2: FlexColumnWidth(1.4),
        3: FlexColumnWidth(1.6),
      },
      children: [
        TableRow(
          children: [
            _HeaderCell(label: 'Plume', align: TextAlign.left),
            _HeaderCell(label: 'Doing', align: TextAlign.left),
            _HeaderCell(label: 'Running on now', align: TextAlign.left),
            _HeaderCell(label: 'Today', align: TextAlign.right),
          ],
        ),
        for (final row in rows)
          TableRow(
            decoration: BoxDecoration(
              border: Border(top: BorderSide(color: colors.line)),
            ),
            children: [
              Padding(
                padding: const EdgeInsets.symmetric(
                  horizontal: 8,
                  vertical: 10,
                ),
                child: Align(
                  alignment: Alignment.centerLeft,
                  child: TextButton(
                    key: Key('watch-${row.plume}'),
                    style: TextButton.styleFrom(
                      padding: EdgeInsets.zero,
                      minimumSize: const Size(0, 32),
                      tapTargetSize: MaterialTapTargetSize.shrinkWrap,
                    ),
                    onPressed: () => onWatch(row.plume),
                    child: Text(
                      row.plume,
                      style: TextStyle(
                        color: colors.text,
                        fontSize: 13,
                        fontWeight: FontWeight.w600,
                        decoration: TextDecoration.underline,
                        decorationColor: colors.textMuted,
                      ),
                    ),
                  ),
                ),
              ),
              Padding(
                padding: const EdgeInsets.symmetric(
                  horizontal: 8,
                  vertical: 10,
                ),
                child: Row(
                  children: [
                    Container(
                      width: 8,
                      height: 8,
                      decoration: BoxDecoration(
                        color: activityColor(row.activity, colors),
                        shape: BoxShape.circle,
                      ),
                    ),
                    const SizedBox(width: 6),
                    Expanded(
                      child: Text(
                        row.doing,
                        style: TextStyle(color: colors.text2, fontSize: 12),
                      ),
                    ),
                  ],
                ),
              ),
              Padding(
                padding: const EdgeInsets.symmetric(
                  horizontal: 8,
                  vertical: 10,
                ),
                child: Text(
                  row.runningOn ?? '—',
                  style: TextStyle(
                    color: row.runningOn == null
                        ? colors.textMuted
                        : colors.text,
                    fontSize: 13,
                  ),
                ),
              ),
              Padding(
                padding: const EdgeInsets.symmetric(
                  horizontal: 8,
                  vertical: 10,
                ),
                child: Text(
                  row.today ?? '—',
                  textAlign: TextAlign.right,
                  style: TextStyle(
                    color: row.today == null ? colors.textMuted : colors.text,
                    fontSize: 13,
                    fontFeatures: const [FontFeature.tabularFigures()],
                  ),
                ),
              ),
            ],
          ),
      ],
    );
  }
}

class _HeaderCell extends StatelessWidget {
  const _HeaderCell({required this.label, required this.align});

  final String label;
  final TextAlign align;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    return Padding(
      padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 6),
      child: Text(
        label,
        textAlign: align,
        style: TextStyle(
          color: colors.textMuted,
          fontSize: 13,
          fontWeight: FontWeight.w500,
        ),
      ),
    );
  }
}

Color activityColor(PlumeActivityDto activity, PlumageColors colors) =>
    switch (activity) {
      PlumeActivityDto.working => colors.working,
      PlumeActivityDto.replying => colors.decision,
      PlumeActivityDto.idle => colors.idle,
      PlumeActivityDto.attention => colors.attention,
    };
