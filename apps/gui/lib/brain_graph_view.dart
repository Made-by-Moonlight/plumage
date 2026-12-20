import 'dart:async';
import 'dart:math' as math;
import 'dart:typed_data';
import 'dart:ui' as ui;

import 'package:core_bridge/core_bridge.dart';
import 'package:design_system/design_system.dart';
import 'package:flutter/gestures.dart';
import 'package:flutter/scheduler.dart';
import 'package:material_ui/material_ui.dart';

import 'brain_desk.dart';

const graphPadding = 16.0;
const labelStyleSize = 11.0;

class BrainGraphView extends StatefulWidget {
  const BrainGraphView({
    super.key,
    required this.desk,
    required this.graph,
    required this.selected,
    required this.shown,
    required this.heat,
    required this.onSelect,
  });

  final BrainDesk desk;
  final GraphDto graph;
  final String? selected;
  final Set<String>? shown;
  final int heat;
  final ValueChanged<String> onSelect;

  @override
  State<BrainGraphView> createState() => _BrainGraphViewState();
}

class _BrainGraphViewState extends State<BrainGraphView>
    with SingleTickerProviderStateMixin {
  late final Ticker ticker = createTicker((_) => unawaited(advance()));
  late final ValueNotifier<Float32List> positions;
  final ValueNotifier<int?> hovered = ValueNotifier(null);
  final Map<String, int> indexOf = {};
  bool stepping = false;
  bool settled = false;
  int? dragging;
  GraphScene? scene;

  @override
  void initState() {
    super.initState();
    positions = ValueNotifier(Float32List.fromList(widget.graph.positions));
    indexNodes();
    startTicking();
  }

  @override
  void didUpdateWidget(BrainGraphView old) {
    super.didUpdateWidget(old);
    if (!identical(old.graph, widget.graph)) {
      positions.value = Float32List.fromList(widget.graph.positions);
      hovered.value = null;
      indexNodes();
      startTicking();
    } else if (old.heat != widget.heat) {
      startTicking();
    }
  }

  @override
  void dispose() {
    ticker.dispose();
    scene?.dispose();
    positions.dispose();
    hovered.dispose();
    super.dispose();
  }

  void indexNodes() {
    indexOf
      ..clear()
      ..addEntries(
        widget.graph.nodes.indexed.map((one) => MapEntry(one.$2.name, one.$1)),
      );
  }

  void startTicking() {
    settled = false;
    if (!ticker.isActive) {
      unawaited(ticker.start());
    }
  }

  Future<void> advance() async {
    if (stepping) {
      return;
    }
    stepping = true;
    final graph = widget.graph;
    try {
      final frame = await widget.desk.step();
      if (!mounted || !identical(graph, widget.graph)) {
        return;
      }
      if (frame.positions.length == positions.value.length) {
        positions.value = frame.positions;
      }
      if (frame.settled && dragging == null) {
        settled = true;
        ticker.stop();
      }
    } finally {
      stepping = false;
    }
  }

  ({double scale, Offset origin}) fit(Size size) {
    final graph = widget.graph;
    final width = math.max(graph.width, 1);
    final height = math.max(graph.height, 1);
    final scale = math.min(
      (size.width - 2 * graphPadding) / width,
      (size.height - 2 * graphPadding) / height,
    );
    return (
      scale: scale,
      origin: Offset(
        (size.width - width * scale) / 2,
        (size.height - height * scale) / 2,
      ),
    );
  }

  Offset toWorld(Offset local, Size size) {
    final view = fit(size);
    return (local - view.origin) / view.scale;
  }

  int? nodeAt(Offset local, Size size) {
    final world = toWorld(local, size);
    final view = fit(size);
    final at = positions.value;
    int? nearest;
    var best = double.infinity;
    for (final (index, node) in widget.graph.nodes.indexed) {
      final dx = at[index * 2] - world.dx;
      final dy = at[index * 2 + 1] - world.dy;
      final reach = node.radius + 4 / view.scale;
      final distance = dx * dx + dy * dy;
      if (distance <= reach * reach && distance < best) {
        best = distance;
        nearest = index;
      }
    }
    return nearest;
  }

  void drag(Offset local, Size size) {
    final index = dragging;
    if (index == null) {
      return;
    }
    final world = toWorld(local, size);
    final next = Float32List.fromList(positions.value);
    next[index * 2] = world.dx;
    next[index * 2 + 1] = world.dy;
    positions.value = next;
    unawaited(widget.desk.pin(index, world.dx, world.dy));
    startTicking();
  }

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    final next = GraphScene(
      graph: widget.graph,
      colors: colors,
      selected: widget.selected,
      shown: widget.shown,
    );
    final held = scene;
    if (held == null || !held.sameLook(next)) {
      held?.dispose();
      scene = next;
    }
    final drawn = scene!;
    return LayoutBuilder(
      builder: (context, space) {
        final size = Size(space.maxWidth, space.maxHeight);
        return Stack(
          children: [
            MouseRegion(
              onHover: (event) =>
                  hovered.value = nodeAt(event.localPosition, size),
              onExit: (_) => hovered.value = null,
              child: GestureDetector(
                key: const Key('brain-graph'),
                behavior: HitTestBehavior.opaque,
                dragStartBehavior: DragStartBehavior.down,
                onTapUp: (details) {
                  final index = nodeAt(details.localPosition, size);
                  if (index != null) {
                    widget.onSelect(widget.graph.nodes[index].name);
                  }
                },
                onPanStart: (details) {
                  dragging = nodeAt(details.localPosition, size);
                  drag(details.localPosition, size);
                },
                onPanUpdate: (details) => drag(details.localPosition, size),
                onPanEnd: (_) => dragging = null,
                onPanCancel: () => dragging = null,
                child: RepaintBoundary(
                  child: CustomPaint(
                    size: size,
                    painter: GraphPainter(
                      scene: drawn,
                      positions: positions,
                      hovered: hovered,
                      fit: fit(size),
                      isMoving: () => !settled,
                    ),
                  ),
                ),
              ),
            ),
            Positioned(
              left: 0,
              right: 0,
              bottom: 0,
              child: ValueListenableBuilder<int?>(
                valueListenable: hovered,
                builder: (context, index, _) => index == null
                    ? const SizedBox.shrink()
                    : _Preview(node: widget.graph.nodes[index]),
              ),
            ),
          ],
        );
      },
    );
  }
}

class _Preview extends StatelessWidget {
  const _Preview({required this.node});

  final GraphNodeDto node;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    return Container(
      key: const Key('brain-preview'),
      padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 8),
      decoration: BoxDecoration(
        color: colors.raised,
        borderRadius: BorderRadius.circular(10),
        border: Border.all(color: colors.line),
      ),
      child: Row(
        children: [
          Container(
            width: 8,
            height: 8,
            decoration: BoxDecoration(
              color: kindColor(colors, node.kind),
              shape: BoxShape.circle,
            ),
          ),
          const SizedBox(width: 8),
          Expanded(
            child: Text(
              node.title,
              style: TextStyle(
                color: colors.text,
                fontSize: 13,
                fontWeight: FontWeight.w600,
              ),
            ),
          ),
          Text(
            '${kindLabel(node.kind)} · ${node.links} links',
            style: TextStyle(color: colors.textMuted, fontSize: 12),
          ),
        ],
      ),
    );
  }
}

class GraphScene {
  GraphScene({
    required this.graph,
    required this.colors,
    required this.selected,
    required this.shown,
  });

  final GraphDto graph;
  final PlumageColors colors;
  final String? selected;
  final Set<String>? shown;

  late final List<Paint> fills = [
    for (final node in graph.nodes)
      Paint()
        ..color = kindColor(colors, node.kind).withValues(
          alpha: shown == null || shown!.contains(node.name) ? 1 : 0.2,
        ),
  ];
  late final Paint ring = Paint()
    ..color = colors.panel
    ..style = PaintingStyle.stroke
    ..strokeWidth = 1.5;
  late final Paint chosen = Paint()
    ..color = colors.accent
    ..style = PaintingStyle.stroke
    ..strokeWidth = 3;
  late final Paint linkPaint = Paint()
    ..color = colors.line
    ..style = PaintingStyle.stroke
    ..strokeWidth = 1;
  late final Paint sharedPaint = Paint()
    ..color = colors.line.withValues(alpha: 0.45)
    ..style = PaintingStyle.stroke
    ..strokeWidth = 0.7;
  late final Paint nearPaint = Paint()
    ..color = colors.accent
    ..style = PaintingStyle.stroke
    ..strokeWidth = 2;
  late final int? selectedIndex = selected == null
      ? null
      : graph.nodes.indexWhere((node) => node.name == selected);
  late final Map<int, TextPainter> labels = {
    for (final (index, node) in graph.nodes.indexed)
      if (node.kind == BrainKind.repo || node.name == selected)
        index: label(
          node.title,
          node.name == selected ? colors.text : colors.textMuted,
          bold: true,
        ),
  };
  late final List<TextPainter> groupLabels = [
    for (final group in graph.groups) label(group, colors.textMuted),
  ];

  TextPainter label(String text, Color color, {bool bold = false}) =>
      TextPainter(
        text: TextSpan(
          text: text,
          style: TextStyle(
            color: color,
            fontSize: labelStyleSize,
            fontWeight: bold ? FontWeight.w600 : FontWeight.w400,
          ),
        ),
        textDirection: TextDirection.ltr,
        maxLines: 1,
        ellipsis: '…',
      )..layout(maxWidth: 160);

  ui.Picture? picture;
  Float32List? pictureAt;
  Size? pictureSize;

  void dispose() {
    picture?.dispose();
    picture = null;
  }

  bool sameLook(GraphScene other) =>
      identical(graph, other.graph) &&
      colors == other.colors &&
      selected == other.selected &&
      shown == other.shown;
}

class GraphPainter extends CustomPainter {
  GraphPainter({
    required this.scene,
    required this.positions,
    required this.hovered,
    required this.fit,
    required this.isMoving,
  }) : super(repaint: Listenable.merge([positions, hovered]));

  final GraphScene scene;
  final ValueNotifier<Float32List> positions;
  final ValueNotifier<int?> hovered;
  final ({double scale, Offset origin}) fit;
  final bool Function() isMoving;

  @override
  void paint(Canvas canvas, Size size) {
    final at = positions.value;
    final held = scene.picture;
    if (!isMoving() &&
        held != null &&
        identical(scene.pictureAt, at) &&
        scene.pictureSize == size) {
      canvas.drawPicture(held);
      paintHover(canvas, at);
      return;
    }
    final recorder = ui.PictureRecorder();
    drawGraph(Canvas(recorder), at);
    final picture = recorder.endRecording();
    canvas.drawPicture(picture);
    if (isMoving()) {
      picture.dispose();
    } else {
      scene.picture?.dispose();
      scene
        ..picture = picture
        ..pictureAt = at
        ..pictureSize = size;
    }
    paintHover(canvas, at);
  }

  void drawGraph(Canvas canvas, Float32List at) {
    canvas
      ..translate(fit.origin.dx, fit.origin.dy)
      ..scale(fit.scale);
    final graph = scene.graph;
    final links = Path();
    final shared = Path();
    final near = Path();
    final selected = scene.selectedIndex;
    for (final edge in graph.edges) {
      final from = edge.from * 2;
      final to = edge.to * 2;
      final path = edge.shared
          ? shared
          : (edge.from == selected || edge.to == selected ? near : links);
      path
        ..moveTo(at[from], at[from + 1])
        ..lineTo(at[to], at[to + 1]);
    }
    canvas
      ..drawPath(shared, scene.sharedPaint)
      ..drawPath(links, scene.linkPaint)
      ..drawPath(near, scene.nearPaint);
    for (final (index, node) in graph.nodes.indexed) {
      final centre = Offset(at[index * 2], at[index * 2 + 1]);
      canvas
        ..drawCircle(centre, node.radius, scene.fills[index])
        ..drawCircle(
          centre,
          node.radius,
          index == selected ? scene.chosen : scene.ring,
        );
    }
    for (final entry in scene.labels.entries) {
      final node = graph.nodes[entry.key];
      entry.value.paint(
        canvas,
        Offset(
          at[entry.key * 2] + node.radius + 4,
          at[entry.key * 2 + 1] - entry.value.height / 2,
        ),
      );
    }
    paintGroupNames(canvas, at);
  }

  void paintGroupNames(Canvas canvas, Float32List at) {
    final graph = scene.graph;
    if (graph.groups.isEmpty) {
      return;
    }
    final sums = List<Offset>.filled(graph.groups.length, Offset.zero);
    final top = List<double>.filled(graph.groups.length, double.infinity);
    final counts = List<int>.filled(graph.groups.length, 0);
    for (final (index, node) in graph.nodes.indexed) {
      final group = node.group;
      if (group == null) {
        continue;
      }
      sums[group] += Offset(at[index * 2], at[index * 2 + 1]);
      top[group] = math.min(top[group], at[index * 2 + 1]);
      counts[group]++;
    }
    for (final (group, painter) in scene.groupLabels.indexed) {
      if (counts[group] == 0) {
        continue;
      }
      final centre = sums[group] / counts[group].toDouble();
      painter.paint(
        canvas,
        Offset(centre.dx - painter.width / 2, top[group] - 26),
      );
    }
  }

  void paintHover(Canvas canvas, Float32List at) {
    final index = hovered.value;
    if (index == null || index >= scene.graph.nodes.length) {
      return;
    }
    final node = scene.graph.nodes[index];
    canvas
      ..save()
      ..translate(fit.origin.dx, fit.origin.dy)
      ..scale(fit.scale)
      ..drawCircle(
        Offset(at[index * 2], at[index * 2 + 1]),
        node.radius + 3,
        scene.chosen..strokeWidth = 2,
      )
      ..restore();
    scene.chosen.strokeWidth = 3;
  }

  @override
  bool shouldRepaint(GraphPainter old) =>
      !scene.sameLook(old.scene) ||
      fit != old.fit ||
      positions != old.positions;
}
