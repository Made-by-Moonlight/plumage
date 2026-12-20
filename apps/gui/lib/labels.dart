import 'package:design_system/design_system.dart';
import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

class Labels {
  const Labels({required this.repo, required this.reads, required this.tags});

  final String? repo;
  final List<String> reads;
  final List<String> tags;

  Labels withRepo(String? repo) => Labels(repo: repo, reads: reads, tags: tags);

  Labels withReads(List<String> reads) =>
      Labels(repo: repo, reads: reads, tags: tags);

  Labels withTags(List<String> tags) =>
      Labels(repo: repo, reads: reads, tags: tags);
}

List<String> wordsOf(String typed) => [
  for (final word in typed.split(RegExp(r'[\s,]+')))
    if (word.isNotEmpty) word,
];

class ChipRow extends StatefulWidget {
  const ChipRow({
    super.key,
    required this.label,
    required this.values,
    required this.onChanged,
    this.single = false,
    this.fixedReason,
  });

  final String label;
  final List<String> values;
  final ValueChanged<List<String>>? onChanged;
  final bool single;
  final String? fixedReason;

  @override
  State<ChipRow> createState() => _ChipRowState();
}

class _ChipRowState extends State<ChipRow> {
  final TextEditingController typed = TextEditingController();
  final FocusNode focus = FocusNode();
  bool isAdding = false;

  @override
  void dispose() {
    typed.dispose();
    focus.dispose();
    super.dispose();
  }

  void add() {
    final words = wordsOf(typed.text);
    final change = widget.onChanged;
    typed.clear();
    if (words.isEmpty || change == null) {
      return;
    }
    if (widget.single) {
      change([words.last]);
      setState(() => isAdding = false);
      return;
    }
    change([
      ...widget.values,
      for (final word in words)
        if (!widget.values.contains(word)) word,
    ]);
  }

  void typing(String text) {
    if (text.contains(',')) {
      add();
    }
  }

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    final change = widget.onChanged;
    final shown = widget.single && isAdding ? const <String>[] : widget.values;
    final canAdd = change != null && (!widget.single || shown.isEmpty);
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
              widget.label,
              style: TextStyle(color: colors.textMuted, fontSize: 12),
            ),
          ),
          for (final value in shown)
            InputChip(
              label: Text(value, style: const TextStyle(fontSize: 12)),
              visualDensity: VisualDensity.compact,
              tooltip: widget.fixedReason,
              deleteButtonTooltipMessage: widget.single
                  ? 'Replace $value'
                  : 'Remove $value',
              deleteIcon: widget.single
                  ? const Icon(Icons.edit, size: 14)
                  : null,
              onDeleted: change == null
                  ? null
                  : widget.single
                  ? () => setState(() => isAdding = true)
                  : () => change([
                      for (final kept in widget.values)
                        if (kept != value) kept,
                    ]),
            ),
          if (shown.isEmpty && !isAdding)
            Text(
              widget.single ? 'none' : 'none yet',
              style: TextStyle(color: colors.textMuted, fontSize: 12),
            ),
          if (isAdding && canAdd)
            SizedBox(
              width: 160,
              child: CallbackShortcuts(
                bindings: {
                  const SingleActivator(LogicalKeyboardKey.escape): () =>
                      setState(() => isAdding = false),
                },
                child: TextField(
                  key: ValueKey('add ${widget.label}'),
                  controller: typed,
                  focusNode: focus,
                  autofocus: true,
                  style: TextStyle(color: colors.text, fontSize: 12),
                  decoration: InputDecoration(
                    isDense: true,
                    hintText: widget.single ? 'repo' : 'Enter or comma adds',
                    hintStyle: TextStyle(color: colors.textMuted),
                  ),
                  onChanged: typing,
                  onSubmitted: (_) => add(),
                ),
              ),
            )
          else if (canAdd)
            TextButton(
              key: ValueKey('+ ${widget.label}'),
              onPressed: () => setState(() => isAdding = true),
              style: TextButton.styleFrom(visualDensity: VisualDensity.compact),
              child: Text('+ add', semanticsLabel: 'Add ${widget.label}'),
            ),
        ],
      ),
    );
  }
}

class LabelsView extends StatelessWidget {
  const LabelsView({
    super.key,
    required this.foundBy,
    required this.labels,
    required this.onChanged,
    this.from,
    this.repoFixed,
    this.onlyRepo = false,
  });

  final String? foundBy;
  final Labels labels;
  final ValueChanged<Labels>? onChanged;
  final String? from;
  final String? repoFixed;
  final bool onlyRepo;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    final change = onChanged;
    final changeRest = onlyRepo ? null : change;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        if (foundBy case final foundBy?)
          Text(
            from == null ? 'found by $foundBy' : 'found by $foundBy in $from',
            style: TextStyle(color: colors.textMuted, fontSize: 11),
          ),
        ChipRow(
          label: 'changes',
          single: true,
          values: [?labels.repo],
          fixedReason: repoFixed,
          onChanged: change == null || repoFixed != null
              ? null
              : (repos) => change(labels.withRepo(repos.firstOrNull)),
        ),
        ChipRow(
          label: 'reads',
          values: labels.reads,
          onChanged: changeRest == null
              ? null
              : (reads) => changeRest(labels.withReads(reads)),
        ),
        ChipRow(
          label: 'tags',
          values: labels.tags,
          onChanged: changeRest == null
              ? null
              : (tags) => changeRest(labels.withTags(tags)),
        ),
      ],
    );
  }
}
