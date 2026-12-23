import 'dart:math' as math;

import 'package:core_bridge/core_bridge.dart';
import 'package:design_system/design_system.dart';
import 'package:material_ui/material_ui.dart';

import 'clusters_view.dart';
import 'focus_graph.dart';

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
    final nodeRadius = reach * 0.075;
    final halfWidth = size.width / 2 - nodeRadius - 14;
    final halfHeight = size.height / 2 - nodeRadius - 14;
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
      final phase = steps == 1 ? -3 * math.pi / 4 : math.pi / 4;
      for (var index = 0; index < ring.length; index++) {
        final angle = phase + 2 * math.pi * index / ring.length;
        nodes.add(
          FocusNode(
            area: ring[index].area,
            steps: steps,
            offset:
                middle +
                Offset(
                  math.cos(angle) * halfWidth * (steps == 1 ? 0.92 : 1.0),
                  math.sin(angle) * halfHeight * (steps == 1 ? 0.92 : 1.0),
                ),
            radius: nodeRadius,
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

class FocusCanvas extends StatefulWidget {
  const FocusCanvas({
    super.key,
    required this.focus,
    required this.onSelectArea,
    this.board,
    this.lineage,
  });

  final FocusDto focus;
  final ValueChanged<String> onSelectArea;
  final BoardDto? board;
  final LineageDto? lineage;

  @override
  State<FocusCanvas> createState() => _FocusCanvasState();
}

class _FocusCanvasState extends State<FocusCanvas> {
  final TransformationController _transform = TransformationController();

  static const double _minScale = 0.5;
  static const double _maxScale = 2.5;
  static const double _zoomStep = 1.25;

  @override
  void dispose() {
    _transform.dispose();
    super.dispose();
  }

  void _zoomBy(double factor) {
    final current = _transform.value.getMaxScaleOnAxis();
    final target = (current * factor).clamp(_minScale, _maxScale);
    final ratio = target / current;
    final next = _transform.value.clone();
    next.scaleByDouble(ratio, ratio, 1, 1);
    setState(() => _transform.value = next);
  }

  void _fit() => setState(() => _transform.value = Matrix4.identity());

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    final focus = widget.focus;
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
              final graph = FocusGraphLayout.compute(
                focus: focus,
                board: widget.board,
                lineage: widget.lineage,
                size: Size(constraints.maxWidth, constraints.maxHeight),
                obstacles: [
                  for (final node in layout.nodes)
                    Rect.fromCircle(
                      center: node.offset,
                      radius: node.radius + 6,
                    ),
                  Rect.fromLTWH(
                    constraints.maxWidth - 52,
                    constraints.maxHeight - 130,
                    52,
                    130,
                  ),
                ],
                neighbourOffsets: {
                  for (final node in layout.nodes.skip(1))
                    node.area.tag: node.offset,
                },
              );
              final canvas = Stack(
                clipBehavior: Clip.none,
                children: [
                  Positioned.fill(
                    child: CustomPaint(
                      painter: _FocusEdges(
                        layout,
                        graph.isEmpty ? focus.links : const [],
                        colors,
                      ),
                    ),
                  ),
                  Positioned.fill(
                    child: CustomPaint(painter: FocusGraphEdges(graph, colors)),
                  ),
                  for (final piece in graph.pieces)
                    FocusPieceView(
                      key: Key('focus-piece-${piece.kind.name}-${piece.name}'),
                      piece: piece,
                      colors: colors,
                    ),
                  for (final node in layout.nodes.reversed)
                    _FocusNodeView(
                      node: node,
                      colors: colors,
                      onTap: node.steps == 0
                          ? null
                          : () => widget.onSelectArea(node.area.tag),
                    ),
                ],
              );
              return Stack(
                children: [
                  Positioned.fill(
                    child: InteractiveViewer(
                      transformationController: _transform,
                      minScale: _minScale,
                      maxScale: _maxScale,
                      constrained: false,
                      child: SizedBox(
                        width: constraints.maxWidth,
                        height: constraints.maxHeight,
                        child: canvas,
                      ),
                    ),
                  ),
                  Positioned(
                    right: 0,
                    bottom: 0,
                    child: AtlasZoomControls(
                      onZoomIn: () => _zoomBy(_zoomStep),
                      onZoomOut: () => _zoomBy(1 / _zoomStep),
                      onFit: _fit,
                    ),
                  ),
                ],
              );
            },
          ),
        ),
        const SizedBox(height: 8),
        Wrap(
          spacing: 18,
          runSpacing: 6,
          crossAxisAlignment: WrapCrossAlignment.center,
          children: [
            _Key(
              label: 'decision',
              child: Transform.rotate(
                angle: math.pi / 4,
                child: Container(width: 9, height: 9, color: colors.decision),
              ),
            ),
            _Key(
              label: 'work item',
              child: Container(
                width: 11,
                height: 11,
                decoration: BoxDecoration(
                  color: colors.work,
                  borderRadius: BorderRadius.circular(3),
                ),
              ),
            ),
            _Key(
              label: 'verification',
              child: Container(
                width: 11,
                height: 11,
                decoration: BoxDecoration(
                  border: Border.all(color: colors.verification, width: 2),
                  borderRadius: BorderRadius.circular(3),
                ),
              ),
            ),
            _Key(
              label: 'plume',
              child: Container(
                width: 8,
                height: 8,
                decoration: BoxDecoration(
                  color: colors.textMuted,
                  shape: BoxShape.circle,
                ),
              ),
            ),
            Text(
              focus.neighbours.isEmpty
                  ? 'No neighbouring areas share tags with ${focus.area.tag}.'
                  : 'Faded rings are neighbouring areas.',
              style: TextStyle(color: colors.textMuted, fontSize: 12),
            ),
          ],
        ),
      ],
    );
  }
}

class _Key extends StatelessWidget {
  const _Key({required this.label, required this.child});

  final String label;
  final Widget child;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    return Row(
      mainAxisSize: MainAxisSize.min,
      children: [
        child,
        const SizedBox(width: 7),
        Text(label, style: TextStyle(color: colors.textMuted, fontSize: 12)),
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
    final neighbour = node.steps > 0;
    final fill = Color.lerp(colors.canvas, tint, neighbour ? 0.14 : 0.22);
    final label = Column(
      mainAxisSize: MainAxisSize.min,
      children: [
        Text(
          area.tag,
          style: TextStyle(
            color: neighbour ? colors.text2 : colors.text,
            fontSize: neighbour ? 12 : 16,
            fontWeight: FontWeight.w600,
          ),
        ),
        if (!neighbour)
          Text(
            area.plumes == null
                ? '${area.items} items'
                : _counted(area.plumes!.length, 'plume', 'plumes'),
            style: TextStyle(color: colors.textMuted, fontSize: 11),
          ),
      ],
    );
    return Positioned(
      left: node.offset.dx - diameter / 2,
      top: node.offset.dy - diameter / 2,
      width: diameter,
      height: diameter,
      child: Opacity(
        opacity: neighbour ? (node.steps == 2 ? 0.5 : 0.7) : 1,
        child: Semantics(
          button: onTap != null,
          label: 'Area ${area.tag}',
          child: Material(
            key: Key('focus-node-${area.tag}'),
            color: fill,
            shape: neighbour
                ? const CircleBorder()
                : CircleBorder(side: BorderSide(color: ring, width: 3)),
            clipBehavior: Clip.antiAlias,
            child: InkWell(
              onTap: onTap,
              child: CustomPaint(
                painter: neighbour ? _DashedRing(ring) : null,
                child: Center(
                  child: Padding(
                    padding: const EdgeInsets.all(4),
                    child: FittedBox(fit: BoxFit.scaleDown, child: label),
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

class _DashedRing extends CustomPainter {
  const _DashedRing(this.color);

  final Color color;

  @override
  void paint(Canvas canvas, Size size) {
    final paint = Paint()
      ..style = PaintingStyle.stroke
      ..strokeWidth = 1.5
      ..color = color;
    final radius = size.width / 2 - 1;
    const dashes = 24;
    for (var index = 0; index < dashes; index++) {
      final start = 2 * math.pi * index / dashes;
      canvas.drawArc(
        Rect.fromCircle(center: size.center(Offset.zero), radius: radius),
        start,
        math.pi / dashes,
        false,
        paint,
      );
    }
  }

  @override
  bool shouldRepaint(_DashedRing old) => old.color != color;
}

class FocusInspector extends StatelessWidget {
  const FocusInspector({
    super.key,
    required this.focus,
    required this.board,
    required this.onSelectArea,
    required this.onDiscuss,
    required this.onShowItems,
    required this.decisions,
  });

  final FocusDto focus;
  final BoardDto? board;
  final ValueChanged<String> onSelectArea;
  final ValueChanged<String> onDiscuss;
  final VoidCallback onShowItems;
  final int? decisions;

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
              : 'Everything ${area.tag} touches',
          style: TextStyle(color: colors.textMuted, fontSize: 13),
        ),
        for (final seen in area.plumeCrafts ?? const <PlumeCraftDto>[])
          Text(
            '${seen.plume} using ${seen.craft}',
            style: TextStyle(color: colors.textMuted, fontSize: 13),
          ),
        const SizedBox(height: AtlasSpacing.inspectorGap),
        IntrinsicHeight(
          child: Row(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              Expanded(
                child: _Metric(
                  value: '${plumes?.length ?? 0}',
                  label: 'plumes',
                ),
              ),
              const SizedBox(width: 10),
              Expanded(
                child: _Metric(value: '${area.open}', label: 'open items'),
              ),
              const SizedBox(width: 10),
              Expanded(
                child: _Metric(
                  value: decisions == null ? '–' : '$decisions',
                  label: 'decisions',
                ),
              ),
            ],
          ),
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
            Container(
              key: Key('focus-waiting-${card.name}'),
              margin: const EdgeInsets.only(bottom: 8),
              padding: const EdgeInsets.all(14),
              decoration: BoxDecoration(
                color: Color.lerp(colors.canvas, colors.attention, 0.1),
                border: Border.all(
                  color: colors.attention.withValues(alpha: 0.5),
                ),
                borderRadius: BorderRadius.circular(AtlasSpacing.cardRadius),
              ),
              child: Row(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Padding(
                    padding: const EdgeInsets.only(top: 4, right: 12),
                    child: Transform.rotate(
                      angle: math.pi / 4,
                      child: Container(
                        width: 8,
                        height: 8,
                        color: colors.attention,
                      ),
                    ),
                  ),
                  Expanded(
                    child: Text(
                      '${card.name}: ${card.subtitle} (${card.when})',
                      style: TextStyle(color: colors.text, fontSize: 13),
                    ),
                  ),
                ],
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
        const Spacer(),
        const SizedBox(height: AtlasSpacing.inspectorGap),
        Wrap(
          spacing: 10,
          runSpacing: 10,
          children: [
            _FocusButton(
              key: const Key('focus-discuss'),
              label: 'Discuss ${area.tag} in design',
              primary: true,
              onTap: () => onDiscuss(area.tag),
            ),
            _FocusButton(
              key: const Key('focus-show-items'),
              label: 'Show items',
              primary: false,
              onTap: onShowItems,
            ),
          ],
        ),
      ],
    );
  }
}

class _FocusButton extends StatelessWidget {
  const _FocusButton({
    super.key,
    required this.label,
    required this.primary,
    required this.onTap,
  });

  final String label;
  final bool primary;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    return Material(
      color: primary ? colors.accent : colors.raised,
      shape: RoundedRectangleBorder(
        borderRadius: BorderRadius.circular(10),
        side: primary ? BorderSide.none : BorderSide(color: colors.line),
      ),
      clipBehavior: Clip.antiAlias,
      child: InkWell(
        focusColor: colors.focus.withValues(alpha: 0.3),
        onTap: onTap,
        child: Padding(
          padding: const EdgeInsets.symmetric(horizontal: 14, vertical: 10),
          child: Text(
            label,
            style: TextStyle(
              color: primary ? colors.onAccent : colors.text,
              fontSize: 13,
              fontWeight: FontWeight.w500,
            ),
          ),
        ),
      ),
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
              Container(
                width: 8,
                height: 8,
                margin: const EdgeInsets.only(right: 10),
                decoration: BoxDecoration(
                  color: colors.areaColor(_colorIndex(tag)),
                  shape: BoxShape.circle,
                ),
              ),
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
