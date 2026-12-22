import 'package:core_bridge/core_bridge.dart';
import 'package:design_system/design_system.dart';
import 'package:material_ui/material_ui.dart';

import 'brain_desk.dart';
import 'markdown_text.dart';

class BrainEntryTile extends StatelessWidget {
  const BrainEntryTile({
    super.key,
    required this.entry,
    required this.how,
    required this.byMeaning,
    required this.limit,
    required this.isOpen,
    required this.onToggle,
    required this.onOpenLink,
  });

  final BrainEntryDto entry;
  final RowHow? how;
  final bool byMeaning;
  final int limit;
  final bool isOpen;
  final VoidCallback onToggle;
  final ValueChanged<String> onOpenLink;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    final color = kindColor(colors, entry.kind);
    final flag = entry.flag;
    return Container(
      decoration: BoxDecoration(
        color: colors.panel,
        borderRadius: BorderRadius.circular(12),
        border: Border.all(color: isOpen ? colors.accent : colors.line),
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Semantics(
            button: true,
            expanded: isOpen,
            label: '${entry.title}, ${kindLabel(entry.kind)}',
            excludeSemantics: true,
            onTap: onToggle,
            child: InkWell(
              key: Key('brain-entry-${entry.name}'),
              borderRadius: BorderRadius.circular(12),
              onTap: onToggle,
              child: Padding(
                padding: const EdgeInsets.symmetric(
                  horizontal: 12,
                  vertical: 10,
                ),
                child: Row(
                  children: [
                    SizedBox(
                      width: 16,
                      child: Text(
                        isOpen ? '▾' : '▸',
                        style: TextStyle(color: colors.textMuted),
                      ),
                    ),
                    _KindTag(label: kindLabel(entry.kind), color: color),
                    const SizedBox(width: 10),
                    Expanded(
                      child: Text(
                        entry.title,
                        style: TextStyle(
                          color: colors.text,
                          fontSize: 14,
                          fontWeight: FontWeight.w600,
                        ),
                      ),
                    ),
                    if (entry.stale) _Mark('● stale', colors.attention),
                    if (flag != null) _Mark('● flagged', colors.attention),
                    if (how != null)
                      _Mark(
                        howLabel(how!, byMeaning: byMeaning),
                        colors.textMuted,
                        small: true,
                      ),
                  ],
                ),
              ),
            ),
          ),
          if (isOpen)
            Padding(
              padding: const EdgeInsets.fromLTRB(44, 0, 14, 14),
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  _Chips(entry: entry),
                  if (entry.stale) ...[
                    const SizedBox(height: 10),
                    _Notice(
                      key: const Key('brain-stale'),
                      title:
                          'Changed since it was confirmed at '
                          '${entry.confirmedAt}',
                      detail: entry.paths.join(', '),
                    ),
                  ],
                  if (flag != null) ...[
                    const SizedBox(height: 10),
                    _Notice(
                      key: const Key('brain-flag'),
                      title: '${flag[0].toUpperCase()}${flag.substring(1)}',
                      detail: 'Split it into smaller entries that link.',
                    ),
                  ],
                  const SizedBox(height: 10),
                  MarkdownText(
                    entry.text,
                    style: TextStyle(
                      color: colors.text,
                      fontSize: 14,
                      height: 1.55,
                    ),
                  ),
                  if (entry.links.isNotEmpty) ...[
                    const SizedBox(height: 10),
                    Wrap(
                      spacing: 6,
                      runSpacing: 6,
                      crossAxisAlignment: WrapCrossAlignment.center,
                      children: [
                        Text(
                          'links',
                          style: TextStyle(
                            color: colors.textMuted,
                            fontSize: 11,
                          ),
                        ),
                        for (final link in entry.links)
                          _LinkButton(link: link, onOpen: onOpenLink),
                      ],
                    ),
                  ],
                  const SizedBox(height: 10),
                  Row(
                    children: [
                      Expanded(
                        child: Text(
                          'confirmed at ${entry.confirmedAt}',
                          style: TextStyle(
                            color: colors.textMuted,
                            fontSize: 12,
                          ),
                        ),
                      ),
                      Text(
                        '${entry.size} / $limit',
                        key: const Key('brain-size'),
                        style: TextStyle(
                          color: flag == null
                              ? colors.textMuted
                              : colors.attention,
                          fontSize: 12,
                        ),
                      ),
                    ],
                  ),
                ],
              ),
            ),
        ],
      ),
    );
  }
}

class BrokenPageTile extends StatelessWidget {
  const BrokenPageTile({super.key, required this.page});

  final BrokenPageDto page;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    return Container(
      key: Key('brain-broken-${page.name}'),
      padding: const EdgeInsets.all(12),
      decoration: BoxDecoration(
        color: colors.panel,
        borderRadius: BorderRadius.circular(12),
        border: Border.all(color: colors.attention.withValues(alpha: 0.5)),
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Row(
            children: [
              Expanded(
                child: Text(
                  page.title,
                  style: TextStyle(
                    color: colors.text,
                    fontSize: 14,
                    fontWeight: FontWeight.w600,
                  ),
                ),
              ),
              _Mark('● flagged', colors.attention),
            ],
          ),
          const SizedBox(height: 6),
          Text(
            'This page cannot be read: ${page.problem}',
            style: TextStyle(color: colors.text2, fontSize: 13),
          ),
        ],
      ),
    );
  }
}

class _KindTag extends StatelessWidget {
  const _KindTag({required this.label, required this.color});

  final String label;
  final Color color;

  @override
  Widget build(BuildContext context) {
    return Container(
      padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 2),
      decoration: BoxDecoration(
        color: color.withValues(alpha: 0.16),
        borderRadius: BorderRadius.circular(999),
      ),
      child: Text(
        label,
        style: TextStyle(
          color: color,
          fontSize: 11,
          fontWeight: FontWeight.w600,
        ),
      ),
    );
  }
}

class _Mark extends StatelessWidget {
  const _Mark(this.label, this.color, {this.small = false});

  final String label;
  final Color color;
  final bool small;

  @override
  Widget build(BuildContext context) {
    return Padding(
      padding: const EdgeInsets.only(left: 10),
      child: Text(
        label,
        style: TextStyle(color: color, fontSize: small ? 11 : 12),
      ),
    );
  }
}

class _Chips extends StatelessWidget {
  const _Chips({required this.entry});

  final BrainEntryDto entry;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    Widget group(String label, List<String> values) => values.isEmpty
        ? const SizedBox.shrink()
        : Wrap(
            spacing: 5,
            runSpacing: 5,
            crossAxisAlignment: WrapCrossAlignment.center,
            children: [
              Text(
                label,
                style: TextStyle(color: colors.textMuted, fontSize: 11),
              ),
              for (final value in values) TagChip(tag: value),
            ],
          );
    return Wrap(
      spacing: 12,
      runSpacing: 6,
      children: [
        group('repos', entry.repos),
        group('paths', entry.paths),
        group('tags', entry.tags),
      ],
    );
  }
}

class _Notice extends StatelessWidget {
  const _Notice({super.key, required this.title, required this.detail});

  final String title;
  final String detail;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    return Container(
      padding: const EdgeInsets.all(12),
      decoration: BoxDecoration(
        color: colors.attention.withValues(alpha: 0.1),
        borderRadius: BorderRadius.circular(10),
        border: Border.all(color: colors.attention.withValues(alpha: 0.4)),
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Text(
            title,
            style: TextStyle(
              color: colors.text,
              fontSize: 13,
              fontWeight: FontWeight.w600,
            ),
          ),
          if (detail.isNotEmpty) ...[
            const SizedBox(height: 4),
            Text(detail, style: TextStyle(color: colors.text2, fontSize: 12)),
          ],
        ],
      ),
    );
  }
}

class _LinkButton extends StatelessWidget {
  const _LinkButton({required this.link, required this.onOpen});

  final BrainLinkDto link;
  final ValueChanged<String> onOpen;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    return InkWell(
      key: Key('brain-link-${link.name}'),
      borderRadius: BorderRadius.circular(12),
      onTap: link.held ? () => onOpen(link.name) : null,
      child: Container(
        padding: const EdgeInsets.symmetric(horizontal: 9, vertical: 3),
        decoration: BoxDecoration(
          borderRadius: BorderRadius.circular(12),
          border: Border.all(color: colors.line),
        ),
        child: Text(
          link.held ? link.title : '${link.title} (not held)',
          style: TextStyle(
            color: link.held ? colors.text : colors.textMuted,
            fontSize: 12,
          ),
        ),
      ),
    );
  }
}
