import 'dart:async';

import 'package:core_bridge/core_bridge.dart';
import 'package:design_system/design_system.dart';
import 'package:material_ui/material_ui.dart';

import 'feature_page.dart';
import 'form_dialog.dart';
import 'labels.dart';
import 'markdown_text.dart';
import 'piece_pages.dart';

typedef Opened = ({ItemDto? item, CurateFailure? failure});

typedef PlannedOpened = ({PlannedDto? planned, PlannedFailure? failure});

abstract interface class BoardDesk {
  Future<Opened> open(String name);

  Future<FeatureOpened> openFeature(String name);

  Future<PiecesOpened> openPieces(String feature);

  Future<PieceOpened> openPiece(String piece, String feature);

  Future<SessionOpened> readSession(String plume, int began, String title);

  Future<PlannedOpened> openPlanned(String? only, String? aim);

  Future<CurateFailure?> aimFor(String name, bool on);

  Future<ProjectFailure?> setIdeaLevel(
    String project,
    int number,
    IdeaLevelDto level,
  );

  Future<CurateFailure?> withdraw(String name, String reason);

  Future<CurateFailure?> edit(String name, EditInput changes);

  Future<CurateFailure?> delete(List<String> names);
}

Future<void> showItem(
  BuildContext context,
  BoardDesk desk,
  String name, {
  bool isPaused = false,
}) => showDialog<void>(
  context: context,
  builder: (context) => ItemSheet(desk: desk, name: name, isPaused: isPaused),
);

class ItemSheet extends StatefulWidget {
  const ItemSheet({
    super.key,
    required this.desk,
    required this.name,
    this.isPaused = false,
  });

  final BoardDesk desk;
  final String name;
  final bool isPaused;

  @override
  State<ItemSheet> createState() => _ItemSheetState();
}

class _ItemSheetState extends State<ItemSheet> {
  final TextEditingController reason = TextEditingController();
  final Map<String, TextEditingController> fields = {};
  ItemDto? item;
  CurateFailure? failure;
  String? news;
  bool isBusy = false;

  @override
  void initState() {
    super.initState();
    unawaited(load());
  }

  @override
  void dispose() {
    reason.dispose();
    for (final field in fields.values) {
      field.dispose();
    }
    super.dispose();
  }

  Future<void> load() async {
    final opened = await widget.desk.open(widget.name);
    if (mounted) {
      setState(() {
        item = opened.item ?? item;
        failure = opened.failure;
      });
    }
  }

  Future<void> act(
    Future<CurateFailure?> Function() action,
    String done,
  ) async {
    setState(() {
      isBusy = true;
      news = null;
    });
    final refused = await action();
    if (!mounted) {
      return;
    }
    setState(() {
      isBusy = false;
      failure = refused;
      news = refused == null ? done : null;
    });
    if (refused == null) {
      await load();
    }
  }

  Future<void> withdraw() async {
    final go = await showDialog<bool>(
      context: context,
      builder: (context) => FormDialog(
        title: 'Withdraw ${widget.name}',
        action: 'Withdraw it',
        intro:
            'It stays on the board, withdrawn. No plume is offered it, nor '
            'any item that needs it.',
        fields: [
          FieldSpec(
            'Why, for whoever reads the board later',
            reason,
            lines: 2,
            autofocus: true,
          ),
        ],
      ),
    );
    if (go == true) {
      await act(
        () => widget.desk.withdraw(widget.name, reason.text),
        'Withdrawn.',
      );
    }
  }

  TextEditingController field(String key, String? now) =>
      fields.putIfAbsent(key, () => TextEditingController(text: now ?? ''));

  String? changed(String key, String? before) {
    final typed = fields[key]?.text;
    return typed == null || typed.trim() == (before ?? '').trim()
        ? null
        : typed;
  }

  Future<void> edit(ItemDto shown) async {
    final now = shown.current;
    final isWork = shown.kind == CardKind.work;
    final go = await showDialog<bool>(
      context: context,
      builder: (context) => FormDialog(
        title: 'Edit ${widget.name}',
        action: 'Keep the changes',
        intro: 'Only what you change is sent, and the item records it.',
        fields: [
          if (isWork)
            FieldSpec(
              'Outcome: what is true once it is done',
              field('outcome', now.outcome),
              autofocus: true,
            ),
          if (isWork)
            FieldSpec(
              'Checks, one command per line',
              field('checks', now.checks),
              lines: 3,
            ),
          FieldSpec(
            'Needs: items to finish first, separated by spaces',
            field('needs', now.needs),
          ),
          FieldSpec(
            'Paths worth reading first, one per line',
            field('paths', now.paths),
            lines: 2,
          ),
          FieldSpec(
            'Out of scope, one per line',
            field('out_of_scope', now.outOfScope),
            lines: 2,
          ),
          FieldSpec('Tags, separated by spaces', field('tags', now.tags)),
        ],
      ),
    );
    if (go != true) {
      return;
    }
    final changes = EditInput(
      outcome: changed('outcome', now.outcome),
      checks: changed('checks', now.checks),
      needs: changed('needs', now.needs),
      paths: changed('paths', now.paths),
      outOfScope: changed('out_of_scope', now.outOfScope),
      tags: changed('tags', now.tags),
      reads: null,
      repo: null,
      level: null,
      giveBack: false,
    );
    await act(() => widget.desk.edit(widget.name, changes), 'Changed.');
  }

  Future<void> relabel(ItemDto shown, Labels labels) async {
    final repo = labels.repo;
    if (repo != shown.repo) {
      if (repo != null) {
        await move(shown, repo);
      }
      return;
    }
    final readsChanged = labels.reads.join(' ') != shown.reads.join(' ');
    final changes = EditInput(
      outcome: null,
      checks: null,
      needs: null,
      paths: null,
      outOfScope: null,
      tags: readsChanged ? null : labels.tags.join(' '),
      reads: readsChanged ? labels.reads.join(' ') : null,
      repo: null,
      level: null,
      giveBack: false,
    );
    await act(() => widget.desk.edit(widget.name, changes), 'Changed.');
  }

  Future<void> setLevel(ItemDto shown, CardLevel level) async {
    final changes = EditInput(
      outcome: null,
      checks: null,
      needs: null,
      paths: null,
      outOfScope: null,
      tags: null,
      reads: null,
      repo: null,
      level: level,
      giveBack: false,
    );
    await act(() => widget.desk.edit(widget.name, changes), 'Changed.');
  }

  Future<void> move(ItemDto shown, String repo) async {
    if (shown.isHeld) {
      final colors = PlumageTheme.of(context);
      final go = await showDialog<bool>(
        context: context,
        builder: (context) => AlertDialog(
          backgroundColor: colors.panel,
          title: Text(
            'Move ${widget.name} to $repo?',
            style: TextStyle(color: colors.text, fontSize: 18),
          ),
          content: Text(
            'Work on it is under way. Moving it gives it back: the '
            'unfinished work stops, and it starts again in $repo.',
            style: TextStyle(color: colors.text2),
          ),
          actions: [
            TextButton(
              onPressed: () => Navigator.of(context).pop(false),
              child: const Text('Cancel'),
            ),
            FilledButton(
              onPressed: () => Navigator.of(context).pop(true),
              child: const Text('Give it back and move it'),
            ),
          ],
        ),
      );
      if (go != true || !mounted) {
        return;
      }
    }
    final changes = EditInput(
      outcome: null,
      checks: null,
      needs: null,
      paths: null,
      outOfScope: null,
      tags: null,
      reads: null,
      repo: repo,
      level: null,
      giveBack: shown.isHeld,
    );
    await act(() => widget.desk.edit(widget.name, changes), 'Moved to $repo.');
  }

  Future<void> delete(List<String> names) async {
    final colors = PlumageTheme.of(context);
    final go = await showDialog<bool>(
      context: context,
      builder: (context) => AlertDialog(
        backgroundColor: colors.panel,
        title: Text(
          'Delete ${names.join(', ')}?',
          style: TextStyle(color: colors.text, fontSize: 18),
        ),
        content: Text(
          'No plume ever claimed ${names.length == 1 ? 'it' : 'them'}. '
          'Deleting cannot be undone; withdrawing keeps it on the board.',
          style: TextStyle(color: colors.text2),
        ),
        actions: [
          TextButton(
            onPressed: () => Navigator.of(context).pop(false),
            child: const Text('Cancel'),
          ),
          FilledButton(
            onPressed: () => Navigator.of(context).pop(true),
            child: const Text('Delete'),
          ),
        ],
      ),
    );
    if (go != true || !mounted) {
      return;
    }
    setState(() => isBusy = true);
    final refused = await widget.desk.delete(names);
    if (!mounted) {
      return;
    }
    if (refused == null) {
      Navigator.of(context).pop();
      return;
    }
    setState(() {
      isBusy = false;
      failure = refused;
    });
  }

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    final shown = item;
    final refused = failure;
    return Dialog(
      backgroundColor: colors.panel,
      insetPadding: const EdgeInsets.all(24),
      shape: RoundedRectangleBorder(
        side: BorderSide(color: colors.line),
        borderRadius: BorderRadius.circular(12),
      ),
      child: ConstrainedBox(
        constraints: const BoxConstraints(maxWidth: 760),
        child: Padding(
          padding: const EdgeInsets.all(20),
          child: Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              ItemHeading(
                name: widget.name,
                item: shown,
                isPaused: widget.isPaused,
              ),
              if (shown != null) ...[
                const SizedBox(height: 8),
                LabelsView(
                  labels: Labels(
                    repo: shown.repo,
                    reads: shown.reads,
                    tags: shown.tags,
                  ),
                  onlyRepo: !shown.canChange,
                  onChanged: (shown.canChange || shown.isHeld) && !isBusy
                      ? (labels) => unawaited(relabel(shown, labels))
                      : null,
                ),
                LevelRow(
                  level: shown.level,
                  onChanged: shown.canChange && !isBusy
                      ? (level) => unawaited(setLevel(shown, level))
                      : null,
                ),
              ],
              if (shown?.withdrawn case final withdrawn?) ...[
                const SizedBox(height: 12),
                WithdrawnNote(withdrawn: withdrawn),
              ],
              const SizedBox(height: 12),
              Flexible(
                child: shown == null
                    ? Padding(
                        padding: const EdgeInsets.all(24),
                        child: Text(
                          refused == null ? 'Loading the item…' : '',
                          style: TextStyle(color: colors.textMuted),
                        ),
                      )
                    : SingleChildScrollView(
                        child: Column(
                          crossAxisAlignment: CrossAxisAlignment.stretch,
                          children: [
                            for (final section in shown.sections)
                              ItemSection(section: section),
                          ],
                        ),
                      ),
              ),
              if (refused != null) ...[
                const SizedBox(height: 12),
                Text(refused.reason, style: TextStyle(color: colors.attention)),
                if (refused.neededBy.isNotEmpty) ...[
                  const SizedBox(height: 8),
                  Align(
                    alignment: Alignment.centerLeft,
                    child: OutlinedButton(
                      onPressed: isBusy
                          ? null
                          : () => unawaited(
                              delete([widget.name, ...refused.neededBy]),
                            ),
                      child: Text(
                        'Delete it with ${refused.neededBy.join(', ')}',
                      ),
                    ),
                  ),
                ],
              ],
              if (news case final news?) ...[
                const SizedBox(height: 12),
                Text(news, style: TextStyle(color: colors.done)),
              ],
              const SizedBox(height: 16),
              Wrap(
                alignment: WrapAlignment.end,
                spacing: 8,
                runSpacing: 8,
                children: [
                  if (shown != null && shown.canChange) ...[
                    OutlinedButton(
                      onPressed: isBusy ? null : () => unawaited(edit(shown)),
                      child: const Text('Edit'),
                    ),
                    OutlinedButton(
                      onPressed: isBusy ? null : () => unawaited(withdraw()),
                      child: const Text('Withdraw'),
                    ),
                  ],
                  if (shown != null && shown.canDelete)
                    OutlinedButton(
                      onPressed: isBusy
                          ? null
                          : () => unawaited(delete([widget.name])),
                      child: const Text('Delete'),
                    ),
                  FilledButton(
                    onPressed: () => Navigator.of(context).pop(),
                    child: const Text('Close'),
                  ),
                ],
              ),
            ],
          ),
        ),
      ),
    );
  }
}

class LevelRow extends StatelessWidget {
  const LevelRow({super.key, required this.level, required this.onChanged});

  final CardLevel level;
  final ValueChanged<CardLevel>? onChanged;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    final change = onChanged;
    return Padding(
      padding: const EdgeInsets.only(top: 4),
      child: Wrap(
        spacing: 6,
        runSpacing: 4,
        crossAxisAlignment: WrapCrossAlignment.center,
        children: [
          SizedBox(
            width: 64,
            child: Text(
              'level',
              style: TextStyle(color: colors.textMuted, fontSize: 12),
            ),
          ),
          SegmentedButton<CardLevel>(
            segments: const [
              ButtonSegment(value: CardLevel.light, label: Text('light')),
              ButtonSegment(value: CardLevel.standard, label: Text('standard')),
              ButtonSegment(value: CardLevel.deep, label: Text('deep')),
            ],
            selected: {level},
            showSelectedIcon: false,
            style: SegmentedButton.styleFrom(
              visualDensity: VisualDensity.compact,
              textStyle: const TextStyle(fontSize: 12),
            ),
            onSelectionChanged: change == null
                ? null
                : (chosen) {
                    final picked = chosen.first;
                    if (picked != level) {
                      change(picked);
                    }
                  },
          ),
        ],
      ),
    );
  }
}

class ItemHeading extends StatelessWidget {
  const ItemHeading({
    super.key,
    required this.name,
    required this.item,
    this.isPaused = false,
  });

  final String name;
  final bool isPaused;
  final ItemDto? item;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    final shown = item;
    final (shape, kindLabel) = switch (shown?.kind) {
      CardKind.verification => (MarkShape.openSquare, 'Verification item'),
      CardKind.work || null => (MarkShape.filledSquare, 'Work item'),
    };
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Row(
          children: [
            KindMark(shape: shape, label: kindLabel),
            const SizedBox(width: 8),
            Expanded(
              child: Semantics(
                header: true,
                child: Text(
                  shown?.title ?? name,
                  style: TextStyle(
                    color: colors.text,
                    fontWeight: FontWeight.w600,
                    fontSize: 16,
                  ),
                ),
              ),
            ),
          ],
        ),
        if (shown != null) ...[
          const SizedBox(height: 4),
          Text(
            name,
            style: TextStyle(
              color: colors.text2,
              fontFamily: 'monospace',
              fontSize: 13,
            ),
          ),
          const SizedBox(height: 4),
          Text(
            isPaused && shown.state.startsWith('in progress')
                ? shown.state.replaceFirst('in progress', 'paused')
                : shown.state,
            style: TextStyle(color: colors.textMuted, fontSize: 13),
          ),
        ],
      ],
    );
  }
}

class WithdrawnNote extends StatelessWidget {
  const WithdrawnNote({super.key, required this.withdrawn});

  final WithdrawnDto withdrawn;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    return Container(
      padding: const EdgeInsets.symmetric(horizontal: 14, vertical: 10),
      decoration: BoxDecoration(
        color: colors.attention.withValues(alpha: 0.09),
        border: Border.all(color: colors.attention.withValues(alpha: 0.4)),
        borderRadius: BorderRadius.circular(10),
      ),
      child: Text(
        'Withdrawn by ${withdrawn.by} ${withdrawn.age}: ${withdrawn.reason}',
        style: TextStyle(color: colors.attention),
      ),
    );
  }
}

const proseLabels = {
  'outcome',
  'why',
  'needs a person',
  'decided',
  'considered',
  'learned',
  'left',
};

class ItemSection extends StatelessWidget {
  const ItemSection({super.key, required this.section});

  final SectionDto section;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    return Padding(
      padding: const EdgeInsets.only(bottom: 14),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Text(
            section.heading,
            style: TextStyle(
              color: colors.text,
              fontSize: 14,
              fontWeight: FontWeight.w600,
            ),
          ),
          const SizedBox(height: 6),
          for (final row in section.rows)
            Padding(
              padding: const EdgeInsets.only(bottom: 3),
              child: Row(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  SizedBox(
                    width: 150,
                    child: Text(
                      row.label,
                      style: TextStyle(color: colors.textMuted, fontSize: 13),
                    ),
                  ),
                  Expanded(
                    child: proseLabels.contains(row.label.trim())
                        ? MarkdownText(
                            row.value,
                            style: TextStyle(
                              color: colors.text2,
                              fontSize: 13,
                              height: 1.4,
                            ),
                          )
                        : SelectableText(
                            row.value,
                            style: TextStyle(color: colors.text2, fontSize: 13),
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
