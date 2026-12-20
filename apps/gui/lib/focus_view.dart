import 'dart:math' as math;

import 'package:core_bridge/core_bridge.dart';
import 'package:design_system/design_system.dart';
import 'package:material_ui/material_ui.dart';

const sharesMostLimit = 3;

class FocusNode {
  const FocusNode({
    required this.area,
    required this.steps,
    required this.offset,
    required this.radius,
  });

  final AreaDto area;
  final int steps;
  final Offset offset;
  final double radius;
}

class FocusLayout {
  const FocusLayout({required this.size, required this.nodes});

  final Size size;
  final List<FocusNode> nodes;

  FocusNode get centre => nodes.first;

  FocusNode? nodeForTag(String tag) {
    for (final node in nodes) {
      if (node.area.tag == tag) {
        return node;
      }
    }
    return null;
  }

  static FocusLayout compute(FocusDto focus, Size size) {
    final middle = Offset(size.width / 2, size.height / 2);
    final reach = math.min(size.width, size.height) / 2;
    final nodes = [
      FocusNode(
        area: focus.area,
        steps: 0,
        offset: middle,
        radius: reach * 0.2,
      ),
    ];
    for (final steps in const [1, 2]) {
      final ring = focus.neighbours
          .where((neighbour) => neighbour.steps == steps)
          .toList();
      final ringRadius = reach * (steps == 1 ? 0.52 : 0.82);
      final phase = steps == 1 ? -math.pi / 2 : -math.pi / 2 + math.pi / 7;
      for (var index = 0; index < ring.length; index++) {
        final angle = phase + 2 * math.pi * index / ring.length;
        nodes.add(
          FocusNode(
            area: ring[index].area,
            steps: steps,
            offset:
                middle + Offset(math.cos(angle), math.sin(angle)) * ringRadius,
            radius: reach * (steps == 1 ? 0.11 : 0.08),
          ),
        );
      }
    }
    return FocusLayout(size: size, nodes: nodes);
  }
}

List<AreaLinkDto> sharesMost(FocusDto focus) {
  final own =
      focus.links
          .where(
            (link) =>
                link.first == focus.area.tag || link.second == focus.area.tag,
          )
          .toList()
        ..sort((a, b) => b.shared.compareTo(a.shared));
  return own.take(sharesMostLimit).toList();
}

String otherEnd(AreaLinkDto link, String tag) =>
    link.first == tag ? link.second : link.first;

List<CardDto> needsAPerson(BoardDto board, String tag) => [
  for (final card in board.waiting.cards)
    if (card.tags.contains(tag)) card,
];

ThreadDto? threadFor(DesignDto design, String tag) {
  for (final thread in design.threads) {
    if (thread.tags.contains(tag)) {
      return thread;
    }
  }
  return null;
}

int _colorIndex(String tag) => tag.codeUnits.fold(0, (sum, unit) => sum + unit);

class FocusCanvas extends StatelessWidget {
  const FocusCanvas({
    super.key,
    required this.focus,
    required this.onSelectArea,
  });

  final FocusDto focus;
  final ValueChanged<String> onSelectArea;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Expanded(
          child: LayoutBuilder(
            builder: (context, constraints) {
              final layout = FocusLayout.compute(
                focus,
                Size(constraints.maxWidth, constraints.maxHeight),
              );
              return Stack(
                clipBehavior: Clip.none,
                children: [
                  Positioned.fill(
                    child: CustomPaint(
                      painter: _FocusEdges(layout, focus.links, colors),
                    ),
                  ),
                  for (final node in layout.nodes.reversed)
                    _FocusNodeView(
                      node: node,
                      colors: colors,
                      onTap: node.steps == 0
                          ? null
                          : () => onSelectArea(node.area.tag),
                    ),
                ],
              );
            },
          ),
        ),
        const SizedBox(height: 8),
        Text(
          focus.neighbours.isEmpty
              ? 'No neighbouring areas share tags with ${focus.area.tag}.'
              : 'Faded rings are neighbouring areas.',
          style: TextStyle(color: colors.textMuted, fontSize: 12),
        ),
      ],
    );
  }
}

class _FocusEdges extends CustomPainter {
  const _FocusEdges(this.layout, this.links, this.colors);

  final FocusLayout layout;
  final List<AreaLinkDto> links;
  final PlumageColors colors;

  @override
  void paint(Canvas canvas, Size size) {
    for (final link in links) {
      final from = layout.nodeForTag(link.first);
      final to = layout.nodeForTag(link.second);
      if (from == null || to == null) {
        continue;
      }
      canvas.drawLine(
        from.offset,
        to.offset,
        Paint()
          ..color = colors.edge
          ..strokeWidth = 1.5 + math.min(link.shared, 8) * 0.8
          ..strokeCap = StrokeCap.round,
      );
    }
  }

  @override
  bool shouldRepaint(_FocusEdges old) =>
      old.layout != layout || old.links != links || old.colors != colors;
}

class _FocusNodeView extends StatelessWidget {
  const _FocusNodeView({
    required this.node,
    required this.colors,
    required this.onTap,
  });

  final FocusNode node;
  final PlumageColors colors;
  final VoidCallback? onTap;

  @override
  Widget build(BuildContext context) {
    final area = node.area;
    final tint = colors.areaColor(_colorIndex(area.tag));
    final ring = area.waiting > 0 ? colors.attention : tint;
    final diameter = node.radius * 2;
    final faded = node.steps == 2;
    return Positioned(
      left: node.offset.dx - diameter / 2,
      top: node.offset.dy - diameter / 2,
      width: diameter,
      height: diameter,
      child: Opacity(
        opacity: faded ? 0.6 : 1,
        child: Semantics(
          button: onTap != null,
          label: 'Area ${area.tag}',
          child: Material(
            key: Key('focus-node-${area.tag}'),
            color: Color.lerp(colors.canvas, tint, 0.22),
            shape: CircleBorder(
              side: BorderSide(color: ring, width: node.steps == 0 ? 3 : 2),
            ),
            clipBehavior: Clip.antiAlias,
            child: InkWell(
              onTap: onTap,
              child: Center(
                child: Padding(
                  padding: const EdgeInsets.all(4),
                  child: FittedBox(
                    fit: BoxFit.scaleDown,
                    child: Column(
                      mainAxisSize: MainAxisSize.min,
                      children: [
                        Text(
                          area.tag,
                          style: TextStyle(
                            color: colors.text,
                            fontSize: node.steps == 0 ? 16 : 12,
                            fontWeight: FontWeight.w600,
                          ),
                        ),
                        Text(
                          '${area.items}',
                          style: TextStyle(
                            color: colors.textMuted,
                            fontSize: 11,
                          ),
                        ),
                      ],
                    ),
                  ),
                ),
              ),
            ),
          ),
        ),
      ),
    );
  }
}

class FocusInspector extends StatelessWidget {
  const FocusInspector({
    super.key,
    required this.focus,
    required this.board,
    required this.onSelectArea,
    required this.onDiscuss,
  });

  final FocusDto focus;
  final BoardDto? board;
  final ValueChanged<String> onSelectArea;
  final ValueChanged<String> onDiscuss;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    final area = focus.area;
    final plumes = area.plumes;
    final waiting = board == null ? null : needsAPerson(board!, area.tag);
    final shares = sharesMost(focus);
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Text(
          area.tag,
          style: TextStyle(
            color: colors.text,
            fontSize: 22,
            fontWeight: FontWeight.w600,
          ),
        ),
        const SizedBox(height: 4),
        Text(
          plumes == null
              ? 'plume presence unavailable'
              : '${_counted(plumes.length, 'plume', 'plumes')} present',
          style: TextStyle(color: colors.textMuted, fontSize: 13),
        ),
        for (final seen in area.plumeCrafts ?? const <PlumeCraftDto>[])
          Text(
            '${seen.plume} using ${seen.craft}',
            style: TextStyle(color: colors.textMuted, fontSize: 13),
          ),
        const SizedBox(height: AtlasSpacing.inspectorGap),
        Row(
          children: [
            Expanded(
              child: _Metric(value: '${area.items}', label: 'items'),
            ),
            const SizedBox(width: 10),
            Expanded(
              child: _Metric(value: '${area.open}', label: 'open'),
            ),
            const SizedBox(width: 10),
            Expanded(
              child: _Metric(value: '${area.waiting}', label: 'waiting'),
            ),
          ],
        ),
        const SizedBox(height: AtlasSpacing.inspectorGap),
        _Heading('Needs a person'),
        const SizedBox(height: 8),
        if (waiting == null)
          _Muted('The board is not available.')
        else if (waiting.isEmpty)
          _Muted('Nothing in ${area.tag} is waiting on a person.')
        else
          for (final card in waiting)
            Padding(
              padding: const EdgeInsets.only(bottom: 8),
              child: Text(
                '${card.name}: ${card.subtitle} (${card.when})',
                style: TextStyle(color: colors.text2, fontSize: 13),
              ),
            ),
        const SizedBox(height: AtlasSpacing.inspectorGap),
        _Heading('Shares most with'),
        const SizedBox(height: 8),
        if (shares.isEmpty)
          _Muted('${area.tag} shares no items with another area.')
        else
          for (final link in shares)
            _ShareRow(
              tag: otherEnd(link, area.tag),
              shared: link.shared,
              onTap: () => onSelectArea(otherEnd(link, area.tag)),
            ),
        const SizedBox(height: AtlasSpacing.inspectorGap),
        Align(
          alignment: Alignment.centerLeft,
          child: Material(
            color: colors.accent,
            shape: RoundedRectangleBorder(
              borderRadius: BorderRadius.circular(10),
            ),
            clipBehavior: Clip.antiAlias,
            child: InkWell(
              key: const Key('focus-discuss'),
              focusColor: colors.focus.withValues(alpha: 0.3),
              onTap: () => onDiscuss(area.tag),
              child: Padding(
                padding: const EdgeInsets.symmetric(
                  horizontal: 14,
                  vertical: 10,
                ),
                child: Text(
                  'Discuss ${area.tag} in design',
                  style: TextStyle(
                    color: colors.onAccent,
                    fontSize: 13,
                    fontWeight: FontWeight.w500,
                  ),
                ),
              ),
            ),
          ),
        ),
      ],
    );
  }
}

class _Metric extends StatelessWidget {
  const _Metric({required this.value, required this.label});

  final String value;
  final String label;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    return Container(
      padding: const EdgeInsets.all(12),
      decoration: BoxDecoration(
        color: colors.raised,
        borderRadius: BorderRadius.circular(AtlasSpacing.cardRadius),
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Text(
            value,
            style: TextStyle(
              color: colors.text,
              fontSize: 20,
              fontWeight: FontWeight.w600,
            ),
          ),
          Text(label, style: TextStyle(color: colors.textMuted, fontSize: 12)),
        ],
      ),
    );
  }
}

class _Heading extends StatelessWidget {
  const _Heading(this.text);

  final String text;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    return Text(
      text,
      style: TextStyle(
        color: colors.textMuted,
        fontSize: 13,
        fontWeight: FontWeight.w600,
      ),
    );
  }
}

class _Muted extends StatelessWidget {
  const _Muted(this.text);

  final String text;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    return Text(text, style: TextStyle(color: colors.textMuted, fontSize: 13));
  }
}

class _ShareRow extends StatelessWidget {
  const _ShareRow({
    required this.tag,
    required this.shared,
    required this.onTap,
  });

  final String tag;
  final int shared;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    return Material(
      color: Colors.transparent,
      child: InkWell(
        key: Key('focus-share-$tag'),
        onTap: onTap,
        child: Padding(
          padding: const EdgeInsets.symmetric(vertical: 6),
          child: Row(
            children: [
              Expanded(
                child: Text(
                  tag,
                  style: TextStyle(color: colors.text, fontSize: 13),
                ),
              ),
              Text(
                _counted(shared, 'item', 'items'),
                style: TextStyle(color: colors.textMuted, fontSize: 12),
              ),
            ],
          ),
        ),
      ),
    );
  }
}

String _counted(int count, String singular, String plural) =>
    count == 1 ? '1 $singular' : '$count $plural';
