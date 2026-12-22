import 'dart:math' as math;

import 'package:core_bridge/core_bridge.dart';
import 'package:design_system/design_system.dart';
import 'package:material_ui/material_ui.dart';

sealed class LineageSelection {
  const LineageSelection();
}

final class SelectedDecision extends LineageSelection {
  const SelectedDecision(this.id);

  final String id;

  @override
  bool operator ==(Object other) => other is SelectedDecision && other.id == id;

  @override
  int get hashCode => Object.hash(SelectedDecision, id);
}

final class SelectedWork extends LineageSelection {
  const SelectedWork(this.name);

  final String name;

  @override
  bool operator ==(Object other) => other is SelectedWork && other.name == name;

  @override
  int get hashCode => Object.hash(SelectedWork, name);
}

final class SelectedVerification extends LineageSelection {
  const SelectedVerification(this.name);

  final String name;

  @override
  bool operator ==(Object other) =>
      other is SelectedVerification && other.name == name;

  @override
  int get hashCode => Object.hash(SelectedVerification, name);
}

typedef ResolvedDecision = ({ThreadDto? thread, DecisionDto? detail});

ResolvedDecision resolveDecision(String decisionId, DesignDto? design) {
  final threads = design?.threads ?? const <ThreadDto>[];
  for (final thread in threads) {
    for (final item in thread.decisions) {
      if (item.id == decisionId) {
        return (thread: thread, detail: item);
      }
    }
  }
  return (thread: null, detail: null);
}

String? threadIdOfDecision(String decisionId, DesignDto? design) {
  final resolved = resolveDecision(decisionId, design);
  if (resolved.thread != null) {
    return resolved.thread!.id;
  }
  final split = decisionId.lastIndexOf('-d');
  if (split <= 0) {
    return null;
  }
  final suffix = decisionId.substring(split + 2);
  if (suffix.isEmpty || int.tryParse(suffix) == null) {
    return null;
  }
  return decisionId.substring(0, split);
}

LineageSelection? defaultLineageSelection(LineageDto lineage) {
  if (lineage.decisions.isNotEmpty) {
    return SelectedDecision(lineage.decisions.first.id);
  }
  if (lineage.work.isNotEmpty) {
    return SelectedWork(lineage.work.first.name);
  }
  if (lineage.verifications.isNotEmpty) {
    return SelectedVerification(lineage.verifications.first.name);
  }
  return null;
}

LineageSelection? normalizeLineageSelection(
  LineageDto lineage,
  LineageSelection? current,
) {
  if (current == null) {
    return defaultLineageSelection(lineage);
  }
  final exists = switch (current) {
    SelectedDecision(:final id) => lineage.decisions.any((one) => one.id == id),
    SelectedWork(:final name) => lineage.work.any((one) => one.name == name),
    SelectedVerification(:final name) => lineage.verifications.any(
      (one) => one.name == name,
    ),
  };
  return exists ? current : defaultLineageSelection(lineage);
}

String lineageStatusLabel(CardStatus status) => switch (status) {
  CardStatus.done => 'done',
  CardStatus.inProgress => 'in progress',
  CardStatus.open => 'open',
  CardStatus.waiting => 'waiting',
};

enum LineageEdgeKind {
  decisionToWork,
  workToVerification,
  rework,
  questionToDecision,
}

class LineageEdge {
  const LineageEdge({
    required this.kind,
    required this.from,
    required this.to,
    required this.fromId,
    required this.toId,
  });

  final LineageEdgeKind kind;
  final Offset from;
  final Offset to;
  final String fromId;
  final String toId;

  bool get isDashed =>
      kind == LineageEdgeKind.rework ||
      kind == LineageEdgeKind.questionToDecision;
}

class PositionedDecision {
  const PositionedDecision({required this.node, required this.center});

  final LineageDecisionDto node;
  final Offset center;
}

class PositionedItem {
  const PositionedItem({required this.node, required this.center});

  final LineageItemDto node;
  final Offset center;
}

class LineageLayout {
  const LineageLayout({
    required this.width,
    required this.height,
    required this.decisionColumnX,
    required this.workColumnX,
    required this.verificationColumnX,
    required this.decisions,
    required this.work,
    required this.verifications,
    required this.edges,
  });

  final double width;
  final double height;
  final double decisionColumnX;
  final double workColumnX;
  final double verificationColumnX;
  final List<PositionedDecision> decisions;
  final List<PositionedItem> work;
  final List<PositionedItem> verifications;
  final List<LineageEdge> edges;

  double get plumeColumnX => width * 0.92;

  static const double minCanvasWidth = 620;
  static const double headerOffsetY = 58;
  static const double rowPitch = 76;
  static const double groupGap = 24;
  static const double bottomPadding = 44;

  static LineageLayout compute(
    LineageDto lineage, {
    required double availableWidth,
    required double availableHeight,
  }) {
    final width = math.max(availableWidth, minCanvasWidth);
    final decisionX = width * 0.17;
    final workX = width * 0.43;
    final verificationX = width * 0.72;

    final workByName = {for (final item in lineage.work) item.name: item};
    final verificationByName = {
      for (final item in lineage.verifications) item.name: item,
    };
    final reworksByOriginal = <String, List<String>>{};
    for (final link in lineage.reworks) {
      reworksByOriginal.putIfAbsent(link.work, () => []).add(link.rework);
    }

    final placedWork = <String, Offset>{};
    final placedVerifications = <String, Offset>{};
    final decisions = <PositionedDecision>[];
    final work = <PositionedItem>[];
    final verifications = <PositionedItem>[];

    var cursorY = headerOffsetY;

    List<String> orderWorkWithReworks(List<String> names) {
      final allowed = names.toSet();
      final ordered = <String>[];
      final visited = <String>{};

      void visit(String name) {
        if (!visited.add(name) || !allowed.contains(name)) {
          return;
        }
        ordered.add(name);
        final children = reworksByOriginal[name] ?? const <String>[];
        for (final child in children) {
          visit(child);
        }
      }

      for (final name in names) {
        final item = workByName[name];
        final reworks = item?.reworks;
        if (reworks == null || !allowed.contains(reworks)) {
          visit(name);
        }
      }
      for (final name in names) {
        visit(name);
      }
      return ordered;
    }

    double placeWorkGroup(List<String> workNames) {
      final ordered = orderWorkWithReworks(workNames);
      final groupYs = <double>[];
      for (final name in ordered) {
        if (placedWork.containsKey(name)) {
          groupYs.add(placedWork[name]!.dy);
          continue;
        }
        final item = workByName[name];
        if (item == null) {
          continue;
        }
        final checks = [
          for (final checkName in item.verifications)
            if (verificationByName.containsKey(checkName) &&
                !placedVerifications.containsKey(checkName))
              verificationByName[checkName]!,
        ];
        final slotCount = math.max(1, checks.length);
        final firstY = cursorY;
        final lastY = cursorY + (slotCount - 1) * rowPitch;
        final workY = (firstY + lastY) / 2;
        final workCenter = Offset(workX, workY);
        placedWork[name] = workCenter;
        work.add(PositionedItem(node: item, center: workCenter));
        groupYs.add(workY);

        for (var i = 0; i < checks.length; i++) {
          final check = checks[i];
          final checkCenter = Offset(verificationX, firstY + i * rowPitch);
          placedVerifications[check.name] = checkCenter;
          verifications.add(PositionedItem(node: check, center: checkCenter));
        }

        cursorY += slotCount * rowPitch;
      }
      if (groupYs.isEmpty) {
        final y = cursorY;
        cursorY += rowPitch;
        return y;
      }
      return (groupYs.first + groupYs.last) / 2;
    }

    final placedDecisions = <String, Offset>{};
    for (var i = 0; i < lineage.decisions.length; i++) {
      final decision = lineage.decisions[i];
      if (i > 0) {
        cursorY += groupGap;
      }
      final decisionY = placeWorkGroup(decision.work);
      final center = Offset(decisionX, decisionY);
      placedDecisions[decision.id] = center;
      decisions.add(PositionedDecision(node: decision, center: center));
    }

    final unplacedWork = [
      for (final item in lineage.work)
        if (!placedWork.containsKey(item.name)) item.name,
    ];
    if (unplacedWork.isNotEmpty) {
      if (decisions.isNotEmpty) {
        cursorY += groupGap;
      }
      placeWorkGroup(unplacedWork);
    }

    final unplacedVerifications = [
      for (final item in lineage.verifications)
        if (!placedVerifications.containsKey(item.name)) item,
    ];
    if (unplacedVerifications.isNotEmpty) {
      if (decisions.isNotEmpty || work.isNotEmpty) {
        cursorY += groupGap;
      }
      for (final item in unplacedVerifications) {
        final center = Offset(verificationX, cursorY);
        placedVerifications[item.name] = center;
        verifications.add(PositionedItem(node: item, center: center));
        cursorY += rowPitch;
      }
    }

    final edges = <LineageEdge>[];
    for (final decision in lineage.decisions) {
      final from = placedDecisions[decision.id];
      if (from == null) {
        continue;
      }
      for (final workName in decision.work) {
        final to = placedWork[workName];
        if (to != null) {
          edges.add(
            LineageEdge(
              kind: LineageEdgeKind.decisionToWork,
              from: Offset(from.dx + 14, from.dy),
              to: Offset(to.dx - 13, to.dy),
              fromId: decision.id,
              toId: workName,
            ),
          );
        }
      }
    }

    for (final item in lineage.work) {
      final from = placedWork[item.name];
      if (from == null) {
        continue;
      }
      for (final checkName in item.verifications) {
        final to = placedVerifications[checkName];
        if (to != null) {
          edges.add(
            LineageEdge(
              kind: LineageEdgeKind.workToVerification,
              from: Offset(from.dx + 13, from.dy),
              to: Offset(to.dx - 13, to.dy),
              fromId: item.name,
              toId: checkName,
            ),
          );
        }
      }
    }

    for (final link in lineage.reworks) {
      final from = placedWork[link.work];
      final to = placedWork[link.rework];
      if (from != null && to != null) {
        final downward = to.dy >= from.dy;
        edges.add(
          LineageEdge(
            kind: LineageEdgeKind.rework,
            from: Offset(from.dx - 12, from.dy + (downward ? 5 : -5)),
            to: Offset(to.dx - 12, to.dy + (downward ? -5 : 5)),
            fromId: link.work,
            toId: link.rework,
          ),
        );
      }
    }

    for (final question in lineage.questions) {
      final targetDecision = question.answeredBy;
      if (targetDecision == null) {
        continue;
      }
      final from =
          placedWork[question.item] ?? placedVerifications[question.item];
      final to = placedDecisions[targetDecision];
      if (from != null && to != null) {
        edges.add(
          LineageEdge(
            kind: LineageEdgeKind.questionToDecision,
            from: Offset(from.dx - 12, from.dy + 6),
            to: Offset(to.dx + 14, to.dy + 6),
            fromId: question.item,
            toId: targetDecision,
          ),
        );
      }
    }

    final contentHeight = cursorY + bottomPadding;
    final height = math.max(availableHeight, contentHeight);

    return LineageLayout(
      width: width,
      height: height,
      decisionColumnX: decisionX,
      workColumnX: workX,
      verificationColumnX: verificationX,
      decisions: decisions,
      work: work,
      verifications: verifications,
      edges: edges,
    );
  }
}

class LineageGraphCanvas extends StatefulWidget {
  const LineageGraphCanvas({
    super.key,
    required this.lineage,
    required this.selection,
    required this.onSelect,
    this.holders = const {},
  });

  final LineageDto lineage;
  final Map<String, String> holders;
  final LineageSelection? selection;
  final ValueChanged<LineageSelection> onSelect;

  @override
  State<LineageGraphCanvas> createState() => _LineageGraphCanvasState();
}

class _LineageGraphCanvasState extends State<LineageGraphCanvas> {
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

  void _resetZoom() {
    setState(() => _transform.value = Matrix4.identity());
  }

  Set<String> _highlightedIds() {
    final selection = widget.selection;
    if (selection == null) {
      return const {};
    }
    switch (selection) {
      case SelectedDecision(:final id):
        final ids = <String>{id};
        for (final decision in widget.lineage.decisions) {
          if (decision.id == id) {
            ids.addAll(decision.work);
            for (final workName in decision.work) {
              for (final item in widget.lineage.work) {
                if (item.name == workName) {
                  ids.addAll(item.verifications);
                }
              }
            }
          }
        }
        return ids;
      case SelectedWork(:final name):
        final ids = <String>{name};
        for (final item in widget.lineage.work) {
          if (item.name == name) {
            if (item.decision != null) {
              ids.add(item.decision!);
            }
            if (item.reworks != null) {
              ids.add(item.reworks!);
            }
            ids.addAll(item.verifications);
          }
        }
        for (final link in widget.lineage.reworks) {
          if (link.work == name || link.rework == name) {
            ids.add(link.work);
            ids.add(link.rework);
          }
        }
        return ids;
      case SelectedVerification(:final name):
        final ids = <String>{name};
        for (final item in widget.lineage.verifications) {
          if (item.name == name && item.verifies != null) {
            ids.add(item.verifies!);
            for (final work in widget.lineage.work) {
              if (work.name == item.verifies && work.decision != null) {
                ids.add(work.decision!);
              }
            }
          }
        }
        return ids;
    }
  }

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    final highlighted = _highlightedIds();
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Expanded(
          child: LayoutBuilder(
            builder: (context, constraints) {
              final layout = LineageLayout.compute(
                widget.lineage,
                availableWidth: constraints.maxWidth,
                availableHeight: constraints.maxHeight,
              );
              final labelWidth = (layout.width * 0.28).clamp(132.0, 210.0);
              return Stack(
                children: [
                  Positioned.fill(
                    child: ClipRect(
                      child: InteractiveViewer(
                        transformationController: _transform,
                        constrained: false,
                        minScale: _minScale,
                        maxScale: _maxScale,
                        boundaryMargin: const EdgeInsets.all(64),
                        child: SizedBox(
                          width: layout.width,
                          height: layout.height,
                          child: Stack(
                            clipBehavior: Clip.none,
                            children: [
                              Positioned.fill(
                                child: CustomPaint(
                                  key: const Key('atlas-lineage-edges'),
                                  painter: LineageEdgesPainter(
                                    edges: layout.edges,
                                    colors: colors,
                                    highlightedIds: highlighted,
                                  ),
                                ),
                              ),
                              _ColumnHeading(
                                label: 'Decisions',
                                centerX: layout.decisionColumnX,
                                width: labelWidth,
                              ),
                              _ColumnHeading(
                                label: 'Work',
                                centerX: layout.workColumnX,
                                width: labelWidth,
                              ),
                              _ColumnHeading(
                                label: 'Verification',
                                centerX: layout.verificationColumnX,
                                width: labelWidth,
                              ),
                              _ColumnHeading(
                                label: 'Plumes',
                                centerX: layout.plumeColumnX,
                                width: labelWidth * 0.6,
                              ),
                              for (final entry in layout.work)
                                if (widget.holders[entry.node.name] != null)
                                  _PlumeMark(
                                    key: Key(
                                      'lineage-plume-${entry.node.name}',
                                    ),
                                    plume: widget.holders[entry.node.name]!,
                                    from: entry.center.dx,
                                    to: layout.plumeColumnX,
                                    y: entry.center.dy,
                                    colors: colors,
                                  ),
                              for (final entry in layout.decisions)
                                _DecisionNodeWidget(
                                  key: Key('lineage-decision-${entry.node.id}'),
                                  decision: entry.node,
                                  center: entry.center,
                                  labelWidth: labelWidth,
                                  isSelected:
                                      widget.selection ==
                                      SelectedDecision(entry.node.id),
                                  onTap: () => widget.onSelect(
                                    SelectedDecision(entry.node.id),
                                  ),
                                ),
                              for (final entry in layout.work)
                                _ItemNodeWidget(
                                  key: Key('lineage-work-${entry.node.name}'),
                                  item: entry.node,
                                  center: entry.center,
                                  labelWidth: labelWidth,
                                  accentColor: colors.work,
                                  kindLabel: 'Work',
                                  isSelected:
                                      widget.selection ==
                                      SelectedWork(entry.node.name),
                                  onTap: () => widget.onSelect(
                                    SelectedWork(entry.node.name),
                                  ),
                                ),
                              for (final entry in layout.verifications)
                                _ItemNodeWidget(
                                  key: Key(
                                    'lineage-verification-${entry.node.name}',
                                  ),
                                  item: entry.node,
                                  center: entry.center,
                                  labelWidth: labelWidth,
                                  accentColor: colors.verification,
                                  kindLabel: 'Verification',
                                  isSelected:
                                      widget.selection ==
                                      SelectedVerification(entry.node.name),
                                  onTap: () => widget.onSelect(
                                    SelectedVerification(entry.node.name),
                                  ),
                                ),
                            ],
                          ),
                        ),
                      ),
                    ),
                  ),
                  Positioned(
                    right: 0,
                    bottom: 0,
                    child: _ZoomControls(
                      onZoomIn: () => _zoomBy(_zoomStep),
                      onZoomOut: () => _zoomBy(1 / _zoomStep),
                      onFit: _resetZoom,
                    ),
                  ),
                ],
              );
            },
          ),
        ),
        const SizedBox(height: 12),
        const _LineageLegend(),
      ],
    );
  }
}

class LineageEdgesPainter extends CustomPainter {
  const LineageEdgesPainter({
    required this.edges,
    required this.colors,
    required this.highlightedIds,
  });

  final List<LineageEdge> edges;
  final PlumageColors colors;
  final Set<String> highlightedIds;

  @override
  void paint(Canvas canvas, Size size) {
    final hasSelection = highlightedIds.isNotEmpty;
    for (final edge in edges) {
      final isHighlighted =
          !hasSelection ||
          (highlightedIds.contains(edge.fromId) &&
              highlightedIds.contains(edge.toId));
      final baseColor = switch (edge.kind) {
        LineageEdgeKind.decisionToWork => colors.decision,
        LineageEdgeKind.workToVerification => colors.verification,
        LineageEdgeKind.rework => colors.attention,
        LineageEdgeKind.questionToDecision => colors.attention,
      };
      final alpha = isHighlighted ? 0.85 : 0.3;
      final strokeWidth = isHighlighted ? 1.8 : 1.3;
      final paint = Paint()
        ..color = baseColor.withValues(alpha: alpha)
        ..style = PaintingStyle.stroke
        ..strokeWidth = strokeWidth
        ..strokeCap = StrokeCap.round;

      final path = _pathFor(edge);
      if (edge.isDashed) {
        _drawDashedPath(canvas, path, paint, dash: 5, gap: 4);
        if (edge.kind == LineageEdgeKind.rework) {
          _drawArrowHead(canvas, edge.to, baseColor.withValues(alpha: alpha));
        }
      } else {
        canvas.drawPath(path, paint);
      }
    }
  }

  Path _pathFor(LineageEdge edge) {
    final from = edge.from;
    final to = edge.to;
    final path = Path()..moveTo(from.dx, from.dy);
    switch (edge.kind) {
      case LineageEdgeKind.decisionToWork:
      case LineageEdgeKind.workToVerification:
        final midX = (from.dx + to.dx) / 2;
        path.cubicTo(midX, from.dy, midX, to.dy, to.dx, to.dy);
      case LineageEdgeKind.rework:
        final dy = (to.dy - from.dy).abs();
        final bow = (36.0 + dy * 0.22).clamp(36.0, 92.0);
        final ctrlX = math.min(from.dx, to.dx) - bow;
        path.cubicTo(ctrlX, from.dy, ctrlX, to.dy, to.dx, to.dy);
      case LineageEdgeKind.questionToDecision:
        final midY = math.max(from.dy, to.dy) + 38;
        final ctrl1X = from.dx - (from.dx - to.dx) * 0.3;
        final ctrl2X = to.dx + (from.dx - to.dx) * 0.3;
        path.cubicTo(ctrl1X, midY, ctrl2X, midY, to.dx, to.dy);
    }
    return path;
  }

  void _drawDashedPath(
    Canvas canvas,
    Path path,
    Paint paint, {
    required double dash,
    required double gap,
  }) {
    for (final metric in path.computeMetrics()) {
      var distance = 0.0;
      while (distance < metric.length) {
        final end = math.min(distance + dash, metric.length);
        canvas.drawPath(metric.extractPath(distance, end), paint);
        distance += dash + gap;
      }
    }
  }

  void _drawArrowHead(Canvas canvas, Offset tip, Color color) {
    final arrow = Path()
      ..moveTo(tip.dx, tip.dy)
      ..lineTo(tip.dx - 6, tip.dy - 3.5)
      ..lineTo(tip.dx - 6, tip.dy + 3.5)
      ..close();
    canvas.drawPath(arrow, Paint()..color = color);
  }

  @override
  bool shouldRepaint(covariant LineageEdgesPainter oldDelegate) =>
      edges != oldDelegate.edges ||
      colors != oldDelegate.colors ||
      highlightedIds != oldDelegate.highlightedIds;
}

class _PlumeMark extends StatelessWidget {
  const _PlumeMark({
    super.key,
    required this.plume,
    required this.from,
    required this.to,
    required this.y,
    required this.colors,
  });

  final String plume;
  final double from;
  final double to;
  final double y;
  final PlumageColors colors;

  @override
  Widget build(BuildContext context) {
    final tint = colors.areaColor(
      plume.codeUnits.fold(0, (sum, unit) => sum + unit),
    );
    return Stack(
      clipBehavior: Clip.none,
      children: [
        Positioned(
          left: from,
          top: y,
          width: to - from,
          height: 1,
          child: ColoredBox(color: colors.edge.withValues(alpha: 0.6)),
        ),
        Positioned(
          left: to - 40,
          top: y - 24,
          width: 80,
          child: Text(
            plume,
            textAlign: TextAlign.center,
            maxLines: 1,
            overflow: TextOverflow.ellipsis,
            style: TextStyle(color: colors.textMuted, fontSize: 11),
          ),
        ),
        Positioned(
          left: to - 5,
          top: y - 5,
          width: 10,
          height: 10,
          child: DecoratedBox(
            decoration: BoxDecoration(color: tint, shape: BoxShape.circle),
          ),
        ),
      ],
    );
  }
}

class _ColumnHeading extends StatelessWidget {
  const _ColumnHeading({
    required this.label,
    required this.centerX,
    required this.width,
  });

  final String label;
  final double centerX;
  final double width;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    return Positioned(
      left: centerX - width / 2,
      top: 4,
      width: width,
      child: Text(
        label,
        textAlign: TextAlign.center,
        maxLines: 1,
        overflow: TextOverflow.ellipsis,
        style: TextStyle(
          color: colors.textMuted,
          fontSize: 13,
          fontWeight: FontWeight.w600,
        ),
      ),
    );
  }
}

class _DecisionNodeWidget extends StatelessWidget {
  const _DecisionNodeWidget({
    super.key,
    required this.decision,
    required this.center,
    required this.labelWidth,
    required this.isSelected,
    required this.onTap,
  });

  final LineageDecisionDto decision;
  final Offset center;
  final double labelWidth;
  final bool isSelected;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    final label = decision.decided ?? decision.id;
    return Positioned(
      left: center.dx - labelWidth / 2,
      top: center.dy - 34,
      width: labelWidth,
      child: Semantics(
        button: true,
        selected: isSelected,
        label: 'Decision: $label',
        excludeSemantics: true,
        onTap: onTap,
        child: Tooltip(
          message: label,
          child: InkWell(
            borderRadius: BorderRadius.circular(8),
            focusColor: colors.focus.withValues(alpha: 0.25),
            onTap: onTap,
            child: Padding(
              padding: const EdgeInsets.symmetric(horizontal: 4, vertical: 2),
              child: Column(
                mainAxisSize: MainAxisSize.min,
                children: [
                  Text(
                    label,
                    textAlign: TextAlign.center,
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                    style: TextStyle(
                      color: isSelected ? colors.text : colors.text2,
                      fontSize: 12.5,
                      fontWeight: FontWeight.w600,
                    ),
                  ),
                  const SizedBox(height: 6),
                  SizedBox(
                    width: 28,
                    height: 28,
                    child: Center(
                      child: Transform.rotate(
                        angle: math.pi / 4,
                        child: Container(
                          width: 17,
                          height: 17,
                          decoration: BoxDecoration(
                            color: colors.decision,
                            border: Border.all(
                              color: isSelected ? colors.text : colors.decision,
                              width: 2,
                            ),
                            boxShadow: isSelected
                                ? [
                                    BoxShadow(
                                      color: colors.focus.withValues(
                                        alpha: 0.45,
                                      ),
                                      blurRadius: 0,
                                      spreadRadius: 3,
                                    ),
                                  ]
                                : null,
                          ),
                        ),
                      ),
                    ),
                  ),
                ],
              ),
            ),
          ),
        ),
      ),
    );
  }
}

class _ItemNodeWidget extends StatelessWidget {
  const _ItemNodeWidget({
    super.key,
    required this.item,
    required this.center,
    required this.labelWidth,
    required this.accentColor,
    required this.kindLabel,
    required this.isSelected,
    required this.onTap,
  });

  final LineageItemDto item;
  final Offset center;
  final double labelWidth;
  final Color accentColor;
  final String kindLabel;
  final bool isSelected;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    final isWaiting = item.status == CardStatus.waiting;
    final strokeColor = isWaiting ? colors.attention : accentColor;
    final fillColor = switch (item.status) {
      CardStatus.done => strokeColor,
      CardStatus.inProgress => Color.lerp(colors.canvas, strokeColor, 0.45)!,
      CardStatus.open => colors.canvas,
      CardStatus.waiting => colors.attention,
    };
    final textColor = isWaiting
        ? colors.attention
        : (isSelected ? colors.text : colors.text2);
    final statusText = lineageStatusLabel(item.status);

    return Positioned(
      left: center.dx - labelWidth / 2,
      top: center.dy - 32,
      width: labelWidth,
      child: Semantics(
        button: true,
        selected: isSelected,
        label: '$kindLabel ${item.name}, $statusText',
        excludeSemantics: true,
        onTap: onTap,
        child: Tooltip(
          message: '${item.name} ($statusText)',
          child: InkWell(
            borderRadius: BorderRadius.circular(8),
            focusColor: colors.focus.withValues(alpha: 0.25),
            onTap: onTap,
            child: Padding(
              padding: const EdgeInsets.symmetric(horizontal: 4, vertical: 2),
              child: Column(
                mainAxisSize: MainAxisSize.min,
                children: [
                  Text(
                    item.name,
                    textAlign: TextAlign.center,
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                    style: TextStyle(
                      color: textColor,
                      fontSize: 12.5,
                      fontWeight: isSelected
                          ? FontWeight.w600
                          : FontWeight.w500,
                    ),
                  ),
                  const SizedBox(height: 8),
                  Container(
                    width: 20,
                    height: 20,
                    decoration: BoxDecoration(
                      color: fillColor,
                      borderRadius: BorderRadius.circular(6),
                      border: Border.all(
                        color: isSelected ? colors.text : strokeColor,
                        width: 2,
                      ),
                      boxShadow: isSelected
                          ? [
                              BoxShadow(
                                color: colors.focus.withValues(alpha: 0.45),
                                blurRadius: 0,
                                spreadRadius: 3,
                              ),
                            ]
                          : null,
                    ),
                  ),
                ],
              ),
            ),
          ),
        ),
      ),
    );
  }
}

class _ZoomControls extends StatelessWidget {
  const _ZoomControls({
    required this.onZoomIn,
    required this.onZoomOut,
    required this.onFit,
  });

  final VoidCallback onZoomIn;
  final VoidCallback onZoomOut;
  final VoidCallback onFit;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    return Semantics(
      container: true,
      label: 'Zoom',
      child: Container(
        decoration: BoxDecoration(
          color: colors.panel,
          borderRadius: BorderRadius.circular(AtlasSpacing.radius),
          border: Border.all(color: colors.line),
        ),
        clipBehavior: Clip.antiAlias,
        child: Column(
          mainAxisSize: MainAxisSize.min,
          children: [
            _ZoomButton(
              label: 'Zoom in',
              onTap: onZoomIn,
              child: Text(
                '+',
                style: TextStyle(
                  color: colors.text,
                  fontSize: 18,
                  fontWeight: FontWeight.w500,
                ),
              ),
            ),
            Divider(height: 1, thickness: 1, color: colors.line),
            _ZoomButton(
              label: 'Zoom out',
              onTap: onZoomOut,
              child: Text(
                '−',
                style: TextStyle(
                  color: colors.text,
                  fontSize: 18,
                  fontWeight: FontWeight.w500,
                ),
              ),
            ),
            Divider(height: 1, thickness: 1, color: colors.line),
            _ZoomButton(
              label: 'Fit graph',
              onTap: onFit,
              child: Icon(Icons.fit_screen, size: 16, color: colors.text),
            ),
          ],
        ),
      ),
    );
  }
}

class _ZoomButton extends StatelessWidget {
  const _ZoomButton({
    required this.label,
    required this.onTap,
    required this.child,
  });

  final String label;
  final VoidCallback onTap;
  final Widget child;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    return Semantics(
      button: true,
      label: label,
      excludeSemantics: true,
      onTap: onTap,
      child: Material(
        color: Colors.transparent,
        child: InkWell(
          focusColor: colors.focus.withValues(alpha: 0.25),
          onTap: onTap,
          child: SizedBox(width: 38, height: 38, child: Center(child: child)),
        ),
      ),
    );
  }
}

class _LineageLegend extends StatelessWidget {
  const _LineageLegend();

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    return Wrap(
      spacing: 18,
      runSpacing: 8,
      crossAxisAlignment: WrapCrossAlignment.center,
      children: [
        _LegendSwatch(label: 'done', fill: colors.work, stroke: colors.work),
        _LegendSwatch(
          label: 'in progress',
          fill: Color.lerp(colors.canvas, colors.work, 0.45)!,
          stroke: colors.work,
        ),
        _LegendSwatch(
          label: 'open',
          fill: Colors.transparent,
          stroke: colors.work,
        ),
        _LegendSwatch(
          label: 'waiting',
          fill: colors.attention,
          stroke: colors.attention,
        ),
        Row(
          mainAxisSize: MainAxisSize.min,
          children: [
            SizedBox(
              width: 24,
              height: 12,
              child: CustomPaint(
                painter: _DashedSwatchPainter(color: colors.attention),
              ),
            ),
            const SizedBox(width: 7),
            Text(
              'Dashed line shows rework',
              style: TextStyle(color: colors.textMuted, fontSize: 12),
            ),
          ],
        ),
      ],
    );
  }
}

class _LegendSwatch extends StatelessWidget {
  const _LegendSwatch({
    required this.label,
    required this.fill,
    required this.stroke,
  });

  final String label;
  final Color fill;
  final Color stroke;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    return Row(
      mainAxisSize: MainAxisSize.min,
      children: [
        Container(
          width: 11,
          height: 11,
          decoration: BoxDecoration(
            color: fill,
            borderRadius: BorderRadius.circular(3),
            border: Border.all(color: stroke, width: 1.5),
          ),
        ),
        const SizedBox(width: 7),
        Text(label, style: TextStyle(color: colors.textMuted, fontSize: 12)),
      ],
    );
  }
}

class _DashedSwatchPainter extends CustomPainter {
  const _DashedSwatchPainter({required this.color});

  final Color color;

  @override
  void paint(Canvas canvas, Size size) {
    final paint = Paint()
      ..color = color
      ..strokeWidth = 1.8
      ..strokeCap = StrokeCap.round;
    final y = size.height / 2;
    canvas.drawLine(Offset(1, y), Offset(7, y), paint);
    canvas.drawLine(Offset(11, y), Offset(17, y), paint);
    canvas.drawLine(Offset(21, y), Offset(23, y), paint);
  }

  @override
  bool shouldRepaint(covariant _DashedSwatchPainter oldDelegate) =>
      color != oldDelegate.color;
}

class LineageInspectorPanel extends StatelessWidget {
  const LineageInspectorPanel({
    super.key,
    required this.lineage,
    required this.design,
    required this.selection,
    required this.onSelect,
    required this.onOpenDesign,
    required this.onOpenQuestion,
  });

  final LineageDto lineage;
  final DesignDto? design;
  final LineageSelection? selection;
  final ValueChanged<LineageSelection> onSelect;
  final ValueChanged<String>? onOpenDesign;
  final ValueChanged<String>? onOpenQuestion;

  @override
  Widget build(BuildContext context) {
    final active = normalizeLineageSelection(lineage, selection);
    if (active == null) {
      return const SizedBox.shrink();
    }
    return switch (active) {
      SelectedDecision(:final id) => _DecisionInspector(
        lineage: lineage,
        design: design,
        decision: lineage.decisions.firstWhere((one) => one.id == id),
        onSelect: onSelect,
        onOpenDesign: onOpenDesign,
        onOpenQuestion: onOpenQuestion,
      ),
      SelectedWork(:final name) => _ItemInspector(
        lineage: lineage,
        design: design,
        item: lineage.work.firstWhere((one) => one.name == name),
        isVerification: false,
        onSelect: onSelect,
        onOpenDesign: onOpenDesign,
        onOpenQuestion: onOpenQuestion,
      ),
      SelectedVerification(:final name) => _ItemInspector(
        lineage: lineage,
        design: design,
        item: lineage.verifications.firstWhere((one) => one.name == name),
        isVerification: true,
        onSelect: onSelect,
        onOpenDesign: onOpenDesign,
        onOpenQuestion: onOpenQuestion,
      ),
    };
  }
}

class _DecisionInspector extends StatelessWidget {
  const _DecisionInspector({
    required this.lineage,
    required this.design,
    required this.decision,
    required this.onSelect,
    required this.onOpenDesign,
    required this.onOpenQuestion,
  });

  final LineageDto lineage;
  final DesignDto? design;
  final LineageDecisionDto decision;
  final ValueChanged<LineageSelection> onSelect;
  final ValueChanged<String>? onOpenDesign;
  final ValueChanged<String>? onOpenQuestion;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    final resolved = resolveDecision(decision.id, design);
    final detail = resolved.detail;
    final threadId = threadIdOfDecision(decision.id, design);
    final heading = detail?.now.decided ?? decision.decided ?? decision.id;
    final authorLine = detail != null
        ? detail.earlier.isEmpty
              ? 'Decided by ${detail.now.by}, ${detail.now.age}'
              : 'Worded by ${detail.now.by}, ${detail.now.age} '
                    '(first by ${detail.firstBy}, ${detail.firstAge})'
        : 'Wording author unavailable';

    final workByName = {for (final item in lineage.work) item.name: item};
    final verificationByName = {
      for (final item in lineage.verifications) item.name: item,
    };

    final relatedWork = <LineageItemDto>[
      for (final name in decision.work)
        if (workByName.containsKey(name)) workByName[name]!,
    ];
    final relatedVerifications = <LineageItemDto>[];
    final seenVerifications = <String>{};
    for (final work in relatedWork) {
      for (final checkName in work.verifications) {
        final check = verificationByName[checkName];
        if (check != null && seenVerifications.add(checkName)) {
          relatedVerifications.add(check);
        }
      }
    }

    final relatedItemNames = <String>{
      for (final work in relatedWork) work.name,
      for (final check in relatedVerifications) check.name,
    };
    final relatedQuestionIds = <String>{
      for (final work in relatedWork) ...work.questions,
      for (final check in relatedVerifications) ...check.questions,
    };
    final raisedQuestions = [
      for (final question in lineage.questions)
        if (relatedItemNames.contains(question.item) ||
            relatedQuestionIds.contains(question.id))
          question,
    ];
    final answeredQuestions = [
      for (final question in lineage.questions)
        if (question.answeredBy == decision.id) question,
    ];

    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Text(
          decision.id,
          style: TextStyle(
            color: colors.decision,
            fontSize: 12,
            fontWeight: FontWeight.w600,
          ),
        ),
        const SizedBox(height: 4),
        Text(
          heading,
          style: TextStyle(
            color: colors.text,
            fontSize: 22,
            fontWeight: FontWeight.w600,
            height: 1.25,
          ),
        ),
        const SizedBox(height: 6),
        Text(
          authorLine,
          style: TextStyle(color: colors.textMuted, fontSize: 13),
        ),
        if (detail != null) ...[
          const SizedBox(height: 18),
          Text(
            detail.now.why,
            style: TextStyle(color: colors.text2, fontSize: 15, height: 1.55),
          ),
          if (detail.now.considered.isNotEmpty) ...[
            const SizedBox(height: 12),
            Text(
              'Considered: ${detail.now.considered.join('; ')}',
              style: TextStyle(
                color: colors.textMuted,
                fontSize: 13,
                height: 1.45,
              ),
            ),
          ],
        ] else if (decision.decided == null) ...[
          const SizedBox(height: 18),
          Text(
            'Decision ruling details are not available yet.',
            style: TextStyle(color: colors.textMuted, fontSize: 14),
          ),
        ],
        if (decision.follows.isNotEmpty) ...[
          const SizedBox(height: AtlasSpacing.inspectorGap),
          _InspectorSection(
            heading: 'Follows',
            children: [
              for (final followed in decision.follows)
                Text(
                  [
                    followed,
                    if (resolveDecision(followed, design).detail
                        case final detail?)
                      detail.now.decided,
                  ].join(': '),
                  style: TextStyle(color: colors.text2, fontSize: 14),
                ),
            ],
          ),
        ],
        if (answeredQuestions.isNotEmpty) ...[
          const SizedBox(height: AtlasSpacing.inspectorGap),
          _InspectorSection(
            heading: 'Answers question',
            children: [
              for (final question in answeredQuestions)
                _QuestionRow(question: question, onOpen: onOpenQuestion),
            ],
          ),
        ],
        const SizedBox(height: AtlasSpacing.inspectorGap),
        _InspectorSection(
          heading: 'What came from it',
          children: [
            if (relatedWork.isEmpty && relatedVerifications.isEmpty)
              Text(
                'No work items linked yet.',
                style: TextStyle(color: colors.textMuted, fontSize: 13),
              )
            else ...[
              for (final item in relatedWork)
                _LinkedItemRow(
                  name: item.name,
                  subtitle: item.reworks == null
                      ? null
                      : 'rework of ${item.reworks}',
                  status: item.status,
                  onTap: () => onSelect(SelectedWork(item.name)),
                ),
              for (final item in relatedVerifications)
                _LinkedItemRow(
                  name: item.name,
                  subtitle: item.verifies == null
                      ? null
                      : 'verifies ${item.verifies}',
                  status: item.status,
                  onTap: () => onSelect(SelectedVerification(item.name)),
                ),
            ],
          ],
        ),
        const SizedBox(height: AtlasSpacing.inspectorGap),
        _InspectorSection(
          heading: 'Questions it raised',
          children: [
            if (raisedQuestions.isEmpty)
              Text(
                'No questions raised.',
                style: TextStyle(color: colors.textMuted, fontSize: 13),
              )
            else
              for (final question in raisedQuestions)
                _QuestionRow(question: question, onOpen: onOpenQuestion),
          ],
        ),
        const Spacer(),
        if (threadId != null && onOpenDesign != null) ...[
          const SizedBox(height: AtlasSpacing.inspectorGap),
          _OpenInDesignButton(onPressed: () => onOpenDesign!(threadId)),
        ],
      ],
    );
  }
}

class _ItemInspector extends StatelessWidget {
  const _ItemInspector({
    required this.lineage,
    required this.design,
    required this.item,
    required this.isVerification,
    required this.onSelect,
    required this.onOpenDesign,
    required this.onOpenQuestion,
  });

  final LineageDto lineage;
  final DesignDto? design;
  final LineageItemDto item;
  final bool isVerification;
  final ValueChanged<LineageSelection> onSelect;
  final ValueChanged<String>? onOpenDesign;
  final ValueChanged<String>? onOpenQuestion;

  String? _linkedDecisionId() {
    if (item.decision != null) {
      return item.decision;
    }
    if (item.verifies != null) {
      for (final work in lineage.work) {
        if (work.name == item.verifies) {
          return work.decision;
        }
      }
    }
    return null;
  }

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    final decisionId = _linkedDecisionId();
    final decisionNode = decisionId == null
        ? null
        : lineage.decisions.where((one) => one.id == decisionId).firstOrNull;
    final resolved = decisionId == null
        ? (thread: null, detail: null)
        : resolveDecision(decisionId, design);
    final threadId = decisionId == null
        ? null
        : threadIdOfDecision(decisionId, design);

    final reworkedBy = [
      for (final link in lineage.reworks)
        if (link.work == item.name) link.rework,
    ];
    final workByName = {for (final one in lineage.work) one.name: one};
    final verificationByName = {
      for (final one in lineage.verifications) one.name: one,
    };
    final itemQuestions = [
      for (final question in lineage.questions)
        if (question.item == item.name || item.questions.contains(question.id))
          question,
    ];
    final kindLabel = isVerification ? 'Verification' : 'Work';
    final statusColor = item.status == CardStatus.waiting
        ? colors.attention
        : colors.textMuted;

    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Text(
          '$kindLabel · ${lineageStatusLabel(item.status)}',
          style: TextStyle(
            color: statusColor,
            fontSize: 12,
            fontWeight: FontWeight.w600,
          ),
        ),
        const SizedBox(height: 4),
        Text(
          item.name,
          style: TextStyle(
            color: colors.text,
            fontSize: 22,
            fontWeight: FontWeight.w600,
            height: 1.25,
          ),
        ),
        const SizedBox(height: 6),
        Text(
          item.title,
          style: TextStyle(color: colors.text2, fontSize: 14, height: 1.45),
        ),
        if (decisionId != null) ...[
          const SizedBox(height: AtlasSpacing.inspectorGap),
          _InspectorSection(
            heading: 'Decision',
            children: [
              InkWell(
                borderRadius: BorderRadius.circular(8),
                onTap: decisionNode == null
                    ? null
                    : () => onSelect(SelectedDecision(decisionId)),
                child: Padding(
                  padding: const EdgeInsets.symmetric(vertical: 4),
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      Text(
                        resolved.detail?.now.decided ??
                            decisionNode?.decided ??
                            decisionId,
                        style: TextStyle(
                          color: colors.decision,
                          fontSize: 14,
                          fontWeight: FontWeight.w500,
                        ),
                      ),
                      if (resolved.detail != null) ...[
                        const SizedBox(height: 2),
                        Text(
                          'Worded by ${resolved.detail!.now.by}, '
                          '${resolved.detail!.now.age}',
                          style: TextStyle(
                            color: colors.textMuted,
                            fontSize: 12,
                          ),
                        ),
                      ],
                    ],
                  ),
                ),
              ),
            ],
          ),
        ],
        if (item.reworks != null ||
            reworkedBy.isNotEmpty ||
            item.verifies != null ||
            item.verifications.isNotEmpty) ...[
          const SizedBox(height: AtlasSpacing.inspectorGap),
          _InspectorSection(
            heading: 'Links',
            children: [
              if (item.reworks != null)
                _LinkedItemRow(
                  name: item.reworks!,
                  subtitle: 'reworks',
                  status: workByName[item.reworks!]?.status,
                  onTap: workByName.containsKey(item.reworks!)
                      ? () => onSelect(SelectedWork(item.reworks!))
                      : null,
                ),
              for (final name in reworkedBy)
                _LinkedItemRow(
                  name: name,
                  subtitle: 'reworked by',
                  status: workByName[name]?.status,
                  onTap: workByName.containsKey(name)
                      ? () => onSelect(SelectedWork(name))
                      : null,
                ),
              if (item.verifies != null)
                _LinkedItemRow(
                  name: item.verifies!,
                  subtitle: 'verifies',
                  status: workByName[item.verifies!]?.status,
                  onTap: workByName.containsKey(item.verifies!)
                      ? () => onSelect(SelectedWork(item.verifies!))
                      : null,
                ),
              for (final name in item.verifications)
                _LinkedItemRow(
                  name: name,
                  subtitle: 'verification',
                  status: verificationByName[name]?.status,
                  onTap: verificationByName.containsKey(name)
                      ? () => onSelect(SelectedVerification(name))
                      : null,
                ),
            ],
          ),
        ],
        const SizedBox(height: AtlasSpacing.inspectorGap),
        _InspectorSection(
          heading: 'Questions it raised',
          children: [
            if (itemQuestions.isEmpty)
              Text(
                'No questions raised.',
                style: TextStyle(color: colors.textMuted, fontSize: 13),
              )
            else
              for (final question in itemQuestions)
                _QuestionRow(question: question, onOpen: onOpenQuestion),
          ],
        ),
        const Spacer(),
        if (threadId != null && onOpenDesign != null) ...[
          const SizedBox(height: AtlasSpacing.inspectorGap),
          _OpenInDesignButton(onPressed: () => onOpenDesign!(threadId)),
        ],
      ],
    );
  }
}

class _InspectorSection extends StatelessWidget {
  const _InspectorSection({required this.heading, required this.children});

  final String heading;
  final List<Widget> children;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Text(
          heading,
          style: TextStyle(
            color: colors.textMuted,
            fontSize: 13,
            fontWeight: FontWeight.w600,
          ),
        ),
        const SizedBox(height: 10),
        for (var i = 0; i < children.length; i++) ...[
          if (i > 0) const SizedBox(height: 8),
          children[i],
        ],
      ],
    );
  }
}

class _LinkedItemRow extends StatelessWidget {
  const _LinkedItemRow({
    required this.name,
    required this.subtitle,
    required this.status,
    required this.onTap,
  });

  final String name;
  final String? subtitle;
  final CardStatus? status;
  final VoidCallback? onTap;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    final statusColor = status == CardStatus.waiting
        ? colors.attention
        : colors.textMuted;
    return InkWell(
      borderRadius: BorderRadius.circular(6),
      onTap: onTap,
      child: Padding(
        padding: const EdgeInsets.symmetric(vertical: 3),
        child: Row(
          crossAxisAlignment: CrossAxisAlignment.baseline,
          textBaseline: TextBaseline.alphabetic,
          children: [
            Expanded(
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Text(
                    name,
                    style: TextStyle(
                      color: colors.text2,
                      fontSize: 14,
                      height: 1.35,
                    ),
                  ),
                  if (subtitle != null)
                    Text(
                      subtitle!,
                      style: TextStyle(color: colors.textMuted, fontSize: 12),
                    ),
                ],
              ),
            ),
            if (status != null) ...[
              const SizedBox(width: 12),
              Text(
                lineageStatusLabel(status!),
                style: TextStyle(color: statusColor, fontSize: 12),
              ),
            ],
          ],
        ),
      ),
    );
  }
}

class _QuestionRow extends StatelessWidget {
  const _QuestionRow({required this.question, required this.onOpen});

  final LineageQuestionDto question;
  final ValueChanged<String>? onOpen;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    final isOpen = question.answeredBy == null;
    final detail = isOpen
        ? 'Raised on ${question.item}'
        : 'Raised on ${question.item} · answered by ${question.answeredBy}';
    return InkWell(
      borderRadius: BorderRadius.circular(6),
      onTap: onOpen == null ? null : () => onOpen!(question.id),
      child: Padding(
        padding: const EdgeInsets.symmetric(vertical: 3),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            Text(
              question.asked,
              style: TextStyle(
                color: isOpen ? colors.attention : colors.text2,
                fontSize: 14,
                height: 1.45,
              ),
            ),
            const SizedBox(height: 2),
            Text(
              detail,
              style: TextStyle(color: colors.textMuted, fontSize: 12),
            ),
          ],
        ),
      ),
    );
  }
}

class _OpenInDesignButton extends StatelessWidget {
  const _OpenInDesignButton({required this.onPressed});

  final VoidCallback onPressed;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    return FilledButton(
      style: FilledButton.styleFrom(
        backgroundColor: colors.accent,
        foregroundColor: colors.onAccent,
        minimumSize: const Size(0, 36),
        padding: const EdgeInsets.symmetric(horizontal: 14),
        shape: RoundedRectangleBorder(borderRadius: BorderRadius.circular(10)),
        textStyle: Theme.of(context).textTheme.labelLarge
            ?.copyWith(fontSize: 13, fontWeight: FontWeight.w500),
      ),
      onPressed: onPressed,
      child: const Text('Open in design'),
    );
  }
}
